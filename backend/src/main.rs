//! 进程入口：子命令、配置、数据库、日志、起服务。
//!
//! 业务逻辑都在 [`home_storage_backend`] 库里，这样集成测试可以直接复用 `app(state)`。

use std::sync::Arc;

use home_storage_backend::config;
use home_storage_backend::objects::unavailable::UnavailableStore;
use home_storage_backend::sts::UnavailableStsProvider;
use home_storage_backend::{api::AppState, app, cli};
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

    // 子命令先于一切：`admin create` 不该需要监听端口，也不该要求 OSS 配置。
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = cli::maybe_run(&args).await {
        std::process::exit(code);
    }

    let config = match config::from_env() {
        Ok(config) => config,
        Err(error) => {
            tracing::error!("{error}");
            std::process::exit(1);
        }
    };

    let pool = match cli::open_database().await {
        Ok(pool) => pool,
        Err(error) => {
            tracing::error!("打开数据库失败：{error}");
            std::process::exit(1);
        }
    };

    // 对象存储与 STS 的真实实现属于 #26。在那之前进程能起来、健康检查能过，
    // 但上传相关端点会明确报错，而不是悄悄用内存实现让人以为可用。
    tracing::warn!("对象存储与 STS 尚未接入（#26），上传相关端点会返回 500");
    let state = AppState::new(
        pool,
        Arc::new(UnavailableStore),
        Arc::new(UnavailableStsProvider),
        Arc::new(config),
    );

    let bind = std::env::var("HS_BIND").unwrap_or_else(|_| DEFAULT_BIND.to_string());

    // 必须显式标注类型：`unwrap_or_else` 的闭包返回 `!`，否则这里会被推断成 `!`。
    let addr: std::net::SocketAddr = bind
        .parse()
        .unwrap_or_else(|_| panic!("HS_BIND 不是合法的监听地址: {bind}"));

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|e| panic!("绑定 {addr} 失败: {e}"));

    tracing::info!(%addr, "home_storage 开始监听");
    axum::serve(listener, app(state))
        .await
        .expect("HTTP 服务异常退出");
}
