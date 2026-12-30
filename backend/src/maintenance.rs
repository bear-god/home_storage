//! 清理任务（#11）。
//!
//! 三条路径，全部**幂等**：崩溃后重跑不会留下半截状态。
//!
//! 硬删的顺序是刻意的：**先删对象、再删行**。反过来的话，一旦在两步之间崩溃，
//! 留下的就是永远无人认领的孤儿对象——而对账只报告、不自动删，它会一直躺在桶里。

use sqlx::SqlitePool;

use crate::objects::ObjectStore;
use crate::store;

/// intent 超过这个时长仍未 `active` 就算过期待清理（#11 路径 A）。
pub const STALE_AFTER_MS: i64 = 24 * 60 * 60 * 1000;
/// 软删后对象的保留时长：到期由 [`purge_deleted`] 物理删除（#11）。
pub const RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// 单次清理的上限，避免长时间持锁。
pub const BATCH_LIMIT: usize = 500;

/// 清掉超时未完成的上传：删对象，把记录标成 `expired`（**保留行**做审计）。
///
/// 单次最多处理 [`BATCH_LIMIT`] 条；删除对象失败被忽略（对象可能从未到达或只传了一半），
/// 数据库更新失败则中止本次循环；对象删除真正失败时残留对象由对账报告。
///
/// # Errors
///
/// 查询过期记录或更新数据库失败时返回错误；对象存储的删除错误被忽略。
pub async fn expire_stale(
    pool: &SqlitePool,
    store: &dyn ObjectStore,
    now_ms: i64,
) -> Result<usize, Box<dyn std::error::Error + Send + Sync>> {
    let cutoff = now_ms - STALE_AFTER_MS;
    let stale = store::stale_uploads(pool, cutoff).await?;
    let mut handled = 0;

    for file in stale.iter().take(BATCH_LIMIT) {
        // 对象可能从没到过，也可能传了一半：删就是了。
        let _ = store.delete(&file.object_key).await;
        sqlx::query("UPDATE files SET status = 'expired' WHERE id = ? AND status IN ('pending','completed')")
            .bind(&file.id)
            .execute(pool)
            .await?;
        handled += 1;
    }

    tracing::info!(count = handled, "stale uploads expired");
    Ok(handled)
}

/// 物理删除过了保留期的软删记录：先删缩略图对象，再删主对象，最后删行。
///
/// 单次最多处理 [`BATCH_LIMIT`] 条；删除对象失败会被忽略并继续删行，残留对象由对账报告。
///
/// # Errors
///
/// 查询缩略图或删除数据库行失败时返回错误；对象存储的删除错误被忽略。
pub async fn purge_deleted(
    pool: &SqlitePool,
    store: &dyn ObjectStore,
    now_ms: i64,
) -> Result<usize, Box<dyn std::error::Error + Send + Sync>> {
    let cutoff = now_ms - RETENTION_MS;
    let expired = store::deleted_before(pool, cutoff).await?;
    let mut handled = 0;

    for file in expired.iter().take(BATCH_LIMIT) {
        let thumbs = store::thumbs_for(pool, std::slice::from_ref(&file.id)).await?;
        if let Some(entries) = thumbs.get(&file.id) {
            for thumb in entries {
                let _ = store.delete(&thumb.object_key).await;
            }
        }
        let _ = store.delete(&file.object_key).await;
        store::delete_file_row(pool, &file.id).await?;
        handled += 1;
    }

    tracing::info!(count = handled, "deleted files purged");
    Ok(handled)
}

/// 对账结果。**只报告，不自动删**（#11）。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ReconcileReport {
    /// 桶里有、数据库没记录的对象。多为「传完但从未确认」的残留。
    pub orphan_objects: Vec<String>,
    /// 数据库说 `active`、桶里却没有的对象。**这是数据丢失信号**，比孤儿严重得多。
    pub missing_objects: Vec<String>,
}

impl ReconcileReport {
    /// 仅当孤儿对象与缺失对象都为空时返回 `true`，即桶与数据库一致。
    pub fn is_clean(&self) -> bool {
        self.orphan_objects.is_empty() && self.missing_objects.is_empty()
    }
}

/// 比对 `originals/` 与 `thumbs/` 前缀下的对象和数据库记录。
///
/// 预期集合取所有 `active` 记录（含回收站里尚未物理删除的）的原始对象与缩略图对象；
/// 仍在 `pending` 等未完成状态的对象会被当成孤儿。
///
/// # Errors
///
/// 查询数据库或列举对象存储失败时返回错误。
pub async fn reconcile(
    pool: &SqlitePool,
    store: &dyn ObjectStore,
) -> Result<ReconcileReport, Box<dyn std::error::Error + Send + Sync>> {
    let files = store::active_files(pool).await?;

    let mut expected: std::collections::HashSet<String> = Default::default();
    for file in &files {
        expected.insert(file.object_key.clone());
    }
    let ids: Vec<String> = files.iter().map(|file| file.id.clone()).collect();
    let thumbs = store::thumbs_for(pool, &ids).await?;
    for entries in thumbs.values() {
        for thumb in entries {
            expected.insert(thumb.object_key.clone());
        }
    }

    let mut actual: std::collections::HashSet<String> = Default::default();
    for prefix in ["originals/", "thumbs/"] {
        for meta in store.list(prefix).await? {
            actual.insert(meta.key);
        }
    }

    let mut orphan_objects: Vec<String> = actual.difference(&expected).cloned().collect();
    let mut missing_objects: Vec<String> = expected.difference(&actual).cloned().collect();
    orphan_objects.sort();
    missing_objects.sort();

    let report = ReconcileReport {
        orphan_objects,
        missing_objects,
    };
    if report.is_clean() {
        tracing::info!("reconcile clean");
    } else {
        tracing::warn!(
            orphans = report.orphan_objects.len(),
            missing = report.missing_objects.len(),
            "reconcile found mismatches"
        );
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::objects::memory::MemoryObjectStore;
    use crate::objects::ObjectMeta;
    use sqlx::SqlitePool;

    async fn pool() -> SqlitePool {
        let pool = db::connect_with("sqlite::memory:", 1).await.unwrap();
        db::migrate(&pool).await.unwrap();
        store::create_member(&pool, "m1", "mom", "hash", crate::domain::Role::User, 0)
            .await
            .unwrap();
        pool
    }

    async fn insert_file(pool: &SqlitePool, id: &str, key: &str, status: &str, created_at: i64) {
        sqlx::query(
            "INSERT INTO files (id, object_key, original_name, content_type, size_bytes,
                                status, uploaded_by, created_at)
             VALUES (?, ?, 'a.jpg', 'image/jpeg', 10, ?, 'm1', ?)",
        )
        .bind(id)
        .bind(key)
        .bind(status)
        .bind(created_at)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn expire_stale_removes_objects_and_keeps_rows() {
        let pool = pool().await;
        let store = MemoryObjectStore::new();
        insert_file(&pool, "f1", "originals/2026/12/f1", "pending", 0).await;
        store.put(ObjectMeta::new("originals/2026/12/f1", 10));

        let now = STALE_AFTER_MS + 1_000;
        let handled = expire_stale(&pool, &store, now).await.unwrap();
        assert_eq!(handled, 1);
        assert!(
            !store.contains("originals/2026/12/f1"),
            "object must be deleted"
        );

        let row = store::find_file(&pool, "f1").await.unwrap().unwrap();
        assert_eq!(row.status, "expired", "row must be kept for audit");
    }

    #[tokio::test]
    async fn expire_stale_leaves_fresh_uploads_alone() {
        let pool = pool().await;
        let store = MemoryObjectStore::new();
        insert_file(&pool, "f1", "originals/2026/12/f1", "pending", 0).await;
        let handled = expire_stale(&pool, &store, 1_000).await.unwrap();
        assert_eq!(handled, 0);
    }

    #[tokio::test]
    async fn purge_deleted_removes_objects_before_rows() {
        let pool = pool().await;
        let store = MemoryObjectStore::new();
        insert_file(&pool, "f1", "originals/2026/12/f1", "active", 0).await;
        sqlx::query("UPDATE files SET deleted_at = 0 WHERE id = 'f1'")
            .execute(&pool)
            .await
            .unwrap();
        store.put(ObjectMeta::new("originals/2026/12/f1", 10));
        store::upsert_thumb(
            &pool,
            "f1",
            "320",
            "thumbs/2026/12/f1/320.webp",
            "webp",
            "present",
        )
        .await
        .unwrap();
        store.put(ObjectMeta::new("thumbs/2026/12/f1/320.webp", 3));

        let handled = purge_deleted(&pool, &store, RETENTION_MS + 1)
            .await
            .unwrap();
        assert_eq!(handled, 1);
        assert!(store.is_empty(), "objects and thumbnails must be deleted");
        assert!(store::find_file(&pool, "f1").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn purge_deleted_waits_for_the_retention_window() {
        let pool = pool().await;
        let store = MemoryObjectStore::new();
        insert_file(&pool, "f1", "originals/2026/12/f1", "active", 0).await;
        sqlx::query("UPDATE files SET deleted_at = 0 WHERE id = 'f1'")
            .execute(&pool)
            .await
            .unwrap();

        let handled = purge_deleted(&pool, &store, RETENTION_MS - 1)
            .await
            .unwrap();
        assert_eq!(handled, 0);
        assert!(store::find_file(&pool, "f1").await.unwrap().is_some());
    }

    #[tokio::test]
    async fn reconcile_reports_both_directions() {
        let pool = pool().await;
        let store = MemoryObjectStore::new();
        insert_file(&pool, "f1", "originals/2026/12/f1", "active", 0).await;
        store.put(ObjectMeta::new("originals/2026/12/ghost", 1));

        let report = reconcile(&pool, &store).await.unwrap();
        assert_eq!(
            report.missing_objects,
            vec!["originals/2026/12/f1".to_string()]
        );
        assert_eq!(
            report.orphan_objects,
            vec!["originals/2026/12/ghost".to_string()]
        );
        assert!(!report.is_clean());
    }

    #[tokio::test]
    async fn reconcile_is_clean_when_everything_matches() {
        let pool = pool().await;
        let store = MemoryObjectStore::new();
        insert_file(&pool, "f1", "originals/2026/12/f1", "active", 0).await;
        store.put(ObjectMeta::new("originals/2026/12/f1", 10));

        let report = reconcile(&pool, &store).await.unwrap();
        assert!(report.is_clean(), "{report:?}");
    }
}
