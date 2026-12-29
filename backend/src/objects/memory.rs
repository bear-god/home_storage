//! 内存版对象存储。给测试用，不用于生产。

use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;

use super::{ObjectMeta, ObjectStore, StoreError};

/// 用 `BTreeMap` 而不是 `HashMap`：`list` 需要按 key 升序，
/// 而 OSS 的 `ListObjectsV2` 本身也是字典序。
///
/// 内部互斥锁中毒时，公共方法都会 panic。
#[derive(Debug, Default)]
pub struct MemoryObjectStore {
    objects: Mutex<BTreeMap<String, ObjectMeta>>,
    /// 真实对象内容；仅 `write_object` 写入，`put` 只登记元数据、不带内容。
    contents: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl MemoryObjectStore {
    /// 创建一个空的内存对象存储。
    pub fn new() -> Self {
        Self::default()
    }

    /// 直接登记一个对象（模拟「客户端已经传完」）。
    ///
    /// 只写元数据、不写真实内容；同名 key 会覆盖元数据，但不清理已有的真实内容。
    ///
    /// # Panics
    ///
    /// 内部互斥锁中毒时 panic。
    pub fn put(&self, meta: ObjectMeta) {
        self.objects
            .lock()
            .expect("in-memory object store lock poisoned")
            .insert(meta.key.clone(), meta);
    }

    /// 判断 key 是否已登记。
    ///
    /// # Panics
    ///
    /// 内部互斥锁中毒时 panic。
    pub fn contains(&self, key: &str) -> bool {
        self.objects
            .lock()
            .expect("in-memory object store lock poisoned")
            .contains_key(key)
    }

    /// 已登记对象的数量。
    ///
    /// # Panics
    ///
    /// 内部互斥锁中毒时 panic。
    pub fn len(&self) -> usize {
        self.objects
            .lock()
            .expect("in-memory object store lock poisoned")
            .len()
    }

    /// 是否没有任何已登记对象。
    ///
    /// # Panics
    ///
    /// 内部互斥锁中毒时 panic。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[async_trait]
impl ObjectStore for MemoryObjectStore {
    async fn head(&self, key: &str) -> Result<Option<ObjectMeta>, StoreError> {
        Ok(self
            .objects
            .lock()
            .expect("in-memory object store lock poisoned")
            .get(key)
            .cloned())
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        // 删除不存在的对象也是成功——契约要求幂等。
        self.objects
            .lock()
            .expect("in-memory object store lock poisoned")
            .remove(key);
        self.contents
            .lock()
            .expect("in-memory object store lock poisoned")
            .remove(key);
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, StoreError> {
        Ok(self
            .objects
            .lock()
            .expect("in-memory object store lock poisoned")
            .range(prefix.to_owned()..)
            .take_while(|(key, _)| key.starts_with(prefix))
            .map(|(_, meta)| meta.clone())
            .collect())
    }

    async fn read_prefix(
        &self,
        key: &str,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        // 服务端写进来的对象有真实内容；模拟客户端上传的对象（`put`）只有元数据，
        // 这时按登记的 `content_type` 造一个合法文件头，让 magic 检查能通过。
        if let Some(bytes) = self
            .contents
            .lock()
            .expect("in-memory object store lock poisoned")
            .get(key)
        {
            let mut out = bytes.clone();
            out.truncate(max_bytes);
            return Ok(Some(out));
        }

        let Some(meta) = self.head(key).await? else {
            return Ok(None);
        };
        Ok(Some(canned_prefix(meta.content_type.as_deref(), max_bytes)))
    }

    async fn write_object(
        &self,
        key: &str,
        body: Vec<u8>,
        content_type: &str,
    ) -> Result<(), StoreError> {
        let meta = ObjectMeta {
            key: key.to_owned(),
            size: body.len() as i64,
            content_type: Some(content_type.to_owned()),
            crc64_ecma: None,
        };
        self.objects
            .lock()
            .expect("in-memory object store lock poisoned")
            .insert(key.to_owned(), meta);
        self.contents
            .lock()
            .expect("in-memory object store lock poisoned")
            .insert(key.to_owned(), body);
        Ok(())
    }
}

fn canned_prefix(content_type: Option<&str>, max_bytes: usize) -> Vec<u8> {
    let mut bytes: Vec<u8> = match content_type {
        Some("image/jpeg") => vec![0xFF, 0xD8, 0xFF, 0xE0],
        Some("image/png") => vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A],
        Some("image/gif") => b"GIF89a".to_vec(),
        Some("image/webp") => b"RIFF\x00\x00\x00\x00WEBP".to_vec(),
        Some("video/webm") => vec![0x1A, 0x45, 0xDF, 0xA3],
        _ => {
            // HEIC / MP4 / MOV 都靠 ftyp 识别
            let mut buffer = b"\x00\x00\x00\x18ftyp".to_vec();
            buffer.extend_from_slice(match content_type {
                Some("image/heic") | Some("image/heif") => b"heic",
                _ => b"isom",
            });
            buffer
        }
    };
    bytes.truncate(max_bytes);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn head_returns_none_for_missing_key() {
        let store = MemoryObjectStore::new();
        assert_eq!(store.head("nope").await.unwrap(), None);
    }

    #[tokio::test]
    async fn put_then_head() {
        let store = MemoryObjectStore::new();
        store.put(ObjectMeta::new("originals/2026/12/a.jpg", 10));
        let meta = store
            .head("originals/2026/12/a.jpg")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(meta.size, 10);
    }

    #[tokio::test]
    async fn delete_is_idempotent() {
        let store = MemoryObjectStore::new();
        store.put(ObjectMeta::new("a", 1));
        store.delete("a").await.unwrap();
        store.delete("a").await.unwrap();
        assert!(store.is_empty());
    }

    #[tokio::test]
    async fn list_filters_by_prefix_and_sorts() {
        let store = MemoryObjectStore::new();
        store.put(ObjectMeta::new("thumbs/2026/12/b/320.webp", 1));
        store.put(ObjectMeta::new("originals/2026/12/a.jpg", 2));
        store.put(ObjectMeta::new("thumbs/2026/12/a/320.webp", 3));

        let thumbs = store.list("thumbs/").await.unwrap();
        let keys: Vec<&str> = thumbs.iter().map(|m| m.key.as_str()).collect();
        assert_eq!(
            keys,
            ["thumbs/2026/12/a/320.webp", "thumbs/2026/12/b/320.webp"]
        );
    }

    #[tokio::test]
    async fn list_of_unknown_prefix_is_empty() {
        let store = MemoryObjectStore::new();
        assert!(store.list("nothing/").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn is_usable_behind_a_trait_object() {
        let store: std::sync::Arc<dyn ObjectStore> = std::sync::Arc::new(MemoryObjectStore::new());
        assert!(store.head("x").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn put_stores_real_contents() {
        let store = MemoryObjectStore::new();
        store
            .write_object(
                "backups/db/x.sqlite",
                vec![1, 2, 3, 4],
                "application/vnd.sqlite3",
            )
            .await
            .unwrap();

        let meta = store.head("backups/db/x.sqlite").await.unwrap().unwrap();
        assert_eq!(meta.size, 4);
        assert_eq!(
            meta.content_type.as_deref(),
            Some("application/vnd.sqlite3")
        );

        let prefix = store
            .read_prefix("backups/db/x.sqlite", 2)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            prefix,
            vec![1, 2],
            "must read back real content and truncate"
        );
    }
}
