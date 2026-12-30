//! 数据库读写。
//!
//! 时间一律由调用方传入（`now_ms`），这个模块自己从不读时钟——
//! 于是「会话过期」「滑动续期」这类行为可以在测试里瞬间跨越。

use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};

use crate::auth::session_rules;
use crate::domain::Role;

/// 成员记录（`members` 表的一行）。带 `password_hash`，不能直接序列化返回给前端。
#[derive(Debug, Clone)]
pub struct Member {
    /// 成员 id（主键），被 `files.uploaded_by` 与 `sessions.member_id` 引用。
    pub id: String,
    /// 登录名；表定义 `COLLATE NOCASE`，唯一性大小写不敏感。
    pub username: String,
    /// 口令哈希，永不返回给客户端。
    pub password_hash: String,
    /// 成员角色；权限模型与授权都以此为准。
    pub role: Role,
    /// 禁用时间（毫秒 epoch）；`None` 表示可正常登录。
    pub disabled_at: Option<i64>,
}

/// 服务端会话记录（`sessions` 表的一行）。`id` 是 token 的 sha256，不是明文 token。
#[derive(Debug, Clone)]
pub struct SessionRow {
    /// token 的 sha256，主键。
    pub id: String,
    /// 所属成员 id。
    pub member_id: String,
    /// 最近一次使用时间（毫秒 epoch），滑动续期时推进。
    pub last_seen_at: i64,
    /// 过期时间（毫秒 epoch）；查询有效会话时要求它严格大于当前时间。
    pub expires_at: i64,
}

fn member_from_row(row: &SqliteRow) -> Member {
    Member {
        id: row.get("id"),
        username: row.get("username"),
        password_hash: row.get("password_hash"),
        role: Role::parse(&row.get::<String, _>("role"))
            .expect("members.role must be root, admin, or user"),
        disabled_at: row.get("disabled_at"),
    }
}

/// 按登录名查成员；用户名在库里以 `COLLATE NOCASE` 唯一，因此大小写不敏感。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn find_member_by_username(
    pool: &SqlitePool,
    username: &str,
) -> Result<Option<Member>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, username, password_hash, role, disabled_at
           FROM members WHERE username = ?",
    )
    .bind(username)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(member_from_row))
}

/// 按成员 id 查成员。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn find_member_by_id(pool: &SqlitePool, id: &str) -> Result<Option<Member>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, username, password_hash, role, disabled_at
           FROM members WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(member_from_row))
}

/// 按角色查成员；用于判断 `root` 是否已初始化。角色不唯一，取最早创建的一条。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn find_member_by_role(
    pool: &SqlitePool,
    role: Role,
) -> Result<Option<Member>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, username, password_hash, role, disabled_at
           FROM members WHERE role = ? ORDER BY created_at ASC, id ASC LIMIT 1",
    )
    .bind(role.as_str())
    .fetch_optional(pool)
    .await?;
    Ok(row.as_ref().map(member_from_row))
}

/// 查成员登录名，用于上传者展示。成员不存在时返回 `Ok(None)`。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn member_username(pool: &SqlitePool, id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar::<_, String>("SELECT username FROM members WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
}

/// 新建成员；用户名重复（大小写不敏感）或成员 id 冲突由数据库约束拒绝。
///
/// # Errors
///
/// 用户名已存在、主键冲突或数据库写入失败时返回 `sqlx::Error`。
pub async fn create_member(
    pool: &SqlitePool,
    id: &str,
    username: &str,
    password_hash: &str,
    role: Role,
    now_ms: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO members (id, username, password_hash, role, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(username)
    .bind(password_hash)
    .bind(role.as_str())
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

/// `id_hash` 写入数据库列 `id`，值是 token 的 sha256（调用方负责哈希），库里不存明文 token。
///
/// # Errors
///
/// 成员不存在（外键约束）、`id_hash` 冲突或数据库写入失败时返回 `sqlx::Error`。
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

/// 查仍有效的会话：必须未撤销且 `expires_at` 严格大于 `now_ms`。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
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
///
/// 不校验会话是否已撤销或过期，调用方应先用 [`find_active_session`] 确认。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
pub async fn touch_session(pool: &SqlitePool, id: &str, now_ms: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE sessions SET last_seen_at = ?, expires_at = ? WHERE id = ?")
        .bind(now_ms)
        .bind(session_rules::next_expiry(now_ms))
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 撤销单个会话。幂等：对已撤销的会话再次调用不报错，也不会覆盖原来的 `revoked_at`。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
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

/// 一条上传意图 / 文件记录（`files` 表的一行）。
///
/// 对象是否已经落桶不改变这条记录的身份；`status` 区分上传意图与文件两个阶段。
#[derive(Debug, Clone)]
pub struct FileRow {
    /// 文件 id（26 位 Crockford base32）；时间线在同一排序时间戳内按它倒序。
    pub id: String,
    /// 对象存储 key，全表唯一。
    pub object_key: String,
    /// 客户端上传时的原始文件名，仅用于展示。
    pub original_name: String,
    /// MIME 类型；`pending` 阶段已通过 [`crate::media::ALLOWED_TYPES`] 白名单校验。
    pub content_type: String,
    /// 字节数；`pending` 时是客户端申报值，[`mark_active`] 复核后覆盖为实测大小。
    pub size_bytes: i64,
    /// 状态字符串，取值见 [`crate::domain::Status`]。
    pub status: String,
    /// 上传者成员 id，对应 `members.id`。
    pub uploaded_by: String,
    /// 创建时间（毫秒 epoch）。
    pub created_at: i64,
    /// 软删除时间（毫秒 epoch）；`None` 表示未删除。
    pub deleted_at: Option<i64>,
    /// 客户端上报的宽度（像素），不可信，仅展示用。
    pub width: Option<i64>,
    /// 客户端上报的高度（像素），不可信，仅展示用。
    pub height: Option<i64>,
    /// 客户端上报的时长（毫秒），不可信，仅展示用。
    pub duration_ms: Option<i64>,
    /// 客户端上报的拍摄时间（毫秒 epoch，写入前经 [`crate::media::clamp_taken_at`] 钳制）。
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
    /// 记录 id（`files.id`）。
    pub id: &'a str,
    /// 对象存储 key，上传完成后对象写入这个 key。
    pub object_key: &'a str,
    /// 客户端上传时的原始文件名，仅展示用。
    pub original_name: &'a str,
    /// 已通过白名单校验的 MIME 类型。
    pub content_type: &'a str,
    /// 客户端申报的字节数；复核时会被实测大小覆盖。
    pub size_bytes: i64,
    /// 上传者成员 id。
    pub uploaded_by: &'a str,
    /// 创建时间（毫秒 epoch），也是过期清理计时的起点。
    pub now_ms: i64,
}

/// 写入一条 `pending` 状态的上传意图。
///
/// # Errors
///
/// `id` 或 `object_key` 冲突、`uploaded_by` 不存在（外键约束）或数据库写入失败时返回 `sqlx::Error`。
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

/// 按 id 查文件 / 上传意图记录，不区分状态。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn find_file(pool: &SqlitePool, id: &str) -> Result<Option<FileRow>, sqlx::Error> {
    let sql = format!("SELECT {FILE_COLUMNS} FROM files f WHERE f.id = ?");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(file_from_row))
}

// ---------------------------------------------------------------------------
// 时间线 / 回收站
// ---------------------------------------------------------------------------

/// 时间线 / 回收站列表项：文件记录加上传者登录名。
#[derive(Debug, Clone)]
pub struct TimelineItem {
    /// 文件 / 上传意图记录。
    pub file: FileRow,
    /// 上传者登录名，来自 `members.username` 的连接结果。
    pub uploader: String,
}

/// 一条缩略图记录（`thumbs` 表的一行）。
#[derive(Debug, Clone)]
pub struct ThumbRow {
    /// 缩略图档位：`320`、`1280` 或视频封面 `cover`。
    pub variant: String,
    /// 缩略图对象在桶里的 key。
    pub object_key: String,
    /// 生成状态：`present`、`missing` 或 `failed`。
    pub status: String,
}

/// 时间线：只扫可见行，按 `COALESCE(taken_at, created_at)` 倒序（#8）。
///
/// 游标是 `(sort_ts, id)` 行值比较——只带时间戳会在同一毫秒的多张照片上漏行。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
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

    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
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
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn trash(pool: &SqlitePool, limit: i64) -> Result<Vec<TimelineItem>, sqlx::Error> {
    let sql = format!(
        "SELECT {FILE_COLUMNS}, m.username AS uploader
           FROM files f JOIN members m ON m.id = f.uploaded_by
          WHERE f.status = 'active' AND f.deleted_at IS NOT NULL
          ORDER BY f.deleted_at DESC, f.id DESC LIMIT ?"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(limit)
        .fetch_all(pool)
        .await?;
    Ok(rows
        .iter()
        .map(|row| TimelineItem {
            file: file_from_row(row),
            uploader: row.get("uploader"),
        })
        .collect())
}

/// 软删除一个 `active` 且未删除的文件：只写 `deleted_at`，对象保留到保留期结束。
///
/// 返回 `false` 表示记录不存在、不是 `active` 或已经软删（重复删除不覆盖原时间）。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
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

/// 恢复已软删的记录：清空 `deleted_at`，对象仍在桶里，所以恢复后立即可见。
///
/// 返回 `false` 表示记录不存在或本来就没有软删。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
pub async fn restore_file(pool: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE files SET deleted_at = NULL WHERE id = ? AND deleted_at IS NOT NULL")
            .bind(id)
            .execute(pool)
            .await?;
    Ok(result.rows_affected() > 0)
}

/// 物理删除一行。缩略图行由外键 `ON DELETE CASCADE` 带走。
///
/// 只删数据库行，不删对象存储里的对象——调用方必须先删对象。
///
/// # Errors
///
/// 数据库删除失败时返回 `sqlx::Error`。
pub async fn delete_file_row(pool: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM files WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// 批量查若干文件的缩略图，按 `file_id` 分组返回；输入为空时不查库直接返回空表。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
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
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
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

/// 共享空间统计。`files` / `total_bytes` 只算可见文件（`active` 且未软删），
/// `trashed_*` 只算回收站里的（`active` 且已软删）。
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    /// 成员总数，含已禁用成员。
    pub members: i64,
    /// 可见文件数。
    pub files: i64,
    /// 可见文件总字节数。
    pub total_bytes: i64,
    /// 回收站里的文件数。
    pub trashed_files: i64,
    /// 回收站里的文件总字节数。
    pub trashed_bytes: i64,
}

/// 读取 [`Stats`]。三条查询不在同一事务里，只用于展示，不保证跨查询快照一致。
///
/// # Errors
///
/// 任一数据库查询失败时返回 `sqlx::Error`。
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
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn stale_uploads(pool: &SqlitePool, cutoff_ms: i64) -> Result<Vec<FileRow>, sqlx::Error> {
    let sql = format!(
        "SELECT {FILE_COLUMNS} FROM files f
          WHERE f.status IN ('pending', 'completed') AND f.created_at < ?"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(cutoff_ms)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(file_from_row).collect())
}

/// 软删到期、该物理删除的记录（#11 路径 F）。
///
/// 返回 `deleted_at` 不晚于 `cutoff_ms`（含等于）的记录。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn deleted_before(
    pool: &SqlitePool,
    cutoff_ms: i64,
) -> Result<Vec<FileRow>, sqlx::Error> {
    let sql = format!(
        "SELECT {FILE_COLUMNS} FROM files f
          WHERE f.deleted_at IS NOT NULL AND f.deleted_at <= ?"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(cutoff_ms)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(file_from_row).collect())
}

/// 所有 `active` 记录，用于对账。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn active_files(pool: &SqlitePool) -> Result<Vec<FileRow>, sqlx::Error> {
    let sql = format!("SELECT {FILE_COLUMNS} FROM files f WHERE f.status = 'active'");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(file_from_row).collect())
}

/// 展示用的元数据。全部来自客户端，不可信，只影响排版（#8）。
#[derive(Debug, Clone, Copy, Default)]
pub struct DisplayMeta {
    /// 客户端上报的宽度（像素）。
    pub width: Option<i64>,
    /// 客户端上报的高度（像素）。
    pub height: Option<i64>,
    /// 客户端上报的时长（毫秒）。
    pub duration_ms: Option<i64>,
    /// 钳制后的拍摄时间（毫秒 epoch）；`None` 时时间线退回 `created_at`。
    pub taken_at: Option<i64>,
}

/// 把记录推到 `active`。**只有复核通过的调用方才能走到这里**（#8 的信任边界）。
///
/// 把 `size_bytes` 更新为复核后的 `verified_size`，并写入展示元数据与复核时间；
/// 只对 `pending` / `completed` 生效，其它状态静默不更新。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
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

/// 把未完成的上传意图标为 `aborted`；只对 `pending` / `completed` 生效，其它状态静默不更新。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
pub async fn mark_aborted(pool: &SqlitePool, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE files SET status = 'aborted' WHERE id = ? AND status IN ('pending', 'completed')",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 写入或覆盖缩略图记录，以 `(file_id, variant)` 为唯一键。
///
/// # Errors
///
/// 文件不存在（外键约束）、档位/格式/状态取值非法（CHECK 约束）或数据库写入失败时返回 `sqlx::Error`。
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

/// 列出全部成员（含已禁用），按 `created_at`、`id` 升序。
///
/// 返回的 [`Member`] 带 `password_hash`，调用方必须显式挑字段再序列化。
///
/// # Errors
///
/// 数据库查询失败时返回 `sqlx::Error`。
pub async fn list_members(pool: &SqlitePool) -> Result<Vec<Member>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, username, password_hash, role, disabled_at
           FROM members ORDER BY created_at ASC, id ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(member_from_row).collect())
}

/// 启用或禁用成员：`disabled` 为真写入 `disabled_at = now_ms`，否则清空。
///
/// 返回 `false` 表示成员不存在。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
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

/// 更新成员口令哈希，返回 `false` 表示成员不存在。
///
/// 改密后撤销旧会话由调用方调用 [`revoke_member_sessions`] 完成，这里不做。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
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

/// 修改成员角色，返回 `false` 表示成员不存在。
///
/// # Errors
///
/// 角色值非法（CHECK 约束）或数据库更新失败时返回 `sqlx::Error`。
pub async fn update_member_role(
    pool: &SqlitePool,
    id: &str,
    role: Role,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("UPDATE members SET role = ? WHERE id = ?")
        .bind(role.as_str())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// 离线重置密码并同时清除禁用状态，返回 `false` 表示成员不存在。
///
/// 改密后撤销旧会话由调用方调用 [`revoke_member_sessions`] 完成，这里不做。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
pub async fn reset_member_password(
    pool: &SqlitePool,
    id: &str,
    password_hash: &str,
) -> Result<bool, sqlx::Error> {
    let result =
        sqlx::query("UPDATE members SET password_hash = ?, disabled_at = NULL WHERE id = ?")
            .bind(password_hash)
            .bind(id)
            .execute(pool)
            .await?;
    Ok(result.rows_affected() > 0)
}

/// 撤销某个成员的全部会话。`except` 用于「改密后保留当前这条」。
///
/// 返回被撤销的会话条数；已撤销的会话不会重复计数。
///
/// # Errors
///
/// 数据库更新失败时返回 `sqlx::Error`。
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
        create_member(&pool, "m1", "Mom", "hash", Role::User, 0)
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
        create_member(&pool, "m1", "mom", "hash", Role::User, 0)
            .await
            .unwrap();
        assert!(create_member(&pool, "m2", "MOM", "hash", Role::User, 0)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn session_lifecycle() {
        let pool = pool().await;
        create_member(&pool, "m1", "mom", "hash", Role::User, 0)
            .await
            .unwrap();
        create_session(&pool, "h1", "m1", 1_000, Some("ua"))
            .await
            .unwrap();

        let found = find_active_session(&pool, "h1", 2_000).await.unwrap();
        assert!(found.is_some());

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
        create_member(&pool, "m1", "mom", "hash", Role::User, 0)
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
