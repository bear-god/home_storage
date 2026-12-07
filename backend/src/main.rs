//! 进程入口：解析监听地址、初始化日志、起服务。
//!
//! 业务逻辑都在 [`home_storage_backend`] 库里，这样集成测试可以直接复用 `app()`。

use home_storage_backend::app;
use tracing_subscriber::EnvFilter;

/// 默认监听地址。部署时由 `HS_BIND` 覆盖（#13 的环境变量清单）。
const DEFAULT_BIND: &str = "0.0.0.0:8080";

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
