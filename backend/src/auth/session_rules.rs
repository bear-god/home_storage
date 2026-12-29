//! 会话的时间规则。纯函数，不碰数据库。
//!
//! 30 天滑动过期（#10）：只有距上次续期超过 1 天才写库，
//! 否则每个请求都更新一次会让「读」变成「写」，SQLite 的单写者直接成为瓶颈。

/// 会话总有效期。
pub const SESSION_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// 续期节流：距上次续期超过这个间隔才更新。
pub const RENEW_AFTER_MS: i64 = 24 * 60 * 60 * 1000;

pub fn is_expired(expires_at: i64, now_ms: i64) -> bool {
    now_ms >= expires_at
}

pub fn should_extend(last_seen_at: i64, now_ms: i64) -> bool {
    now_ms.saturating_sub(last_seen_at) > RENEW_AFTER_MS
}

pub fn next_expiry(now_ms: i64) -> i64 {
    now_ms.saturating_add(SESSION_TTL_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_is_inclusive_at_the_boundary() {
        assert!(!is_expired(1_001, 1_000));
        assert!(is_expired(1_000, 1_000), "expired exactly at expiry");
        assert!(is_expired(999, 1_000));
    }

    #[test]
    fn extend_only_after_a_full_day() {
        let now = 10 * RENEW_AFTER_MS;
        assert!(
            !should_extend(now, now),
            "should not extend at the same instant"
        );
        assert!(
            !should_extend(now - RENEW_AFTER_MS, now),
            "should not extend after exactly one day"
        );
        assert!(should_extend(now - RENEW_AFTER_MS - 1, now));
    }

    #[test]
    fn next_expiry_is_thirty_days_out() {
        assert_eq!(next_expiry(0), SESSION_TTL_MS);
        assert_eq!(next_expiry(1_000), 1_000 + SESSION_TTL_MS);
    }

    #[test]
    fn arithmetic_does_not_overflow() {
        let _ = next_expiry(i64::MAX);
        let _ = should_extend(i64::MIN, i64::MAX);
    }
}
