//! 命令行子命令。
//!
//! 目前只有一个：`admin create`。它存在的理由是**引导**——库里一个成员都没有时，
//! 必须有个不依赖网页的入口来创建第一个管理员。
//!
//! 密码从 **stdin** 读，不从参数读：命令行参数会进 shell 历史和进程列表。

use std::io::BufRead;
use std::path::PathBuf;

use sqlx::SqlitePool;

use crate::auth::{password, token};
use crate::clock;
use crate::db;
use crate::store;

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
    if args.get(1).map(String::as_str) != Some("admin") {
        return None;
    }
    Some(match args.get(2).map(String::as_str) {
        Some("create") => run_create(&args[3..]).await,
        _ => {
            eprintln!("用法：home_storage admin create --username <名字> --password-stdin");
            2
        }
    })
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
}
