//! 命令行子命令与参数解析。
//!
//! 不带子命令时由 `main.rs` 启动服务；这里负责：
//! - `config init`：生成默认配置文件，可用 `--env` 同时生成环境变量模板；
//! - `config check`：校验配置文件与必需环境变量（类似 `nginx -t`）；
//! - `admin create`：库里没有成员时**引导**创建第一个管理员；
//! - `backup`：用 `VACUUM INTO` 生成一致性快照并上传到对象存储。
//!
//! 密码从 **stdin** 读，不从参数读：命令行参数会进 shell 历史和进程列表。

use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};
use sqlx::SqlitePool;

use crate::auth::{password, token};
use crate::clock;
use crate::config;
use crate::db;
use crate::objects::oss::OssStore;
use crate::objects::ObjectStore;
use crate::store;
use crate::timefmt;

/// 数据库文件名，位于配置的 `server.data_dir` 下（见 [`open_database`]）。
pub const DB_FILE: &str = "home_storage.db";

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

    /// 要执行的子命令；省略时启动服务。
    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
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
    /// 管理成员
    Admin {
        /// 要执行的成员管理动作。
        #[command(subcommand)]
        action: AdminAction,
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

/// `admin` 子命令的动作（目前只有创建第一个管理员）。
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum AdminAction {
    /// 创建第一个管理员（库里已有成员时拒绝）
    Create {
        /// 管理员用户名
        #[arg(long, short)]
        username: String,
        /// 从标准输入读取密码（避免进 shell 历史和进程列表）
        #[arg(long)]
        password_stdin: bool,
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

/// [`create_admin`] 的结果。
#[derive(Debug, PartialEq, Eq)]
pub enum CreateAdminOutcome {
    /// 创建成功：新管理员已以 `is_admin = true` 写入 `members`。
    Created,
    /// 库里已经有成员了。**拒绝**创建，防止误建第二个管理员。
    MembersExist,
}

/// 创建第一个管理员。库里已有成员时不做任何事。
///
/// `username` 会先 `trim`；空用户名或空密码直接报错。成功时新成员的 `is_admin` 为 `true`。
///
/// # Errors
///
/// `username` `trim` 后为空、`plain_password` 为空、密码哈希失败或数据库读写失败时返回错误。
pub async fn create_admin(
    pool: &SqlitePool,
    username: &str,
    plain_password: &str,
) -> Result<CreateAdminOutcome, Box<dyn std::error::Error>> {
    let username = username.trim();
    if username.is_empty() {
        return Err("username must not be empty".into());
    }
    if plain_password.is_empty() {
        return Err("password must not be empty".into());
    }
    if store::count_members(pool).await? > 0 {
        return Ok(CreateAdminOutcome::MembersExist);
    }

    let hash = password::hash_password(plain_password)?;
    // 成员的 id 用随机 32 字节的 base64url 形态；文件用时间有序的 ULID 形态（见 `ids::new_id`，#19）。
    let id = token::generate()?;
    store::create_member(pool, &id, username, &hash, true, clock::now_ms()).await?;
    Ok(CreateAdminOutcome::Created)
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

fn read_password_from_stdin() -> Result<String, String> {
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|error| format!("failed to read stdin: {error}"))?;
    let password = line.trim_end_matches(['\r', '\n']).to_owned();
    if password.is_empty() {
        return Err("password must not be empty".to_owned());
    }
    Ok(password)
}

/// 执行非服务子命令，返回退出码。
///
/// 退出码：`0` 成功，`1` 配置/数据库/上传等运行失败，`2` 参数用法错误或读取 stdin 失败。
pub async fn run_command(cli: &Cli, command: &Command) -> i32 {
    match command {
        Command::Config { action } => run_config(cli, action),
        Command::Admin { action } => run_admin(cli, action).await,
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

async fn run_admin(cli: &Cli, action: &AdminAction) -> i32 {
    let AdminAction::Create {
        username,
        password_stdin,
    } = action;
    if !password_stdin {
        eprintln!("Must pass --password-stdin to read the password from stdin (keeps it out of shell history)");
        eprintln!("Usage: home_storage admin create --username <name> --password-stdin");
        return 2;
    }

    let plain_password = match read_password_from_stdin() {
        Ok(password) => password,
        Err(message) => {
            eprintln!("{message}");
            return 2;
        }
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

    match create_admin(&pool, username, &plain_password).await {
        Ok(CreateAdminOutcome::Created) => {
            println!("Created admin: {username}");
            0
        }
        Ok(CreateAdminOutcome::MembersExist) => {
            eprintln!("Members already exist; refusing to create another admin. Log in with an existing member.");
            1
        }
        Err(error) => {
            eprintln!("Failed to create admin: {error}");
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
    use clap::Parser;

    async fn pool() -> SqlitePool {
        let pool = db::connect_with("sqlite::memory:", 1).await.unwrap();
        db::migrate(&pool).await.unwrap();
        pool
    }

    #[test]
    fn bare_invocation_uses_default_config_path() {
        let cli = Cli::try_parse_from(["home_storage"]).unwrap();
        assert_eq!(cli.command, None);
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
    fn parses_config_init_admin_create_and_backup() {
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

        let create = Cli::try_parse_from([
            "home_storage",
            "admin",
            "create",
            "--username",
            "mom",
            "--password-stdin",
        ])
        .unwrap();
        assert_eq!(
            create.command,
            Some(Command::Admin {
                action: AdminAction::Create {
                    username: "mom".to_owned(),
                    password_stdin: true,
                }
            })
        );

        let backup = Cli::try_parse_from(["home_storage", "backup"]).unwrap();
        assert_eq!(backup.command, Some(Command::Backup));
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
        let cli = Cli {
            config: Some(path.clone()),
            bind: None,
            data_dir: None,
            log_level: None,
            command: None,
        };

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
        let cli = Cli {
            config: Some(config_path.clone()),
            bind: None,
            data_dir: None,
            log_level: None,
            command: None,
        };

        assert_eq!(run_config_init(&cli, false, Some(&env_path)), 0);
        assert_eq!(
            std::fs::read_to_string(&config_path).unwrap(),
            config::default_config_toml()
        );
        assert_eq!(
            std::fs::read_to_string(&env_path).unwrap(),
            config::default_env_file()
        );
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
    async fn creates_the_first_admin_and_it_can_authenticate() {
        let pool = pool().await;
        let outcome = create_admin(&pool, "mom", "secret").await.unwrap();
        assert_eq!(outcome, CreateAdminOutcome::Created);

        let member = store::find_member_by_username(&pool, "mom")
            .await
            .unwrap()
            .expect("member should exist");
        assert!(member.is_admin);
        assert!(password::verify_password("secret", &member.password_hash));
    }

    #[tokio::test]
    async fn refuses_when_members_already_exist() {
        let pool = pool().await;
        create_admin(&pool, "mom", "secret").await.unwrap();
        let outcome = create_admin(&pool, "dad", "other").await.unwrap();
        assert_eq!(outcome, CreateAdminOutcome::MembersExist);
        assert!(
            store::find_member_by_username(&pool, "dad")
                .await
                .unwrap()
                .is_none(),
            "no member should be written on refusal"
        );
    }

    #[tokio::test]
    async fn rejects_blank_credentials() {
        let pool = pool().await;
        assert!(create_admin(&pool, "  ", "secret").await.is_err());
        assert!(create_admin(&pool, "mom", "").await.is_err());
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
