//! 数据库连接与迁移。
//!
//! 三个 PRAGMA 是**连接级**的，不能写进迁移文件：
//! - `foreign_keys` 默认关闭，不设的话外键约束形同虚设；
//! - `journal_mode = WAL` 是让「写的时候还能读」成立的前提（#8）；
//! - `busy_timeout` 设为 5 秒，并发写时等锁而不是立刻报 busy。

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;

/// 默认连接池上限。家庭量级下这个数是富余的，写并发本来就只有单写者。
pub const DEFAULT_MAX_CONNECTIONS: u32 = 4;

fn with_pragmas(options: SqliteConnectOptions) -> SqliteConnectOptions {
    options
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(5))
}

async fn pool_from(
    options: SqliteConnectOptions,
    max_connections: u32,
) -> Result<SqlitePool, sqlx::Error> {
    SqlitePoolOptions::new()
        .max_connections(max_connections)
        .connect_with(options)
        .await
}

/// 打开一个连接池，并在每条连接上设好 PRAGMA。
///
/// # Errors
///
/// SQLite 打开连接或设置 PRAGMA 失败时返回 `sqlx::Error`。
pub async fn connect(url: &str) -> Result<SqlitePool, sqlx::Error> {
    connect_with(url, DEFAULT_MAX_CONNECTIONS).await
}

/// 同 [`connect`]，但可以指定连接数。
///
/// 内存库必须用 `1`：每个连接会各自打开一个**独立的**内存数据库，
/// 多连接时会看到「迁移跑过了但表不存在」这种假象。
///
/// # Errors
///
/// URL 无法解析或打开连接失败时返回 `sqlx::Error`。
pub async fn connect_with(url: &str, max_connections: u32) -> Result<SqlitePool, sqlx::Error> {
    let options = with_pragmas(SqliteConnectOptions::from_str(url)?);
    pool_from(options, max_connections).await
}

/// 按文件路径打开，文件不存在则创建。
///
/// 不用 URL 拼路径，是为了绕开 Windows 盘符与反斜杠在 `sqlite://` 里的转义问题。
///
/// # Errors
///
/// 创建/打开数据库文件或设置 PRAGMA 失败时返回 `sqlx::Error`。
pub async fn connect_file(path: &Path, max_connections: u32) -> Result<SqlitePool, sqlx::Error> {
    let options = with_pragmas(
        SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true),
    );
    pool_from(options, max_connections).await
}

/// 执行 `migrations/` 下的迁移。幂等：已应用的会被跳过。
///
/// # Errors
///
/// 迁移失败（SQL 错误、校验和不匹配或数据库不可写）时返回 `sqlx::migrate::MigrateError`。
pub async fn migrate(pool: &SqlitePool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn memory_pool() -> SqlitePool {
        // 内存库必须单连接，否则每条连接都是独立数据库。
        connect_with("sqlite::memory:", 1)
            .await
            .expect("open in-memory database")
    }

    #[tokio::test]
    async fn foreign_keys_are_enforced() {
        let pool = memory_pool().await;
        let on: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .expect("read PRAGMA");
        assert_eq!(on, 1, "foreign_keys is off and would be silently ignored");
    }

    #[tokio::test]
    async fn migrations_create_expected_objects() {
        let pool = memory_pool().await;
        migrate(&pool).await.expect("run migrations");

        let names: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type IN ('table','index')")
                .fetch_all(&pool)
                .await
                .expect("query sqlite_master");

        for expected in [
            "members",
            "files",
            "thumbs",
            "sessions",
            "files_timeline",
            "sessions_member",
        ] {
            assert!(
                names.iter().any(|n| n == expected),
                "missing {expected}; current: {names:?}"
            );
        }
    }

    #[tokio::test]
    async fn migrations_are_idempotent() {
        let pool = memory_pool().await;
        migrate(&pool).await.expect("run first migration");
        migrate(&pool)
            .await
            .expect("duplicate migration must be a no-op");
    }

    #[tokio::test]
    async fn foreign_key_violation_is_rejected() {
        let pool = memory_pool().await;
        migrate(&pool).await.expect("run migrations");

        let err = sqlx::query(
            "INSERT INTO thumbs (file_id, variant, object_key, format, status)
             VALUES ('nope', '320', 'thumbs/x/320.webp', 'webp', 'present')",
        )
        .execute(&pool)
        .await;

        assert!(err.is_err(), "foreign key was not enforced: {err:?}");
    }

    #[tokio::test]
    async fn status_check_constraint_rejects_unknown_value() {
        let pool = memory_pool().await;
        migrate(&pool).await.expect("run migrations");

        sqlx::query(
            "INSERT INTO members (id, username, password_hash, role, created_at)
             VALUES ('m1', 'mom', 'x', 'user', 1)",
        )
        .execute(&pool)
        .await
        .expect("insert member");

        let err = sqlx::query(
            "INSERT INTO files (id, object_key, original_name, content_type, size_bytes,
                                status, uploaded_by, created_at)
             VALUES ('f1', 'originals/2026/12/f1', 'a.jpg', 'image/jpeg', 10,
                     'bogus', 'm1', 1)",
        )
        .execute(&pool)
        .await;

        assert!(err.is_err(), "status CHECK was not enforced: {err:?}");
    }

    #[tokio::test]
    async fn role_check_constraint_rejects_unknown_value() {
        let pool = memory_pool().await;
        migrate(&pool).await.expect("run migrations");

        let err = sqlx::query(
            "INSERT INTO members (id, username, password_hash, role, created_at)
             VALUES ('m1', 'mom', 'x', 'owner', 1)",
        )
        .execute(&pool)
        .await;

        assert!(err.is_err(), "role CHECK was not enforced: {err:?}");
    }

    /// 文件路径打开方式必须真的落盘并可重复打开。
    #[tokio::test]
    async fn connect_file_creates_and_reopens() {
        let dir = std::env::temp_dir().join(format!("hs-db-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.db");
        let _ = std::fs::remove_file(&path);

        let pool = connect_file(&path, 1).await.expect("create database file");
        migrate(&pool).await.expect("run migrations");
        pool.close().await;
        assert!(path.exists(), "database file must exist");

        let pool = connect_file(&path, 1).await.expect("reopen database");
        migrate(&pool).await.expect("migrations must be idempotent");
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
