//! 内存版对象存储。给测试用，不用于生产。

use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;

use super::{ObjectMeta, ObjectStore, StoreError};

/// 用 `BTreeMap` 而不是 `HashMap`：`list` 需要按 key 升序，
/// 而 OSS 的 `ListObjectsV2` 本身也是字典序。
#[derive(Debug, Default)]
pub struct MemoryObjectStore {
    objects: Mutex<BTreeMap<String, ObjectMeta>>,
}

impl MemoryObjectStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 直接放入一个对象（模拟「客户端已经传完」）。
    pub fn put(&self, meta: ObjectMeta) {
        self.objects
            .lock()
            .expect("内存对象存储的锁未被毒化")
            .insert(meta.key.clone(), meta);
    }

    pub fn contains(&self, key: &str) -> bool {
        self.objects
            .lock()
            .expect("内存对象存储的锁未被毒化")
            .contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.objects.lock().expect("内存对象存储的锁未被毒化").len()
    }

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
            .expect("内存对象存储的锁未被毒化")
            .get(key)
            .cloned())
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        // 删除不存在的对象也是成功——契约要求幂等。
        self.objects
            .lock()
            .expect("内存对象存储的锁未被毒化")
            .remove(key);
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, StoreError> {
        Ok(self
            .objects
            .lock()
            .expect("内存对象存储的锁未被毒化")
            .range(prefix.to_owned()..)
            .take_while(|(key, _)| key.starts_with(prefix))
            .map(|(_, meta)| meta.clone())
            .collect())
    }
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
}
