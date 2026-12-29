//! V4 **请求签名**（Header 形式）。
//!
//! 与 [`super::v4`] 的关系：`v4` 是原语（派生密钥、待签名字符串、HMAC），
//! 这里负责把一次具体请求拼成**规范化请求**，再套上 `Authorization` 头。
//!
//! 规范化请求的形状由官方文档「在 Header 中包含 V4 签名」定义，并且文档给出了一份
//! 完整的 PutObject 示例——本模块的测试就是逐字符对齐那份示例。

use super::v4;

/// `Authorization` 头生成时的错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignError {
    /// 时间戳短于 `YYYYMMDDTHHMMSSZ` 的前 8 位。
    InvalidTimestamp,
}

impl std::fmt::Display for SignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SignError::InvalidTimestamp => f.write_str("invalid timestamp format"),
        }
    }
}

impl std::error::Error for SignError {}

/// 参与签名的一次请求。
#[derive(Debug, Clone, Copy)]
pub struct SignInput<'a> {
    /// HTTP 方法，如 `PUT`。
    pub method: &'a str,
    /// 已 URI 编码的资源路径（含 bucket），保持 `/` 不编码。
    pub canonical_uri: &'a str,
    /// 原始查询参数，未编码；内部会编码并排序。
    pub query: &'a [(&'a str, &'a str)],
    /// 参与签名的请求头，未排序；内部会转小写并按名排序。
    pub headers: &'a [(&'a str, &'a str)],
    /// `AdditionalHeaders` 里声明的可选头（已小写、已排序）。
    pub additional_headers: &'a [&'a str],
    /// 负载哈希。OSS 目前只支持 `UNSIGNED-PAYLOAD`。
    pub payload: &'a str,
}

/// 签发请求签名所用的凭证。
#[derive(Debug, Clone, Copy)]
pub struct Credentials<'a> {
    /// 阿里云 AccessKey ID，写入 `Credential`。
    pub access_key_id: &'a str,
    /// 阿里云 AccessKey Secret，用于派生签名密钥。
    pub secret: &'a str,
    /// 区域 ID，如 `cn-hangzhou`，写入 `Scope`。
    pub region: &'a str,
    /// ISO8601，如 `20250411T064124Z`。
    pub timestamp: &'a str,
}

fn unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

fn percent_encode(value: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if unreserved(byte) || (keep_slash && byte == b'/') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// URI 编码的资源路径：保留 `/`（文档明确要求）。
pub fn encode_uri_path(path: &str) -> String {
    percent_encode(path, true)
}

/// 查询参数分量：`/` 也要编码。
pub fn encode_query_component(value: &str) -> String {
    percent_encode(value, false)
}

fn canonical_query(query: &[(&str, &str)]) -> String {
    let mut pairs: Vec<(String, String)> = query
        .iter()
        .map(|(key, value)| (encode_query_component(key), encode_query_component(value)))
        .collect();
    pairs.sort();

    pairs
        .iter()
        .map(|(key, value)| {
            if value.is_empty() {
                key.clone()
            } else {
                format!("{key}={value}")
            }
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// 拼出规范化请求。
///
/// ```text
/// HTTP Verb "\n"
/// Canonical URI "\n"
/// Canonical Query String "\n"
/// Canonical Headers            (每个 header 以 "\n" 结尾)
/// Additional Headers "\n"
/// Hashed Payload
/// ```
pub fn canonical_request(input: &SignInput<'_>) -> String {
    let mut headers: Vec<(String, String)> = input
        .headers
        .iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    headers.sort_by(|a, b| a.0.cmp(&b.0));

    let mut header_block = String::new();
    for (name, value) in &headers {
        header_block.push_str(name);
        header_block.push(':');
        header_block.push_str(value);
        header_block.push('\n');
    }

    let query = canonical_query(input.query);
    let additional = input.additional_headers.join(";");

    // header_block 已经以 '\n' 结尾，格式化里的那个 '\n' 就是文档中的空行。
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        input.method, input.canonical_uri, query, header_block, additional, input.payload
    )
}

/// 生成 `Authorization` 头的值。
///
/// # Errors
///
/// `credentials.timestamp` 短于 8 位时返回 [`SignError::InvalidTimestamp`]。
pub fn authorization_header(
    credentials: &Credentials<'_>,
    input: &SignInput<'_>,
) -> Result<String, SignError> {
    let date = credentials
        .timestamp
        .get(..8)
        .ok_or(SignError::InvalidTimestamp)?;
    let scope = v4::scope(date, credentials.region);

    let string_to_sign =
        v4::string_to_sign(credentials.timestamp, &scope, &canonical_request(input));
    let signing_key = v4::signing_key(credentials.secret, date, credentials.region);
    let signature = v4::signature_hex(&signing_key, &string_to_sign);

    let mut header = format!(
        "{} Credential={}/{},Signature={}",
        v4::ALGORITHM,
        credentials.access_key_id,
        scope,
        signature
    );
    if !input.additional_headers.is_empty() {
        // 文档里的字段顺序是 Credential, AdditionalHeaders, Signature；
        // 这里重建一次以保持与官方一致。
        header = format!(
            "{} Credential={}/{},AdditionalHeaders={},Signature={}",
            v4::ALGORITHM,
            credentials.access_key_id,
            scope,
            input.additional_headers.join(";"),
            signature
        );
    }
    Ok(header)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 官方文档「在 Header 中包含 V4 签名」里 PutObject 示例的规范化请求。
    const DOC_CANONICAL_REQUEST: &str = "PUT\n\
        /examplebucket/exampleobject\n\
        \n\
        content-disposition:attachment\n\
        content-length:3\n\
        content-md5:ICy5YqxZB1uWSwcVLSNLcA==\n\
        content-type:text/plain\n\
        x-oss-content-sha256:UNSIGNED-PAYLOAD\n\
        x-oss-date:20250411T064124Z\n\
        \n\
        content-disposition;content-length\n\
        UNSIGNED-PAYLOAD";

    fn doc_input() -> SignInput<'static> {
        SignInput {
            method: "PUT",
            canonical_uri: "/examplebucket/exampleobject",
            query: &[],
            headers: &[
                ("Content-Disposition", "attachment"),
                ("Content-Length", "3"),
                ("Content-MD5", "ICy5YqxZB1uWSwcVLSNLcA=="),
                ("Content-Type", "text/plain"),
                ("x-oss-content-sha256", "UNSIGNED-PAYLOAD"),
                ("x-oss-date", "20250411T064124Z"),
            ],
            additional_headers: &["content-disposition", "content-length"],
            payload: "UNSIGNED-PAYLOAD",
        }
    }

    #[test]
    fn canonical_request_matches_the_official_example() {
        assert_eq!(canonical_request(&doc_input()), DOC_CANONICAL_REQUEST);
    }

    #[test]
    fn string_to_sign_hash_matches_the_official_example() {
        assert_eq!(
            v4::sha256_hex(canonical_request(&doc_input()).as_bytes()),
            "c46d96390bdbc2d739ac9363293ae9d710b14e48081fcb22cd8ad54b63136eca"
        );
    }

    #[test]
    fn header_order_and_case_do_not_change_the_result() {
        let shuffled = SignInput {
            headers: &[
                ("x-oss-date", "20250411T064124Z"),
                ("content-type", "text/plain"),
                ("content-md5", "ICy5YqxZB1uWSwcVLSNLcA=="),
                ("x-oss-content-sha256", "UNSIGNED-PAYLOAD"),
                ("Content-Length", "3"),
                ("content-disposition", " attachment "),
            ],
            ..doc_input()
        };
        assert_eq!(canonical_request(&shuffled), DOC_CANONICAL_REQUEST);
    }

    #[test]
    fn authorization_header_has_the_documented_shape() {
        let credentials = Credentials {
            access_key_id: "LTAIEXAMPLE",
            secret: "secret",
            region: "cn-hangzhou",
            timestamp: "20250411T064124Z",
        };
        let header = authorization_header(&credentials, &doc_input()).unwrap();
        assert!(
            header.starts_with(
                "OSS4-HMAC-SHA256 Credential=LTAIEXAMPLE/20250411/cn-hangzhou/oss/aliyun_v4_request,"
            ),
            "{header}"
        );
        let signature = header.rsplit("Signature=").next().unwrap();
        assert_eq!(signature.len(), 64);
        assert!(signature.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn authorization_header_is_deterministic_and_secret_dependent() {
        let base = Credentials {
            access_key_id: "AK",
            secret: "s1",
            region: "cn-chengdu",
            timestamp: "20261207T080000Z",
        };
        let a = authorization_header(&base, &doc_input()).unwrap();
        let b = authorization_header(&base, &doc_input()).unwrap();
        assert_eq!(a, b);

        let other = Credentials {
            secret: "s2",
            ..base
        };
        assert_ne!(a, authorization_header(&other, &doc_input()).unwrap());
    }

    #[test]
    fn additional_headers_appear_in_the_header() {
        let credentials = Credentials {
            access_key_id: "AK",
            secret: "s",
            region: "cn-chengdu",
            timestamp: "20261207T080000Z",
        };
        let header = authorization_header(&credentials, &doc_input()).unwrap();
        assert!(header.contains("AdditionalHeaders=content-disposition;content-length"));
    }

    #[test]
    fn rejects_short_timestamps() {
        let credentials = Credentials {
            access_key_id: "AK",
            secret: "s",
            region: "cn-chengdu",
            timestamp: "2026",
        };
        assert_eq!(
            authorization_header(&credentials, &doc_input()),
            Err(SignError::InvalidTimestamp)
        );
    }

    #[test]
    fn query_is_encoded_and_sorted() {
        let input = SignInput {
            method: "GET",
            canonical_uri: "/bucket/",
            query: &[("prefix", "a b"), ("max-keys", "20"), ("marker", "x&y")],
            headers: &[("x-oss-date", "20260701T000000Z")],
            additional_headers: &[],
            payload: "UNSIGNED-PAYLOAD",
        };
        let canonical = canonical_request(&input);
        assert!(
            canonical.contains("marker=x%26y&max-keys=20&prefix=a%20b"),
            "{canonical}"
        );
    }

    #[test]
    fn path_encoding_keeps_slashes() {
        assert_eq!(encode_uri_path("/bucket/a+b.png"), "/bucket/a%2Bb.png");
        assert_eq!(encode_query_component("a/b"), "a%2Fb");
    }
}
