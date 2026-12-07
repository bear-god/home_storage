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

pub async fn member_username(pool: &SqlitePool, id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar::<_, String>("SELECT username FROM members WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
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

// ---------------------------------------------------------------------------
// 上传意图 / 文件
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct FileRow {
    pub id: String,
    pub object_key: String,
    pub original_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub status: String,
    pub uploaded_by: String,
    pub created_at: i64,
    pub deleted_at: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub taken_at: Option<i64>,
}

/// 排序键：拍摄时间优先，取不到退回上传时间（#8）。
pub fn sort_ts(file: &FileRow) -> i64 {
    file.taken_at.unwrap_or(file.created_at)
}

fn file_from_row(row: &SqliteRow) -> FileRow {
    FileRow {
        id: row.get("id"),
        object_key: row.get("object_key"),
        original_name: row.get("original_name"),
        content_type: row.get("content_type"),
        size_bytes: row.get("size_bytes"),
        status: row.get("status"),
        uploaded_by: row.get("uploaded_by"),
        created_at: row.get("created_at"),
        deleted_at: row.get("deleted_at"),
        width: row.get("width"),
        height: row.get("height"),
        duration_ms: row.get("duration_ms"),
        taken_at: row.get("taken_at"),
    }
}

const FILE_COLUMNS: &str = "f.id, f.object_key, f.original_name, f.content_type, f.size_bytes, \
                            f.status, f.uploaded_by, f.created_at, f.deleted_at, \
                            f.width, f.height, f.duration_ms, f.taken_at";

/// 新建上传意图的参数。用结构体而不是长参数列表，避免调用处把顺序写错。
pub struct NewUpload<'a> {
    pub id: &'a str,
    pub object_key: &'a str,
    pub original_name: &'a str,
    pub content_type: &'a str,
    pub size_bytes: i64,
    pub uploaded_by: &'a str,
    pub now_ms: i64,
}

pub async fn create_upload(pool: &SqlitePool, upload: NewUpload<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO files (id, object_key, original_name, content_type, size_bytes,
                            status, uploaded_by, created_at)
         VALUES (?, ?, ?, ?, ?, 'pending', ?, ?)",
    )
    .bind(upload.id)
    .bind(upload.object_key)
    .bind(upload.original_name)
    .bind(upload.content_type)
    .bind(upload.size_bytes)
    .bind(upload.uploaded_by)
    .bind(upload.now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_file(pool: &SqlitePool, id: &str) -> Result<Option<FileRow>, sqlx::Error> {
    let sql = format!("SELECT {FILE_COLUMNS} FROM files f WHERE f.id = ?");
    let row = sqlx::query(&sql).bind(id).fetch_optional(pool).await?;
    Ok(row.as_ref().map(file_from_row))
}

// ---------------------------------------------------------------------------
// 时间线 / 回收站
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct TimelineItem {
    pub file: FileRow,
    pub uploader: String,
}

#[derive(Debug, Clone)]
pub struct ThumbRow {
    pub variant: String,
    pub object_key: String,
    pub status: String,
}

/// 时间线：只扫可见行，按 `COALESCE(taken_at, created_at)` 倒序（#8）。
///
/// 游标是 `(sort_ts, id)` 行值比较——只带时间戳会在同一毫秒的多张照片上漏行。
pub async fn timeline(
    pool: &SqlitePool,
    cursor: Option<(i64, String)>,
    limit: i64,
) -> Result<Vec<TimelineItem>, sqlx::Error> {
    let mut sql = format!(
        "SELECT {FILE_COLUMNS}, m.username AS uploader
           FROM files f JOIN members m ON m.id = f.uploaded_by
          WHERE f.status = 'active' AND f.deleted_at IS NULL"
    );
    if cursor.is_some() {
        sql.push_str(" AND (COALESCE(f.taken_at, f.created_at), f.id) < (?, ?)");
    }
    sql.push_str(" ORDER BY COALESCE(f.taken_at, f.created_at) DESC, f.id DESC LIMIT ?");

    let mut query = sqlx::query(&sql);
    if let Some((sort_ts, id)) = &cursor {
        query = query.bind(*sort_ts).bind(id);
    }
    let rows = query.bind(limit).fetch_all(pool).await?;
    Ok(rows
        .iter()
        .map(|row| TimelineItem {
            file: file_from_row(row),
            uploader: row.get("uploader"),
        })
        .collect())
}

/// 回收站：同样只扫 `active` 行，但要求已经软删。
///
/// 回收站不提供游标：家庭量级下它的条目远少于时间线，按删除时间倒序取前 N 条足够。
pub async fn trash(pool: &SqlitePool, limit: i64) -> Result<Vec<TimelineItem>, sqlx::Error> {
    let sql = format!(
        "SELECT {FILE_COLUMNS}, m.username AS uploader
           FROM files f JOIN members m ON m.id = f.uploaded_by
          WHERE f.status = 'active' AND f.deleted_at IS NOT NULL
          ORDER BY f.deleted_at DESC, f.id DESC LIMIT ?"
    );
    let rows = sqlx::query(&sql).bind(limit).fetch_all(pool).await?;
    Ok(rows
        .iter()
        .map(|row| TimelineItem {
            file: file_from_row(row),
            uploader: row.get("uploader"),
        })
        .collect())
}

pub async fn soft_delete(pool: &SqlitePool, id: &str, now_ms: i64) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE files SET deleted_at = ?
          WHERE id = ? AND status = 'active' AND deleted_at IS NULL",
    )
    .bind(now_ms)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn restore_file(pool: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE files SET deleted_at = NULL WHERE id = ? AND deleted_at IS NOT NULL")
            .bind(id)
            .execute(pool)
            .await?;
    Ok(result.rows_affected() > 0)
}

/// 物理删除一行。缩略图行由外键 `ON DELETE CASCADE` 带走。
pub async fn delete_file_row(pool: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM files WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn thumbs_for(
    pool: &SqlitePool,
    file_ids: &[String],
) -> Result<std::collections::HashMap<String, Vec<ThumbRow>>, sqlx::Error> {
    let mut map: std::collections::HashMap<String, Vec<ThumbRow>> = Default::default();
    if file_ids.is_empty() {
        return Ok(map);
    }

    let placeholders = vec!["?"; file_ids.len()].join(",");
    let sql = format!(
        "SELECT file_id, variant, object_key, status
           FROM thumbs WHERE file_id IN ({placeholders})"
    );
    let mut query = sqlx::query(&sql);
    for id in file_ids {
        query = query.bind(id);
    }
    for row in query.fetch_all(pool).await? {
        let entry = map.entry(row.get::<String, _>("file_id")).or_default();
        entry.push(ThumbRow {
            variant: row.get("variant"),
            object_key: row.get("object_key"),
            status: row.get("status"),
        });
    }
    Ok(map)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    pub members: i64,
    pub files: i64,
    pub total_bytes: i64,
    pub trashed_files: i64,
    pub trashed_bytes: i64,
}

pub async fn stats(pool: &SqlitePool) -> Result<Stats, sqlx::Error> {
    let members = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM members")
        .fetch_one(pool)
        .await?;
    let (files, total_bytes) = sqlx::query_as::<_, (i64, i64)>(
        "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM files
          WHERE status = 'active' AND deleted_at IS NULL",
    )
    .fetch_one(pool)
    .await?;
    let (trashed_files, trashed_bytes) = sqlx::query_as::<_, (i64, i64)>(
        "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM files
          WHERE status = 'active' AND deleted_at IS NOT NULL",
    )
    .fetch_one(pool)
    .await?;
    Ok(Stats {
        members,
        files,
        total_bytes,
        trashed_files,
        trashed_bytes,
    })
}

// ---------------------------------------------------------------------------
// 清理任务用的查询
// ---------------------------------------------------------------------------

/// 超过时限仍未 `active` 的 intent（#11 路径 A）。
pub async fn stale_uploads(pool: &SqlitePool, cutoff_ms: i64) -> Result<Vec<FileRow>, sqlx::Error> {
    let sql = format!(
        "SELECT {FILE_COLUMNS} FROM files f
          WHERE f.status IN ('pending', 'completed') AND f.created_at < ?"
    );
    let rows = sqlx::query(&sql).bind(cutoff_ms).fetch_all(pool).await?;
    Ok(rows.iter().map(file_from_row).collect())
}

/// 软删到期、该物理删除的记录（#11 路径 F）。
pub async fn deleted_before(
    pool: &SqlitePool,
    cutoff_ms: i64,
) -> Result<Vec<FileRow>, sqlx::Error> {
    let sql = format!(
        "SELECT {FILE_COLUMNS} FROM files f
          WHERE f.deleted_at IS NOT NULL AND f.deleted_at <= ?"
    );
    let rows = sqlx::query(&sql).bind(cutoff_ms).fetch_all(pool).await?;
    Ok(rows.iter().map(file_from_row).collect())
}

/// 所有 `active` 记录，用于对账。
pub async fn active_files(pool: &SqlitePool) -> Result<Vec<FileRow>, sqlx::Error> {
    let sql = format!("SELECT {FILE_COLUMNS} FROM files f WHERE f.status = 'active'");
    let rows = sqlx::query(&sql).fetch_all(pool).await?;
    Ok(rows.iter().map(file_from_row).collect())
}

/// 展示用的元数据。全部来自客户端，不可信，只影响排版（#8）。
#[derive(Debug, Clone, Copy, Default)]
pub struct DisplayMeta {
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub taken_at: Option<i64>,
}

/// 把记录推到 `active`。**只有复核通过的调用方才能走到这里**（#8 的信任边界）。
pub async fn mark_active(
    pool: &SqlitePool,
    id: &str,
    verified_size: i64,
    meta: DisplayMeta,
    now_ms: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE files
            SET status = 'active',
                size_bytes = ?,
                width = ?, height = ?, duration_ms = ?, taken_at = ?,
                completed_at = ?, verified_at = ?, last_verify_at = ?
          WHERE id = ? AND status IN ('pending', 'completed')",
    )
    .bind(verified_size)
    .bind(meta.width)
    .bind(meta.height)
    .bind(meta.duration_ms)
    .bind(meta.taken_at)
    .bind(now_ms)
    .bind(now_ms)
    .bind(now_ms)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_aborted(pool: &SqlitePool, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE files SET status = 'aborted' WHERE id = ? AND status IN ('pending', 'completed')",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn upsert_thumb(
    pool: &SqlitePool,
    file_id: &str,
    variant: &str,
    object_key: &str,
    format: &str,
    status: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO thumbs (file_id, variant, object_key, format, status)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (file_id, variant)
         DO UPDATE SET object_key = excluded.object_key,
                       format = excluded.format,
                       status = excluded.status",
    )
    .bind(file_id)
    .bind(variant)
    .bind(object_key)
    .bind(format)
    .bind(status)
    .execute(pool)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 成员管理（#25）
// ---------------------------------------------------------------------------

pub async fn list_members(pool: &SqlitePool) -> Result<Vec<Member>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, username, password_hash, is_admin, disabled_at
           FROM members ORDER BY created_at ASC, id ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(member_from_row).collect())
}

/// 还能登录的管理员数量。用来挡住「把最后一个管理员禁用掉」。
pub async fn count_active_admins(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM members WHERE is_admin = 1 AND disabled_at IS NULL",
    )
    .fetch_one(pool)
    .await
}

pub async fn set_member_disabled(
    pool: &SqlitePool,
    id: &str,
    disabled: bool,
    now_ms: i64,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE members SET disabled_at = ? WHERE id = ?")
        .bind(if disabled { Some(now_ms) } else { None })
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn update_member_password(
    pool: &SqlitePool,
    id: &str,
    password_hash: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE members SET password_hash = ? WHERE id = ?")
        .bind(password_hash)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// 撤销某个成员的全部会话。`except` 用于「改密后保留当前这条」。
pub async fn revoke_member_sessions(
    pool: &SqlitePool,
    member_id: &str,
    except: Option<&str>,
    now_ms: i64,
) -> Result<u64, sqlx::Error> {
    let result = match except {
        Some(keep) => {
            sqlx::query(
                "UPDATE sessions SET revoked_at = ?
                  WHERE member_id = ? AND revoked_at IS NULL AND id <> ?",
            )
            .bind(now_ms)
            .bind(member_id)
            .bind(keep)
            .execute(pool)
            .await?
        }
        None => {
            sqlx::query(
                "UPDATE sessions SET revoked_at = ?
                  WHERE member_id = ? AND revoked_at IS NULL",
            )
            .bind(now_ms)
            .bind(member_id)
            .execute(pool)
            .await?
        }
    };
    Ok(result.rows_affected())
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
