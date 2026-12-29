//! 成员管理与改密（#25）。
//!
//! 一条贯穿全模块的规则：**任何响应都不返回 `password_hash`**。
//! `store::Member` 带着哈希，所以每个出口都必须显式挑字段，不能 `json!(member)`。

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::auth::{require_admin, require_session};
use crate::api::{ApiError, AppState};
use crate::auth::{password, token};
use crate::clock;
use crate::store;

/// 密码最短长度；需求未规定下限，8 是平衡安全与可用性的默认值。
const MIN_PASSWORD_LEN: usize = 8;
const MAX_USERNAME_LEN: usize = 64;

/// 挂载成员管理路由：成员列表/创建、编辑、会话撤销与当前成员改密。
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/members", get(list_members).post(create_member))
        .route("/api/members/{id}", patch(update_member))
        .route("/api/members/{id}/sessions/revoke", post(revoke_sessions))
        .route("/api/auth/password", post(change_password))
}

/// 创建成员请求体。
#[derive(Debug, Deserialize)]
pub struct CreateMemberBody {
    /// 登录名；服务端会 `trim`，长度上限为 64 个字符，唯一性大小写不敏感。
    pub username: String,
    /// 初始密码明文；至少 8 个字符，入库前做 argon2 哈希。
    pub password: String,
    /// 是否管理员；缺省为 `false`。
    #[serde(default)]
    pub is_admin: bool,
}

/// 编辑成员请求体；字段均可省略，只更新出现的字段。
#[derive(Debug, Deserialize, Default)]
pub struct UpdateMemberBody {
    /// `Some(true)` 禁用、`Some(false)` 启用；禁用会同时撤销该成员的全部会话。
    pub disabled: Option<bool>,
    /// 管理员重置该成员的密码；设置后会撤销其全部会话，且不保留当前会话。
    pub password: Option<String>,
}

/// 当前成员改密请求体。
#[derive(Debug, Deserialize)]
pub struct ChangePasswordBody {
    /// 旧密码明文；用于确认当前会话持有人知道密码，错误返回 `invalid_credentials`。
    pub current: String,
    /// 新密码明文；至少 8 个字符。
    pub new: String,
}

fn member_json(member: &store::Member) -> Value {
    json!({
        "id": member.id,
        "username": member.username,
        "is_admin": member.is_admin,
        "disabled": member.disabled_at.is_some(),
    })
}

fn validate_username(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request(
            "invalid_username",
            "username cannot be empty",
        ));
    }
    if trimmed.chars().count() > MAX_USERNAME_LEN {
        return Err(ApiError::bad_request(
            "invalid_username",
            "username too long",
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_password(raw: &str) -> Result<(), ApiError> {
    if raw.chars().count() < MIN_PASSWORD_LEN {
        return Err(ApiError::bad_request(
            "weak_password",
            format!("password must be at least {MIN_PASSWORD_LEN} characters"),
        ));
    }
    Ok(())
}

/// argon2 是 CPU 密集的，必须在阻塞线程池里算，否则会卡住整个 async 执行器。
async fn hash_in_background(raw: String) -> Result<String, ApiError> {
    tokio::task::spawn_blocking(move || password::hash_password(&raw))
        .await
        .map_err(|_| ApiError::internal("password hashing task failed"))?
        .map_err(|_| ApiError::internal("password hashing failed"))
}

async fn verify_in_background(raw: String, stored: String) -> Result<bool, ApiError> {
    tokio::task::spawn_blocking(move || password::verify_password(&raw, &stored))
        .await
        .map_err(|_| ApiError::internal("password verification task failed"))
}

/// 管理员列出全部成员（含已禁用）；响应由 `member_json` 显式挑字段，绝不返回密码哈希。
///
/// # Errors
///
/// 未登录（401）、非管理员（403）或数据库查询失败（500）时返回 [`ApiError`]。
pub async fn list_members(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    require_admin(&state, &headers).await?;
    let members = store::list_members(&state.db).await?;
    Ok(Json(json!({
        "items": members.iter().map(member_json).collect::<Vec<_>>(),
    })))
}

/// 管理员创建成员：校验用户名与密码、哈希后写库，返回 `201` 与新成员 JSON。
///
/// # Errors
///
/// 未登录（401）、非管理员（403）、用户名或密码非法（400 `invalid_username` /
/// `weak_password`）、用户名已存在（409 `username_taken`）、哈希、id 生成或数据库失败（500）时
/// 返回 [`ApiError`]。
pub async fn create_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateMemberBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_admin(&state, &headers).await?;

    let username = validate_username(&body.username)?;
    validate_password(&body.password)?;

    if store::find_member_by_username(&state.db, &username)
        .await?
        .is_some()
    {
        return Err(ApiError::conflict(
            "username_taken",
            "username already taken",
        ));
    }

    let hash = hash_in_background(body.password).await?;
    let id = token::generate().map_err(|_| ApiError::internal("failed to generate id"))?;

    match store::create_member(
        &state.db,
        &id,
        &username,
        &hash,
        body.is_admin,
        clock::now_ms(),
    )
    .await
    {
        Ok(()) => {}
        // 并发建号时先查后插会漏，靠 UNIQUE 约束兜底。
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            return Err(ApiError::conflict(
                "username_taken",
                "username already taken",
            ));
        }
        Err(other) => return Err(other.into()),
    }

    let member = store::find_member_by_id(&state.db, &id)
        .await?
        .ok_or_else(|| ApiError::internal("member not found after creation"))?;

    Ok((StatusCode::CREATED, Json(member_json(&member))))
}

/// 管理员修改成员：禁用/启用与重置密码，可同时生效；禁用或重置密码都会撤销目标成员的全部会话。
///
/// # Errors
///
/// 未登录（401）、非管理员（403）、目标不存在（404）、禁用最后一个可用管理员
/// （409 `last_admin`）、新密码过短（400 `weak_password`）或哈希、数据库失败（500）时
/// 返回 [`ApiError`]。
pub async fn update_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdateMemberBody>,
) -> Result<Json<Value>, ApiError> {
    require_admin(&state, &headers).await?;

    let target = store::find_member_by_id(&state.db, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;

    let now = clock::now_ms();

    if let Some(disabled) = body.disabled {
        if disabled && target.is_admin && target.disabled_at.is_none() {
            // 禁用自己是可以的——前提是还有另一个可用管理员。
            // 否则后台会变成没人能进。
            let remaining = store::count_active_admins(&state.db).await?;
            if remaining <= 1 {
                return Err(ApiError::conflict(
                    "last_admin",
                    "cannot disable the last active admin",
                ));
            }
        }
        store::set_member_disabled(&state.db, &target.id, disabled, now).await?;
        if disabled {
            // `require_session` 已经会查 `disabled_at`，这里再撤一次是为了
            // 让「会话表」本身也反映事实，排查时不必两处对照。
            store::revoke_member_sessions(&state.db, &target.id, None, now).await?;
        }
    }

    if let Some(raw) = body.password {
        validate_password(&raw)?;
        let hash = hash_in_background(raw).await?;
        store::update_member_password(&state.db, &target.id, &hash).await?;
        // 管理员重置密码 = 那个人应当被踢下线（含自己，所以不留例外）。
        store::revoke_member_sessions(&state.db, &target.id, None, now).await?;
    }

    let updated = store::find_member_by_id(&state.db, &target.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(member_json(&updated)))
}

/// 管理员撤销目标成员的全部会话；目标是操作者本人时保留当前这条会话。
///
/// 响应 `{"revoked": n}` 中 `n` 是本次实际被撤销的会话数。
///
/// # Errors
///
/// 未登录（401）、非管理员（403）、目标不存在（404）或数据库更新失败（500）时返回 [`ApiError`]。
pub async fn revoke_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (actor_session, actor) = require_admin(&state, &headers).await?;

    let target = store::find_member_by_id(&state.db, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;

    // 让自己下线时保留当前这条，否则请求成功了你却已经被踢出去，很怪。
    let keep = if target.id == actor.id {
        Some(actor_session.id.as_str())
    } else {
        None
    };
    let revoked =
        store::revoke_member_sessions(&state.db, &target.id, keep, clock::now_ms()).await?;

    Ok(Json(json!({ "revoked": revoked })))
}

/// 当前登录成员改密：校验旧密码后更新哈希，再撤销除当前会话外的所有会话，成功返回 `204`。
///
/// # Errors
///
/// 未登录（401）、旧密码错误（401 `invalid_credentials`）、新密码过短（400 `weak_password`）或
/// 哈希、数据库、会话撤销失败（500）时返回 [`ApiError`]。
pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordBody>,
) -> Result<StatusCode, ApiError> {
    let (session, member) = require_session(&state, &headers).await?;

    // 必须显式带旧密码——否则一个被劫持的会话就能直接改掉密码。
    let verified = verify_in_background(body.current, member.password_hash.clone()).await?;
    if !verified {
        return Err(ApiError::invalid_credentials());
    }

    validate_password(&body.new)?;
    let hash = hash_in_background(body.new).await?;
    store::update_member_password(&state.db, &member.id, &hash).await?;

    // 改密的动机通常是「怀疑泄露」，所以必须把其它设备踢掉——只留当前这条。
    store::revoke_member_sessions(&state.db, &member.id, Some(&session.id), clock::now_ms())
        .await?;

    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::test_state;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    struct Ctx {
        state: AppState,
        admin_token: String,
        admin_id: String,
    }

    async fn setup() -> Ctx {
        let (state, _store) = test_state().await;
        let hash = password::hash_password("adminpass").unwrap();
        store::create_member(&state.db, "admin", "root", &hash, true, 0)
            .await
            .unwrap();
        let admin_token = "admin-token";
        store::create_session(
            &state.db,
            &token::hash_hex(admin_token),
            "admin",
            clock::now_ms(),
            None,
        )
        .await
        .unwrap();
        Ctx {
            state,
            admin_token: admin_token.to_owned(),
            admin_id: "admin".to_owned(),
        }
    }

    async fn request(
        ctx: &Ctx,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            builder = builder.header("cookie", format!("hs_session={token}"));
        }
        let body = match body {
            Some(value) => {
                builder = builder.header("content-type", "application/json");
                Body::from(value.to_string())
            }
            None => Body::empty(),
        };
        let response = crate::app(ctx.state.clone())
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        (status, value)
    }

    #[tokio::test]
    async fn non_admin_cannot_touch_member_endpoints() {
        let ctx = setup().await;
        let hash = password::hash_password("memberpass").unwrap();
        store::create_member(&ctx.state.db, "m1", "kid", &hash, false, 0)
            .await
            .unwrap();
        let kid_token = "kid-token";
        store::create_session(
            &ctx.state.db,
            &token::hash_hex(kid_token),
            "m1",
            clock::now_ms(),
            None,
        )
        .await
        .unwrap();

        let (status, body) = request(&ctx, "GET", "/api/members", Some(kid_token), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "forbidden");
    }

    #[tokio::test]
    async fn list_never_returns_password_hashes() {
        let ctx = setup().await;
        let (status, body) =
            request(&ctx, "GET", "/api/members", Some(&ctx.admin_token), None).await;
        assert_eq!(status, StatusCode::OK);
        let raw = body.to_string();
        assert!(!raw.contains("password_hash"), "{raw}");
        assert!(!raw.contains("$argon2"), "{raw}");
    }

    #[tokio::test]
    async fn admin_creates_a_member_who_can_authenticate() {
        let ctx = setup().await;
        let (status, body) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.admin_token),
            Some(json!({ "username": "mom", "password": "motherpass", "is_admin": false })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["username"], "mom");
        assert_eq!(body["disabled"], false);

        let created = store::find_member_by_username(&ctx.state.db, "mom")
            .await
            .unwrap()
            .unwrap();
        assert!(password::verify_password(
            "motherpass",
            &created.password_hash
        ));
    }

    #[tokio::test]
    async fn duplicate_username_is_rejected() {
        let ctx = setup().await;
        let body = json!({ "username": "mom", "password": "motherpass" });
        let (status, _) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.admin_token),
            Some(body.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        let (status, payload) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.admin_token),
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(payload["error"]["code"], "username_taken");
    }

    #[tokio::test]
    async fn short_passwords_are_rejected() {
        let ctx = setup().await;
        let (status, body) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.admin_token),
            Some(json!({ "username": "kid", "password": "short" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "weak_password");
    }

    #[tokio::test]
    async fn the_last_admin_cannot_be_disabled() {
        let ctx = setup().await;
        let (status, body) = request(
            &ctx,
            "PATCH",
            &format!("/api/members/{}", ctx.admin_id),
            Some(&ctx.admin_token),
            Some(json!({ "disabled": true })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"]["code"], "last_admin");
    }

    #[tokio::test]
    async fn an_admin_can_be_disabled_when_another_remains() {
        let ctx = setup().await;
        let hash = password::hash_password("secondpass").unwrap();
        store::create_member(&ctx.state.db, "admin2", "root2", &hash, true, 0)
            .await
            .unwrap();

        let (status, _) = request(
            &ctx,
            "PATCH",
            "/api/members/admin2",
            Some(&ctx.admin_token),
            Some(json!({ "disabled": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let disabled = store::find_member_by_id(&ctx.state.db, "admin2")
            .await
            .unwrap()
            .unwrap();
        assert!(disabled.disabled_at.is_some());
    }

    #[tokio::test]
    async fn disabling_a_member_invalidates_their_session() {
        let ctx = setup().await;
        let hash = password::hash_password("memberpass").unwrap();
        store::create_member(&ctx.state.db, "m1", "kid", &hash, false, 0)
            .await
            .unwrap();
        let kid_token = "kid-token";
        store::create_session(
            &ctx.state.db,
            &token::hash_hex(kid_token),
            "m1",
            clock::now_ms(),
            None,
        )
        .await
        .unwrap();

        let (status, _) = request(
            &ctx,
            "PATCH",
            "/api/members/m1",
            Some(&ctx.admin_token),
            Some(json!({ "disabled": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(kid_token), None).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "disabled member must lose access immediately"
        );
    }

    #[tokio::test]
    async fn changing_the_password_revokes_other_devices() {
        let ctx = setup().await;

        // 管理员给自己的账号开第二个会话，模拟「另一台设备」。
        let other_token = "other-device";
        store::create_session(
            &ctx.state.db,
            &token::hash_hex(other_token),
            &ctx.admin_id,
            clock::now_ms(),
            None,
        )
        .await
        .unwrap();

        let (status, body) = request(
            &ctx,
            "POST",
            "/api/auth/password",
            Some(&ctx.admin_token),
            Some(json!({ "current": "wrongpass", "new": "newadminpass" })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "invalid_credentials");

        let (status, _) = request(
            &ctx,
            "POST",
            "/api/auth/password",
            Some(&ctx.admin_token),
            Some(json!({ "current": "adminpass", "new": "newadminpass" })),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        // 当前设备仍然可用
        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(&ctx.admin_token), None).await;
        assert_eq!(status, StatusCode::OK);

        // 另一台设备被踢下线
        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(other_token), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn admin_can_force_a_member_offline() {
        let ctx = setup().await;
        let hash = password::hash_password("memberpass").unwrap();
        store::create_member(&ctx.state.db, "m1", "kid", &hash, false, 0)
            .await
            .unwrap();
        let kid_token = "kid-token";
        store::create_session(
            &ctx.state.db,
            &token::hash_hex(kid_token),
            "m1",
            clock::now_ms(),
            None,
        )
        .await
        .unwrap();

        let (status, body) = request(
            &ctx,
            "POST",
            "/api/members/m1/sessions/revoke",
            Some(&ctx.admin_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["revoked"], 1);

        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(kid_token), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}
