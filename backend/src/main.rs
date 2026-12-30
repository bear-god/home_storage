//! 进程入口：命令行解析、配置、日志、数据库、起服务。
//!
//! 业务逻辑都在 [`home_storage_backend`] 库里，这样集成测试可以直接复用 `app(state)`。

#![deny(missing_docs)]

use std::io::IsTerminal;
use std::sync::Arc;

use home_storage_backend::config;
use home_storage_backend::objects::oss::OssStore;
use home_storage_backend::objects::unavailable::UnavailableStore;
use home_storage_backend::objects::ObjectStore;
use home_storage_backend::sts::{AliyunStsProvider, StsProvider, UnavailableStsProvider};
use home_storage_backend::{api::AppState, app, cli};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    let cli = match cli::Cli::try_parse_from(std::env::args_os()) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    let code = match cli.command.as_ref() {
        Some(command) => cli::run_command(&cli, command).await,
        None => run_server(&cli).await,
    };
    if code != 0 {
        std::process::exit(code);
    }
}

async fn run_server(cli: &cli::Cli) -> i32 {
    let config_path = cli.config_path();
    let config = match config::load_app_config(&config_path, &cli.overrides()) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(config.server.log_level.clone()))
        .init();
    tracing::info!(config = %config_path.display(), "loaded config");

    let pool = match cli::open_database(&config.server.data_dir).await {
        Ok(pool) => pool,
        Err(error) => {
            tracing::error!(%error, "failed to open database");
            return 1;
        }
    };

    let root_password_env = match std::env::var(cli::ROOT_PASSWORD_ENV) {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => None,
        // 非 UTF-8 按提供了空密码处理：root 已存在时直接忽略，启动流程不受影响。
        Err(std::env::VarError::NotUnicode(_)) => Some(String::new()),
    };
    match cli::ensure_root_initialized(
        &pool,
        cli.root_passwd.as_deref(),
        root_password_env.as_deref(),
        std::io::stdin().is_terminal(),
        &mut |prompt| rpassword::prompt_password(prompt),
    )
    .await
    {
        Ok(cli::RootInitOutcome::Created) => tracing::info!("created initial root account"),
        Ok(cli::RootInitOutcome::AlreadyExists) => {}
        Err(error) => {
            tracing::error!(%error, "failed to initialize root account");
            return 1;
        }
    }

    // 对象存储走真实实现；构造失败才退回「明确失败」的实现，而不是悄悄换成内存版。
    let store: Arc<dyn ObjectStore> = match OssStore::new(
        &config.oss.api_endpoint,
        &config.oss.bucket,
        &config.oss.region,
        &config.secrets.access_key_id,
        &config.secrets.access_key_secret,
    ) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            tracing::error!(%error, "failed to build oss client");
            Arc::new(UnavailableStore)
        }
    };

    let sts: Arc<dyn StsProvider> = match &config.sts {
        Some(settings) => match AliyunStsProvider::new(
            &settings.endpoint,
            &config.oss.bucket,
            &settings.role_arn,
            &config.secrets.access_key_id,
            &config.secrets.access_key_secret,
            &settings.session_name,
        ) {
            Ok(provider) => Arc::new(provider),
            Err(error) => {
                tracing::error!(%error, "failed to build sts client");
                Arc::new(UnavailableStsProvider)
            }
        },
        None => {
            tracing::warn!("sts role arn missing, chunked uploads disabled");
            Arc::new(UnavailableStsProvider)
        }
    };

    let state = AppState::new(pool, store, sts, Arc::new(config));
    let addr = state.config.server.bind;

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(error) => {
            tracing::error!(%addr, %error, "failed to bind address");
            return 1;
        }
    };

    tracing::info!(%addr, "server listening");
    match axum::serve(listener, app(state)).await {
        Ok(()) => 0,
        Err(error) => {
            tracing::error!(%error, "http server exited unexpectedly");
            1
        }
    }
}
