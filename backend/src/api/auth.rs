//! 登录、登出、当前用户。

use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{ApiError, AppState};
use crate::auth::rate_limit::Decision;
use crate::auth::{cookie, password, session_rules, token};
use crate::clock;
use crate::store;

/// 认证路由：`POST /api/auth/login`、`POST /api/auth/logout`、`GET /api/auth/me`。
///
/// `login` 下发 `Set-Cookie`，`logout` 撤销会话并清空 cookie，`me` 返回当前登录成员。
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me))
}

/// 登录请求体。
#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    /// 登录名；匹配时大小写不敏感（库内用户名列 `COLLATE NOCASE`）。
    pub username: String,
    /// 明文密码，仅在本次校验中与 Argon2 哈希比对，不落库也不记入日志。
    pub password: String,
}

/// 取客户端 IP。
///
/// 依赖宿主机反向代理把 `X-Forwarded-For` 写进来；直连时退化为 `unknown`，
/// 也就是所有直连请求共享一个限流桶——比完全不限流好。
fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(|ip| ip.trim().to_owned())
        .filter(|ip| !ip.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

fn session_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    cookie::token_from_header(raw).map(str::to_owned)
}

/// 解析 cookie 中的会话 token，校验会话有效且成员未禁用，并在需要时做滑动续期。
///
/// 续期只在距上次使用超过 `RENEW_AFTER_MS`（1 天）时写库，
/// 避免每个请求都把读变成写。
///
/// # Errors
///
/// 未带 cookie、无对应有效会话（不存在、过期或已撤销）或成员已禁用时返回
/// 401 `unauthenticated`；数据库操作失败时返回 500 `internal`。
pub(crate) async fn require_session(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(store::SessionRow, store::Member), ApiError> {
    let token = session_token(headers).ok_or_else(ApiError::unauthenticated)?;
    let id_hash = token::hash_hex(&token);
    let now = clock::now_ms();

    let session = store::find_active_session(&state.db, &id_hash, now)
        .await?
        .ok_or_else(ApiError::unauthenticated)?;

    let member = store::find_member_by_id(&state.db, &session.member_id)
        .await?
        .filter(|member| member.disabled_at.is_none())
        .ok_or_else(ApiError::unauthenticated)?;

    if session_rules::should_extend(session.last_seen_at, now) {
        store::touch_session(&state.db, &session.id, now).await?;
    }

    Ok((session, member))
}

/// 要求管理员及以上角色（`admin` 或 `root`）。前端隐藏按钮不等于权限，服务端必须在此校验（#12）。
///
/// # Errors
///
/// 会话校验失败时按 [`require_session`] 返回 401 或 500；已登录但不是管理员及以上时返回
/// 403 `forbidden`。
pub(crate) async fn require_admin(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(store::SessionRow, store::Member), ApiError> {
    let (session, member) = require_session(state, headers).await?;
    if !member.role.can_manage() {
        return Err(ApiError::forbidden());
    }
    Ok((session, member))
}

/// 登录：校验用户名密码后创建会话，并在响应中下发 `Set-Cookie`（`hs_session`）。
///
/// 按 `X-Forwarded-For` 的首个地址限流：先查连续失败退避，再查滑动窗口。
/// 密码校验是 CPU 密集操作，放到阻塞线程池执行。
///
/// # Errors
///
/// 处于退避期或超过滑动窗口上限时返回 429 `rate_limited`；用户名不存在、密码错误或
/// 账号已禁用统一返回 401 `invalid_credentials`；数据库、密码校验任务或 token 生成失败
/// 时返回 500 `internal`。请求体 JSON 解析失败由 `axum::Json` 提取器自行响应，
/// 不经过 [`ApiError`]。
///
/// # Panics
///
/// 仅当拼出的 cookie 值不是合法 HTTP header 值时 panic；token 是无填充 base64url，
/// 正常情况下不会触发。
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let now = clock::now_ms();
    let ip = client_ip(&headers);

    // 退避优先：连续失败后先按退避时间拦，再走窗口限流。
    let backoff = state.login_limiter.backoff_remaining(&ip, now);
    if backoff > 0 {
        return Err(ApiError::rate_limited(backoff));
    }
    if let Decision::Deny { retry_after_ms } = state.login_limiter.check(&ip, now) {
        return Err(ApiError::rate_limited(retry_after_ms));
    }

    let member = store::find_member_by_username(&state.db, &body.username)
        .await?
        .filter(|member| member.disabled_at.is_none());

    let Some(member) = member else {
        state.login_limiter.record_failure(&ip, now);
        return Err(ApiError::invalid_credentials());
    };

    // argon2 是 CPU 密集的：放在阻塞线程池里算，别占住 async 的执行器。
    let stored = member.password_hash.clone();
    let attempted = body.password.clone();
    let verified =
        tokio::task::spawn_blocking(move || password::verify_password(&attempted, &stored))
            .await
            .map_err(|error| {
                tracing::error!(%error, "password verification task failed");
                ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "internal server error",
                )
            })?;

    if !verified {
        state.login_limiter.record_failure(&ip, now);
        return Err(ApiError::invalid_credentials());
    }

    state.login_limiter.record_success(&ip);

    let plain_token = token::generate().map_err(|error| {
        tracing::error!(%error, "session token generation failed");
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "internal server error",
        )
    })?;
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok());

    store::create_session(
        &state.db,
        &token::hash_hex(&plain_token),
        &member.id,
        now,
        user_agent,
    )
    .await?;

    let cookie_value = cookie::set_cookie(&plain_token, session_rules::SESSION_TTL_MS / 1000);
    let mut response = Json(json!({
        "id": member.id,
        "username": member.username,
        "role": member.role.as_str(),
    }))
    .into_response();

    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie_value).expect("cookie value must be a valid HeaderValue"),
    );
    Ok(response)
}

/// 返回当前登录成员的信息（`id`、`username`、`role`）。
///
/// 成功调用可能触发会话滑动续期。
///
/// # Errors
///
/// 未登录或会话无效时返回 401 `unauthenticated`；会话校验或续期时数据库操作失败返回
/// 500 `internal`。
pub async fn me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let (_, member) = require_session(&state, &headers).await?;
    Ok(Json(json!({
        "id": member.id,
        "username": member.username,
        "role": member.role.as_str(),
    })))
}

/// 登出：撤销当前会话并下发 `Max-Age=0` 的 cookie，让浏览器立即丢弃。
///
/// 撤销后该 token 的后续请求一律 401；未携带有效会话时也返回 401，而不是静默成功。
///
/// # Errors
///
/// 未登录或会话无效时返回 401 `unauthenticated`；写库撤销会话失败时返回 500 `internal`。
///
/// # Panics
///
/// 仅当清空 cookie 的固定文本不是合法 HTTP header 值时 panic；该文本是静态 ASCII，
/// 实际不会触发。
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (session, _) = require_session(&state, &headers).await?;
    store::revoke_session(&state.db, &session.id, clock::now_ms()).await?;

    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie::clear_cookie())
            .expect("cookie value must be a valid HeaderValue"),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn state() -> AppState {
        let (state, _store) = crate::api::test_state().await;
        let hash = password::hash_password("secret").unwrap();
        store::create_member(&state.db, "m1", "mom", &hash, crate::domain::Role::Admin, 0)
            .await
            .unwrap();
        state
    }

    async fn send(state: &AppState, request: Request<Body>) -> (StatusCode, HeaderMap, Value) {
        let response = crate::app(state.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, headers, value)
    }

    fn login_request(username: &str, password: &str) -> Request<Body> {
        let body = json!({ "username": username, "password": password }).to_string();
        Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header("content-type", "application/json")
            .header("x-forwarded-for", "1.2.3.4")
            .body(Body::from(body))
            .unwrap()
    }

    #[tokio::test]
    async fn login_sets_a_cookie_and_me_works() {
        let state = state().await;
        let (status, headers, body) = send(&state, login_request("mom", "secret")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["username"], "mom");
        assert_eq!(body["role"], "admin");

        let set_cookie = headers
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert!(set_cookie.starts_with("hs_session="));
        let token = set_cookie
            .trim_start_matches("hs_session=")
            .split(';')
            .next()
            .unwrap()
            .to_owned();

        let request = Request::builder()
            .uri("/api/auth/me")
            .header("cookie", format!("hs_session={token}"))
            .body(Body::empty())
            .unwrap();
        let (status, _, body) = send(&state, request).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["username"], "mom");
        assert_eq!(body["role"], "admin");
        assert!(body.get("is_admin").is_none());
    }

    #[tokio::test]
    async fn wrong_password_is_401_and_does_not_reveal_which_field_failed() {
        let state = state().await;
        let (status, _, body) = send(&state, login_request("mom", "nope")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "invalid_credentials");
    }

    #[tokio::test]
    async fn unknown_user_returns_the_same_error() {
        let state = state().await;
        let (status, _, body) = send(&state, login_request("ghost", "nope")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "invalid_credentials");
    }

    #[tokio::test]
    async fn me_without_cookie_is_401() {
        let state = state().await;
        let request = Request::builder()
            .uri("/api/auth/me")
            .body(Body::empty())
            .unwrap();
        let (status, _, body) = send(&state, request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "unauthenticated");
    }

    #[tokio::test]
    async fn logout_invalidates_the_session() {
        let state = state().await;
        let (_, headers, _) = send(&state, login_request("mom", "secret")).await;
        let set_cookie = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
        let token = set_cookie
            .trim_start_matches("hs_session=")
            .split(';')
            .next()
            .unwrap()
            .to_owned();

        let request = Request::builder()
            .method("POST")
            .uri("/api/auth/logout")
            .header("cookie", format!("hs_session={token}"))
            .body(Body::empty())
            .unwrap();
        let (status, _, _) = send(&state, request).await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let request = Request::builder()
            .uri("/api/auth/me")
            .header("cookie", format!("hs_session={token}"))
            .body(Body::empty())
            .unwrap();
        let (status, _, _) = send(&state, request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn login_is_rate_limited_per_ip() {
        let state = state().await;
        let mut last_status = None;
        for _ in 0..12 {
            let (status, _, _) = send(&state, login_request("ghost", "x")).await;
            last_status = Some(status);
        }
        assert_eq!(last_status, Some(StatusCode::TOO_MANY_REQUESTS));
    }
}
