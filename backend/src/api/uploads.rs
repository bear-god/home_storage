//! 上传票据与完成校验（#2 的协议，端点在 #19）。
//!
//! 这一组端点是整个信任边界的落点：
//!
//! - 发票据时校验类型与大小，并把 key 与 content-type **钉进 policy**；
//! - 完成时用 `HeadObject` 复核大小、用 magic bytes 抓瞒报的类型；
//! - `active` 只能由这里的服务端逻辑写入，客户端永远推不动（#8）。

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::auth::require_session;
use crate::api::{ApiError, AppState};
use crate::clock;
use crate::media;
use crate::sign::policy::{self, PolicyParams};
use crate::store::{self, FileRow};
use crate::timefmt;

/// 上传票据与缩略图票据的有效期：1 小时。
const TICKET_TTL_MS: i64 = 60 * 60 * 1000;
/// 分片路径的 STS 会话时长（#2：单文件 900、分片 3600）。
const MULTIPART_STS_TTL_SECONDS: i64 = 3_600;
/// magic bytes 抽检读多少字节。
const MAGIC_PROBE_BYTES: usize = 16;
/// 允许的缩略图档位：`320`、`1280` 与视频封面 `cover`。
const THUMB_VARIANTS: [&str; 3] = ["320", "1280", "cover"];

/// 挂载上传相关路由：申请票据、刷新凭证、缩略图票据、完成与中止。
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/uploads", post(create_upload))
        .route("/api/uploads/{id}/credentials", post(refresh_credentials))
        .route("/api/uploads/{id}/thumbnail", post(thumbnail_ticket))
        .route("/api/uploads/{id}/complete", post(complete_upload))
        .route("/api/uploads/{id}/abort", post(abort_upload))
}

/// 申请上传票据的请求体。
#[derive(Debug, Deserialize)]
pub struct CreateUploadBody {
    /// 原始文件名，仅展示用（服务端 `trim` 后入库）。
    pub filename: String,
    /// 客户端申报的字节数；须通过大小上限校验，并被钉进 policy 成为完成校验的权威大小。
    pub size: i64,
    /// 申报的 MIME 类型；须精确命中白名单 `media::ALLOWED_TYPES`。
    pub content_type: String,
}

/// 客户端上报的展示元数据；字段均可缺省。
#[derive(Debug, Deserialize, Default)]
pub struct DisplayMetaBody {
    /// 宽度（像素）。
    pub width: Option<i64>,
    /// 高度（像素）。
    pub height: Option<i64>,
    /// 视频时长（毫秒）。
    pub duration_ms: Option<i64>,
    /// 拍摄时间（毫秒 epoch）；完成时会被钳制到允许区间，防止伪造未来时间。
    pub taken_at: Option<i64>,
}

/// 完成上传时声明的缩略图。
#[derive(Debug, Deserialize)]
pub struct ThumbDeclBody {
    /// 档位，仅允许 `320`、`1280`、`cover`。
    pub variant: String,
    /// 编码格式，仅允许 `webp` 或 `jpeg`。
    pub format: String,
}

/// 完成上传请求体。
#[derive(Debug, Deserialize)]
pub struct CompleteBody {
    /// 客户端再次确认的字节数；须与发票据时申报的大小一致，否则返回 409 `size_mismatch`。
    pub size: i64,
    /// 客户端上报的对象 ETag；当前服务端不校验此字段，以 `HeadObject` 结果为准。
    #[serde(default)]
    pub etag: Option<String>,
    /// 展示元数据。
    #[serde(default)]
    pub meta: Option<DisplayMetaBody>,
    /// 客户端声明的缩略图列表；服务端逐个核对桶中对象是否存在。
    #[serde(default)]
    pub thumbs: Vec<ThumbDeclBody>,
}

/// 申请缩略图上传票据的请求体。
#[derive(Debug, Deserialize)]
pub struct ThumbnailBody {
    /// 档位：`320`、`1280` 或 `cover`。
    pub variant: String,
    /// 编码格式：`webp` 或 `jpeg`，决定对象 content-type 与 key 扩展名。
    pub format: String,
    /// 客户端申报的缩略图字节数；须通过大小范围校验并钉进 policy。
    pub size: i64,
}

/// 取一个属于当前成员的 intent。找不到与「不是自己的」都返回 404——
/// 区分它们等于提供一个「这个 id 存在吗」的探测接口。
async fn load_owned_file(state: &AppState, member_id: &str, id: &str) -> Result<FileRow, ApiError> {
    store::find_file(&state.db, id)
        .await?
        .filter(|file| file.uploaded_by == member_id)
        .ok_or_else(ApiError::not_found)
}

fn thumb_key(file: &FileRow, variant: &str, format: &str) -> String {
    let (year, month) = timefmt::year_month(file.created_at);
    format!("thumbs/{year:04}/{month:02}/{}/{variant}.{format}", file.id)
}

/// 申请上传票据：校验类型与大小，写入 `pending` 上传意图，按大小返回单文件 PostObject 表单
/// 或分片上传所需的 STS 临时凭证；key、content-type 与大小都钉进 policy。
///
/// # Errors
///
/// 未登录（401）、类型不在白名单（400 `content_type_not_allowed`）、大小越界
/// （400 `size_exceeded`）或 id 生成、签名、STS、数据库失败（500）时返回 [`ApiError`]。
pub async fn create_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateUploadBody>,
) -> Result<Json<Value>, ApiError> {
    let (_, member) = require_session(&state, &headers).await?;

    if !media::is_allowed_type(&body.content_type) {
        return Err(ApiError::bad_request(
            "content_type_not_allowed",
            "only photos and videos are accepted",
        ));
    }
    if !media::is_allowed_size(body.size) {
        return Err(ApiError::bad_request(
            "size_exceeded",
            "file size out of allowed range",
        ));
    }

    let now = clock::now_ms();
    let id = crate::ids::new_id(now).map_err(|_| ApiError::internal("failed to generate id"))?;
    let (year, month) = timefmt::year_month(now);
    let object_key = format!("originals/{year:04}/{month:02}/{id}");

    store::create_upload(
        &state.db,
        store::NewUpload {
            id: &id,
            object_key: &object_key,
            original_name: body.filename.trim(),
            content_type: &body.content_type,
            size_bytes: body.size,
            uploaded_by: &member.id,
            now_ms: now,
        },
    )
    .await?;

    let mode = media::mode_for(body.size);
    let expires_at = now + TICKET_TTL_MS;
    let mut response = json!({
        "upload_id": id,
        "mode": mode.as_str(),
        "key": object_key,
        "expires_at": expires_at,
    });

    match mode {
        media::UploadMode::Single => {
            let timestamp = timefmt::iso8601_basic(now);
            let expiration = timefmt::iso8601_millis(expires_at);
            let params = PolicyParams {
                bucket: &state.config.oss.bucket,
                access_key_id: &state.config.secrets.access_key_id,
                region: &state.config.oss.region,
                timestamp: &timestamp,
                expiration: &expiration,
                security_token: None,
                object_key: &object_key,
                content_type: &body.content_type,
                content_length: body.size,
            };
            let form = policy::post_form(
                &params,
                &state.config.secrets.access_key_secret,
                &state.config.oss.endpoint,
            )
            .map_err(|_| ApiError::internal("failed to create upload ticket"))?;

            let fields: Vec<Value> = form
                .fields
                .iter()
                .map(|(name, value)| json!([name, value]))
                .collect();
            response["post"] = json!({ "url": form.url, "fields": fields });
        }
        media::UploadMode::Multipart => {
            let sts = state
                .sts
                .assume_role(&object_key, MULTIPART_STS_TTL_SECONDS)
                .await
                .map_err(|_| ApiError::internal("failed to request temporary credentials"))?;
            // 客户端要用 ali-oss 构造实例，必须有 bucket 与 region——
            // 它们不是秘密，但也不该写死在前端代码里。
            response["bucket"] = json!(state.config.oss.bucket);
            response["region"] = json!(state.config.oss.region);
            response["sts"] = json!({
                "access_key_id": sts.access_key_id,
                "access_key_secret": sts.access_key_secret,
                "security_token": sts.security_token,
                "expires_at": sts.expires_at_ms,
            });
            response["part_size"] = json!(media::PART_SIZE);
        }
    }

    Ok(Json(response))
}

/// 为尚未完成的上传重新签发分片上传的 STS 临时凭证。
///
/// 仅上传者本人可访问；`active` 或 `aborted` 状态的上传返回 409 `conflict`。
///
/// # Errors
///
/// 未登录（401）、不存在或不属于当前成员（404）、上传已结束（409 `conflict`）或
/// STS 请求失败（500）时返回 [`ApiError`]。
pub async fn refresh_credentials(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (_, member) = require_session(&state, &headers).await?;
    let file = load_owned_file(&state, &member.id, &id).await?;

    if matches!(file.status.as_str(), "active" | "aborted") {
        return Err(ApiError::conflict(
            "conflict",
            "this upload has already finished",
        ));
    }

    let sts = state
        .sts
        .assume_role(&file.object_key, MULTIPART_STS_TTL_SECONDS)
        .await
        .map_err(|_| ApiError::internal("failed to request temporary credentials"))?;

    Ok(Json(json!({
        "upload_id": file.id,
        "key": file.object_key,
        "sts": {
            "access_key_id": sts.access_key_id,
            "access_key_secret": sts.access_key_secret,
            "security_token": sts.security_token,
            "expires_at": sts.expires_at_ms,
        },
        "part_size": media::PART_SIZE,
    })))
}

/// 为某次上传的缩略图签发 PostObject 上传表单；key 由服务端按文件日期、档位与格式派生。
///
/// # Errors
///
/// 未登录（401）、不存在或不属于当前成员（404）、档位/格式非法或大小越界（400）或
/// 表单签名失败（500）时返回 [`ApiError`]。
pub async fn thumbnail_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ThumbnailBody>,
) -> Result<Json<Value>, ApiError> {
    let (_, member) = require_session(&state, &headers).await?;
    let file = load_owned_file(&state, &member.id, &id).await?;

    if !THUMB_VARIANTS.contains(&body.variant.as_str()) {
        return Err(ApiError::bad_request(
            "invalid_variant",
            "unknown thumbnail variant",
        ));
    }
    let content_type = match body.format.as_str() {
        "webp" => "image/webp",
        "jpeg" => "image/jpeg",
        _ => {
            return Err(ApiError::bad_request(
                "invalid_format",
                "thumbnail must be webp or jpeg",
            ))
        }
    };
    if !media::is_allowed_size(body.size) {
        return Err(ApiError::bad_request(
            "size_exceeded",
            "invalid thumbnail size",
        ));
    }

    let key = thumb_key(&file, &body.variant, &body.format);
    let now = clock::now_ms();
    let expires_at = now + TICKET_TTL_MS;
    let timestamp = timefmt::iso8601_basic(now);
    let expiration = timefmt::iso8601_millis(expires_at);
    let params = PolicyParams {
        bucket: &state.config.oss.bucket,
        access_key_id: &state.config.secrets.access_key_id,
        region: &state.config.oss.region,
        timestamp: &timestamp,
        expiration: &expiration,
        security_token: None,
        object_key: &key,
        content_type,
        content_length: body.size,
    };
    let form = policy::post_form(
        &params,
        &state.config.secrets.access_key_secret,
        &state.config.oss.endpoint,
    )
    .map_err(|_| ApiError::internal("failed to create thumbnail ticket"))?;

    let fields: Vec<Value> = form
        .fields
        .iter()
        .map(|(name, value)| json!([name, value]))
        .collect();

    Ok(Json(json!({
        "key": key,
        "expires_at": expires_at,
        "post": { "url": form.url, "fields": fields },
    })))
}

/// 完成上传：用 `HeadObject` 复核对象存在性、大小与 content-type，并抽检 magic bytes；
/// 通过后把记录置为 `active` 并登记声明的缩略图状态。
///
/// 幂等：已 `active` 的上传直接返回 `active`。缩略图缺失只记 `failed`，不影响主文件转 `active`；
/// 声明大小与票据不符、对象大小/类型不符或 magic 不符都会拒绝，magic 不符还会删除已上传对象。
///
/// # Errors
///
/// 未登录（401）、不存在或不属于当前成员（404）、状态不允许完成或对象尚未可见/大小/类型不符
/// （409）、magic 不符（400 `magic_mismatch`）或对象存储、数据库失败（500）时返回 [`ApiError`]。
pub async fn complete_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<CompleteBody>,
) -> Result<Json<Value>, ApiError> {
    let (_, member) = require_session(&state, &headers).await?;
    let file = load_owned_file(&state, &member.id, &id).await?;

    // 已经 active 的直接返回：complete 必须幂等（#2）。
    if file.status == "active" {
        return Ok(Json(json!({ "id": file.id, "status": "active" })));
    }
    if !matches!(file.status.as_str(), "pending" | "completed") {
        return Err(ApiError::conflict(
            "conflict",
            "this upload has already finished",
        ));
    }

    let Some(object) = state
        .store
        .head(&file.object_key)
        .await
        .map_err(|_| ApiError::internal("failed to query object"))?
    else {
        // 对象还没可见：让客户端重试（#2 的 409 upload_not_visible）。
        return Err(ApiError::conflict(
            "upload_not_visible",
            "object not visible yet, retry later",
        ));
    };

    // 权威大小是**发票据时申报的那个**——policy 钉的就是它（#2）。
    // 请求体里的大小只用来确认客户端没有临时改口。
    if body.size != file.size_bytes {
        return Err(ApiError::conflict(
            "size_mismatch",
            "declared size does not match ticket",
        ));
    }
    if object.size != file.size_bytes {
        return Err(ApiError::conflict(
            "size_mismatch",
            "object size does not match declared size",
        ));
    }
    if let Some(actual) = object.content_type.as_deref() {
        if actual != file.content_type {
            return Err(ApiError::conflict(
                "content_type_mismatch",
                "declared content type does not match object",
            ));
        }
    }

    // magic bytes 抽检：抓「声称是图片、其实是 HTML」这类瞒报。
    let prefix = state
        .store
        .read_prefix(&file.object_key, MAGIC_PROBE_BYTES)
        .await
        .map_err(|_| ApiError::internal("failed to read object prefix"))?;
    if let Some(prefix) = prefix {
        if !media::magic_matches(&file.content_type, &prefix) {
            // 删掉这个对象：它永远不会被任何记录引用。
            let _ = state.store.delete(&file.object_key).await;
            return Err(ApiError::bad_request(
                "magic_mismatch",
                "file content does not match declared content type",
            ));
        }
    }

    let now = clock::now_ms();
    let meta = body.meta.unwrap_or_default();
    let taken_at = meta.taken_at.map(|value| media::clamp_taken_at(value, now));
    store::mark_active(
        &state.db,
        &file.id,
        object.size,
        store::DisplayMeta {
            width: meta.width,
            height: meta.height,
            duration_ms: meta.duration_ms,
            taken_at,
        },
        now,
    )
    .await?;

    // 声明的缩略图逐个核对：不在桶里的记 failed，但**不影响主文件转 active**（#2）。
    let mut thumbs_present = Vec::new();
    for decl in &body.thumbs {
        if !THUMB_VARIANTS.contains(&decl.variant.as_str()) {
            continue;
        }
        if !matches!(decl.format.as_str(), "webp" | "jpeg") {
            continue;
        }
        let key = thumb_key(&file, &decl.variant, &decl.format);
        let exists = state
            .store
            .head(&key)
            .await
            .map_err(|_| ApiError::internal("failed to query thumbnail"))?
            .is_some();
        let status = if exists { "present" } else { "failed" };
        store::upsert_thumb(
            &state.db,
            &file.id,
            &decl.variant,
            &key,
            &decl.format,
            status,
        )
        .await?;
        if exists {
            thumbs_present.push(decl.variant.clone());
        }
    }

    Ok(Json(json!({
        "id": file.id,
        "status": "active",
        "thumbs_present": thumbs_present,
    })))
}

/// 中止未完成的上传：把记录标为 `aborted` 并尽力删除可能已上传的对象；重复中止幂等。
///
/// # Errors
///
/// 未登录（401）、不存在或不属于当前成员（404）、文件已 `active`（409 `conflict`）或
/// 数据库更新失败（500）时返回 [`ApiError`]。
pub async fn abort_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (_, member) = require_session(&state, &headers).await?;
    let file = load_owned_file(&state, &member.id, &id).await?;

    if file.status == "active" {
        return Err(ApiError::conflict(
            "conflict",
            "completed file cannot be aborted",
        ));
    }

    store::mark_aborted(&state.db, &file.id).await?;
    // 对象可能已经传了一半：删掉它，别留孤儿（#11）。
    let _ = state.store.delete(&file.object_key).await;

    Ok(Json(json!({ "id": file.id, "status": "aborted" })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::password;
    use crate::objects::memory::MemoryObjectStore;
    use crate::objects::ObjectMeta;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use std::sync::Arc;
    use tower::ServiceExt;

    struct Session {
        state: AppState,
        store: Arc<MemoryObjectStore>,
        token: String,
    }

    async fn authed() -> Session {
        let (state, store) = crate::api::test_state().await;
        let hash = password::hash_password("secret").unwrap();
        store::create_member(&state.db, "m1", "mom", &hash, crate::domain::Role::User, 0)
            .await
            .unwrap();
        let token = "test-session-token";
        store::create_session(
            &state.db,
            &crate::auth::token::hash_hex(token),
            "m1",
            clock::now_ms(),
            None,
        )
        .await
        .unwrap();
        Session {
            state,
            store,
            token: token.to_owned(),
        }
    }

    fn post_json(uri: &str, token: &str, body: Value) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri(uri)
            .header("content-type", "application/json")
            .header("cookie", format!("hs_session={token}"))
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    async fn send(session: &Session, request: Request<Body>) -> (StatusCode, Value) {
        let response = crate::app(session.state.clone())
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

    fn create_body(size: i64, content_type: &str) -> Value {
        json!({ "filename": "a.jpg", "size": size, "content_type": content_type })
    }

    #[tokio::test]
    async fn single_path_returns_a_policy_ticket() {
        let session = authed().await;
        let (status, body) = send(
            &session,
            post_json(
                "/api/uploads",
                &session.token,
                create_body(1_024, "image/jpeg"),
            ),
        )
        .await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["mode"], "single");
        let key = body["key"].as_str().unwrap();
        assert!(key.starts_with("originals/"), "{key}");

        let fields = body["post"]["fields"].as_array().unwrap();
        for required in ["key", "policy", "x-oss-signature", "x-oss-credential"] {
            assert!(
                fields.iter().any(|pair| pair[0] == required),
                "ticket missing {required}"
            );
        }
        assert!(body["sts"].is_null(), "single path must not issue STS");
    }

    #[tokio::test]
    async fn multipart_path_returns_sts_and_part_size() {
        let session = authed().await;
        let big = media::SINGLE_PATH_LIMIT + 1;
        let (status, body) = send(
            &session,
            post_json(
                "/api/uploads",
                &session.token,
                create_body(big, "video/mp4"),
            ),
        )
        .await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["mode"], "multipart");
        assert_eq!(body["part_size"], media::PART_SIZE);
        assert!(body["sts"]["security_token"].is_string());
    }

    #[tokio::test]
    async fn rejects_unsupported_types_and_oversize() {
        let session = authed().await;
        let (status, body) = send(
            &session,
            post_json("/api/uploads", &session.token, create_body(10, "text/html")),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "content_type_not_allowed");

        let (status, body) = send(
            &session,
            post_json(
                "/api/uploads",
                &session.token,
                create_body(media::MAX_BYTES + 1, "image/jpeg"),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "size_exceeded");
    }

    async fn create_and_get_key(session: &Session, size: i64, content_type: &str) -> String {
        let (_, body) = send(
            session,
            post_json(
                "/api/uploads",
                &session.token,
                create_body(size, content_type),
            ),
        )
        .await;
        body["key"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn complete_before_the_object_lands_is_a_retryable_conflict() {
        let session = authed().await;
        let key = create_and_get_key(&session, 1_024, "image/jpeg").await;
        let id = key.rsplit('/').next().unwrap().to_owned();

        let (status, body) = send(
            &session,
            post_json(
                &format!("/api/uploads/{id}/complete"),
                &session.token,
                json!({ "size": 1_024 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"]["code"], "upload_not_visible");
    }

    #[tokio::test]
    async fn complete_activates_the_file_and_is_idempotent() {
        let session = authed().await;
        let key = create_and_get_key(&session, 1_024, "image/jpeg").await;
        let id = key.rsplit('/').next().unwrap().to_owned();

        let mut meta = ObjectMeta::new(key.clone(), 1_024);
        meta.content_type = Some("image/jpeg".to_owned());
        session.store.put(meta);

        let request = || {
            post_json(
                &format!("/api/uploads/{id}/complete"),
                &session.token,
                json!({ "size": 1_024, "meta": { "width": 4, "height": 3, "taken_at": 1_700_000_000_000i64 } }),
            )
        };

        let (status, body) = send(&session, request()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "active");

        let row = store::find_file(&session.state.db, &id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "active");
        assert_eq!(row.size_bytes, 1_024);

        // 再调一次：幂等返回 active，不报错。
        let (status, body) = send(&session, request()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "active");
    }

    #[tokio::test]
    async fn complete_rejects_an_object_larger_than_declared() {
        let session = authed().await;
        let key = create_and_get_key(&session, 1_024, "image/jpeg").await;
        let id = key.rsplit('/').next().unwrap().to_owned();

        // 票据申报 1024，对象却是 2048：服务端必须以申报值为准。
        let mut meta = ObjectMeta::new(key.clone(), 2_048);
        meta.content_type = Some("image/jpeg".to_owned());
        session.store.put(meta);

        let (status, body) = send(
            &session,
            post_json(
                &format!("/api/uploads/{id}/complete"),
                &session.token,
                json!({ "size": 1_024 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"]["code"], "size_mismatch");
    }

    #[tokio::test]
    async fn complete_rejects_a_client_that_changes_its_mind() {
        let session = authed().await;
        let key = create_and_get_key(&session, 1_024, "image/jpeg").await;
        let id = key.rsplit('/').next().unwrap().to_owned();

        let mut meta = ObjectMeta::new(key.clone(), 1_024);
        meta.content_type = Some("image/jpeg".to_owned());
        session.store.put(meta);

        let (status, body) = send(
            &session,
            post_json(
                &format!("/api/uploads/{id}/complete"),
                &session.token,
                json!({ "size": 2_048 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"]["code"], "size_mismatch");
    }

    #[tokio::test]
    async fn complete_deletes_an_object_whose_bytes_lie_about_their_type() {
        let session = authed().await;
        let key = create_and_get_key(&session, 1_024, "image/jpeg").await;
        let id = key.rsplit('/').next().unwrap().to_owned();

        // 没有 content_type：内存实现会造出一个 ftyp 头，与 image/jpeg 的魔数不符。
        session.store.put(ObjectMeta::new(key.clone(), 1_024));

        let (status, body) = send(
            &session,
            post_json(
                &format!("/api/uploads/{id}/complete"),
                &session.token,
                json!({ "size": 1_024 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "magic_mismatch");
        assert!(
            !session.store.contains(&key),
            "object with mismatched magic must be deleted"
        );

        let row = store::find_file(&session.state.db, &id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            row.status, "pending",
            "failed verification must not move the row to active"
        );
    }

    #[tokio::test]
    async fn another_member_cannot_touch_someone_elses_upload() {
        let session = authed().await;
        let key = create_and_get_key(&session, 1_024, "image/jpeg").await;
        let id = key.rsplit('/').next().unwrap().to_owned();

        let hash = password::hash_password("other").unwrap();
        store::create_member(
            &session.state.db,
            "m2",
            "dad",
            &hash,
            crate::domain::Role::User,
            0,
        )
        .await
        .unwrap();
        let other_token = "other-token";
        store::create_session(
            &session.state.db,
            &crate::auth::token::hash_hex(other_token),
            "m2",
            clock::now_ms(),
            None,
        )
        .await
        .unwrap();

        let mut meta = ObjectMeta::new(key.clone(), 1_024);
        meta.content_type = Some("image/jpeg".to_owned());
        session.store.put(meta);

        let (status, body) = send(
            &session,
            post_json(
                &format!("/api/uploads/{id}/complete"),
                other_token,
                json!({ "size": 1_024 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "not_found");
    }

    #[tokio::test]
    async fn abort_marks_the_intent_and_removes_the_object() {
        let session = authed().await;
        let key = create_and_get_key(&session, 1_024, "image/jpeg").await;
        let id = key.rsplit('/').next().unwrap().to_owned();
        session.store.put(ObjectMeta::new(key.clone(), 1_024));

        let (status, body) = send(
            &session,
            post_json(
                &format!("/api/uploads/{id}/abort"),
                &session.token,
                json!({}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "aborted");
        assert!(!session.store.contains(&key));

        let row = store::find_file(&session.state.db, &id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "aborted");
    }

    #[tokio::test]
    async fn thumbnail_ticket_derives_the_key_server_side() {
        let session = authed().await;
        let key = create_and_get_key(&session, 4_096, "image/jpeg").await;
        let id = key.rsplit('/').next().unwrap().to_owned();

        let (status, body) = send(
            &session,
            post_json(
                &format!("/api/uploads/{id}/thumbnail"),
                &session.token,
                json!({ "variant": "320", "format": "webp", "size": 2_048 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let thumb_key = body["key"].as_str().unwrap();
        assert!(thumb_key.starts_with("thumbs/"), "{thumb_key}");
        assert!(thumb_key.ends_with("/320.webp"), "{thumb_key}");

        let (status, body) = send(
            &session,
            post_json(
                &format!("/api/uploads/{id}/thumbnail"),
                &session.token,
                json!({ "variant": "999", "format": "webp", "size": 2_048 }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "invalid_variant");
    }
}
