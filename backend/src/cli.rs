//! 命令行子命令。
//!
//! 目前有 `admin create` 与 `backup`：前者用于库里没有成员时**引导**创建第一个管理员，
//! 后者用 `VACUUM INTO` 生成一致性快照并上传到对象存储。
//!
//! 密码从 **stdin** 读，不从参数读：命令行参数会进 shell 历史和进程列表。

use std::io::BufRead;
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

use crate::auth::{password, token};
use crate::clock;
use crate::config;
use crate::db;
use crate::objects::oss::OssStore;
use crate::objects::ObjectStore;
use crate::store;
use crate::timefmt;

pub const DEFAULT_DATA_DIR: &str = "data";
pub const DB_FILE: &str = "home_storage.db";

pub fn data_dir() -> PathBuf {
    std::env::var("HS_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_DATA_DIR))
}

/// 打开（必要时创建）数据库并跑迁移。
pub async fn open_database() -> Result<SqlitePool, Box<dyn std::error::Error>> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir)?;
    let pool = db::connect_file(&dir.join(DB_FILE), db::DEFAULT_MAX_CONNECTIONS).await?;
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

#[derive(Debug, PartialEq, Eq)]
struct CreateArgs {
    username: String,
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

fn parse_create_args(rest: &[String]) -> Result<CreateArgs, String> {
    let mut username: Option<String> = None;
    let mut password_stdin = false;
    let mut index = 0;

    while index < rest.len() {
        match rest[index].as_str() {
            "--username" | "-u" => {
                index += 1;
                username = rest.get(index).cloned();
            }
            "--password-stdin" => password_stdin = true,
            other => return Err(format!("未知参数：{other}")),
        }
        index += 1;
    }

    let username = username.ok_or("缺少 --username")?;
    if !password_stdin {
        return Err("必须用 --password-stdin 从标准输入读密码（避免进 shell 历史）".to_owned());
    }
    Ok(CreateArgs { username })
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

async fn run_create(rest: &[String]) -> i32 {
    let CreateArgs { username } = match parse_create_args(rest) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            eprintln!("用法：home_storage admin create --username <名字> --password-stdin");
            return 2;
        }
    };

    let plain_password = match read_password_from_stdin() {
        Ok(password) => password,
        Err(message) => {
            eprintln!("{message}");
            return 2;
        }
    };

    let pool = match open_database().await {
        Ok(pool) => pool,
        Err(error) => {
            eprintln!("打开数据库失败：{error}");
            return 1;
        }
    };

    match create_admin(&pool, &username, &plain_password).await {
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

/// 命中子命令就执行并返回退出码；否则返回 `None`，由调用方继续起服务。
pub async fn maybe_run(args: &[String]) -> Option<i32> {
    match args.get(1).map(String::as_str) {
        Some("admin") => Some(match args.get(2).map(String::as_str) {
            Some("create") => run_create(&args[3..]).await,
            _ => {
                eprintln!("用法：home_storage admin create --username <名字> --password-stdin");
                2
            }
        }),
        Some("backup") => Some(run_backup().await),
        _ => None,
    }
}

async fn run_backup() -> i32 {
    let config = match config::from_env() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let pool = match open_database().await {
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

    match backup_database(&pool, &store, clock::now_ms(), &data_dir()).await {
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

    async fn pool() -> SqlitePool {
        let pool = db::connect_with("sqlite::memory:", 1).await.unwrap();
        db::migrate(&pool).await.unwrap();
        pool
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

    #[test]
    fn parses_flags() {
        let args: Vec<String> = ["--username", "mom", "--password-stdin"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            parse_create_args(&args),
            Ok(CreateArgs {
                username: "mom".to_owned()
            })
        );
    }

    #[test]
    fn requires_password_stdin() {
        let args: Vec<String> = ["--username", "mom"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(parse_create_args(&args).is_err());
    }

    #[test]
    fn rejects_unknown_flags_and_missing_username() {
        let unknown: Vec<String> = ["--username", "mom", "--password-stdin", "--oops"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(parse_create_args(&unknown).is_err());
        let missing: Vec<String> = ["--password-stdin"].iter().map(|s| s.to_string()).collect();
        assert!(parse_create_args(&missing).is_err());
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
