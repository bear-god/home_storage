//! 密码哈希。
//!
//! 参数取 OWASP 现行推荐（#12）：`argon2id`，`m=19456 KiB`（19 MiB）、`t=2`、`p=1`。
//! 19 MiB 对一台小 ECS 是合适的——再高会让并发登录把内存吃光，再低则削弱抗暴力能力。

use argon2::password_hash::{
    rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::{Algorithm, Argon2, Params, Version};

/// 内存成本，单位 KiB。
pub const MEMORY_KIB: u32 = 19_456;
/// 迭代次数。
pub const TIME_COST: u32 = 2;
/// 并行度。
pub const PARALLELISM: u32 = 1;

fn hasher() -> Argon2<'static> {
    let params = Params::new(MEMORY_KIB, TIME_COST, PARALLELISM, None)
        .expect("固定的 argon2id 参数一定合法");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// 生成哈希。每次调用都会用新的随机盐，所以同一个密码每次结果都不同。
pub fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    let salt = SaltString::generate(&mut OsRng);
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
            "参数没写进哈希：{hash}"
        );
    }

    #[test]
    fn same_password_gets_a_different_salt_each_time() {
        let a = hash_password("same").unwrap();
        let b = hash_password("same").unwrap();
        assert_ne!(a, b, "每次都应当用新盐");
        assert!(verify_password("same", &a));
        assert!(verify_password("same", &b));
    }

    #[test]
    fn corrupted_hash_fails_closed() {
        assert!(!verify_password("x", "not-a-hash"));
        assert!(!verify_password("x", ""));
    }
}
