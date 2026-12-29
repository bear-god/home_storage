//! 命令行子命令与参数解析。
//!
//! 不带子命令时由 `main.rs` 启动服务；这里负责：
//! - `config init`：生成默认配置文件；
//! - `config check`：校验配置文件与必需环境变量（类似 `nginx -t`）；
//! - `admin create`：库里没有成员时**引导**创建第一个管理员；
//! - `backup`：用 `VACUUM INTO` 生成一致性快照并上传到对象存储。
//!
//! 密码从 **stdin** 读，不从参数读：命令行参数会进 shell 历史和进程列表。

use std::io::BufRead;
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

pub const DB_FILE: &str = "home_storage.db";

/// 顶层参数与子命令。
#[derive(Debug, Parser, PartialEq, Eq)]
#[command(name = "home_storage", version, about = "home_storage 家庭文件服务")]
pub struct Cli {
    /// 配置文件路径（默认 /etc/home-storage/config.toml）
    #[arg(short, long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// 覆盖配置文件里的 server.bind（启动服务时生效）
    #[arg(long, global = true, value_name = "ADDR")]
    pub bind: Option<SocketAddr>,

    /// 覆盖配置文件里的 server.data_dir
    #[arg(long, global = true, value_name = "DIR")]
    pub data_dir: Option<PathBuf>,

    /// 覆盖配置文件里的 server.log_level
    #[arg(long, global = true, value_name = "LEVEL")]
    pub log_level: Option<String>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
    pub fn config_path(&self) -> PathBuf {
        config::resolve_config_path(self.config.as_deref())
    }

    pub fn overrides(&self) -> config::Overrides {
        config::Overrides {
            bind: self.bind,
            data_dir: self.data_dir.clone(),
            log_level: self.log_level.clone(),
        }
    }
}

#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum Command {
    /// 管理配置文件
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// 管理成员
    Admin {
        #[command(subcommand)]
        action: AdminAction,
    },
    /// 备份数据库并上传到对象存储
    Backup,
}

#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum ConfigAction {
    /// 生成默认配置文件
    Init {
        /// 如果配置文件已存在则覆盖
        #[arg(long)]
        force: bool,
    },
    /// 校验配置文件与必需的环境变量（类似 nginx -t）
    Check,
}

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
pub async fn open_database(data_dir: &Path) -> Result<SqlitePool, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(data_dir)?;
    let pool = db::connect_file(&data_dir.join(DB_FILE), db::DEFAULT_MAX_CONNECTIONS).await?;
    db::migrate(&pool).await?;
    Ok(pool)
}

#[derive(Debug, PartialEq, Eq)]
pub enum CreateAdminOutcome {
    Created,
    /// 库里已经有成员了。**拒绝**创建，防止误建第二个管理员。
    MembersExist,
}

/// 创建第一个管理员。库里已有成员时不做任何事。
pub async fn create_admin(
    pool: &SqlitePool,
    username: &str,
    plain_password: &str,
) -> Result<CreateAdminOutcome, Box<dyn std::error::Error>> {
    let username = username.trim();
    if username.is_empty() {
        return Err("用户名不能为空".into());
    }
    if plain_password.is_empty() {
        return Err("密码不能为空".into());
    }
    if store::count_members(pool).await? > 0 {
        return Ok(CreateAdminOutcome::MembersExist);
    }

    let hash = password::hash_password(plain_password)?;
    // 成员的 id 用随机 32 字节的 base64url 形态；文件用的 ULID 在 #19 引入。
    let id = token::generate()?;
    store::create_member(pool, &id, username, &hash, true, clock::now_ms()).await?;
    Ok(CreateAdminOutcome::Created)
}

/// 把数据库快照传到对象存储，返回上传的 key。
///
/// 用 `VACUUM INTO` 而不是直接拷文件：正被写入的 SQLite 文件拷出来可能是半截状态，
/// 而 `VACUUM INTO` 产出的是**一致性快照**（#13）。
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
    sqlx::query(&format!("VACUUM INTO '{literal}'"))
        .execute(pool)
        .await?;

    let bytes = std::fs::read(&snapshot)
        .map_err(|error| format!("读取快照失败（{error}）：VACUUM INTO 可能没有写出文件"))?;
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
        .map_err(|error| format!("读取标准输入失败：{error}"))?;
    let password = line.trim_end_matches(['\r', '\n']).to_owned();
    if password.is_empty() {
        return Err("密码不能为空".to_owned());
    }
    Ok(password)
}

/// 执行非服务子命令，返回退出码。
pub async fn run_command(cli: &Cli, command: &Command) -> i32 {
    match command {
        Command::Config { action } => run_config(cli, action),
        Command::Admin { action } => run_admin(cli, action).await,
        Command::Backup => run_backup(cli).await,
    }
}

fn run_config(cli: &Cli, action: &ConfigAction) -> i32 {
    match action {
        ConfigAction::Init { force } => run_config_init(cli, *force),
        ConfigAction::Check => run_config_check(cli),
    }
}

fn run_config_init(cli: &Cli, force: bool) -> i32 {
    let path = cli.config_path();
    if path.exists() && !force {
        eprintln!("配置文件已存在：{}（如需覆盖请加 --force）", path.display());
        return 1;
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                eprintln!("创建配置目录失败（{}）：{error}", parent.display());
                return 1;
            }
        }
    }
    if let Err(error) = std::fs::write(&path, config::default_config_toml()) {
        eprintln!("写入配置文件失败（{}）：{error}", path.display());
        return 1;
    }

    println!("已生成默认配置文件：{}", path.display());
    println!("请按需编辑该文件；密钥通过环境变量提供：");
    println!("  HS_OSS_ACCESS_KEY_ID、HS_OSS_ACCESS_KEY_SECRET、HS_CDN_AUTH_KEY");
    0
}

fn run_config_check(cli: &Cli) -> i32 {
    let path = cli.config_path();
    match config::load_app_config(&path, &cli.overrides()) {
        Ok(config) => {
            println!("配置检查通过：{}", path.display());
            println!("  监听地址：{}", config.server.bind);
            println!("  数据目录：{}", config.server.data_dir.display());
            println!("  日志级别：{}", config.server.log_level);
            println!("  OSS 桶：{}（{}）", config.oss.bucket, config.oss.region);
            println!("  OSS endpoint：{}", config.oss.endpoint);
            println!("  媒体域名：{}", config.media_host);
            println!("  前端 Origin：{}", config.web_origin);
            println!(
                "  STS：{}",
                if config.sts.is_some() {
                    "已配置"
                } else {
                    "未配置（>100 MiB 分片上传不可用）"
                }
            );
            0
        }
        Err(error) => {
            eprintln!("配置检查失败：");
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
        eprintln!("必须用 --password-stdin 从标准输入读密码（避免进 shell 历史）");
        eprintln!("用法：home_storage admin create --username <名字> --password-stdin");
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
            eprintln!("打开数据库失败：{error}");
            return 1;
        }
    };

    match create_admin(&pool, username, &plain_password).await {
        Ok(CreateAdminOutcome::Created) => {
            println!("已创建管理员：{username}");
            0
        }
        Ok(CreateAdminOutcome::MembersExist) => {
            eprintln!("库里已经有成员了，拒绝再建管理员。请直接用已有成员登录。");
            1
        }
        Err(error) => {
            eprintln!("创建失败：{error}");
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
            eprintln!("打开数据库失败：{error}");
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
            eprintln!("构造 OSS 客户端失败：{error}");
            return 1;
        }
    };

    match backup_database(&pool, &store, clock::now_ms(), &config.server.data_dir).await {
        Ok(key) => {
            println!("备份已上传：{key}");
            0
        }
        Err(error) => {
            eprintln!("备份失败：{error}");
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
                action: ConfigAction::Init { force: true }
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

        assert_eq!(run_config_init(&cli, false), 0);
        assert!(path.exists());
        assert_eq!(run_config_init(&cli, false), 1);
        assert_eq!(run_config_init(&cli, true), 0);

        let base = config::load_base_config(&path, &config::Overrides::default()).unwrap();
        assert_eq!(base.server, config::ServerSettings::default());
        assert_eq!(base.oss.bucket, "media-home-storage");

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn creates_the_first_admin_and_it_can_authenticate() {
        let pool = pool().await;
        let outcome = create_admin(&pool, "mom", "secret").await.unwrap();
        assert_eq!(outcome, CreateAdminOutcome::Created);

        let member = store::find_member_by_username(&pool, "mom")
            .await
            .unwrap()
            .expect("成员应存在");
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
            "拒绝时不应写入任何成员"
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
            .expect("打开文件库");
        db::migrate(&pool).await.expect("跑迁移");

        let store = MemoryObjectStore::new();
        let work_dir = root.join("snapshots");

        let key = backup_database(&pool, &store, 1_767_225_600_000, &work_dir)
            .await
            .expect("备份应当成功");

        assert!(key.starts_with("backups/db/db-"), "{key}");
        let meta = store.head(&key).await.unwrap().unwrap();
        assert!(meta.size > 0, "快照不应为空");
        assert_eq!(
            meta.content_type.as_deref(),
            Some("application/vnd.sqlite3")
        );
        // 本地快照必须被清掉
        assert!(!work_dir.join("db-20261207.sqlite").exists());

        pool.close().await;
        let _ = std::fs::remove_dir_all(&root);
    }
}
