//! 真实的 OSS 客户端：`reqwest` + 自写 V4 请求签名。
//!
//! **请求 URL 必须用虚拟主机风格**（`https://{bucket}.oss-cn-chengdu.aliyuncs.com/key`）：
//! 真桶对 path-style（`https://oss-cn-chengdu.aliyuncs.com/{bucket}/key`）直接返回
//! `403 SecondLevelDomainForbidden`。
//!
//! 但 canonical URI **仍要包含 bucket**（`/{bucket}/{key}`）——这一点与官方
//! Python/JS SDK 的 V4 实现一致；虚拟主机风格下 canonical URI 少写 bucket 会得到
//! `SignatureDoesNotMatch`。

use std::time::Duration;

use async_trait::async_trait;
use reqwest::{Client, Method, Response, StatusCode};

use super::list_xml;
use super::{ObjectMeta, ObjectStore, StoreError};
use crate::sign::request::{
    authorization_header, encode_query_component, encode_uri_path, Credentials, SignInput,
};

/// 通过阿里云 OSS REST API 实现 [`ObjectStore`] 的客户端。
pub struct OssStore {
    client: Client,
    bucket: String,
    /// 区域级 endpoint，例如 `https://oss-cn-chengdu.aliyuncs.com`。
    api_endpoint: String,
    region: String,
    access_key_id: String,
    access_key_secret: String,
}

impl OssStore {
    /// 创建 OSS 客户端。
    ///
    /// `api_endpoint` 为区域级 endpoint，末尾斜杠会被去掉；每次请求超时固定为 30 秒。
    ///
    /// # Errors
    ///
    /// 无法构建 HTTP 客户端（如 TLS 初始化失败）时返回 [`StoreError`]。
    pub fn new(
        api_endpoint: impl Into<String>,
        bucket: impl Into<String>,
        region: impl Into<String>,
        access_key_id: impl Into<String>,
        access_key_secret: impl Into<String>,
    ) -> Result<Self, StoreError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|error| StoreError::new(format!("failed to build HTTP client: {error}")))?;
        Ok(Self {
            client,
            bucket: bucket.into(),
            api_endpoint: api_endpoint.into().trim_end_matches('/').to_owned(),
            region: region.into(),
            access_key_id: access_key_id.into(),
            access_key_secret: access_key_secret.into(),
        })
    }

    fn canonical_uri(&self, key: &str) -> String {
        // 签名用的资源路径永远带 bucket（即使请求 URL 是虚拟主机风格）。
        format!("/{}{}", self.bucket, Self::object_path(key))
    }

    /// 请求 URL 实际使用的路径：不带 bucket，只含编码后的 key。
    fn object_path(key: &str) -> String {
        // 注意 `encode_uri_path` 只做百分号编码，**不会**补前导斜杠
        // （补斜杠的是 `sign::cdn::encode_path`，那是另一条链路）。
        let trimmed = key.trim_start_matches('/');
        if trimmed.is_empty() {
            "/".to_owned()
        } else {
            format!("/{}", encode_uri_path(trimmed))
        }
    }

    /// 把区域级 endpoint 拼成虚拟主机风格的请求 URL；
    /// host 已以 `<bucket>.` 开头时原样使用，不再重复拼接。
    fn request_url(&self, key: &str, query_string: &str) -> String {
        let (scheme, host) = self
            .api_endpoint
            .split_once("://")
            .unwrap_or(("https", self.api_endpoint.as_str()));
        let authority = if host.starts_with(&format!("{}.", self.bucket)) {
            host.to_owned()
        } else {
            format!("{}.{}", self.bucket, host)
        };
        let mut url = format!("{scheme}://{authority}{}", Self::object_path(key));
        if !query_string.is_empty() {
            url.push('?');
            url.push_str(query_string);
        }
        url
    }

    fn signed_query(query: &[(&str, &str)]) -> String {
        let mut pairs: Vec<(String, String)> = query
            .iter()
            .map(|(name, value)| (encode_query_component(name), encode_query_component(value)))
            .collect();
        pairs.sort();
        pairs
            .iter()
            .map(|(name, value)| {
                if value.is_empty() {
                    name.clone()
                } else {
                    format!("{name}={value}")
                }
            })
            .collect::<Vec<_>>()
            .join("&")
    }

    async fn send(
        &self,
        method: Method,
        key: &str,
        query: &[(&str, &str)],
        extra_headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<Response, StoreError> {
        let timestamp = crate::timefmt::iso8601_basic(crate::clock::now_ms());
        let payload = "UNSIGNED-PAYLOAD";
        let uri = self.canonical_uri(key);

        // 只有 `x-oss-*` 与 content-type/content-md5 参与签名；Range 之类的
        // 普通请求头不参与，可以在签名之后再带上。
        // 写入对象时 content-type 必须一起签，否则服务端算出来的签名会不同。
        let mut signed_headers = vec![
            ("x-oss-content-sha256", payload),
            ("x-oss-date", timestamp.as_str()),
        ];
        if let Some(content_type) = content_type {
            signed_headers.push(("content-type", content_type));
        }

        let input = SignInput {
            method: method.as_str(),
            canonical_uri: &uri,
            query,
            headers: &signed_headers,
            additional_headers: &[],
            payload,
        };
        let credentials = Credentials {
            access_key_id: &self.access_key_id,
            secret: &self.access_key_secret,
            region: &self.region,
            timestamp: &timestamp,
        };
        let authorization = authorization_header(&credentials, &input)
            .map_err(|_| StoreError::new("request signing failed"))?;

        let query_string = Self::signed_query(query);
        let url = self.request_url(key, &query_string);

        let mut request = self
            .client
            .request(method, url)
            .header("x-oss-content-sha256", payload)
            .header("x-oss-date", timestamp)
            .header("authorization", authorization);

        if let Some(content_type) = content_type {
            request = request.header("content-type", content_type);
        }
        for (name, value) in extra_headers {
            request = request.header(*name, *value);
        }
        if let Some(body) = body {
            request = request.body(body);
        }

        request
            .send()
            .await
            .map_err(|error| StoreError::new(format!("OSS request failed: {error}")))
    }

    async fn expect_success(response: Response, context: &str) -> Result<Response, StoreError> {
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let parsed = list_xml::parse_error(&body);
        let code = parsed.code.unwrap_or_else(|| status.to_string());
        let message = parsed.message.unwrap_or_default();
        Err(StoreError::new(format!(
            "{context} failed ({code}): {message}"
        )))
    }
}

fn header_string(response: &Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

#[async_trait]
impl ObjectStore for OssStore {
    async fn head(&self, key: &str) -> Result<Option<ObjectMeta>, StoreError> {
        let response = self.send(Method::HEAD, key, &[], &[], None, None).await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = Self::expect_success(response, "HEAD object").await?;

        let size = header_string(&response, "content-length")
            .and_then(|raw| raw.parse::<i64>().ok())
            .unwrap_or(0);

        Ok(Some(ObjectMeta {
            key: key.to_owned(),
            size,
            content_type: header_string(&response, "content-type"),
            crc64_ecma: header_string(&response, "x-oss-hash-crc64ecma"),
        }))
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        // OSS 对不存在的对象也返回 204，天然满足接口要求的幂等。
        let response = self.send(Method::DELETE, key, &[], &[], None, None).await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        Self::expect_success(response, "delete object").await?;
        Ok(())
    }

    async fn list(&self, prefix: &str) -> Result<Vec<ObjectMeta>, StoreError> {
        let mut collected = Vec::new();
        let mut cursor: Option<String> = None;

        loop {
            let token = cursor.clone();
            let mut query: Vec<(&str, &str)> = vec![("list-type", "2"), ("prefix", prefix)];
            if let Some(value) = token.as_deref() {
                query.push(("continuation-token", value));
            }

            let response = self.send(Method::GET, "", &query, &[], None, None).await?;
            let response = Self::expect_success(response, "list objects").await?;
            let body = response
                .text()
                .await
                .map_err(|error| StoreError::new(format!("failed to read list result: {error}")))?;

            let page = list_xml::parse_list(&body);
            collected.extend(
                page.keys
                    .into_iter()
                    .map(|item| ObjectMeta::new(item.key, item.size)),
            );

            if !page.is_truncated {
                break;
            }
            match page.next_token {
                Some(next) => cursor = Some(next),
                None => break,
            }

            // 安全阀：前缀扫错时不要把进程拖死；超过 100_000 条后提前结束，结果会不完整。
            if collected.len() > 100_000 {
                break;
            }
        }

        Ok(collected)
    }

    async fn read_prefix(
        &self,
        key: &str,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        if max_bytes == 0 {
            return Ok(Some(Vec::new()));
        }
        let range = format!("bytes=0-{}", max_bytes - 1);
        let response = self
            .send(
                Method::GET,
                key,
                &[],
                &[("range", range.as_str())],
                None,
                None,
            )
            .await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = Self::expect_success(response, "read object prefix").await?;

        let bytes = response
            .bytes()
            .await
            .map_err(|error| StoreError::new(format!("failed to read object prefix: {error}")))?;
        let mut out = bytes.to_vec();
        out.truncate(max_bytes);
        Ok(Some(out))
    }

    async fn write_object(
        &self,
        key: &str,
        body: Vec<u8>,
        content_type: &str,
    ) -> Result<(), StoreError> {
        // content-type 必须在签名里（`send` 会把它加进 signed headers），
        // 否则 OSS 侧的规范化请求与我们的不同，直接 403。
        let response = self
            .send(Method::PUT, key, &[], &[], Some(body), Some(content_type))
            .await?;
        Self::expect_success(response, "put object").await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> OssStore {
        OssStore::new(
            "https://oss-cn-chengdu.aliyuncs.com",
            "media-home-storage",
            "cn-chengdu",
            "LTAIEXAMPLE",
            "secret",
        )
        .unwrap()
    }

    #[test]
    fn canonical_uri_includes_bucket() {
        let store = store();
        assert_eq!(
            store.canonical_uri("originals/2026/12/01JB"),
            "/media-home-storage/originals/2026/12/01JB"
        );
        // 列举用空前缀时，URI 是 bucket 根。
        assert_eq!(store.canonical_uri(""), "/media-home-storage/");
    }

    #[test]
    fn request_url_is_virtual_host_style() {
        let store = store();
        assert_eq!(
            store.request_url("originals/2026/12/01JB", ""),
            "https://media-home-storage.oss-cn-chengdu.aliyuncs.com/originals/2026/12/01JB"
        );
        assert_eq!(
            store.request_url("", "list-type=2&prefix=originals%2F"),
            "https://media-home-storage.oss-cn-chengdu.aliyuncs.com/?list-type=2&prefix=originals%2F"
        );
        assert_eq!(
            store.request_url("originals/low poly.png", ""),
            "https://media-home-storage.oss-cn-chengdu.aliyuncs.com/originals/low%20poly.png"
        );
    }

    #[test]
    fn request_url_keeps_http_and_existing_bucket_host() {
        let store = OssStore::new(
            "http://media-home-storage.example.test:9000",
            "media-home-storage",
            "cn-chengdu",
            "LTAIEXAMPLE",
            "secret",
        )
        .unwrap();
        assert_eq!(
            store.request_url("a.jpg", ""),
            "http://media-home-storage.example.test:9000/a.jpg"
        );
    }

    #[test]
    fn canonical_uri_percent_encodes_special_chars() {
        let store = store();
        assert_eq!(
            store.canonical_uri("originals/low poly.png"),
            "/media-home-storage/originals/low%20poly.png"
        );
    }

    #[test]
    fn query_is_sorted_and_encoded() {
        assert_eq!(
            OssStore::signed_query(&[
                ("prefix", "originals/"),
                ("list-type", "2"),
                ("continuation-token", "a b"),
            ]),
            "continuation-token=a%20b&list-type=2&prefix=originals%2F"
        );
    }

    /// 连真桶的验证。**默认跳过**，需要 `HS_TEST_OSS=1`、真实凭据，
    /// 以及配置文件（默认 `/etc/home-storage/config.toml`，可用 `HS_TEST_CONFIG` 指定）。
    ///
    /// 刻意只做「无害」的操作：head 一个不存在的 key、delete 一个不存在的 key、
    /// 列举一个前缀。签名错会立刻拿到 403，而桶里的数据一条都不会被动到。
    #[tokio::test]
    #[ignore = "requires a real bucket and credentials: HS_TEST_OSS=1 cargo test -- --ignored"]
    async fn talks_to_a_real_bucket_without_touching_data() {
        if std::env::var("HS_TEST_OSS").unwrap_or_default() != "1" {
            return;
        }
        let config_path = std::env::var("HS_TEST_CONFIG")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::PathBuf::from(crate::config::DEFAULT_CONFIG_PATH));
        let config = crate::config::load_app_config(&config_path, &Default::default())
            .expect("requires a valid config file and OSS environment variables");
        let store = OssStore::new(
            &config.oss.api_endpoint,
            &config.oss.bucket,
            &config.oss.region,
            &config.secrets.access_key_id,
            &config.secrets.access_key_secret,
        )
        .expect("build client");

        let missing = "originals/__probe_should_not_exist__";
        assert!(
            store
                .head(missing)
                .await
                .expect("HEAD must succeed")
                .is_none(),
            "this key must not exist"
        );
        store
            .delete(missing)
            .await
            .expect("deleting a missing object must be idempotent");
        let _ = store.list("originals/").await.expect("list must succeed");
    }
}
