//! 对象存储的抽象。
//!
//! 这一层的存在是为了让上传票据（#19）与读端点（#20）的测试**不触网**：
//! 生产实现连阿里云 OSS，测试实现是内存里的 `BTreeMap`。
//!
//! 接口只暴露业务真正需要的五个操作，不做通用对象存储抽象。不用 `opendal`
//! （#24）：我们本来就要为 STS `AssumeRole` 自带 HTTP 客户端，而这些操作在已有
//! V4 原语之上只需要一个请求签名器。

pub mod list_xml;
pub mod memory;
pub mod oss;
pub mod unavailable;

use async_trait::async_trait;

/// 对象的元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectMeta {
    /// 桶内完整对象 key（如 `originals/2026/12/<id>`）。
    pub key: String,
    /// 对象字节数；响应缺少 `content-length` 时实现会回退为 0。
    pub size: i64,
    /// 对象登记的内容类型（如 `image/jpeg`）；未知时为 `None`。
    pub content_type: Option<String>,
    /// OSS 自己算的 CRC64-ECMA 校验值（`x-oss-hash-crc64ecma`）。
    ///
    /// 分片上传的 ETag 不是 MD5，所以完成校验要靠它——见 #8。
    pub crc64_ecma: Option<String>,
}

impl ObjectMeta {
    /// 构造只有 key 与大小的元数据；`content_type` 与 `crc64_ecma` 初始为 `None`。
    pub fn new(key: impl Into<String>, size: i64) -> Self {
        Self {
            key: key.into(),
            size,
            content_type: None,
            crc64_ecma: None,
        }
    }
}

/// 对象存储操作失败时返回的错误，只携带可读说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    /// 面向日志与排错的失败说明。
    pub message: String,
}

impl StoreError {
    /// 用给定的可读说明构造错误。
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StoreError {}

/// 对象存储的最小接口。
#[async_trait]
pub trait ObjectStore: Send + Sync {
    /// 查询对象元数据。对象不存在时返回 `Ok(None)`，而不是错误——
    /// 「不存在」是 `complete` 要处理的一种正常情况（#2：`409 upload_not_visible`）。
    ///
    /// # Errors
    ///
    /// 存储后端请求失败（网络、签名或非 2xx 响应）时返回 [`StoreError`]；
    /// 对象不存在不算错误。
    async fn head(&self, key: &str) -> Result<Option<ObjectMeta>, StoreError>;

    /// 删除对象。**必须幂等**：删一个不存在的对象也返回 `Ok(())`。
    ///
    /// 清理任务会在崩溃后重试（#11：先删对象再删行），非幂等的删除会让重试变成错误风暴。
    ///
    /// # Errors
    ///
    /// 存储后端请求失败（网络、签名或非 2xx 响应）时返回 [`StoreError`]。
    async fn delete(&self, key: &str) -> Result<(), StoreError>;

    /// 列出某个前缀下的全部对象，按 key 升序。
    ///
    /// 调用方看到的是「已经翻完页」的结果，分页细节由实现负责。
    ///
    /// # Errors
    ///
    /// 任一页请求失败（网络、签名或非 2xx 响应）时返回 [`StoreError`]。
    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, StoreError>;

    /// 读对象开头的若干字节，最多 `max_bytes` 字节。对象不存在时返回 `Ok(None)`。
    ///
    /// 用途只有一个：magic bytes 抽检（#12）。服务端读 16 个字节不经过 ECS 的出口带宽，
    /// 也不会把文件内容泄给客户端。
    ///
    /// # Errors
    ///
    /// 存储后端请求失败（网络、签名或非 2xx 响应）时返回 [`StoreError`]。
    async fn read_prefix(&self, key: &str, max_bytes: usize)
        -> Result<Option<Vec<u8>>, StoreError>;

    /// 写入一个由**服务端自己生成**的小对象。
    ///
    /// 目前唯一的用途是数据库备份（#23）。用户文件的上传不走这里——那是浏览器直传（#2），
    /// 服务端连字节都不该看。
    ///
    /// # Errors
    ///
    /// 存储后端请求失败（网络、签名或非 2xx 响应）时返回 [`StoreError`]。
    async fn write_object(
        &self,
        key: &str,
        body: Vec<u8>,
        content_type: &str,
    ) -> Result<(), StoreError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_displays_its_message() {
        let error = StoreError::new("object storage unavailable");
        assert_eq!(error.to_string(), "object storage unavailable");
    }

    #[test]
    fn meta_defaults_are_empty() {
        let meta = ObjectMeta::new("k", 3);
        assert_eq!(meta.content_type, None);
        assert_eq!(meta.crc64_ecma, None);
    }
}
