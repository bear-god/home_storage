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

use axum::{routing::get, Json, Router};
use serde_json::{json, Value};

use api::AppState;

/// 组装路由。
///
/// 端点契约的唯一来源是 `utoipa` 生成的 OpenAPI（#10）；目前尚未接入。
pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/api/healthz", get(healthz))
        .merge(api::auth::routes())
        .merge(api::uploads::routes())
        .merge(api::files::routes())
        .merge(api::members::routes())
        .with_state(state)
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

    #[tokio::test]
    async fn healthz_returns_ok() {
        let Json(body) = healthz().await;
        assert_eq!(body["ok"], json!(true));
    }
}
