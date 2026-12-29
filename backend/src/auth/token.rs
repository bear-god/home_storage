//! 会话 token。
//!
//! 32 字节 CSPRNG，base64url 编码后是 43 个字符，放进 cookie。
//! 数据库里**只存 sha256**（#10）：即使库泄露，攻击者也拿不到可直接重放的凭证。

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use sha2::{Digest, Sha256};

/// 会话 token 的随机字节数；base64url 无填充编码后为 43 个字符。
pub const TOKEN_BYTES: usize = 32;

/// 生成 token 时的错误。
///
/// 不直接把 `getrandom::Error` 暴露出去：它是否实现 `std::error::Error`
/// 取决于 getrandom 的 feature 组合，不该让这个细节漏到调用方。
#[derive(Debug)]
pub struct TokenError;

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("failed to get randomness from the OS")
    }
}

impl std::error::Error for TokenError {}

/// 生成新 token：32 字节 CSPRNG，base64url 无填充编码。
///
/// # Errors
///
/// 操作系统熵源失败时返回 [`TokenError`]。
pub fn generate() -> Result<String, TokenError> {
    let mut buffer = [0u8; TOKEN_BYTES];
    getrandom::getrandom(&mut buffer).map_err(|_| TokenError)?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

/// token 的存储形态：小写十六进制 sha256。
pub fn hash_hex(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(char::from_digit(u32::from(byte >> 4), 16).expect("high nibble"));
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).expect("low nibble"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_has_expected_shape() {
        let token = generate().unwrap();
        // 32 字节 base64url 无填充 = 43 个字符
        assert_eq!(token.len(), 43, "unexpected token length: {token}");
        assert!(token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    }

    #[test]
    fn tokens_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..64 {
            assert!(
                seen.insert(generate().unwrap()),
                "generated a duplicate token"
            );
        }
    }

    #[test]
    fn hash_is_stable_and_hex() {
        let token = "abc";
        let hashed = hash_hex(token);
        assert_eq!(hashed.len(), 64);
        assert!(hashed.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(hashed, hash_hex(token));
        assert_ne!(hashed, hash_hex("abd"));
    }

    /// 已知向量：sha256("abc")，锁住编码方向（不要写成大小写混用）。
    #[test]
    fn hash_matches_known_sha256() {
        assert_eq!(
            hash_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
