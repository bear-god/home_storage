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

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub login_limiter: Arc<RateLimiter>,
    pub store: Arc<dyn ObjectStore>,
    pub sts: Arc<dyn StsProvider>,
    pub config: Arc<AppConfig>,
}

impl AppState {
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
        .expect("打开内存库");
    crate::db::migrate(&pool).await.expect("跑迁移");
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
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    pub fn bad_request(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    pub fn unauthenticated() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthenticated", "请先登录")
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "没有权限")
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "找不到该资源")
    }

    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }

    pub fn rate_limited(retry_after_ms: i64) -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            format!(
                "尝试过于频繁，请 {} 秒后再试",
                // `i64::div_ceil` 在稳定版里还没 stabilized（只有无符号整型有），手写向上取整。
                retry_after_ms.saturating_add(999) / 1000
            ),
        )
    }

    pub fn invalid_credentials() -> Self {
        // 刻意不区分「用户名不存在」与「密码错误」：区分它们等于提供用户名枚举接口。
        Self::new(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "用户名或密码不正确",
        )
    }

    pub fn internal(context: &'static str) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "服务器内部错误",
        )
        .with_context(context)
    }

    fn with_context(mut self, context: &'static str) -> Self {
        tracing::error!(context, "请求处理失败");
        self.code = "internal";
        self
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        tracing::error!(%error, "数据库操作失败");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "服务器内部错误",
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
