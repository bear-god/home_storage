//! STS 临时凭证。
//!
//! 分片上传路径要由浏览器直连 OSS（#2），所以服务端得先 `AssumeRole` 拿到
//! 作用域被收紧的临时凭证。真正的 HTTP 调用在
//! [#26](https://github.com/bear-god/home_storage/issues/26) 里接；
//! 这里先定接口，让上传端点能被离线测试。

use async_trait::async_trait;

use crate::objects::StoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StsCredentials {
    pub access_key_id: String,
    pub access_key_secret: String,
    pub security_token: String,
    pub expires_at_ms: i64,
}

#[async_trait]
pub trait StsProvider: Send + Sync {
    /// 为某个对象 key 前缀申请临时凭证。
    ///
    /// `key_prefix` 必须落在会话策略允许的范围里（`originals/*` 或 `thumbs/*`），
    /// 实现方不应接受任意前缀。
    async fn assume_role(
        &self,
        key_prefix: &str,
        ttl_seconds: i64,
    ) -> Result<StsCredentials, StoreError>;
}

/// 尚未接入 STS 时使用：**明确失败**，绝不返回假凭证。
///
/// 假凭证会让上传请求在 OSS 侧以 `InvalidAccessKeyId` 失败，排查时很难定位到
/// 「服务端根本没接 STS」这件事。
#[derive(Debug, Default, Clone)]
pub struct UnavailableStsProvider;

#[async_trait]
impl StsProvider for UnavailableStsProvider {
    async fn assume_role(
        &self,
        _key_prefix: &str,
        _ttl_seconds: i64,
    ) -> Result<StsCredentials, StoreError> {
        Err(StoreError::new("STS 尚未接入（见 #26）"))
    }
}

/// 测试与本地开发用的假实现：返回结构正确、但绝不可能通过 OSS 校验的凭证。
#[derive(Debug, Default, Clone)]
pub struct FakeStsProvider;

#[async_trait]
impl StsProvider for FakeStsProvider {
    async fn assume_role(
        &self,
        key_prefix: &str,
        ttl_seconds: i64,
    ) -> Result<StsCredentials, StoreError> {
        Ok(StsCredentials {
            access_key_id: "STS.FAKE.ACCESS.KEY.ID".to_owned(),
            access_key_secret: "fake-secret".to_owned(),
            security_token: format!("fake-token-for-{key_prefix}"),
            expires_at_ms: crate::clock::now_ms() + ttl_seconds * 1_000,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fake_provider_scopes_the_token_to_the_prefix() {
        let provider = FakeStsProvider;
        let credentials = provider
            .assume_role("originals/2026/12/x", 3_600)
            .await
            .unwrap();
        assert!(
            credentials.security_token.contains("originals/2026/12/x"),
            "令牌应当带上作用域前缀以便断言：{:?}",
            credentials
        );
        assert!(credentials.expires_at_ms > crate::clock::now_ms());
    }
}
