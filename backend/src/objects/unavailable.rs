//! 尚未接入的对象存储。
//!
//! 真实实现要连阿里云，属于 [#26](https://github.com/bear-god/home_storage/issues/26)。
//! 在那之前，进程要能起来、健康检查要能过，但上传相关端点必须**明确失败**，
//! 而不是悄悄写到内存里让人以为能用。

use async_trait::async_trait;

use super::{ObjectMeta, ObjectStore, StoreError};

const MESSAGE: &str = "object storage not available yet (see #26)";

/// 未接入对象存储时的占位实现：所有操作都明确返回错误，绝不静默退化到内存实现。
#[derive(Debug, Default, Clone)]
pub struct UnavailableStore;

fn unavailable() -> StoreError {
    StoreError::new(MESSAGE)
}

#[async_trait]
impl ObjectStore for UnavailableStore {
    async fn head(&self, _key: &str) -> Result<Option<ObjectMeta>, StoreError> {
        Err(unavailable())
    }

    async fn delete(&self, _key: &str) -> Result<(), StoreError> {
        Err(unavailable())
    }

    async fn list(&self, _prefix: &str) -> Result<Vec<ObjectMeta>, StoreError> {
        Err(unavailable())
    }

    async fn read_prefix(
        &self,
        _key: &str,
        _max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        Err(unavailable())
    }

    async fn write_object(
        &self,
        _key: &str,
        _body: Vec<u8>,
        _content_type: &str,
    ) -> Result<(), StoreError> {
        Err(unavailable())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_operation_fails_loudly() {
        let store = UnavailableStore;
        assert!(store.head("k").await.is_err());
        assert!(store.delete("k").await.is_err());
        assert!(store.list("p/").await.is_err());
        assert!(store.read_prefix("k", 16).await.is_err());
    }
}
