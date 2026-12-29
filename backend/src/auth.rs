//! 鉴权的零件。
//!
//! 依据票据 #10 / #12：
//! - 登录态是服务端 session，凭证放在 host-only 的 `HttpOnly; Secure; SameSite=Lax`
//!   cookie 里，数据库只存 token 的 SHA-256
//! - 密码用 `argon2id`，参数 `m=19456 KiB, t=2, p=1`
//! - 会话 token 是 32 字节 CSPRNG

pub mod cookie;
pub mod password;
pub mod rate_limit;
pub mod session_rules;
pub mod token;
