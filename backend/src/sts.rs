//! STS 临时凭证。
//!
//! 分片上传路径要由浏览器直连 OSS（#2），所以服务端得先 `AssumeRole` 拿到
//! 作用域被收紧的临时凭证。真正的 HTTP 调用在
//! [#26](https://github.com/bear-god/home_storage/issues/26) 里接；
//! 这里先定接口，让上传端点能被离线测试。

use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha1::Sha1;

use crate::objects::StoreError;

/// 一次 `AssumeRole` 得到的临时访问凭证。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StsCredentials {
    /// 临时 AccessKeyId。
    pub access_key_id: String,
    /// 临时 AccessKeySecret，仅对本次会话有效。
    pub access_key_secret: String,
    /// 会话安全令牌，与临时 AccessKey 配对使用。
    pub security_token: String,
    /// 过期时间，Unix 毫秒时间戳。
    pub expires_at_ms: i64,
}

/// 为浏览器直传 OSS 申请临时凭证的抽象；测试与本地开发可用假实现。
#[async_trait]
pub trait StsProvider: Send + Sync {
    /// 为某个对象 key 申请临时凭证。
    ///
    /// `key_prefix` 由调用方传入单个对象的完整 key（如 `originals/2026/12/<id>`），
    /// 应落在 `originals/*` 或 `thumbs/*` 范围内；实现不得把它放宽成任意前缀授权。
    /// `ttl_seconds` 为期望有效期（秒）。
    ///
    /// # Errors
    ///
    /// 网络失败、签名失败或 STS 返回错误时返回 [`StoreError`]。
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
        Err(StoreError::new("STS not available yet (see #26)"))
    }
}

/// 真实实现：调用阿里云 STS 的 `AssumeRole`。
///
/// STS 是 **RPC 风格**接口，签名方式与 OSS 的 REST V4 完全不同（不能用
/// `sign::v4`）：先把参数按名排序、RFC3986 编码拼成规范化查询串，再对
/// `"POST&<pct(/)>&<pct(canonical)>"` 做 HMAC-SHA1，最后 Base64。
///
/// **未在真实环境验证过**：需要真凭据。首次连通时若拿到
/// `SignatureDoesNotMatch`，先核对 `rpc_encode` 是否把 `*` 之类也编码了。
pub struct AliyunStsProvider {
    client: reqwest::Client,
    endpoint: String,
    bucket: String,
    role_arn: String,
    access_key_id: String,
    access_key_secret: String,
    session_name: String,
}

fn rpc_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            b' ' => out.push_str("%20"),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(message);
    mac.finalize().into_bytes().to_vec()
}

/// 把会话策略收敛到单个对象 key（#2：会话策略与角色策略取交集）。
fn session_policy(bucket: &str, key: &str) -> String {
    format!(
        concat!(
            r#"{{"Version":"1","Statement":[{{"Effect":"Allow","Action":["#,
            r#""oss:PutObject","oss:AbortMultipartUpload","oss:ListParts"],"#,
            r#""Resource":["acs:oss:*:*:{bucket}/{key}"]}}]}}"#
        ),
        bucket = bucket,
        key = key
    )
}

impl AliyunStsProvider {
    /// 创建阿里云 STS 客户端；每次请求超时固定为 15 秒。
    ///
    /// # Errors
    ///
    /// 无法构建 HTTP 客户端（如 TLS 初始化失败）时返回 [`StoreError`]。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        endpoint: impl Into<String>,
        bucket: impl Into<String>,
        role_arn: impl Into<String>,
        access_key_id: impl Into<String>,
        access_key_secret: impl Into<String>,
        session_name: impl Into<String>,
    ) -> Result<Self, StoreError> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|error| StoreError::new(format!("failed to build STS client: {error}")))?;
        Ok(Self {
            client,
            endpoint: endpoint.into(),
            bucket: bucket.into(),
            role_arn: role_arn.into(),
            access_key_id: access_key_id.into(),
            access_key_secret: access_key_secret.into(),
            session_name: session_name.into(),
        })
    }
}

#[async_trait]
impl StsProvider for AliyunStsProvider {
    async fn assume_role(
        &self,
        key_prefix: &str,
        ttl_seconds: i64,
    ) -> Result<StsCredentials, StoreError> {
        let now = crate::clock::now_ms();
        let (year, month, day, hour, minute, second, _) = crate::timefmt::split(now);
        let timestamp = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z");

        let mut nonce_bytes = [0u8; 16];
        getrandom::getrandom(&mut nonce_bytes)
            .map_err(|_| StoreError::new("failed to generate random string"))?;
        let nonce = crate::sign::v4::to_hex(&nonce_bytes);

        let policy = session_policy(&self.bucket, key_prefix);

        let params: Vec<(&str, String)> = vec![
            ("Action", "AssumeRole".to_owned()),
            ("Version", "2015-04-01".to_owned()),
            ("Format", "JSON".to_owned()),
            ("AccessKeyId", self.access_key_id.clone()),
            ("SignatureMethod", "HMAC-SHA1".to_owned()),
            ("SignatureVersion", "1.0".to_owned()),
            ("SignatureNonce", nonce),
            ("Timestamp", timestamp),
            ("RoleArn", self.role_arn.clone()),
            ("RoleSessionName", self.session_name.clone()),
            ("DurationSeconds", ttl_seconds.to_string()),
            ("Policy", policy),
        ];

        let mut encoded: Vec<(String, String)> = params
            .iter()
            .map(|(name, value)| (rpc_encode(name), rpc_encode(value)))
            .collect();
        encoded.sort();
        let canonical = encoded
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("&");

        let string_to_sign = format!("POST&{}&{}", rpc_encode("/"), rpc_encode(&canonical));
        let signing_key = format!("{}&", self.access_key_secret);
        let signature =
            STANDARD.encode(hmac_sha1(signing_key.as_bytes(), string_to_sign.as_bytes()));

        let mut form: Vec<(String, String)> = encoded;
        form.push(("Signature".to_owned(), rpc_encode(&signature)));

        // 自己拼 body，不用 `.form()`：这些值已经百分号编码过了，
        // 交给 serde_urlencoded 会再编码一次，签名立刻对不上。
        let body = form
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("&");

        let response = self
            .client
            .post(&self.endpoint)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|error| StoreError::new(format!("STS request failed: {error}")))?;

        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| StoreError::new(format!("failed to read STS response: {error}")))?;

        if !status.is_success() {
            return Err(StoreError::new(format!(
                "AssumeRole failed ({status}): {body}"
            )));
        }

        let payload: serde_json::Value = serde_json::from_str(&body)
            .map_err(|error| StoreError::new(format!("failed to parse STS response: {error}")))?;
        let credentials = &payload["Credentials"];
        let pick = |field: &str| {
            credentials[field]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| {
                    StoreError::new(format!("STS response is missing Credentials.{field}"))
                })
        };

        Ok(StsCredentials {
            access_key_id: pick("AccessKeyId")?,
            access_key_secret: pick("AccessKeySecret")?,
            security_token: pick("SecurityToken")?,
            // 用本地时间 + 请求的时长，不去解析服务端返回的 Expiration：
            // 差几秒不影响使用，而解析又是一种没验过的格式。
            expires_at_ms: now + ttl_seconds * 1_000,
        })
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
            "token must carry the scope prefix for assertions: {:?}",
            credentials
        );
        assert!(credentials.expires_at_ms > crate::clock::now_ms());
    }
}
