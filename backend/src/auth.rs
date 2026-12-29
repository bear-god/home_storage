//! 鉴权的零件。
//!
//! 依据 ADR-0003 与票据 #10 / #12：
//! - 密码用 `argon2id`，参数 `m=19456 KiB, t=2, p=1`
//! - 会话 token 32 字节 CSPRNG，库里只存它的 sha256
//! - cookie 是 host-only、`HttpOnly; Secure; SameSite=Lax`

pub mod cookie;
pub mod password;
pub mod rate_limit;
pub mod session_rules;
pub mod token;
