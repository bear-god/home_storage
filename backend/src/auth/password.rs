//! 密码哈希。
//!
//! 参数取 OWASP 现行推荐（#12）：`argon2id`，`m=19456 KiB`（19 MiB）、`t=2`、`p=1`。
//! 19 MiB 对一台小 ECS 是合适的——再高会让并发登录把内存吃光，再低则削弱抗暴力能力。

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};

/// 密码模块自己的错误类型。
///
/// 不直接用 `password_hash::Error` 当返回值，是因为熵源失败也要能表达。
#[derive(Debug)]
pub enum PasswordError {
    /// 取不到随机盐。
    RandomSource,
    /// 哈希本身失败（参数、编码等）。
    Hash(argon2::password_hash::Error),
}

impl std::fmt::Display for PasswordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PasswordError::RandomSource => f.write_str("failed to get randomness from the OS"),
            PasswordError::Hash(error) => write!(f, "password hashing failed: {error}"),
        }
    }
}

impl std::error::Error for PasswordError {}

impl From<argon2::password_hash::Error> for PasswordError {
    fn from(error: argon2::password_hash::Error) -> Self {
        PasswordError::Hash(error)
    }
}

/// OWASP 推荐的 argon2id 内存成本，单位 KiB（19 MiB）；再高会让小 ECS 上的并发登录吃光内存。
pub const MEMORY_KIB: u32 = 19_456;
/// OWASP 推荐的 argon2id 迭代次数。
pub const TIME_COST: u32 = 2;
/// OWASP 推荐的 argon2id 并行度。
pub const PARALLELISM: u32 = 1;

fn hasher() -> Argon2<'static> {
    let params = Params::new(MEMORY_KIB, TIME_COST, PARALLELISM, None)
        .expect("fixed argon2id parameters must be valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// 生成哈希。每次调用都会用新的随机盐，所以同一个密码每次结果都不同。
///
/// 盐自己用 `getrandom` 取，而不是走 `SaltString::generate(&mut OsRng)`：
/// 后者的 `OsRng` 来自 `password_hash::rand_core` 的 re-export，
/// 是否可用取决于 argon2 的 feature 组合，且会引入第二个熵源版本。
///
/// # Errors
///
/// 操作系统熵源失败返回 [`PasswordError::RandomSource`]；
/// 哈希失败返回 [`PasswordError::Hash`]。
pub fn hash_password(password: &str) -> Result<String, PasswordError> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).map_err(|_| PasswordError::RandomSource)?;
    let salt = SaltString::encode_b64(&bytes)?;
    Ok(hasher()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

/// 校验。库里的哈希格式损坏时返回 `false`，而不是报错——
/// 对调用方来说「验证不过」和「记录坏了」都应当导向同一个 401。
pub fn verify_password(password: &str, stored: &str) -> bool {
    match PasswordHash::new(stored) {
        Ok(parsed) => hasher()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_then_verify_round_trips() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(verify_password("correct horse battery staple", &hash));
    }

    #[test]
    fn wrong_password_is_rejected() {
        let hash = hash_password("right").unwrap();
        assert!(!verify_password("wrong", &hash));
    }

    #[test]
    fn hash_encodes_the_chosen_parameters() {
        let hash = hash_password("x").unwrap();
        assert!(
            hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "parameters missing from hash: {hash}"
        );
    }

    #[test]
    fn same_password_gets_a_different_salt_each_time() {
        let a = hash_password("same").unwrap();
        let b = hash_password("same").unwrap();
        assert_ne!(a, b, "should use a new salt each time");
        assert!(verify_password("same", &a));
        assert!(verify_password("same", &b));
    }

    #[test]
    fn corrupted_hash_fails_closed() {
        assert!(!verify_password("x", "not-a-hash"));
        assert!(!verify_password("x", ""));
    }
}
