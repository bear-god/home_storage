//! 命令行子命令与参数解析。
//!
//! 不带子命令时由 `main.rs` 启动服务；这里负责：
//! - `config init`：生成默认配置文件，可用 `--env` 同时生成环境变量模板；
//! - `config check`：校验配置文件与必需环境变量（类似 `nginx -t`）；
//! - `root passwd`：重置 `root` 密码、清除禁用状态并撤销其全部会话；
//! - `backup`：用 `VACUUM INTO` 生成一致性快照并上传到对象存储。
//!
//! 服务首次启动时若数据库没有 `root`，按启动参数、`HS_ROOT_PASSWORD`、终端交互的优先级
//! 取得密码并创建账号；新增密码时默认从终端隐藏输入或 stdin 读取。

use std::io::{BufRead, IsTerminal, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};
use sqlx::SqlitePool;

use crate::auth::{password, token};
use crate::clock;
use crate::config;
use crate::db;
use crate::domain::Role;
use crate::objects::oss::OssStore;
use crate::objects::ObjectStore;
use crate::store;
use crate::timefmt;

/// 数据库文件名，位于配置的 `server.data_dir` 下（见 [`open_database`]）。
pub const DB_FILE: &str = "home_storage.db";
/// 首次启动设置初始 `root` 密码的环境变量名。
pub const ROOT_PASSWORD_ENV: &str = "HS_ROOT_PASSWORD";
/// 超级管理员账号固定使用的用户名。
pub const ROOT_USERNAME: &str = "root";

/// 顶层参数与子命令。
#[derive(Debug, Parser, PartialEq, Eq)]
#[command(
    name = "home_storage",
    version,
    about = "home_storage household file service"
)]
pub struct Cli {
    /// 配置文件路径（默认 /etc/home-storage/config.toml）
    #[arg(short, long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// 覆盖配置文件里的 server.bind（启动服务与 `config check` 均生效）
    #[arg(long, global = true, value_name = "ADDR")]
    pub bind: Option<SocketAddr>,

    /// 覆盖配置文件里的 server.data_dir
    #[arg(long, global = true, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,

    /// 覆盖配置文件里的 server.log_level
    #[arg(long, global = true, value_name = "LEVEL")]
    pub log_level: Option<String>,

    /// 首次启动时设置 root 密码（仅在 root 不存在且未使用子命令时生效）
    #[arg(long, value_name = "PASSWORD")]
    pub root_passwd: Option<String>,

    /// 要执行的子命令；省略时启动服务。
    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
    /// 解析命令行，并拒绝把 `--root-passwd` 与任何子命令一起使用。
    ///
    /// # Errors
    ///
    /// 参数无法解析，或 `--root-passwd` 与子命令同时出现时返回 [`clap::Error`]。
    pub fn try_parse_from<I, T>(itr: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        let cli = <Self as Parser>::try_parse_from(itr)?;
        if cli.root_passwd.is_some() && cli.command.is_some() {
            return Err(clap::Error::raw(
                clap::error::ErrorKind::ArgumentConflict,
                "--root-passwd cannot be used with a subcommand",
            ));
        }
        Ok(cli)
    }

    /// 实际使用的配置文件路径：`--config` 优先，否则用 [`config::DEFAULT_CONFIG_PATH`]。
    pub fn config_path(&self) -> PathBuf {
        config::resolve_config_path(self.config.as_deref())
    }

    /// 把命令行上的 `--bind` / `--data-dir` / `--log-level` 收集为 [`config::Overrides`]。
    pub fn overrides(&self) -> config::Overrides {
        config::Overrides {
            bind: self.bind,
            data_dir: self.data_dir.clone(),
            log_level: self.log_level.clone(),
        }
    }
}

/// `home_storage` 的非服务子命令；由 [`run_command`] 分发，省略时由 `main.rs` 启动服务。
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum Command {
    /// 管理配置文件
    Config {
        /// 要执行的配置动作（`init` / `check`）。
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// 管理 root 账号
    Root {
        /// 要执行的 root 管理动作。
        #[command(subcommand)]
        action: RootAction,
    },
    /// 备份数据库并上传到对象存储
    Backup,
}

/// `config` 子命令的动作。
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum ConfigAction {
    /// 生成默认配置文件
    Init {
        /// 如果配置文件已存在则覆盖
        #[arg(long)]
        force: bool,
        /// 同时生成环境变量模板（文件已存在时需 --force）
        #[arg(long, value_name = "PATH")]
        env: Option<PathBuf>,
    },
    /// 校验配置文件与必需的环境变量（类似 nginx -t）
    Check,
}

/// `root` 子命令的动作（目前只有重置密码）。
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum RootAction {
    /// 重置 root 密码并撤销其全部会话
    Passwd {
        /// 从标准输入读一行作为新密码
        #[arg(long, conflicts_with = "passwd")]
        password_stdin: bool,
        /// 直接指定新密码
        #[arg(long, value_name = "PASSWORD")]
        passwd: Option<String>,
    },
}

/// 打开（必要时创建）数据库并跑迁移。
///
/// 会先创建 `data_dir` 目录，数据库文件为 `data_dir` 下的 [`DB_FILE`]。
///
/// # Errors
///
/// 无法创建目录、无法打开 SQLite 文件（最多 [`db::DEFAULT_MAX_CONNECTIONS`] 个连接）或迁移失败时返回错误。
pub async fn open_database(data_dir: &Path) -> Result<SqlitePool, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(data_dir)?;
    let pool = db::connect_file(&data_dir.join(DB_FILE), db::DEFAULT_MAX_CONNECTIONS).await?;
    db::migrate(&pool).await?;
    Ok(pool)
}

/// 首次启动初始化 `root` 账号的结果。
#[derive(Debug, PartialEq, Eq)]
pub enum RootInitOutcome {
    /// 已创建 `root` 账号。
    Created,
    /// `root` 账号已存在，未做任何修改。
    AlreadyExists,
}

/// 首次启动时 `root` 密码的来源。
#[derive(Debug, PartialEq, Eq)]
pub enum RootPasswordPlan {
    /// 直接使用给定密码。
    Provided(String),
    /// 从终端交互输入两次。
    Prompt,
}

/// CLI 密码校验：只拒绝空字符串与仅空白，不设长度下限。
///
/// # Errors
///
/// 密码为空或仅含空白字符时返回错误。
pub fn validate_cli_password(password: &str) -> Result<(), String> {
    if password.trim().is_empty() {
        return Err("password must not be empty".to_owned());
    }
    Ok(())
}

/// 决定首次启动时的 `root` 密码来源，优先级为命令行参数、环境变量、终端交互。
///
/// 高优先级来源提供空值或仅空白时直接报错，不继续回落到后续来源。
///
/// # Errors
///
/// 命令行参数或环境变量为空/仅空白，或既未提供两者且标准输入不是终端时返回错误。
pub fn decide_root_password(
    arg: Option<&str>,
    env: Option<&str>,
    stdin_is_terminal: bool,
) -> Result<RootPasswordPlan, String> {
    if let Some(value) = arg {
        if value.trim().is_empty() {
            return Err("--root-passwd must not be empty".to_owned());
        }
        return Ok(RootPasswordPlan::Provided(value.to_owned()));
    }
    if let Some(value) = env {
        if value.trim().is_empty() {
            return Err(format!("{ROOT_PASSWORD_ENV} must not be empty"));
        }
        return Ok(RootPasswordPlan::Provided(value.to_owned()));
    }
    if stdin_is_terminal {
        Ok(RootPasswordPlan::Prompt)
    } else {
        Err(format!(
            "root account is not initialized; set {ROOT_PASSWORD_ENV} or run with a terminal"
        ))
    }
}

/// 两次读取隐藏输入的密码；两次不一致或密码为空/仅空白都返回错误。
///
/// `read` 让调用方注入读取实现，测试不必占用真实终端。
///
/// # Errors
///
/// 读取失败、密码为空或仅空白、两次输入不一致时返回错误。
pub fn prompt_new_password(
    prompt: &str,
    confirm_prompt: &str,
    read: &mut dyn FnMut(&str) -> std::io::Result<String>,
) -> Result<String, String> {
    let first = read(prompt).map_err(|error| format!("failed to read password: {error}"))?;
    let second =
        read(confirm_prompt).map_err(|error| format!("failed to read password: {error}"))?;
    validate_cli_password(&first)?;
    if first != second {
        return Err("passwords do not match".to_owned());
    }
    Ok(first)
}

/// 确保数据库中存在 `root` 账号；不存在时按优先级确定密码并创建。
///
/// 已存在时忽略环境变量且不提示输入；显式传入 `root_passwd` 则报错并提示改用
/// `root passwd`。密码来源与终端读取分离，便于测试注入。
///
/// # Errors
///
/// `root` 已存在却显式传入 `root_passwd`、密码来源不可用或为空、交互输入失败、
/// 密码哈希失败或数据库读写失败时返回错误。
pub async fn ensure_root_initialized(
    pool: &SqlitePool,
    root_passwd: Option<&str>,
    env_password: Option<&str>,
    stdin_is_terminal: bool,
    read_password: &mut dyn FnMut(&str) -> std::io::Result<String>,
) -> Result<RootInitOutcome, Box<dyn std::error::Error>> {
    if store::find_member_by_role(pool, Role::Root)
        .await?
        .is_some()
    {
        if root_passwd.is_some() {
            return Err(
                "root account already exists; use `home_storage root passwd` to reset the password"
                    .into(),
            );
        }
        return Ok(RootInitOutcome::AlreadyExists);
    }

    let plain_password = match decide_root_password(root_passwd, env_password, stdin_is_terminal)? {
        RootPasswordPlan::Provided(value) => value,
        RootPasswordPlan::Prompt => prompt_new_password(
            "Enter new root password: ",
            "Confirm root password: ",
            read_password,
        )?,
    };

    let hash = password::hash_password(&plain_password)?;
    let id = token::generate()?;
    store::create_member(pool, &id, ROOT_USERNAME, &hash, Role::Root, clock::now_ms()).await?;
    Ok(RootInitOutcome::Created)
}

/// 重置 `root` 密码：更新哈希、清除禁用状态并撤销 `root` 的全部会话。
///
/// # Errors
///
/// 密码为空或仅空白、`root` 不存在、密码哈希失败或数据库读写失败时返回错误。
pub async fn reset_root_password(
    pool: &SqlitePool,
    plain_password: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    validate_cli_password(plain_password)?;
    let Some(root) = store::find_member_by_role(pool, Role::Root).await? else {
        return Err("root account does not exist".into());
    };
    let hash = password::hash_password(plain_password)?;
    store::reset_member_password(pool, &root.id, &hash).await?;
    store::revoke_member_sessions(pool, &root.id, None, clock::now_ms()).await?;
    Ok(())
}

/// 把数据库快照传到对象存储，返回上传的 key。
///
/// 用 `VACUUM INTO` 而不是直接拷文件：正被写入的 SQLite 文件拷出来可能是半截状态，
/// 而 `VACUUM INTO` 产出的是**一致性快照**（#13）。
///
/// 快照写在 `work_dir` 下，上传的 key 形如 `backups/db/db-<日期>.sqlite`；
/// 无论上传成功与否都会删除本地快照。
///
/// # Errors
///
/// 创建 `work_dir`、执行 `VACUUM INTO`、读取快照或上传对象存储失败时返回错误（本地快照仍会清理）。
pub async fn backup_database(
    pool: &SqlitePool,
    store: &dyn ObjectStore,
    now_ms: i64,
    work_dir: &Path,
) -> Result<String, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(work_dir)?;

    let name = format!("db-{}.sqlite", timefmt::date_part(now_ms));
    let snapshot = work_dir.join(&name);
    if snapshot.exists() {
        std::fs::remove_file(&snapshot)?;
    }

    // VACUUM INTO 接的是字面量路径，所以要自己转义单引号。
    let literal = snapshot.to_string_lossy().replace('\'', "''");
    sqlx::query(sqlx::AssertSqlSafe(format!("VACUUM INTO '{literal}'")))
        .execute(pool)
        .await?;

    let bytes = std::fs::read(&snapshot).map_err(|error| {
        format!("failed to read snapshot ({error}): VACUUM INTO may not have written the file")
    })?;
    let key = format!("backups/db/{name}");
    let uploaded = store
        .write_object(&key, bytes, "application/vnd.sqlite3")
        .await;

    // 无论上传成败都清掉本地快照，避免把数据盘塞满。
    let _ = std::fs::remove_file(&snapshot);
    uploaded?;

    Ok(key)
}

/// `root passwd` 的密码输入方式。
#[derive(Debug, PartialEq, Eq)]
pub enum RootPasswdSource<'a> {
    /// `--passwd` 直接提供。
    Flag(&'a str),
    /// 从标准输入读一行。
    Stdin,
    /// 从终端交互输入两次。
    Prompt,
}

/// 选择 `root passwd` 的输入方式。
///
/// 同时传 `--password-stdin` 与 `--passwd`，或标准输入不是终端且未传任何输入参数，
/// 都属于用法错误。
///
/// # Errors
///
/// 输入参数互斥或缺少可用输入来源时返回错误说明。
pub fn select_root_passwd_source<'a>(
    password_stdin: bool,
    passwd: Option<&'a str>,
    stdin_is_terminal: bool,
) -> Result<RootPasswdSource<'a>, String> {
    if password_stdin && passwd.is_some() {
        return Err("--password-stdin and --passwd are mutually exclusive".to_owned());
    }
    if password_stdin {
        return Ok(RootPasswdSource::Stdin);
    }
    if let Some(value) = passwd {
        return Ok(RootPasswdSource::Flag(value));
    }
    if stdin_is_terminal {
        Ok(RootPasswdSource::Prompt)
    } else {
        Err(
            "missing password input: pass --password-stdin or --passwd when stdin is not a terminal"
                .to_owned(),
        )
    }
}

#[derive(Debug)]
enum StdinPasswordError {
    Io(std::io::Error),
    Empty,
}

fn password_from_stdin_line(line: &str) -> Result<String, StdinPasswordError> {
    let password = if let Some(rest) = line.strip_suffix("\r\n") {
        rest
    } else if let Some(rest) = line.strip_suffix('\n') {
        rest
    } else {
        line
    };
    if password.trim().is_empty() {
        return Err(StdinPasswordError::Empty);
    }
    Ok(password.to_owned())
}

fn read_password_from_stdin() -> Result<String, StdinPasswordError> {
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(StdinPasswordError::Io)?;
    password_from_stdin_line(&line)
}

/// 执行非服务子命令，返回退出码。
///
/// 退出码：`0` 成功，`1` 配置/数据库/上传等运行失败，`2` 参数用法错误或读取 stdin 失败。
pub async fn run_command(cli: &Cli, command: &Command) -> i32 {
    match command {
        Command::Config { action } => run_config(cli, action),
        Command::Root { action } => run_root(cli, action).await,
        Command::Backup => run_backup(cli).await,
    }
}

fn run_config(cli: &Cli, action: &ConfigAction) -> i32 {
    match action {
        ConfigAction::Init { force, env } => run_config_init(cli, *force, env.as_deref()),
        ConfigAction::Check => run_config_check(cli),
    }
}

fn run_config_init(cli: &Cli, force: bool, env_path: Option<&Path>) -> i32 {
    let path = cli.config_path();
    if let Some(env_path) = env_path {
        if env_path.as_os_str().is_empty() {
            eprintln!("Environment file path must not be empty");
            return 1;
        }
        if env_path == path.as_path() {
            eprintln!(
                "Config file and environment file must be different paths: {}",
                path.display()
            );
            return 1;
        }
    }
    if path.exists() && !force {
        eprintln!(
            "Config file already exists: {} (use --force to overwrite)",
            path.display()
        );
        return 1;
    }
    if let Some(env_path) = env_path {
        if env_path.exists() && !force {
            eprintln!(
                "Environment file already exists: {} (use --force to overwrite)",
                env_path.display()
            );
            return 1;
        }
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                eprintln!(
                    "Failed to create config directory ({}): {error}",
                    parent.display()
                );
                return 1;
            }
        }
    }
    if let Some(env_path) = env_path {
        if let Some(parent) = env_path.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(error) = std::fs::create_dir_all(parent) {
                    eprintln!(
                        "Failed to create environment directory ({}): {error}",
                        parent.display()
                    );
                    return 1;
                }
            }
        }
    }
    if let Err(error) = std::fs::write(&path, config::default_config_toml()) {
        eprintln!("Failed to write config file ({}): {error}", path.display());
        return 1;
    }
    if let Some(env_path) = env_path {
        if let Err(error) = write_env_file(env_path) {
            eprintln!(
                "Failed to write environment file ({}): {error}",
                env_path.display()
            );
            return 1;
        }
    }

    println!("Wrote default config: {}", path.display());
    if let Some(env_path) = env_path {
        println!("Wrote environment template: {}", env_path.display());
    }
    println!("Edit the files as needed; secrets are provided via environment variables:");
    println!("  HS_OSS_ACCESS_KEY_ID, HS_OSS_ACCESS_KEY_SECRET, HS_CDN_AUTH_KEY");
    0
}

fn write_env_file(path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(config::default_env_file().as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn run_config_check(cli: &Cli) -> i32 {
    let path = cli.config_path();
    match config::load_app_config(&path, &cli.overrides()) {
        Ok(config) => {
            println!("Config check passed: {}", path.display());
            println!("  Listen address: {}", config.server.bind);
            println!("  Data directory: {}", config.server.data_dir.display());
            println!("  Log level: {}", config.server.log_level);
            println!(
                "  OSS bucket: {} ({})",
                config.oss.bucket, config.oss.region
            );
            println!("  OSS endpoint: {}", config.oss.endpoint);
            println!("  Media host: {}", config.media_host);
            println!("  Web origin: {}", config.web_origin);
            println!(
                "  STS: {}",
                if config.sts.is_some() {
                    "configured"
                } else {
                    "not configured (multipart uploads >100 MiB unavailable)"
                }
            );
            0
        }
        Err(error) => {
            eprintln!("Config check failed:");
            eprintln!("{error}");
            1
        }
    }
}

async fn run_root(cli: &Cli, action: &RootAction) -> i32 {
    let RootAction::Passwd {
        password_stdin,
        passwd,
    } = action;

    let source = match select_root_passwd_source(
        *password_stdin,
        passwd.as_deref(),
        std::io::stdin().is_terminal(),
    ) {
        Ok(source) => source,
        Err(message) => {
            eprintln!("{message}");
            eprintln!("Usage: home_storage root passwd [--password-stdin | --passwd <PASSWORD>]");
            return 2;
        }
    };

    let plain_password = match source {
        RootPasswdSource::Flag(value) => {
            if let Err(message) = validate_cli_password(value) {
                eprintln!("{message}");
                return 1;
            }
            value.to_owned()
        }
        RootPasswdSource::Stdin => match read_password_from_stdin() {
            Ok(password) => password,
            Err(StdinPasswordError::Io(error)) => {
                eprintln!("failed to read stdin: {error}");
                return 2;
            }
            Err(StdinPasswordError::Empty) => {
                eprintln!("password must not be empty");
                return 1;
            }
        },
        RootPasswdSource::Prompt => match prompt_new_password(
            "Enter new root password: ",
            "Confirm root password: ",
            &mut |prompt| rpassword::prompt_password(prompt),
        ) {
            Ok(password) => password,
            Err(message) => {
                eprintln!("{message}");
                return 1;
            }
        },
    };

    let base = match config::load_base_config(&cli.config_path(), &cli.overrides()) {
        Ok(base) => base,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };

    let pool = match open_database(&base.server.data_dir).await {
        Ok(pool) => pool,
        Err(error) => {
            eprintln!("Failed to open database: {error}");
            return 1;
        }
    };

    match reset_root_password(&pool, &plain_password).await {
        Ok(()) => {
            println!("Root password updated; all root sessions revoked");
            0
        }
        Err(error) => {
            eprintln!("Failed to reset root password: {error}");
            1
        }
    }
}

async fn run_backup(cli: &Cli) -> i32 {
    let config = match config::load_app_config(&cli.config_path(), &cli.overrides()) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let pool = match open_database(&config.server.data_dir).await {
        Ok(pool) => pool,
        Err(error) => {
            eprintln!("Failed to open database: {error}");
            return 1;
        }
    };
    let store = match OssStore::new(
        &config.oss.api_endpoint,
        &config.oss.bucket,
        &config.oss.region,
        &config.secrets.access_key_id,
        &config.secrets.access_key_secret,
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("Failed to build OSS client: {error}");
            return 1;
        }
    };

    match backup_database(&pool, &store, clock::now_ms(), &config.server.data_dir).await {
        Ok(key) => {
            println!("Backup uploaded: {key}");
            0
        }
        Err(error) => {
            eprintln!("Backup failed: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::password;
    use crate::domain::Role;

    async fn pool() -> SqlitePool {
        let pool = db::connect_with("sqlite::memory:", 1).await.unwrap();
        db::migrate(&pool).await.unwrap();
        pool
    }

    async fn seed_root(pool: &SqlitePool, plain_password: &str) -> store::Member {
        let hash = password::hash_password(plain_password).unwrap();
        store::create_member(pool, "root", "root", &hash, Role::Root, 0)
            .await
            .unwrap();
        store::find_member_by_username(pool, "root")
            .await
            .unwrap()
            .unwrap()
    }

    fn cli_with_path(path: PathBuf) -> Cli {
        Cli {
            config: Some(path),
            bind: None,
            data_dir: None,
            log_level: None,
            root_passwd: None,
            command: None,
        }
    }

    #[test]
    fn bare_invocation_uses_default_config_path() {
        let cli = Cli::try_parse_from(["home_storage"]).unwrap();
        assert_eq!(cli.command, None);
        assert_eq!(cli.root_passwd, None);
        assert_eq!(
            cli.config_path(),
            PathBuf::from(config::DEFAULT_CONFIG_PATH)
        );
        assert_eq!(cli.overrides(), config::Overrides::default());
    }

    #[test]
    fn parses_config_path_and_overrides() {
        let cli = Cli::try_parse_from([
            "home_storage",
            "--config",
            "/tmp/custom.toml",
            "--bind",
            "127.0.0.1:9090",
            "--data-dir",
            "/tmp/data",
            "--log-level",
            "debug",
            "config",
            "check",
        ])
        .unwrap();

        assert_eq!(cli.config_path(), PathBuf::from("/tmp/custom.toml"));
        assert_eq!(
            cli.overrides(),
            config::Overrides {
                bind: Some("127.0.0.1:9090".parse().unwrap()),
                data_dir: Some(PathBuf::from("/tmp/data")),
                log_level: Some("debug".to_owned()),
            }
        );
        assert_eq!(
            cli.command,
            Some(Command::Config {
                action: ConfigAction::Check
            })
        );
    }

    #[test]
    fn global_options_work_after_subcommand() {
        let cli =
            Cli::try_parse_from(["home_storage", "config", "check", "--config", "/tmp/x.toml"])
                .unwrap();
        assert_eq!(cli.config_path(), PathBuf::from("/tmp/x.toml"));
        assert_eq!(
            cli.command,
            Some(Command::Config {
                action: ConfigAction::Check
            })
        );
    }

    #[test]
    fn parses_config_init_root_passwd_and_backup() {
        let init = Cli::try_parse_from(["home_storage", "config", "init", "--force"]).unwrap();
        assert_eq!(
            init.command,
            Some(Command::Config {
                action: ConfigAction::Init {
                    force: true,
                    env: None
                }
            })
        );

        let init_env = Cli::try_parse_from([
            "home_storage",
            "config",
            "init",
            "--config",
            "./home-storage.toml",
            "--env",
            "./home-storage.env",
        ])
        .unwrap();
        assert_eq!(
            init_env.command,
            Some(Command::Config {
                action: ConfigAction::Init {
                    force: false,
                    env: Some(PathBuf::from("./home-storage.env"))
                }
            })
        );

        let passwd =
            Cli::try_parse_from(["home_storage", "root", "passwd", "--passwd", "newpass"]).unwrap();
        assert_eq!(
            passwd.command,
            Some(Command::Root {
                action: RootAction::Passwd {
                    password_stdin: false,
                    passwd: Some("newpass".to_owned()),
                }
            })
        );

        let stdin =
            Cli::try_parse_from(["home_storage", "root", "passwd", "--password-stdin"]).unwrap();
        assert_eq!(
            stdin.command,
            Some(Command::Root {
                action: RootAction::Passwd {
                    password_stdin: true,
                    passwd: None,
                }
            })
        );

        let backup = Cli::try_parse_from(["home_storage", "backup"]).unwrap();
        assert_eq!(backup.command, Some(Command::Backup));
    }

    #[test]
    fn root_passwd_top_level_flag_conflicts_with_subcommands() {
        let cli = Cli::try_parse_from(["home_storage", "--root-passwd", "initialpass"]).unwrap();
        assert_eq!(cli.command, None);
        assert_eq!(cli.root_passwd.as_deref(), Some("initialpass"));

        assert!(Cli::try_parse_from([
            "home_storage",
            "--root-passwd",
            "initialpass",
            "config",
            "check",
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "home_storage",
            "config",
            "check",
            "--root-passwd",
            "initialpass",
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "home_storage",
            "root",
            "passwd",
            "--password-stdin",
            "--passwd",
            "x",
        ])
        .is_err());
    }

    #[test]
    fn rejects_invalid_bind_and_unknown_args() {
        assert!(Cli::try_parse_from(["home_storage", "--bind", "not-an-addr"]).is_err());
        assert!(Cli::try_parse_from(["home_storage", "--oops"]).is_err());
        assert!(Cli::try_parse_from(["home_storage", "admin", "create"]).is_err());
    }

    #[test]
    fn config_init_writes_default_file_and_requires_force_to_overwrite() {
        let path = std::env::temp_dir()
            .join(format!("hs-cli-config-{}", std::process::id()))
            .join("config.toml");
        if let Some(parent) = path.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
        let cli = cli_with_path(path.clone());

        assert_eq!(run_config_init(&cli, false, None), 0);
        assert!(path.exists());
        assert_eq!(run_config_init(&cli, false, None), 1);
        assert_eq!(run_config_init(&cli, true, None), 0);

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            config::default_config_toml()
        );
        let error = config::load_base_config(&path, &config::Overrides::default()).unwrap_err();
        assert!(error.to_string().contains("oss.bucket"), "{error}");

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn config_init_env_creates_template_and_refuses_overwrite_without_force() {
        let dir = std::env::temp_dir().join(format!("hs-cli-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config_path = dir.join("config.toml");
        let env_path = dir.join("home-storage.env");
        let cli = cli_with_path(config_path.clone());

        assert_eq!(run_config_init(&cli, false, Some(&env_path)), 0);
        assert_eq!(
            std::fs::read_to_string(&config_path).unwrap(),
            config::default_config_toml()
        );
        let env_text = std::fs::read_to_string(&env_path).unwrap();
        assert_eq!(env_text, config::default_env_file());
        assert!(env_text.contains("# HS_ROOT_PASSWORD="), "{env_text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&env_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        std::fs::remove_file(&config_path).unwrap();
        std::fs::write(&env_path, "KEEP=1\n").unwrap();
        assert_eq!(run_config_init(&cli, false, Some(&env_path)), 1);
        assert!(!config_path.exists());
        assert_eq!(std::fs::read_to_string(&env_path).unwrap(), "KEEP=1\n");

        assert_eq!(run_config_init(&cli, true, Some(&env_path)), 0);
        assert_eq!(
            std::fs::read_to_string(&env_path).unwrap(),
            config::default_env_file()
        );
        assert_eq!(run_config_init(&cli, true, Some(&config_path)), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn initial_root_uses_argument_over_environment() {
        let pool = pool().await;
        let mut prompted = false;
        let outcome =
            ensure_root_initialized(&pool, Some("argpass"), Some("envpass"), true, &mut |_| {
                prompted = true;
                Ok("promptpass".to_owned())
            })
            .await
            .unwrap();
        assert_eq!(outcome, RootInitOutcome::Created);
        assert!(!prompted);

        let root = store::find_member_by_username(&pool, "root")
            .await
            .unwrap()
            .expect("root should exist");
        assert_eq!(root.username, "root");
        assert_eq!(root.role, Role::Root);
        assert!(password::verify_password("argpass", &root.password_hash));
        assert!(!password::verify_password("envpass", &root.password_hash));
    }

    #[tokio::test]
    async fn initial_root_uses_environment_when_no_argument() {
        let pool = pool().await;
        let outcome = ensure_root_initialized(&pool, None, Some("envpass"), true, &mut |_| {
            panic!("prompt must not be used when env password is set")
        })
        .await
        .unwrap();
        assert_eq!(outcome, RootInitOutcome::Created);
        let root = store::find_member_by_role(&pool, Role::Root)
            .await
            .unwrap()
            .unwrap();
        assert!(password::verify_password("envpass", &root.password_hash));
    }

    #[tokio::test]
    async fn initial_root_prompts_twice_on_terminal() {
        let pool = pool().await;
        let mut prompts = Vec::new();
        let outcome = ensure_root_initialized(&pool, None, None, true, &mut |prompt| {
            prompts.push(prompt.to_owned());
            Ok("promptpass".to_owned())
        })
        .await
        .unwrap();
        assert_eq!(outcome, RootInitOutcome::Created);
        assert_eq!(prompts.len(), 2);
        let root = store::find_member_by_role(&pool, Role::Root)
            .await
            .unwrap()
            .unwrap();
        assert!(password::verify_password("promptpass", &root.password_hash));
    }

    #[tokio::test]
    async fn initial_root_prompt_mismatch_or_blank_fails_without_retry() {
        let pool = pool().await;
        let mut values = ["first", "second"].into_iter();
        let error = ensure_root_initialized(&pool, None, None, true, &mut |_| {
            Ok(values.next().unwrap().to_owned())
        })
        .await
        .unwrap_err();
        assert!(error.to_string().contains("match"), "{error}");
        assert!(store::find_member_by_role(&pool, Role::Root)
            .await
            .unwrap()
            .is_none());

        let mut blank = ["   ", "   "].into_iter();
        let error = ensure_root_initialized(&pool, None, None, true, &mut |_| {
            Ok(blank.next().unwrap().to_owned())
        })
        .await
        .unwrap_err();
        assert!(error.to_string().contains("empty"), "{error}");
        assert!(store::find_member_by_role(&pool, Role::Root)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn initial_root_blank_sources_do_not_fall_back() {
        let pool = pool().await;
        let error = ensure_root_initialized(&pool, Some("   "), Some("envpass"), true, &mut |_| {
            panic!("must not prompt after blank argument")
        })
        .await
        .unwrap_err();
        assert!(error.to_string().contains("--root-passwd"), "{error}");
        assert!(store::find_member_by_role(&pool, Role::Root)
            .await
            .unwrap()
            .is_none());

        let error = ensure_root_initialized(&pool, None, Some("   "), true, &mut |_| {
            panic!("must not prompt after blank environment")
        })
        .await
        .unwrap_err();
        assert!(error.to_string().contains(ROOT_PASSWORD_ENV), "{error}");
        assert!(store::find_member_by_role(&pool, Role::Root)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn initial_root_non_tty_without_sources_fails_with_hint() {
        let pool = pool().await;
        let error = ensure_root_initialized(&pool, None, None, false, &mut |_| {
            panic!("must not prompt when stdin is not a terminal")
        })
        .await
        .unwrap_err();
        assert!(error.to_string().contains(ROOT_PASSWORD_ENV), "{error}");
    }

    #[tokio::test]
    async fn initial_root_accepts_any_non_blank_password() {
        let pool = pool().await;
        ensure_root_initialized(&pool, None, Some("x"), false, &mut |_| {
            panic!("must not prompt")
        })
        .await
        .unwrap();
        let root = store::find_member_by_role(&pool, Role::Root)
            .await
            .unwrap()
            .unwrap();
        assert!(password::verify_password("x", &root.password_hash));
    }

    #[tokio::test]
    async fn existing_root_ignores_environment_and_prompt() {
        let pool = pool().await;
        seed_root(&pool, "oldpass").await;
        let outcome = ensure_root_initialized(&pool, None, Some("newenvpass"), true, &mut |_| {
            panic!("must not prompt when root already exists")
        })
        .await
        .unwrap();
        assert_eq!(outcome, RootInitOutcome::AlreadyExists);
        let root = store::find_member_by_username(&pool, "root")
            .await
            .unwrap()
            .unwrap();
        assert!(password::verify_password("oldpass", &root.password_hash));
        assert!(!password::verify_password(
            "newenvpass",
            &root.password_hash
        ));

        let outcome = ensure_root_initialized(&pool, None, Some("   "), false, &mut |_| {
            panic!("must not prompt")
        })
        .await
        .unwrap();
        assert_eq!(outcome, RootInitOutcome::AlreadyExists);
    }

    #[tokio::test]
    async fn existing_root_rejects_explicit_argument_with_hint() {
        let pool = pool().await;
        seed_root(&pool, "oldpass").await;
        let error = ensure_root_initialized(&pool, Some("newargpass"), None, false, &mut |_| {
            panic!("must not prompt")
        })
        .await
        .unwrap_err();
        assert!(error.to_string().contains("root passwd"), "{error}");
        let root = store::find_member_by_username(&pool, "root")
            .await
            .unwrap()
            .unwrap();
        assert!(password::verify_password("oldpass", &root.password_hash));
    }

    #[tokio::test]
    async fn root_passwd_source_selection_and_usage_errors() {
        assert!(matches!(
            select_root_passwd_source(true, None, false),
            Ok(RootPasswdSource::Stdin)
        ));
        assert_eq!(
            select_root_passwd_source(false, Some("secret"), false).unwrap(),
            RootPasswdSource::Flag("secret")
        );
        assert_eq!(
            select_root_passwd_source(false, None, true).unwrap(),
            RootPasswdSource::Prompt
        );
        assert!(select_root_passwd_source(true, Some("secret"), true).is_err());
        let error = select_root_passwd_source(false, None, false).unwrap_err();
        assert!(error.contains("--password-stdin"), "{error}");
    }

    #[test]
    fn stdin_password_strips_only_trailing_newlines_and_preserves_spaces() {
        assert_eq!(password_from_stdin_line(" secret ").unwrap(), " secret ");
        assert_eq!(
            password_from_stdin_line(" secret \r\n").unwrap(),
            " secret "
        );
        assert_eq!(password_from_stdin_line("pass\n").unwrap(), "pass");
        assert_eq!(password_from_stdin_line("pass\r\n").unwrap(), "pass");
        assert_eq!(password_from_stdin_line("pass\r").unwrap(), "pass\r");
        assert!(matches!(
            password_from_stdin_line("   \r\n"),
            Err(StdinPasswordError::Empty)
        ));
        assert!(matches!(
            password_from_stdin_line(""),
            Err(StdinPasswordError::Empty)
        ));
    }

    #[tokio::test]
    async fn reset_root_password_updates_hash_clears_disability_and_revokes_sessions() {
        let pool = pool().await;
        let root = seed_root(&pool, "oldpass").await;
        let now = clock::now_ms();
        store::set_member_disabled(&pool, &root.id, true, now)
            .await
            .unwrap();
        let token_hash = token::hash_hex("root-session");
        store::create_session(&pool, &token_hash, &root.id, now, None)
            .await
            .unwrap();
        assert!(store::find_active_session(&pool, &token_hash, now)
            .await
            .unwrap()
            .is_some());

        reset_root_password(&pool, "newpass").await.unwrap();

        let updated = store::find_member_by_username(&pool, "root")
            .await
            .unwrap()
            .unwrap();
        assert!(updated.disabled_at.is_none());
        assert_eq!(updated.role, Role::Root);
        assert!(password::verify_password("newpass", &updated.password_hash));
        assert!(!password::verify_password(
            "oldpass",
            &updated.password_hash
        ));
        assert!(store::find_active_session(&pool, &token_hash, now)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn reset_root_password_rejects_blank_and_missing_root() {
        let pool = pool().await;
        let error = reset_root_password(&pool, "newpass").await.unwrap_err();
        assert!(error.to_string().contains("does not exist"), "{error}");

        seed_root(&pool, "oldpass").await;
        for blank in ["", "   "] {
            let error = reset_root_password(&pool, blank).await.unwrap_err();
            assert!(error.to_string().contains("empty"), "{error}");
        }
        let root = store::find_member_by_username(&pool, "root")
            .await
            .unwrap()
            .unwrap();
        assert!(password::verify_password("oldpass", &root.password_hash));
    }

    #[tokio::test]
    async fn run_root_passwd_uses_base_config_and_resets_password() {
        let dir = std::env::temp_dir().join(format!("hs-root-passwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.toml");
        std::fs::write(
            &config_path,
            r#"
[oss]
bucket = "media-home-storage"
endpoint = "https://b.oss-cn-chengdu.aliyuncs.com"
region = "cn-chengdu"

[media]
host = "media.example.com"

[http]
web_origin = "https://hs.example.com"
"#,
        )
        .unwrap();
        let data_dir = dir.join("data");
        let pool = open_database(&data_dir).await.unwrap();
        seed_root(&pool, "oldpass").await;
        pool.close().await;

        let cli = Cli {
            config: Some(config_path),
            bind: None,
            data_dir: Some(data_dir.clone()),
            log_level: None,
            root_passwd: None,
            command: Some(Command::Root {
                action: RootAction::Passwd {
                    password_stdin: false,
                    passwd: Some("newpass".to_owned()),
                },
            }),
        };
        let code = run_command(&cli, cli.command.as_ref().unwrap()).await;
        assert_eq!(code, 0);

        let pool = db::connect_file(&data_dir.join(DB_FILE), 1).await.unwrap();
        let root = store::find_member_by_username(&pool, "root")
            .await
            .unwrap()
            .unwrap();
        assert!(password::verify_password("newpass", &root.password_hash));
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn backup_writes_a_snapshot_into_the_store() {
        use crate::objects::memory::MemoryObjectStore;

        // 用**文件库**而不是内存库：生产就是文件的，而且 `VACUUM INTO`
        // 在内存库上不会落出可读取的文件。
        let root = std::env::temp_dir().join(format!("hs-backup-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let pool = db::connect_file(&root.join("home_storage.db"), 1)
            .await
            .expect("open file db");
        db::migrate(&pool).await.expect("run migrations");

        let store = MemoryObjectStore::new();
        let work_dir = root.join("snapshots");

        let key = backup_database(&pool, &store, 1_767_225_600_000, &work_dir)
            .await
            .expect("backup should succeed");

        assert!(key.starts_with("backups/db/db-"), "{key}");
        let meta = store.head(&key).await.unwrap().unwrap();
        assert!(meta.size > 0, "snapshot should not be empty");
        assert_eq!(
            meta.content_type.as_deref(),
            Some("application/vnd.sqlite3")
        );
        assert!(!work_dir.join("db-20261207.sqlite").exists());

        pool.close().await;
        let _ = std::fs::remove_dir_all(&root);
    }
}
