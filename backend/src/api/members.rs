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
use crate::domain::Role;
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
    /// 要分配的角色（`admin` 或 `user`）；缺省为 `user`。
    #[serde(default)]
    pub role: Option<String>,
}

/// 编辑成员请求体；字段均可省略，只更新出现的字段。
#[derive(Debug, Deserialize, Default)]
pub struct UpdateMemberBody {
    /// `Some(true)` 禁用、`Some(false)` 启用；禁用会同时撤销该成员的全部会话。
    pub disabled: Option<bool>,
    /// 管理员重置该成员的密码；设置后会撤销其全部会话，且不保留当前会话。
    pub password: Option<String>,
    /// 要切换到的角色（`admin` 或 `user`）。
    pub role: Option<String>,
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
        "role": member.role.as_str(),
        "disabled": member.disabled_at.is_some(),
    })
}

fn parse_assignable_role(raw: &str) -> Result<Role, ApiError> {
    Role::parse_assignable(raw).ok_or_else(|| ApiError::bad_request("invalid_role", "invalid role"))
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

/// 管理员及以上列出全部成员（含已禁用）；响应由 `member_json` 显式挑字段，绝不返回密码哈希。
///
/// # Errors
///
/// 未登录（401）、管理员以下角色（403）或数据库查询失败（500）时返回 [`ApiError`]。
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

/// 管理员及以上创建成员：校验用户名、密码与角色后写库，返回 `201` 与新成员 JSON。
///
/// # Errors
///
/// 未登录（401）、权限不足（403：管理员创建管理员）、角色非法或为 `root`
/// （400 `invalid_role`）、用户名或密码非法（400 `invalid_username` / `weak_password`）、
/// 用户名已存在（409 `username_taken`）、哈希、id 生成或数据库失败（500）时返回 [`ApiError`]。
pub async fn create_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateMemberBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (_, actor) = require_admin(&state, &headers).await?;

    let role = match body.role.as_deref() {
        None => Role::User,
        Some(raw) => parse_assignable_role(raw)?,
    };
    if !actor.role.can_manage_target(role) {
        return Err(ApiError::forbidden());
    }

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

    match store::create_member(&state.db, &id, &username, &hash, role, clock::now_ms()).await {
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

/// 管理员及以上修改成员：禁用/启用、重置密码与切换角色；禁用或重置密码会撤销目标成员的全部会话，
/// 角色变更不撤销会话。`admin` 只能修改 `user`，`root` 不可被修改。
///
/// # Errors
///
/// 未登录（401）、权限不足（403）、目标不存在（404）、角色非法或为 `root`
/// （400 `invalid_role`）、新密码过短（400 `weak_password`）或哈希、数据库失败（500）时
/// 返回 [`ApiError`]。
pub async fn update_member(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdateMemberBody>,
) -> Result<Json<Value>, ApiError> {
    let (_, actor) = require_admin(&state, &headers).await?;

    let target = store::find_member_by_id(&state.db, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;

    if !actor.role.can_manage_target(target.role) {
        return Err(ApiError::forbidden());
    }

    let role_update = match body.role.as_deref() {
        Some(raw) => Some(parse_assignable_role(raw)?),
        None => None,
    };

    if role_update.is_some() && !actor.role.is_root() {
        return Err(ApiError::forbidden());
    }

    let now = clock::now_ms();

    if let Some(disabled) = body.disabled {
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

    if let Some(role) = role_update {
        store::update_member_role(&state.db, &target.id, role).await?;
    }

    let updated = store::find_member_by_id(&state.db, &target.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(member_json(&updated)))
}

/// 管理员及以上撤销目标成员的全部会话；目标是操作者本人时保留当前这条会话。
/// 撤销他人时 `root` 可操作 `admin` 与 `user`，`admin` 只能操作 `user`。
///
/// 响应 `{"revoked": n}` 中 `n` 是本次实际被撤销的会话数。
///
/// # Errors
///
/// 未登录（401）、权限不足（403）、目标不存在（404）或数据库更新失败（500）时返回 [`ApiError`]。
pub async fn revoke_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (actor_session, actor) = require_admin(&state, &headers).await?;

    let target = store::find_member_by_id(&state.db, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;

    if target.id != actor.id && !actor.role.can_manage_target(target.role) {
        return Err(ApiError::forbidden());
    }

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
    use crate::auth::password;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    struct Ctx {
        state: AppState,
        root_token: String,
        admin_token: String,
        user_token: String,
    }

    async fn setup() -> Ctx {
        let (state, _store) = test_state().await;
        for (index, (id, username, role, plain)) in [
            ("root", "root", Role::Root, "rootpass"),
            ("admin", "admin", Role::Admin, "adminpass"),
            ("kid", "kid", Role::User, "kidpass"),
        ]
        .into_iter()
        .enumerate()
        {
            let hash = password::hash_password(plain).unwrap();
            store::create_member(&state.db, id, username, &hash, role, index as i64)
                .await
                .unwrap();
            let token = format!("{id}-token");
            store::create_session(
                &state.db,
                &token::hash_hex(&token),
                id,
                clock::now_ms(),
                None,
            )
            .await
            .unwrap();
        }
        Ctx {
            state,
            root_token: "root-token".to_owned(),
            admin_token: "admin-token".to_owned(),
            user_token: "kid-token".to_owned(),
        }
    }

    async fn add_session(ctx: &Ctx, member_id: &str, plain_token: &str) {
        store::create_session(
            &ctx.state.db,
            &token::hash_hex(plain_token),
            member_id,
            clock::now_ms(),
            None,
        )
        .await
        .unwrap();
    }

    async fn add_member(ctx: &Ctx, id: &str, username: &str, role: Role) {
        let hash = password::hash_password("password1").unwrap();
        store::create_member(&ctx.state.db, id, username, &hash, role, 0)
            .await
            .unwrap();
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
    async fn user_cannot_touch_member_endpoints() {
        let ctx = setup().await;
        for (method, uri, body) in [
            ("GET", "/api/members", None),
            (
                "POST",
                "/api/members",
                Some(json!({ "username": "nope", "password": "password1" })),
            ),
            (
                "PATCH",
                "/api/members/kid",
                Some(json!({ "disabled": true })),
            ),
            ("POST", "/api/members/kid/sessions/revoke", None),
        ] {
            let (status, body) = request(&ctx, method, uri, Some(&ctx.user_token), body).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}");
            assert_eq!(body["error"]["code"], "forbidden");
        }
    }

    #[tokio::test]
    async fn list_returns_all_roles_and_never_password_hashes() {
        let ctx = setup().await;
        let (status, body) =
            request(&ctx, "GET", "/api/members", Some(&ctx.admin_token), None).await;
        assert_eq!(status, StatusCode::OK);
        let items = body["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        let roles: Vec<&str> = items
            .iter()
            .map(|item| item["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["root", "admin", "user"]);
        assert!(items.iter().all(|item| item.get("is_admin").is_none()));
        let raw = body.to_string();
        assert!(!raw.contains("password_hash"), "{raw}");
        assert!(!raw.contains("$argon2"), "{raw}");
    }

    #[tokio::test]
    async fn admin_can_only_create_user_members() {
        let ctx = setup().await;
        let (status, body) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.admin_token),
            Some(json!({ "username": "mom", "password": "motherpass" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["username"], "mom");
        assert_eq!(body["role"], "user");
        assert_eq!(body["disabled"], false);

        let created = store::find_member_by_username(&ctx.state.db, "mom")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(created.role, Role::User);
        assert!(password::verify_password(
            "motherpass",
            &created.password_hash
        ));

        let (status, _) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.admin_token),
            Some(json!({ "username": "dad", "password": "fatherpass", "role": "user" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        let (status, body) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.admin_token),
            Some(json!({ "username": "boss", "password": "fatherpass", "role": "admin" })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"]["code"], "forbidden");

        for invalid in ["root", "owner", ""] {
            let (status, body) = request(
                &ctx,
                "POST",
                "/api/members",
                Some(&ctx.admin_token),
                Some(json!({ "username": "badrole", "password": "fatherpass", "role": invalid })),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "role={invalid}");
            assert_eq!(body["error"]["code"], "invalid_role");
        }
    }

    #[tokio::test]
    async fn root_can_create_admins_and_users_but_never_root() {
        let ctx = setup().await;
        let (status, body) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.root_token),
            Some(json!({ "username": "mom", "password": "motherpass", "role": "admin" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["role"], "admin");

        let (status, body) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.root_token),
            Some(json!({ "username": "dad", "password": "fatherpass" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["role"], "user");

        for invalid in ["root", "superuser"] {
            let (status, body) = request(
                &ctx,
                "POST",
                "/api/members",
                Some(&ctx.root_token),
                Some(json!({ "username": "badrole", "password": "fatherpass", "role": invalid })),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "role={invalid}");
            assert_eq!(body["error"]["code"], "invalid_role");
        }
    }

    #[tokio::test]
    async fn duplicate_username_and_root_casing_are_rejected() {
        let ctx = setup().await;
        let (status, _body) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.root_token),
            Some(json!({ "username": "mom", "password": "motherpass" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);

        for name in ["mom", "MOM"] {
            let (status, payload) = request(
                &ctx,
                "POST",
                "/api/members",
                Some(&ctx.root_token),
                Some(json!({ "username": name, "password": "motherpass" })),
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT, "{name}");
            assert_eq!(payload["error"]["code"], "username_taken");
        }

        for name in ["root", "Root", "ROOT"] {
            let (status, payload) = request(
                &ctx,
                "POST",
                "/api/members",
                Some(&ctx.root_token),
                Some(json!({ "username": name, "password": "motherpass" })),
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT, "{name}");
            assert_eq!(payload["error"]["code"], "username_taken");
        }
    }

    #[tokio::test]
    async fn short_passwords_are_rejected() {
        let ctx = setup().await;
        let (status, body) = request(
            &ctx,
            "POST",
            "/api/members",
            Some(&ctx.admin_token),
            Some(json!({ "username": "short", "password": "short" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "weak_password");
    }

    #[tokio::test]
    async fn root_cannot_be_updated_through_the_member_api() {
        let ctx = setup().await;
        for token in [&ctx.root_token, &ctx.admin_token] {
            for body in [
                json!({ "disabled": true }),
                json!({ "password": "newrootpass" }),
                json!({ "role": "user" }),
                json!({ "role": "root" }),
                json!({ "role": "bogus" }),
            ] {
                let (status, payload) = request(
                    &ctx,
                    "PATCH",
                    "/api/members/root",
                    Some(token),
                    Some(body.clone()),
                )
                .await;
                assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
                assert_eq!(payload["error"]["code"], "forbidden");
            }
        }
        let root = store::find_member_by_id(&ctx.state.db, "root")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(root.role, Role::Root);
        assert!(root.disabled_at.is_none());
        assert!(password::verify_password("rootpass", &root.password_hash));
    }

    #[tokio::test]
    async fn admin_cannot_manage_admins_or_root() {
        let ctx = setup().await;
        add_member(&ctx, "admin2", "admin2", Role::Admin).await;

        for target in ["root", "admin", "admin2"] {
            for body in [
                json!({ "disabled": true }),
                json!({ "password": "newpass123" }),
                json!({ "role": "user" }),
            ] {
                let (status, payload) = request(
                    &ctx,
                    "PATCH",
                    &format!("/api/members/{target}"),
                    Some(&ctx.admin_token),
                    Some(body),
                )
                .await;
                assert_eq!(status, StatusCode::FORBIDDEN, "target={target}");
                assert_eq!(payload["error"]["code"], "forbidden");
            }
        }

        let (status, payload) = request(
            &ctx,
            "PATCH",
            "/api/members/kid",
            Some(&ctx.admin_token),
            Some(json!({ "role": "admin" })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(payload["error"]["code"], "forbidden");

        let (status, payload) = request(
            &ctx,
            "PATCH",
            "/api/members/kid",
            Some(&ctx.admin_token),
            Some(json!({ "role": "user" })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(payload["error"]["code"], "forbidden");

        let (status, payload) = request(
            &ctx,
            "PATCH",
            "/api/members/kid",
            Some(&ctx.admin_token),
            Some(json!({ "role": "root" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(payload["error"]["code"], "invalid_role");
    }

    #[tokio::test]
    async fn root_can_manage_admin_and_user_accounts() {
        let ctx = setup().await;
        add_member(&ctx, "admin2", "admin2", Role::Admin).await;

        for target in ["admin", "admin2", "kid"] {
            let (status, body) = request(
                &ctx,
                "PATCH",
                &format!("/api/members/{target}"),
                Some(&ctx.root_token),
                Some(json!({ "disabled": true })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "target={target}");
            assert_eq!(body["disabled"], true);

            let (status, body) = request(
                &ctx,
                "PATCH",
                &format!("/api/members/{target}"),
                Some(&ctx.root_token),
                Some(json!({ "disabled": false })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "target={target}");
            assert_eq!(body["disabled"], false);
        }

        let (status, body) = request(
            &ctx,
            "PATCH",
            "/api/members/kid",
            Some(&ctx.root_token),
            Some(json!({ "password": "newkidpass" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["role"], "user");
        let kid = store::find_member_by_id(&ctx.state.db, "kid")
            .await
            .unwrap()
            .unwrap();
        assert!(password::verify_password("newkidpass", &kid.password_hash));
    }

    #[tokio::test]
    async fn disabling_every_admin_succeeds_without_last_admin_protection() {
        let ctx = setup().await;
        add_member(&ctx, "admin2", "admin2", Role::Admin).await;
        for target in ["admin", "admin2"] {
            let (status, body) = request(
                &ctx,
                "PATCH",
                &format!("/api/members/{target}"),
                Some(&ctx.root_token),
                Some(json!({ "disabled": true })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "target={target}");
            assert_eq!(body["disabled"], true);
        }
        let (status, _) = request(&ctx, "GET", "/api/members", Some(&ctx.root_token), None).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn role_change_takes_effect_immediately_without_revoking_sessions() {
        let ctx = setup().await;
        let (status, body) = request(
            &ctx,
            "PATCH",
            "/api/members/admin",
            Some(&ctx.root_token),
            Some(json!({ "role": "user" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["role"], "user");

        let (status, me) = request(&ctx, "GET", "/api/auth/me", Some(&ctx.admin_token), None).await;
        assert_eq!(status, StatusCode::OK, "session must stay valid");
        assert_eq!(me["role"], "user");
        let (status, _) = request(&ctx, "GET", "/api/members", Some(&ctx.admin_token), None).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "demoted member must lose admin access immediately"
        );

        let (status, _) = request(
            &ctx,
            "PATCH",
            "/api/members/admin",
            Some(&ctx.root_token),
            Some(json!({ "role": "admin" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = request(&ctx, "GET", "/api/members", Some(&ctx.admin_token), None).await;
        assert_eq!(status, StatusCode::OK);

        let (status, _) = request(
            &ctx,
            "PATCH",
            "/api/members/kid",
            Some(&ctx.root_token),
            Some(json!({ "role": "admin" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = request(&ctx, "GET", "/api/members", Some(&ctx.user_token), None).await;
        assert_eq!(status, StatusCode::OK);

        let (status, body) = request(
            &ctx,
            "PATCH",
            "/api/members/admin",
            Some(&ctx.root_token),
            Some(json!({ "role": "root" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "invalid_role");
    }

    #[tokio::test]
    async fn disabling_member_invalidates_their_session() {
        let ctx = setup().await;
        let (status, _) = request(
            &ctx,
            "PATCH",
            "/api/members/kid",
            Some(&ctx.admin_token),
            Some(json!({ "disabled": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(&ctx.user_token), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn resetting_password_revokes_all_target_sessions() {
        let ctx = setup().await;
        let (status, _) = request(
            &ctx,
            "PATCH",
            "/api/members/kid",
            Some(&ctx.admin_token),
            Some(json!({ "password": "newkidpass" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(&ctx.user_token), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn self_revoke_keeps_current_session_for_admin_and_root() {
        let ctx = setup().await;
        add_session(&ctx, "admin", "admin-other").await;
        add_session(&ctx, "root", "root-other").await;

        for (id, token, other) in [
            ("admin", &ctx.admin_token, "admin-other"),
            ("root", &ctx.root_token, "root-other"),
        ] {
            let (status, body) = request(
                &ctx,
                "POST",
                &format!("/api/members/{id}/sessions/revoke"),
                Some(token),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{id}");
            assert_eq!(body["revoked"], 1, "{id}");
            let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(token), None).await;
            assert_eq!(
                status,
                StatusCode::OK,
                "current session must survive for {id}"
            );
            let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(other), None).await;
            assert_eq!(
                status,
                StatusCode::UNAUTHORIZED,
                "other session revoked for {id}"
            );
        }
    }

    #[tokio::test]
    async fn session_revocation_follows_role_hierarchy() {
        let ctx = setup().await;
        add_member(&ctx, "admin2", "admin2", Role::Admin).await;
        add_session(&ctx, "admin2", "admin2-token").await;

        for target in ["root", "admin2"] {
            let (status, body) = request(
                &ctx,
                "POST",
                &format!("/api/members/{target}/sessions/revoke"),
                Some(&ctx.admin_token),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "target={target}");
            assert_eq!(body["error"]["code"], "forbidden");
        }

        let (status, body) = request(
            &ctx,
            "POST",
            "/api/members/kid/sessions/revoke",
            Some(&ctx.admin_token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["revoked"], 1);

        for target in ["admin", "admin2", "kid"] {
            let (status, _) = request(
                &ctx,
                "POST",
                &format!("/api/members/{target}/sessions/revoke"),
                Some(&ctx.root_token),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "root revoking {target}");
        }
    }

    #[tokio::test]
    async fn changing_password_revokes_other_devices_and_keeps_current() {
        let ctx = setup().await;
        add_session(&ctx, "admin", "admin-other").await;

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

        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(&ctx.admin_token), None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some("admin-other"), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn root_can_change_own_password_through_settings_flow() {
        let ctx = setup().await;
        add_session(&ctx, "root", "root-other").await;
        let (status, _) = request(
            &ctx,
            "POST",
            "/api/auth/password",
            Some(&ctx.root_token),
            Some(json!({ "current": "rootpass", "new": "newrootpass" })),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some(&ctx.root_token), None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = request(&ctx, "GET", "/api/auth/me", Some("root-other"), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}
