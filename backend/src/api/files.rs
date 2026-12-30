//! 时间线、详情、软删除、回收站与统计（#10 的端点清单，#11 的语义）。

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::auth::{require_admin, require_session};
use crate::api::{ApiError, AppState};
use crate::clock;
use crate::cursor::Cursor;
use crate::sign::cdn;
use crate::store::{self, ThumbRow, TimelineItem};

/// 访问链接有效期：12 小时（#3）。
const CDN_TTL_MS: i64 = 12 * 60 * 60 * 1000;
const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 200;

/// 文件相关路由：时间线/回收站列表、详情、软删除、批量软删除、恢复、彻底删除与统计。
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/files", get(list_files))
        .route("/api/files/{id}", get(file_detail).delete(delete_file))
        .route("/api/files/batch-delete", post(batch_delete))
        .route("/api/files/{id}/restore", post(restore_file))
        .route("/api/files/{id}/purge", post(purge_file))
        .route("/api/stats", get(stats))
}

/// `/api/files` 的查询参数。
#[derive(Debug, Deserialize)]
pub struct ListParams {
    /// 上一页响应里的 `next_cursor`，原样带回；回收站视图忽略此参数。
    pub cursor: Option<String>,
    /// 每页条数，缺省 50，钳制到 `1..=200`。
    pub limit: Option<i64>,
    /// 非 0 表示列出回收站；缺省或 0 为正常时间线。
    pub deleted: Option<i64>,
}

/// 给一个对象签发 CDN 访问链接（Type A 鉴权，#3）。
///
/// 返回 `(url, expires_at_ms)`；过期时间固定为 `now_ms + CDN_TTL_MS`。
/// 系统随机源失败时返回 `None`。
fn signed_url(state: &AppState, object_key: &str, now_ms: i64) -> Option<(String, i64)> {
    let mut random = [0u8; 16];
    getrandom::getrandom(&mut random).ok()?;
    let rand = crate::sign::v4::to_hex(&random);
    let url = cdn::signed_url(
        &state.config.media_host,
        object_key,
        now_ms / 1000,
        &rand,
        &state.config.secrets.cdn_auth_key,
    );
    Some((url, now_ms + CDN_TTL_MS))
}

fn thumb_key<'a>(thumbs: &'a [ThumbRow], variant: &str) -> Option<&'a str> {
    thumbs
        .iter()
        .find(|thumb| thumb.variant == variant && thumb.status == "present")
        .map(|thumb| thumb.object_key.as_str())
}

fn item_json(state: &AppState, item: &TimelineItem, thumbs: &[ThumbRow], now_ms: i64) -> Value {
    let file = &item.file;
    let (url, thumb_url, thumb_1280_url, cover_url, expires_at) = {
        let primary = signed_url(state, &file.object_key, now_ms);
        let expires_at = primary.as_ref().map(|(_, expires)| *expires);
        let url = primary.map(|(value, _)| value);

        let thumb_url = thumb_key(thumbs, "320")
            .and_then(|key| signed_url(state, key, now_ms))
            .map(|(value, _)| value);
        let thumb_1280_url = thumb_key(thumbs, "1280")
            .and_then(|key| signed_url(state, key, now_ms))
            .map(|(value, _)| value);
        let cover_url = thumb_key(thumbs, "cover")
            .and_then(|key| signed_url(state, key, now_ms))
            .map(|(value, _)| value);

        (url, thumb_url, thumb_1280_url, cover_url, expires_at)
    };

    json!({
        "id": file.id,
        "original_name": file.original_name,
        "content_type": file.content_type,
        "size_bytes": file.size_bytes,
        "width": file.width,
        "height": file.height,
        "duration_ms": file.duration_ms,
        "taken_at": file.taken_at,
        "created_at": file.created_at,
        "deleted_at": file.deleted_at,
        "uploaded_by": { "id": file.uploaded_by, "username": item.uploader },
        "url": url,
        "thumb_url": thumb_url,
        "thumb_1280_url": thumb_1280_url,
        "cover_url": cover_url,
        "expires_at": expires_at,
    })
}

async fn build_items(
    state: &AppState,
    items: &[TimelineItem],
    now_ms: i64,
) -> Result<Vec<Value>, ApiError> {
    let ids: Vec<String> = items.iter().map(|item| item.file.id.clone()).collect();
    let thumbs = store::thumbs_for(&state.db, &ids).await?;
    Ok(items
        .iter()
        .map(|item| {
            let empty = Vec::new();
            let entries = thumbs.get(&item.file.id).unwrap_or(&empty);
            item_json(state, item, entries, now_ms)
        })
        .collect())
}

/// 列出时间线或回收站，返回 `{ items, next_cursor }`。
///
/// 只有正常时间线提供游标分页：一页取满时 `next_cursor` 指向本页最后一条，否则为 `null`。
/// 回收站按删除时间倒序取前 `limit` 条，不接收也不返回游标。
/// 每条 item 的媒体 URL 在响应时现场签发，有效期见 `CDN_TTL_MS`。
///
/// # Errors
///
/// 未登录返回 401 `unauthenticated`；`cursor` 无法解码返回 400 `invalid_cursor`；
/// 数据库查询失败返回 500 `internal`。
pub async fn list_files(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<ListParams>,
) -> Result<Json<Value>, ApiError> {
    require_session(&state, &headers).await?;

    let limit = params.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let now = clock::now_ms();
    let trashed = params.deleted.unwrap_or(0) != 0;

    let (items, next_cursor) = if trashed {
        let rows = store::trash(&state.db, limit).await?;
        (rows, None)
    } else {
        let cursor = match params.cursor.as_deref() {
            None | Some("") => None,
            Some(raw) => {
                let cursor = Cursor::decode(raw)
                    .map_err(|_| ApiError::bad_request("invalid_cursor", "invalid cursor"))?;
                Some((cursor.sort_ts, cursor.id))
            }
        };
        let rows = store::timeline(&state.db, cursor, limit).await?;
        let next = if rows.len() as i64 == limit {
            rows.last()
                .map(|item| Cursor::new(store::sort_ts(&item.file), item.file.id.clone()).encode())
        } else {
            None
        };
        (rows, next)
    };

    let json_items = build_items(&state, &items, now).await?;
    Ok(Json(json!({
        "items": json_items,
        "next_cursor": next_cursor,
    })))
}

/// 返回单个文件的详情，字段形状与时间线条目一致。
///
/// 状态不是 `active` 的记录（如 `pending`、`aborted` 上传意图）按 404 处理，不暴露其存在。
///
/// # Errors
///
/// 未登录返回 401 `unauthenticated`；文件不存在或状态不是 `active` 时返回 404 `not_found`；
/// 数据库查询失败返回 500 `internal`。
pub async fn file_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_session(&state, &headers).await?;

    let Some(file) = store::find_file(&state.db, &id).await? else {
        return Err(ApiError::not_found());
    };
    if file.status != "active" {
        return Err(ApiError::not_found());
    }

    let uploader = store::member_username(&state.db, &file.uploaded_by)
        .await?
        .unwrap_or_default();
    let thumbs = store::thumbs_for(&state.db, std::slice::from_ref(&id)).await?;
    let entries = thumbs.get(&id).cloned().unwrap_or_default();

    let item = TimelineItem { file, uploader };
    Ok(Json(item_json(&state, &item, &entries, clock::now_ms())))
}

/// 软删除一个文件：只写 `deleted_at`，对象保留到保留期结束。
///
/// 重复删除同一个 id 返回 404，不会覆盖原来的删除时间。
///
/// # Errors
///
/// 未登录返回 401 `unauthenticated`；记录不存在、不是 `active` 或已软删时返回
/// 404 `not_found`；数据库更新失败返回 500 `internal`。
pub async fn delete_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_session(&state, &headers).await?;
    let deleted = store::soft_delete(&state.db, &id, clock::now_ms()).await?;
    if !deleted {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// 批量删除请求体。
#[derive(Debug, Deserialize)]
pub struct BatchBody {
    /// 要软删除的文件 id 列表；不存在或已删除的 id 不会让请求失败，而是进入响应里的 `failed`。
    pub ids: Vec<String>,
}

/// 批量软删除，返回 `{ deleted, failed }`：`deleted` 是成功条数，`failed` 是未能删除的 id 列表。
///
/// 逐条更新而非事务：若中途数据库出错则直接返回 500，之前已删除的条目保持软删状态。
///
/// # Errors
///
/// 未登录返回 401 `unauthenticated`；数据库操作失败返回 500 `internal`。
pub async fn batch_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<BatchBody>,
) -> Result<Json<Value>, ApiError> {
    require_session(&state, &headers).await?;
    let now = clock::now_ms();
    let mut deleted = 0;
    let mut failed = Vec::new();
    for id in &body.ids {
        if store::soft_delete(&state.db, id, now).await? {
            deleted += 1;
        } else {
            failed.push(id.clone());
        }
    }
    Ok(Json(json!({ "deleted": deleted, "failed": failed })))
}

/// 从回收站恢复文件：清空 `deleted_at`，返回 `{ id, deleted_at: null }`。
///
/// 对象在软删后仍留在桶里，所以恢复后立即可见。
///
/// # Errors
///
/// 未登录返回 401 `unauthenticated`；记录不存在或本来未软删时返回 404 `not_found`；
/// 数据库更新失败返回 500 `internal`。
pub async fn restore_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    require_session(&state, &headers).await?;
    if !store::restore_file(&state.db, &id).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "id": id, "deleted_at": Value::Null })))
}

/// 彻底删除文件（管理员及以上）：依次删除缩略图对象、主对象与数据库行。
///
/// 对象删除失败会被忽略（`let _ = ...`），仍会删掉数据库行并返回 204，因此存储里可能
/// 留下孤儿对象。缩略图行由外键级联随文件行一起删除。
///
/// # Errors
///
/// 未登录返回 401 `unauthenticated`；管理员以下角色返回 403 `forbidden`；文件不存在返回
/// 404 `not_found`；查询或删除数据库行失败返回 500 `internal`。
pub async fn purge_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_admin(&state, &headers).await?;

    let Some(file) = store::find_file(&state.db, &id).await? else {
        return Err(ApiError::not_found());
    };

    // 顺序：先删缩略图对象，再删主对象，最后删行（#11）。
    let thumbs = store::thumbs_for(&state.db, std::slice::from_ref(&id)).await?;
    if let Some(entries) = thumbs.get(&id) {
        for thumb in entries {
            let _ = state.store.delete(&thumb.object_key).await;
        }
    }
    let _ = state.store.delete(&file.object_key).await;
    store::delete_file_row(&state.db, &id).await?;

    Ok(StatusCode::NO_CONTENT)
}

/// 共享空间统计：返回成员数、可见文件数与字节数、回收站文件数与字节数。
///
/// 成员数含已禁用成员；各项来自多条独立查询，不保证跨字段快照一致。
///
/// # Errors
///
/// 未登录返回 401 `unauthenticated`；数据库查询失败返回 500 `internal`。
pub async fn stats(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_session(&state, &headers).await?;
    let stats = store::stats(&state.db).await?;
    Ok(Json(json!({
        "members": stats.members,
        "files": stats.files,
        "total_bytes": stats.total_bytes,
        "trashed_files": stats.trashed_files,
        "trashed_bytes": stats.trashed_bytes,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::test_state;
    use crate::auth::password;
    use crate::objects::memory::MemoryObjectStore;
    use crate::objects::ObjectMeta;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use std::sync::Arc;
    use tower::ServiceExt;

    struct Ctx {
        state: AppState,
        store: Arc<MemoryObjectStore>,
        token: String,
    }

    async fn setup() -> Ctx {
        let (state, store) = test_state().await;
        let hash = password::hash_password("secret").unwrap();
        store::create_member(&state.db, "m1", "mom", &hash, crate::domain::Role::Admin, 0)
            .await
            .unwrap();
        let token = "token";
        store::create_session(
            &state.db,
            &crate::auth::token::hash_hex(token),
            "m1",
            clock::now_ms(),
            None,
        )
        .await
        .unwrap();
        Ctx {
            state,
            store,
            token: token.to_owned(),
        }
    }

    async fn insert_file(ctx: &Ctx, id: &str, created_at: i64, taken_at: Option<i64>) {
        sqlx::query(
            "INSERT INTO files (id, object_key, original_name, content_type, size_bytes,
                                status, uploaded_by, created_at, taken_at)
             VALUES (?, ?, 'a.jpg', 'image/jpeg', 10, 'active', 'm1', ?, ?)",
        )
        .bind(id)
        .bind(format!("originals/2026/12/{id}"))
        .bind(created_at)
        .bind(taken_at)
        .execute(&ctx.state.db)
        .await
        .unwrap();
        ctx.store
            .put(ObjectMeta::new(format!("originals/2026/12/{id}"), 10));
    }

    async fn get(ctx: &Ctx, uri: &str) -> (StatusCode, Value) {
        let request = Request::builder()
            .uri(uri)
            .header("cookie", format!("hs_session={}", ctx.token))
            .body(Body::empty())
            .unwrap();
        let response = crate::app(ctx.state.clone())
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, value)
    }

    async fn post(ctx: &Ctx, uri: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method("POST")
            .uri(uri)
            .header("content-type", "application/json")
            .header("cookie", format!("hs_session={}", ctx.token))
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = crate::app(ctx.state.clone())
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, value)
    }

    #[tokio::test]
    async fn timeline_returns_items_with_signed_urls() {
        let ctx = setup().await;
        insert_file(&ctx, "f1", 1_000, None).await;

        let (status, body) = get(&ctx, "/api/files").await;
        assert_eq!(status, StatusCode::OK);
        let items = body["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);

        let url = items[0]["url"].as_str().unwrap();
        assert!(url.starts_with("https://media-home-storage.beargod.cool/originals/"));
        assert!(url.contains("auth_key="), "{url}");
        assert!(
            items[0]["thumb_url"].is_null(),
            "thumb_url should be null when there is no thumbnail"
        );
        assert_eq!(items[0]["uploaded_by"]["username"], "mom");
    }

    #[tokio::test]
    async fn timeline_orders_by_taken_at_then_created_at() {
        let ctx = setup().await;
        insert_file(&ctx, "uploaded-later-shot-earlier", 2_000, Some(500)).await;
        insert_file(&ctx, "uploaded-earlier-shot-later", 1_000, Some(1_500)).await;

        let (_, body) = get(&ctx, "/api/files").await;
        let ids: Vec<&str> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            ["uploaded-earlier-shot-later", "uploaded-later-shot-earlier"],
            "sorted by taken_at, not created_at"
        );
    }

    #[tokio::test]
    async fn pagination_walks_without_overlap() {
        let ctx = setup().await;
        for index in 0..5 {
            insert_file(&ctx, &format!("f{index}"), 1_000 + index, None).await;
        }

        let (_, first) = get(&ctx, "/api/files?limit=2").await;
        let cursor = first["next_cursor"].as_str().unwrap().to_owned();
        assert_eq!(first["items"].as_array().unwrap().len(), 2);

        let (_, second) = get(&ctx, &format!("/api/files?limit=2&cursor={cursor}")).await;
        let first_ids: Vec<&str> = first["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        for item in second["items"].as_array().unwrap() {
            assert!(!first_ids.contains(&item["id"].as_str().unwrap()));
        }
    }

    #[tokio::test]
    async fn soft_delete_moves_to_trash_and_restore_brings_it_back() {
        let ctx = setup().await;
        insert_file(&ctx, "f1", 1_000, None).await;

        let (status, _) = crate::app(ctx.state.clone())
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/api/files/f1")
                    .header("cookie", format!("hs_session={}", ctx.token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .map(|response| (response.status(), Value::Null))
            .unwrap();
        assert_eq!(status, StatusCode::NO_CONTENT);

        let (_, timeline) = get(&ctx, "/api/files").await;
        assert!(timeline["items"].as_array().unwrap().is_empty());

        let (_, trash) = get(&ctx, "/api/files?deleted=1").await;
        assert_eq!(trash["items"].as_array().unwrap().len(), 1);

        let (status, _) = post(&ctx, "/api/files/f1/restore", json!({})).await;
        assert_eq!(status, StatusCode::OK);
        let (_, timeline) = get(&ctx, "/api/files").await;
        assert_eq!(timeline["items"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn purge_requires_admin() {
        let ctx = setup().await;
        insert_file(&ctx, "f1", 1_000, None).await;

        sqlx::query("UPDATE members SET role = 'user' WHERE id = 'm1'")
            .execute(&ctx.state.db)
            .await
            .unwrap();

        let (status, body) = post(&ctx, "/api/files/f1/purge", json!({})).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "forbidden");
        assert!(
            ctx.store.contains("originals/2026/12/f1"),
            "object must not be deleted"
        );
    }

    #[tokio::test]
    async fn purge_removes_objects_and_row_for_admin() {
        let ctx = setup().await;
        insert_file(&ctx, "f1", 1_000, None).await;

        let (status, _) = post(&ctx, "/api/files/f1/purge", json!({})).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(!ctx.store.contains("originals/2026/12/f1"));
        assert!(store::find_file(&ctx.state.db, "f1")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn purge_is_available_to_root() {
        let ctx = setup().await;
        insert_file(&ctx, "f1", 1_000, None).await;
        sqlx::query("UPDATE members SET role = 'root' WHERE id = 'm1'")
            .execute(&ctx.state.db)
            .await
            .unwrap();

        let (status, _) = post(&ctx, "/api/files/f1/purge", json!({})).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(!ctx.store.contains("originals/2026/12/f1"));
    }

    #[tokio::test]
    async fn stats_counts_visible_and_trashed() {
        let ctx = setup().await;
        insert_file(&ctx, "f1", 1_000, None).await;
        insert_file(&ctx, "f2", 2_000, None).await;
        store::soft_delete(&ctx.state.db, "f2", 3_000)
            .await
            .unwrap();

        let (status, body) = get(&ctx, "/api/stats").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["files"], 1);
        assert_eq!(body["trashed_files"], 1);
        assert_eq!(body["total_bytes"], 10);
        assert_eq!(body["members"], 1);
    }
}
