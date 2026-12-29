//! home_storage 后端。
//!
//! 模块划分对应决策票：
//! - [`domain`]：上传意图 / 文件的状态机（#8）
//! - [`cursor`]：时间线分页游标的编解码（#8、#10）
//! - [`db`] / [`store`]：SQLite 连接、迁移与读写（#8、#10）
//! - [`sign`]：OSS V4、PostObject policy、CDN Type A（#2、#3、#18）
//! - [`objects`] / [`sts`]：对象存储与临时凭证的接口（#24）
//! - [`media`] / [`ids`] / [`timefmt`]：上传链路的纯规则（#12、#8）
//! - [`auth`] / [`api`]：登录、会话、上传票据与 HTTP 层（#10、#12、#17、#19）

#![deny(missing_docs)]

pub mod api;
pub mod auth;
pub mod cli;
pub mod clock;
pub mod config;
pub mod cursor;
pub mod db;
pub mod domain;
pub mod ids;
pub mod maintenance;
pub mod media;
pub mod objects;
pub mod sign;
pub mod store;
pub mod sts;
pub mod timefmt;

use axum::http::{header, HeaderValue, Method};
use axum::{routing::get, Json, Router};
use serde_json::{json, Value};
use std::time::Duration;
use tower_http::cors::CorsLayer;

use api::AppState;

/// 组装路由。
///
/// 端点契约的唯一来源是 `utoipa` 生成的 OpenAPI（#10）；目前尚未接入。
///
/// # Panics
///
/// 当 `state.config.web_origin` 不是合法的 HTTP header 值（如含非法字符）时 panic；
/// [`config::load_app_config`] 已校验该字段，正常启动不会触发。
pub fn app(state: AppState) -> Router {
    // 前端与 API 跨源但同站：登录态在 cookie 里，所以只允许配置的前端 Origin 并允许携带凭证。
    let web_origin = HeaderValue::from_str(&state.config.web_origin)
        .expect("http.web_origin is not a valid origin (e.g. https://hs.beargod.cool)");
    let cors = CorsLayer::new()
        .allow_origin(vec![web_origin])
        .allow_credentials(true)
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::DELETE])
        .allow_headers([header::CONTENT_TYPE])
        .max_age(Duration::from_secs(600));

    Router::new()
        .route("/api/healthz", get(healthz))
        .merge(api::auth::routes())
        .merge(api::uploads::routes())
        .merge(api::files::routes())
        .merge(api::members::routes())
        .with_state(state)
        .layer(cors)
}

/// 健康检查：**不查库**。
///
/// 查库会让探活因为一次数据库锁而失败，从而在网络抖动时误杀一个其实还在正常服务的进程。
async fn healthz() -> Json<Value> {
    Json(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    #[tokio::test]
    async fn healthz_returns_ok() {
        let Json(body) = healthz().await;
        assert_eq!(body["ok"], json!(true));
    }

    #[tokio::test]
    async fn cors_allows_configured_origin_with_credentials() {
        let (state, _store) = crate::api::test_state().await;
        let response = app(state)
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/api/auth/login")
                    .header("origin", "https://hs.beargod.cool")
                    .header("access-control-request-method", "POST")
                    .header("access-control-request-headers", "content-type")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get("access-control-allow-origin")
                .unwrap(),
            "https://hs.beargod.cool"
        );
        assert_eq!(
            response
                .headers()
                .get("access-control-allow-credentials")
                .unwrap(),
            "true"
        );
        assert!(response
            .headers()
            .get("access-control-allow-methods")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("POST"));
    }

    #[tokio::test]
    async fn cors_rejects_other_origins() {
        let (state, _store) = crate::api::test_state().await;
        let response = app(state)
            .oneshot(
                Request::builder()
                    .uri("/api/healthz")
                    .header("origin", "https://evil.example")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert!(response
            .headers()
            .get("access-control-allow-origin")
            .is_none());
    }
}
