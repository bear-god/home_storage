//! HTTP 层。

pub mod auth;
pub mod files;
pub mod members;
pub mod uploads;

use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use sqlx::SqlitePool;

use crate::auth::rate_limit::RateLimiter;
use crate::config::AppConfig;
use crate::objects::ObjectStore;
use crate::sts::StsProvider;

/// 登录限流：同一出口 IP 每分钟 10 次（#12）。
const LOGIN_LIMIT: usize = 10;
const LOGIN_WINDOW_MS: i64 = 60_000;

/// 所有 HTTP 路由共享的应用状态。
///
/// 各字段通过 `Arc` 或连接池句柄共享，克隆 `AppState` 不会复制底层资源。
#[derive(Clone)]
pub struct AppState {
    /// SQLite 连接池。
    pub db: SqlitePool,
    /// 登录限流器：按出口 IP 计滑动窗口与连续失败退避，跨请求共享同一份内存状态。
    pub login_limiter: Arc<RateLimiter>,
    /// 对象存储后端（生产为 OSS，测试为内存实现）。
    pub store: Arc<dyn ObjectStore>,
    /// 分片上传的 STS 临时凭证提供方；未配置或初始化失败时用明确拒绝的实现。
    pub sts: Arc<dyn StsProvider>,
    /// 运行期配置，含 OSS、密钥与媒体域名。
    pub config: Arc<AppConfig>,
}

impl AppState {
    /// 用给定的数据库、对象存储、STS 与配置装配状态；
    /// 登录限流器按固定的 10 次 / 60 秒窗口在内部创建，不从配置读取。
    pub fn new(
        db: SqlitePool,
        store: Arc<dyn ObjectStore>,
        sts: Arc<dyn StsProvider>,
        config: Arc<AppConfig>,
    ) -> Self {
        Self {
            db,
            login_limiter: Arc::new(RateLimiter::new(LOGIN_LIMIT, LOGIN_WINDOW_MS)),
            store,
            sts,
            config,
        }
    }
}

/// 单元测试用的装配：内存对象存储 + 假 STS + 测试配置。
///
/// 返回具体的存储实现，测试才能往里面塞对象。
#[cfg(test)]
pub(crate) async fn test_state() -> (AppState, Arc<crate::objects::memory::MemoryObjectStore>) {
    let pool = crate::db::connect_with("sqlite::memory:", 1)
        .await
        .expect("open in-memory database");
    crate::db::migrate(&pool).await.expect("run migrations");
    let store = Arc::new(crate::objects::memory::MemoryObjectStore::new());
    let state = AppState::new(
        pool,
        store.clone(),
        Arc::new(crate::sts::FakeStsProvider),
        Arc::new(crate::config::for_tests()),
    );
    (state, store)
}

/// 统一错误形状：`{"error": {"code": ..., "message": ...}}`（#10）。
pub struct ApiError {
    /// 响应的 HTTP 状态码。
    pub status: StatusCode,
    /// 机器可读的错误码，原样出现在响应体 `error.code`，供前端做分支。
    pub code: &'static str,
    /// 面向用户的英文说明，原样出现在响应体 `error.message`；不得包含内部细节。
    pub message: String,
}

impl ApiError {
    /// 直接用状态码、错误码与说明构造错误；其余构造器是它的语义化快捷方式。
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    /// 400 `Bad Request`，错误码与说明由调用方按校验失败原因给出。
    pub fn bad_request(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    /// 401 `unauthenticated`：未带 cookie、会话已过期/已撤销或成员已禁用。
    pub fn unauthenticated() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "login required",
        )
    }

    /// 403 `forbidden`：已登录但不满足权限要求（例如非管理员调用管理员操作）。
    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "permission denied")
    }

    /// 404 `not_found`：资源不存在，或按当前视图不应暴露其存在。
    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "not found")
    }

    /// 409 `Conflict`，错误码与说明由调用方按冲突类型给出。
    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }

    /// 429 `rate_limited`：`retry_after_ms` 是需等待的毫秒数，消息里向上取整为秒；
    /// 不附带 `Retry-After` 响应头。
    pub fn rate_limited(retry_after_ms: i64) -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            format!(
                "too many attempts, retry in {} seconds",
                retry_after_ms.saturating_add(999) / 1000
            ),
        )
    }

    /// 401 `invalid_credentials`：用户名不存在、密码错误或账号已禁用都用同一个响应。
    ///
    /// 刻意不区分具体原因：区分「用户名不存在」与「密码错误」等于提供用户名枚举接口。
    pub fn invalid_credentials() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "invalid username or password",
        )
    }

    /// 500 `internal`：用 `context` 记一条 error 日志，响应体只给通用说明，不外泄内部细节。
    pub fn internal(context: &'static str) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "internal server error",
        )
        .with_context(context)
    }

    fn with_context(mut self, context: &'static str) -> Self {
        tracing::error!(context, "request handling failed");
        self.code = "internal";
        self
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        tracing::error!(%error, "database operation failed");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "internal server error",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({ "error": { "code": self.code, "message": self.message } })),
        )
            .into_response()
    }
}
