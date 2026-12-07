//! 数据库读写。
//!
//! 时间一律由调用方传入（`now_ms`），这个模块自己从不读时钟——
//! 于是「会话过期」「滑动续期」这类行为可以在测试里瞬间跨越。

use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};

use crate::auth::session_rules;

#[derive(Debug, Clone)]
pub struct Member {
    pub id: String,
    pub username: String,
    pub password_hash: String,
    pub is_admin: bool,
    pub disabled_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct SessionRow {
    pub id: String,
    pub member_id: String,
    pub last_seen_at: i64,
    pub expires_at: i64,
}

fn member_from_row(row: &SqliteRow) -> Member {
    Member {
        id: row.get("id"),
        username: row.get("username"),
        password_hash: row.get("password_hash"),
        is_admin: row.get::<i64, _>("is_admin") != 0,
        disabled_at: row.get("disabled_at"),
    }
}

pub async fn find_member_by_username(
    pool: &SqlitePool,
    username: &str,
) -> Result<Option<Member>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, username, password_hash, is_admin, disabled_at
           FROM members WHERE username = ?",
    )
    .bind(username)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(member_from_row))
}

pub async fn find_member_by_id(pool: &SqlitePool, id: &str) -> Result<Option<Member>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, username, password_hash, is_admin, disabled_at
           FROM members WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(member_from_row))
}

pub async fn count_members(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM members")
        .fetch_one(pool)
        .await
}

pub async fn create_member(
    pool: &SqlitePool,
    id: &str,
    username: &str,
    password_hash: &str,
    is_admin: bool,
    now_ms: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO members (id, username, password_hash, is_admin, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(username)
    .bind(password_hash)
    .bind(i64::from(is_admin))
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

/// `id` 传入的是 token 的 sha256（调用方负责），库里不存明文 token。
pub async fn create_session(
    pool: &SqlitePool,
    id_hash: &str,
    member_id: &str,
    now_ms: i64,
    user_agent: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO sessions (id, member_id, created_at, last_seen_at, expires_at, user_agent)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(id_hash)
    .bind(member_id)
    .bind(now_ms)
    .bind(now_ms)
    .bind(session_rules::next_expiry(now_ms))
    .bind(user_agent)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_active_session(
    pool: &SqlitePool,
    id_hash: &str,
    now_ms: i64,
) -> Result<Option<SessionRow>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, member_id, last_seen_at, expires_at
           FROM sessions
          WHERE id = ? AND revoked_at IS NULL AND expires_at > ?",
    )
    .bind(id_hash)
    .bind(now_ms)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|row| SessionRow {
        id: row.get("id"),
        member_id: row.get("member_id"),
        last_seen_at: row.get("last_seen_at"),
        expires_at: row.get("expires_at"),
    }))
}

/// 滑动续期：同时推进 `last_seen_at` 与 `expires_at`。
pub async fn touch_session(pool: &SqlitePool, id: &str, now_ms: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE sessions SET last_seen_at = ?, expires_at = ? WHERE id = ?")
        .bind(now_ms)
        .bind(session_rules::next_expiry(now_ms))
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn revoke_session(pool: &SqlitePool, id: &str, now_ms: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE sessions SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL")
        .bind(now_ms)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    async fn pool() -> SqlitePool {
        let pool = db::connect_with("sqlite::memory:", 1).await.unwrap();
        db::migrate(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn username_lookup_is_case_insensitive() {
        let pool = pool().await;
        create_member(&pool, "m1", "Mom", "hash", false, 0)
            .await
            .unwrap();
        assert!(find_member_by_username(&pool, "mom")
            .await
            .unwrap()
            .is_some());
        assert!(find_member_by_username(&pool, "MOM")
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn duplicate_username_is_rejected() {
        let pool = pool().await;
        create_member(&pool, "m1", "mom", "hash", false, 0)
            .await
            .unwrap();
        assert!(create_member(&pool, "m2", "MOM", "hash", false, 0)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn session_lifecycle() {
        let pool = pool().await;
        create_member(&pool, "m1", "mom", "hash", false, 0)
            .await
            .unwrap();
        create_session(&pool, "h1", "m1", 1_000, Some("ua"))
            .await
            .unwrap();

        let found = find_active_session(&pool, "h1", 2_000).await.unwrap();
        assert!(found.is_some());

        // 越过 30 天就查不到
        let expired_at = session_rules::next_expiry(1_000);
        assert!(find_active_session(&pool, "h1", expired_at)
            .await
            .unwrap()
            .is_none());

        revoke_session(&pool, "h1", 3_000).await.unwrap();
        assert!(find_active_session(&pool, "h1", 3_001)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn touch_pushes_expiry_forward() {
        let pool = pool().await;
        create_member(&pool, "m1", "mom", "hash", false, 0)
            .await
            .unwrap();
        create_session(&pool, "h1", "m1", 0, None).await.unwrap();

        let later = session_rules::SESSION_TTL_MS - 1;
        touch_session(&pool, "h1", later).await.unwrap();

        let row = find_active_session(&pool, "h1", later)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.expires_at, session_rules::next_expiry(later));
    }
}
