//! home_storage 的后端进程入口。
//!
//! V1 的第一张构建票只做一件事：把进程跑起来，并暴露一个不查库的健康检查。
//! 端点契约见 issue #10；部署形态见 issue #13。

use axum::{routing::get, Json, Router};
use serde_json::{json, Value};
use tracing_subscriber::EnvFilter;

/// 默认监听地址。真正部署时由 `HS_BIND` 覆盖（#13 的环境变量清单）。
const DEFAULT_BIND: &str = "0.0.0.0:8080";

fn app() -> Router {
    Router::new().route("/api/healthz", get(healthz))
}

/// 健康检查：**不查库**，只要进程还能收请求就算健康。
///
/// 查库会让探活变成一个可能因为数据库锁而失败的操作，
/// 从而在网络抖动时误杀一个其实还在正常服务的进程。
async fn healthz() -> Json<Value> {
    Json(json!({ "ok": true }))
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let bind = std::env::var("HS_BIND").unwrap_or_else(|_| DEFAULT_BIND.to_string());
    // 必须显式标注类型：`unwrap_or_else` 的闭包返回 `!`，否则这里会被推断成 `!`。
    let addr: std::net::SocketAddr = bind
        .parse()
        .unwrap_or_else(|_| panic!("HS_BIND 不是合法的监听地址: {bind}"));

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|e| panic!("绑定 {addr} 失败: {e}"));

    tracing::info!(%addr, "home_storage 开始监听");
    axum::serve(listener, app())
        .await
        .expect("HTTP 服务异常退出");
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
