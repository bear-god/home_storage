//! OSS V4（`OSS4-HMAC-SHA256`）签名的原语。
//!
//! 依据官方文档「在 Header 中包含 V4 签名」
//! <https://help.aliyun.com/zh/oss/developer-reference/recommend-to-use-signature-version-4>
//! 与官方 Python SDK 的 `signer/v4.py`：派生链与 SDK 逐行一致。
//!
//! 一个容易写错的点：`aliyun_v4` 前缀是拼在 **Secret** 上的，不是拼在日期上。
//! 阿里云的 `DateKey = HMAC("aliyun_v4" + SK, Date)` 与 AWS 的
//! `DateKey = HMAC("AWS4" + SK, Date)` 形式相同但常量不同，混用会得到一个语法正确、
//! 签名永远对不上的实现。

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

/// 签名算法名，写入 `Authorization` 与 policy 的 `x-oss-signature-version`。
pub const ALGORITHM: &str = "OSS4-HMAC-SHA256";
/// OSS 的 V4 服务名，参与 `Scope` 与派生链第三步。
pub const SERVICE: &str = "oss";
/// V4 请求版本串，是 `Scope` 的末段与派生链最后一步。
pub const REQUEST_VERSION: &str = "aliyun_v4_request";

/// 小写十六进制。手写而不是引 `hex`，少一个依赖。
pub fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit(u32::from(byte >> 4), 16).expect("high nibble"));
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).expect("low nibble"));
    }
    out
}

/// 对数据求 SHA-256，返回小写十六进制；用于规范化请求哈希与待签名字符串。
pub fn sha256_hex(data: &[u8]) -> String {
    to_hex(&Sha256::digest(data))
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(message);
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

/// `Credential` / `Scope` 的后半段：`<date>/<region>/oss/aliyun_v4_request`。
pub fn scope(date: &str, region: &str) -> String {
    format!("{date}/{region}/{SERVICE}/{REQUEST_VERSION}")
}

/// 派生签名密钥。
///
/// ```text
/// DateKey        = HMAC-SHA256("aliyun_v4" + Secret, Date)
/// DateRegionKey  = HMAC-SHA256(DateKey, Region)
/// DateServiceKey = HMAC-SHA256(DateRegionKey, "oss")
/// SigningKey     = HMAC-SHA256(DateServiceKey, "aliyun_v4_request")
/// ```
pub fn signing_key(secret: &str, date: &str, region: &str) -> [u8; 32] {
    let mut prefixed = Vec::with_capacity(9 + secret.len());
    prefixed.extend_from_slice(b"aliyun_v4");
    prefixed.extend_from_slice(secret.as_bytes());

    let date_key = hmac_sha256(&prefixed, date.as_bytes());
    let region_key = hmac_sha256(&date_key, region.as_bytes());
    let service_key = hmac_sha256(&region_key, SERVICE.as_bytes());
    hmac_sha256(&service_key, REQUEST_VERSION.as_bytes())
}

/// 用派生密钥对任意消息求签名（十六进制）。
///
/// Header 签名传 `StringToSign`，POST policy 签名传 **base64 后的 policy**——
/// 两者的区别只在消息内容，HMAC 这一步是同一个。
pub fn signature_hex(signing_key: &[u8], message: &str) -> String {
    to_hex(&hmac_sha256(signing_key, message.as_bytes()))
}

/// 待签名字符串：
///
/// ```text
/// OSS4-HMAC-SHA256
/// <TimeStamp>
/// <Scope>
/// <Hex(SHA256(CanonicalRequest))>
/// ```
pub fn string_to_sign(timestamp: &str, scope: &str, canonical_request: &str) -> String {
    format!(
        "{ALGORITHM}\n{timestamp}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_hex(text: &str) -> Vec<u8> {
        let bytes = text.as_bytes();
        assert!(bytes.len().is_multiple_of(2), "hex length must be even");
        bytes
            .chunks(2)
            .map(|pair| {
                let hi = char::from(pair[0]).to_digit(16).expect("hex digit");
                let lo = char::from(pair[1]).to_digit(16).expect("hex digit");
                ((hi << 4) | lo) as u8
            })
            .collect()
    }

    /// 官方文档里 PutObject 示例的规范化请求。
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

    #[test]
    fn sha256_matches_the_documented_canonical_request() {
        assert_eq!(
            sha256_hex(DOC_CANONICAL_REQUEST.as_bytes()),
            "c46d96390bdbc2d739ac9363293ae9d710b14e48081fcb22cd8ad54b63136eca"
        );
    }

    #[test]
    fn string_to_sign_matches_the_documented_shape() {
        let sts = string_to_sign(
            "20250411T064124Z",
            "20250411/cn-hangzhou/oss/aliyun_v4_request",
            DOC_CANONICAL_REQUEST,
        );
        assert_eq!(
            sts,
            "OSS4-HMAC-SHA256\n\
             20250411T064124Z\n\
             20250411/cn-hangzhou/oss/aliyun_v4_request\n\
             c46d96390bdbc2d739ac9363293ae9d710b14e48081fcb22cd8ad54b63136eca"
        );
    }

    /// 官方文档给出的 SigningKey 与 Signature 这一对，锚定「签名」这一步。
    #[test]
    fn signature_matches_the_documented_vector() {
        let documented_key =
            from_hex("3543b7686e65eda71e5e5ca19d548d78423c37e8ddba4dc9d83f90228b457c76");
        let sts = string_to_sign(
            "20250411T064124Z",
            "20250411/cn-hangzhou/oss/aliyun_v4_request",
            DOC_CANONICAL_REQUEST,
        );
        assert_eq!(
            signature_hex(&documented_key, &sts),
            "053edbf550ebd239b32a9cdfd93b0b2b3f2d223083aa61f75e9ac16856d61f23"
        );
    }

    /// 声明密钥的派生链。
    ///
    /// 这个值不是从文档抄来的（文档示例用的是被打码的真实密钥，复现不出来），
    /// 而是按官方 SDK `_calc_signature` 的公式独立算出来的，用来锁住派生链不被改坏。
    #[test]
    fn signing_key_follows_the_documented_derivation() {
        let key = signing_key("yourAccessKeySecret", "20250411", "cn-hangzhou");
        assert_eq!(
            to_hex(&key),
            "8a01ff4efcc65ca2cbc75375045c61ab5f3fa8b9a2d84f0add27ef16a25feb3c"
        );
    }

    #[test]
    fn signing_key_depends_on_secret_date_and_region() {
        let base = to_hex(&signing_key("s", "20250411", "cn-hangzhou"));
        assert_ne!(base, to_hex(&signing_key("s2", "20250411", "cn-hangzhou")));
        assert_ne!(base, to_hex(&signing_key("s", "20250412", "cn-hangzhou")));
        assert_ne!(base, to_hex(&signing_key("s", "20250411", "cn-chengdu")));
    }

    #[test]
    fn scope_is_built_from_date_and_region() {
        assert_eq!(
            scope("20261207", "cn-chengdu"),
            "20261207/cn-chengdu/oss/aliyun_v4_request"
        );
    }
}
