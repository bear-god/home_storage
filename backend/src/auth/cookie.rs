//! 会话 cookie 的拼装与解析。
//!
//! 手写而不是引 `axum-extra`：这里只需要两个函数，而 cookie 的坑都在属性上，
//! 属性写得对不对必须一眼能看出来。
//!
//! `Domain` **不设**（#10）：cookie 只在 `hs-api.beargod.cool` 上有效，
//! 前端域根本拿不到它，暴露面小一圈。

/// 会话 cookie 的名称，值是未哈希的会话 token。
pub const COOKIE_NAME: &str = "hs_session";

/// 构造清除会话 cookie 的 `Set-Cookie` 值；`Max-Age=0` 让浏览器立刻丢弃。
pub fn clear_cookie() -> String {
    format!("{COOKIE_NAME}=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax")
}

/// 构造 `Set-Cookie` 的值：`Path=/`、`Max-Age=<max_age_seconds>`、
/// `HttpOnly; Secure; SameSite=Lax`，且不设 `Domain`（host-only）。
///
/// `max_age_seconds` 是 cookie 存活秒数；`0` 或负数会让浏览器立刻丢弃。
pub fn set_cookie(token: &str, max_age_seconds: i64) -> String {
    format!(
        "{COOKIE_NAME}={token}; Path=/; Max-Age={max_age_seconds}; HttpOnly; Secure; SameSite=Lax"
    )
}

/// 从 `Cookie` 请求头里取出会话 token；名字两侧空白会被忽略，值为空视为不存在。
pub fn token_from_header(header: &str) -> Option<&str> {
    header.split(';').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        if name.trim() == COOKIE_NAME {
            let value = value.trim();
            if value.is_empty() {
                None
            } else {
                Some(value)
            }
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_cookie_carries_every_required_attribute() {
        let value = set_cookie("tok", 2_592_000);
        assert!(value.starts_with("hs_session=tok;"));
        for attribute in [
            "Path=/",
            "Max-Age=2592000",
            "HttpOnly",
            "Secure",
            "SameSite=Lax",
        ] {
            assert!(value.contains(attribute), "missing {attribute}: {value}");
        }
        assert!(
            !value.contains("Domain="),
            "Domain must not be set: cookie must be host-only"
        );
    }

    #[test]
    fn clear_cookie_expires_immediately() {
        assert!(clear_cookie().contains("Max-Age=0"));
    }

    #[test]
    fn parses_the_token_among_other_cookies() {
        assert_eq!(
            token_from_header("theme=dark; hs_session=abc123; other=1"),
            Some("abc123")
        );
        assert_eq!(token_from_header(" hs_session = abc123 "), Some("abc123"));
    }

    #[test]
    fn missing_or_empty_cookie_yields_none() {
        assert_eq!(token_from_header(""), None);
        assert_eq!(token_from_header("theme=dark"), None);
        assert_eq!(token_from_header("hs_session="), None);
        assert_eq!(token_from_header("hs_session"), None);
    }
}
