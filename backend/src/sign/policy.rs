//! PostObject 的 V4 policy 与表单字段（票据 #2：浏览器直传 OSS，后端只签票据）。
//!
//! policy 是这一段里唯一由我们**逐字节生成**的 JSON：它直接进 base64、再进 HMAC，
//! 任何多余的空白都会让签名和 OSS 侧的重算对不上。所以这里手写字符串，
//! 并拒收任何含引号、反斜杠或控制字符的值。

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

use super::v4;

/// `policy` 与表单生成过程中的错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyError {
    /// 值里含有会破坏 JSON 的字符。
    UnsafeValue {
        /// 含不安全字符的字段名，用于定位是哪个参数。
        field: &'static str,
    },
    /// 申报的大小必须为正。
    InvalidLength {
        /// 调用方传入的 `content_length` 原值。
        declared: i64,
    },
    /// 时间戳短于 `YYYYMMDDTHHMMSSZ` 的前 8 位。
    InvalidTimestamp,
}

impl std::fmt::Display for PolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PolicyError::UnsafeValue { field } => {
                write!(f, "field {field} contains unsafe characters")
            }
            PolicyError::InvalidLength { declared } => {
                write!(f, "declared size must be positive, got {declared}")
            }
            PolicyError::InvalidTimestamp => f.write_str("invalid timestamp format"),
        }
    }
}

impl std::error::Error for PolicyError {}

/// 生成 PostObject policy 所需的参数。
#[derive(Debug, Clone, Copy)]
pub struct PolicyParams<'a> {
    /// OSS bucket 名。
    pub bucket: &'a str,
    /// 阿里云 AccessKey ID，写入 `x-oss-credential`。
    pub access_key_id: &'a str,
    /// 区域 ID，如 `cn-chengdu`。
    pub region: &'a str,
    /// ISO8601，如 `20261207T080000Z`。前 8 位即签名用的 date。
    pub timestamp: &'a str,
    /// ISO8601 GMT，如 `2026-12-07T16:00:00.000Z`。
    pub expiration: &'a str,
    /// STS 临时凭证；为 `Some` 时写进 policy 与表单。
    pub security_token: Option<&'a str>,
    /// 对象 key，policy 用它钉死表单的 `key`。
    pub object_key: &'a str,
    /// 上传的 MIME 类型，policy 用 `Content-Type` 条件钉死。
    pub content_type: &'a str,
    /// 申报的字节数。policy 用它把上传大小钉死成 `[n, n]`（票据 #2）。
    pub content_length: i64,
}

/// 已签名的 PostObject 表单。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostForm {
    /// POST 的目标地址，即 bucket 的对外域名。
    pub url: String,
    /// 表单字段。**调用方必须把 `file` 放在最后一个字段**——OSS 要求如此。
    pub fields: Vec<(String, String)>,
    /// base64 后的 policy，便于日志与排错时对照。
    pub policy_base64: String,
}

fn reject_unsafe(field: &'static str, value: &str) -> Result<(), PolicyError> {
    if value
        .bytes()
        .any(|b| b == b'"' || b == b'\\' || b < 0x20 || b == 0x7f)
    {
        return Err(PolicyError::UnsafeValue { field });
    }
    Ok(())
}

fn date_of(timestamp: &str) -> Result<&str, PolicyError> {
    timestamp.get(..8).ok_or(PolicyError::InvalidTimestamp)
}

/// 生成 policy JSON。字段顺序与分隔符固定：policy 会逐字节进入 base64 与 HMAC，
/// 任何改动都会改变签名内容。
///
/// # Errors
///
/// 任一字段含引号、反斜杠或控制字符时返回 [`PolicyError::UnsafeValue`]；
/// `content_length <= 0` 返回 [`PolicyError::InvalidLength`]；
/// `timestamp` 不足 8 位返回 [`PolicyError::InvalidTimestamp`]。
pub fn build_policy(params: &PolicyParams<'_>) -> Result<String, PolicyError> {
    reject_unsafe("bucket", params.bucket)?;
    reject_unsafe("access_key_id", params.access_key_id)?;
    reject_unsafe("region", params.region)?;
    reject_unsafe("expiration", params.expiration)?;
    reject_unsafe("object_key", params.object_key)?;
    reject_unsafe("content_type", params.content_type)?;
    reject_unsafe("timestamp", params.timestamp)?;
    if let Some(token) = params.security_token {
        reject_unsafe("security_token", token)?;
    }
    if params.content_length <= 0 {
        return Err(PolicyError::InvalidLength {
            declared: params.content_length,
        });
    }

    let date = date_of(params.timestamp)?;
    let scope = v4::scope(date, params.region);
    let length = params.content_length;

    let mut json = String::new();
    json.push_str("{\"expiration\":\"");
    json.push_str(params.expiration);
    json.push_str("\",\"conditions\":[");
    json.push_str(&format!("{{\"bucket\":\"{}\"}},", params.bucket));
    json.push_str("{\"x-oss-signature-version\":\"OSS4-HMAC-SHA256\"},");
    json.push_str(&format!(
        "{{\"x-oss-credential\":\"{}/{}\"}},",
        params.access_key_id, scope
    ));
    if let Some(token) = params.security_token {
        json.push_str(&format!("{{\"x-oss-security-token\":\"{token}\"}},"));
    }
    json.push_str(&format!("{{\"x-oss-date\":\"{}\"}},", params.timestamp));
    json.push_str(&format!("[\"content-length-range\",{length},{length}],"));
    json.push_str("[\"eq\",\"$success_action_status\",\"201\"],");
    json.push_str(&format!(
        "[\"eq\",\"$Content-Type\",\"{}\"],",
        params.content_type
    ));
    json.push_str(&format!("[\"eq\",\"$key\",\"{}\"]", params.object_key));
    json.push_str("]}");
    Ok(json)
}

/// 生成完整的 POST 表单（不含 `file`）。`bucket_endpoint` 即表单提交的目标地址。
///
/// # Errors
///
/// 生成 policy 失败时原样返回 [`PolicyError`]。
pub fn post_form(
    params: &PolicyParams<'_>,
    secret: &str,
    bucket_endpoint: &str,
) -> Result<PostForm, PolicyError> {
    let policy = build_policy(params)?;
    let policy_base64 = STANDARD.encode(policy.as_bytes());

    let date = date_of(params.timestamp)?;
    let signing_key = v4::signing_key(secret, date, params.region);
    let signature = v4::signature_hex(&signing_key, &policy_base64);

    let mut fields = vec![
        ("key".to_owned(), params.object_key.to_owned()),
        ("policy".to_owned(), policy_base64.clone()),
        (
            "x-oss-signature-version".to_owned(),
            v4::ALGORITHM.to_owned(),
        ),
        (
            "x-oss-credential".to_owned(),
            format!(
                "{}/{}",
                params.access_key_id,
                v4::scope(date, params.region)
            ),
        ),
        ("x-oss-date".to_owned(), params.timestamp.to_owned()),
        ("x-oss-signature".to_owned(), signature),
        ("Content-Type".to_owned(), params.content_type.to_owned()),
        ("success_action_status".to_owned(), "201".to_owned()),
    ];
    if let Some(token) = params.security_token {
        fields.push(("x-oss-security-token".to_owned(), token.to_owned()));
    }

    Ok(PostForm {
        url: bucket_endpoint.to_owned(),
        fields,
        policy_base64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN_POLICY: &str = concat!(
        r#"{"expiration":"2026-12-07T16:00:00.000Z","conditions":["#,
        r#"{"bucket":"media-home-storage"},"#,
        r#"{"x-oss-signature-version":"OSS4-HMAC-SHA256"},"#,
        r#"{"x-oss-credential":"LTAIEXAMPLEACCESSKEY/20261207/cn-chengdu/oss/aliyun_v4_request"},"#,
        r#"{"x-oss-date":"20261207T080000Z"},"#,
        r#"["content-length-range",4821831,4821831],"#,
        r#"["eq","$success_action_status","201"],"#,
        r#"["eq","$Content-Type","image/jpeg"],"#,
        r#"["eq","$key","originals/2026/12/01JB0000000000000000000001"]]}"#
    );

    const GOLDEN_B64: &str = "eyJleHBpcmF0aW9uIjoiMjAyNi0xMi0wN1QxNjowMDowMC4wMDBaIiwiY29uZGl0aW9ucyI6W3siYnVja2V0IjoibWVkaWEtaG9tZS1zdG9yYWdlIn0seyJ4LW9zcy1zaWduYXR1cmUtdmVyc2lvbiI6Ik9TUzQtSE1BQy1TSEEyNTYifSx7Ingtb3NzLWNyZWRlbnRpYWwiOiJMVEFJRVhBTVBMRUFDQ0VTU0tFWS8yMDI2MTIwNy9jbi1jaGVuZ2R1L29zcy9hbGl5dW5fdjRfcmVxdWVzdCJ9LHsieC1vc3MtZGF0ZSI6IjIwMjYxMjA3VDA4MDAwMFoifSxbImNvbnRlbnQtbGVuZ3RoLXJhbmdlIiw0ODIxODMxLDQ4MjE4MzFdLFsiZXEiLCIkc3VjY2Vzc19hY3Rpb25fc3RhdHVzIiwiMjAxIl0sWyJlcSIsIiRDb250ZW50LVR5cGUiLCJpbWFnZS9qcGVnIl0sWyJlcSIsIiRrZXkiLCJvcmlnaW5hbHMvMjAyNi8xMi8wMUpCMDAwMDAwMDAwMDAwMDAwMDAwMDAwMSJdXX0=";

    const GOLDEN_SIGNATURE: &str =
        "9a22471bd73f1a08c7a3e5934b2e8858834b7a36462199e158b6d2dc718fe844";

    fn golden_params() -> PolicyParams<'static> {
        PolicyParams {
            bucket: "media-home-storage",
            access_key_id: "LTAIEXAMPLEACCESSKEY",
            region: "cn-chengdu",
            timestamp: "20261207T080000Z",
            expiration: "2026-12-07T16:00:00.000Z",
            security_token: None,
            object_key: "originals/2026/12/01JB0000000000000000000001",
            content_type: "image/jpeg",
            content_length: 4_821_831,
        }
    }

    #[test]
    fn policy_is_byte_exact() {
        assert_eq!(build_policy(&golden_params()).unwrap(), GOLDEN_POLICY);
    }

    #[test]
    fn form_matches_the_golden_signature() {
        let form = post_form(
            &golden_params(),
            "yourAccessKeySecret",
            "https://example.com",
        )
        .unwrap();
        assert_eq!(form.policy_base64, GOLDEN_B64);

        let signature = form
            .fields
            .iter()
            .find(|(name, _)| name == "x-oss-signature")
            .map(|(_, value)| value.as_str())
            .expect("must have x-oss-signature");
        assert_eq!(signature, GOLDEN_SIGNATURE);
    }

    #[test]
    fn form_carries_every_field_oss_requires() {
        let form = post_form(&golden_params(), "secret", "https://example.com").unwrap();
        for required in [
            "key",
            "policy",
            "x-oss-signature-version",
            "x-oss-credential",
            "x-oss-date",
            "x-oss-signature",
            "Content-Type",
            "success_action_status",
        ] {
            assert!(
                form.fields.iter().any(|(name, _)| name == required),
                "form is missing {required}"
            );
        }
        assert!(
            !form.fields.iter().any(|(name, _)| name == "file"),
            "file must be appended last by the caller and must not appear here"
        );
    }

    /// 票据 #2 的核心：申报多大就只能传多大。
    #[test]
    fn content_length_is_pinned_to_the_declared_size() {
        let mut params = golden_params();
        params.content_length = 7;
        let policy = build_policy(&params).unwrap();
        assert!(
            policy.contains(r#"["content-length-range",7,7]"#),
            "policy does not pin the size: {policy}"
        );
    }

    #[test]
    fn security_token_is_included_only_when_present() {
        let mut params = golden_params();
        params.security_token = Some("CAIS-token");
        let policy = build_policy(&params).unwrap();
        assert!(policy.contains(r#"{"x-oss-security-token":"CAIS-token"}"#));

        params.security_token = None;
        let policy = build_policy(&params).unwrap();
        assert!(!policy.contains("x-oss-security-token"));
    }

    #[test]
    fn rejects_values_that_would_break_the_json() {
        for (field, params) in [
            (
                "bucket",
                PolicyParams {
                    bucket: "bad\"bucket",
                    ..golden_params()
                },
            ),
            (
                "object_key",
                PolicyParams {
                    object_key: "a\\b",
                    ..golden_params()
                },
            ),
            (
                "content_type",
                PolicyParams {
                    content_type: "image/jpeg\n",
                    ..golden_params()
                },
            ),
        ] {
            assert_eq!(
                build_policy(&params),
                Err(PolicyError::UnsafeValue { field }),
                "{field} must be rejected"
            );
        }
    }

    #[test]
    fn rejects_non_positive_length() {
        let mut params = golden_params();
        params.content_length = 0;
        assert_eq!(
            build_policy(&params),
            Err(PolicyError::InvalidLength { declared: 0 })
        );
    }

    #[test]
    fn different_secret_changes_the_signature() {
        let a = post_form(&golden_params(), "secret-a", "https://e").unwrap();
        let b = post_form(&golden_params(), "secret-b", "https://e").unwrap();
        assert_ne!(a.fields, b.fields);
        assert_eq!(
            a.policy_base64, b.policy_base64,
            "policy itself must not depend on the secret"
        );
    }
}
