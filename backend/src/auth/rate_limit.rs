//! 登录限流与失败退避（#12）。
//!
//! 两个机制叠在一起：
//!
//! 1. **滑动窗口**：同一个 key（出口 IP）每 60 秒最多 10 次尝试；
//! 2. **指数退避**：连续失败 5 次后，每次失败都把下一次尝试推后
//!    `2^(n-5)` 秒，上限 30 秒。
//!
//! 刻意**不锁账户**：家人常共用同一个出口 IP，锁账户会无辜连坐。
//!
//! 时钟由调用方传入，所以测试能在不 sleep 的情况下跨越整个窗口。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// 限流判定的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// 放行本次尝试，并把它记入滑动窗口。
    Allow,
    /// 拒绝本次尝试；本次不记入窗口，等 `retry_after_ms` 毫秒后可重试。
    Deny {
        /// 距窗口滑出、可再次尝试的毫秒数，至少为 0。
        retry_after_ms: i64,
    },
}

#[derive(Debug, Clone, Copy)]
struct FailureState {
    consecutive: u32,
    last_failure_ms: i64,
}

/// 连续失败多少次开始退避。
const BACKOFF_AFTER: u32 = 5;
/// 退避上限（毫秒）。指数最多到 `1000 << 5 = 32000`，所以截到 30 秒。
const MAX_BACKOFF_MS: i64 = 30_000;
/// 失败状态多久没有新失败就重置（避免陈旧记录永远拖慢登录）。
const FAILURE_RESET_MS: i64 = 60 * 60 * 1000;

/// 按 key（通常是出口 IP）维护滑动窗口与连续失败退避的登录限流器。
///
/// 内部状态用 `Arc<Mutex<_>>` 共享，克隆后指向同一份计数。
#[derive(Debug, Clone)]
pub struct RateLimiter {
    limit: usize,
    window_ms: i64,
    hits: Arc<Mutex<HashMap<String, Vec<i64>>>>,
    failures: Arc<Mutex<HashMap<String, FailureState>>>,
}

impl RateLimiter {
    /// 创建限流器：`limit` 是每个窗口内允许的最大尝试次数，`window_ms` 是窗口长度（毫秒）。
    ///
    /// # Panics
    ///
    /// 当 `limit <= 0` 或 `window_ms <= 0` 时 panic。
    pub fn new(limit: usize, window_ms: i64) -> Self {
        assert!(limit > 0, "limit must be positive");
        assert!(window_ms > 0, "window_ms must be positive");
        Self {
            limit,
            window_ms,
            hits: Arc::new(Mutex::new(HashMap::new())),
            failures: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 记一次尝试并判断是否放行；被拒绝的尝试不记入窗口。
    ///
    /// # Panics
    ///
    /// 内部互斥锁中毒时 panic。
    pub fn check(&self, key: &str, now_ms: i64) -> Decision {
        let mut hits = self.hits.lock().expect("rate limiter lock poisoned");
        let window_start = now_ms.saturating_sub(self.window_ms);
        let entry = hits.entry(key.to_owned()).or_default();
        entry.retain(|at| *at > window_start);

        if entry.len() >= self.limit {
            let oldest = entry.first().copied().unwrap_or(now_ms);
            return Decision::Deny {
                retry_after_ms: (oldest + self.window_ms - now_ms).max(0),
            };
        }

        entry.push(now_ms);
        Decision::Allow
    }

    /// 记一次失败。返回下一次允许尝试需要等待的毫秒数（0 表示不拦）。
    /// 距上次失败超过 `FAILURE_RESET_MS` 时连续失败数清零。
    ///
    /// # Panics
    ///
    /// 内部互斥锁中毒时 panic。
    pub fn record_failure(&self, key: &str, now_ms: i64) -> i64 {
        let mut failures = self.failures.lock().expect("rate limiter lock poisoned");
        let state = failures.entry(key.to_owned()).or_insert(FailureState {
            consecutive: 0,
            last_failure_ms: now_ms,
        });

        if now_ms.saturating_sub(state.last_failure_ms) > FAILURE_RESET_MS {
            state.consecutive = 0;
        }
        state.consecutive = state.consecutive.saturating_add(1);
        state.last_failure_ms = now_ms;

        if state.consecutive < BACKOFF_AFTER {
            return 0;
        }
        let exponent = (state.consecutive - BACKOFF_AFTER).min(5);
        (1_000_i64 << exponent).min(MAX_BACKOFF_MS)
    }

    /// 登录成功后清空失败计数。
    ///
    /// # Panics
    ///
    /// 内部互斥锁中毒时 panic。
    pub fn record_success(&self, key: &str) {
        self.failures
            .lock()
            .expect("rate limiter lock poisoned")
            .remove(key);
    }

    /// 返回退避剩余的等待毫秒数；0 表示当前不被退避拦住。
    ///
    /// 只读失败状态，不改动滑动窗口。
    ///
    /// # Panics
    ///
    /// 内部互斥锁中毒时 panic。
    pub fn backoff_remaining(&self, key: &str, now_ms: i64) -> i64 {
        let failures = self.failures.lock().expect("rate limiter lock poisoned");
        let Some(state) = failures.get(key) else {
            return 0;
        };
        if state.consecutive < BACKOFF_AFTER {
            return 0;
        }
        let exponent = (state.consecutive - BACKOFF_AFTER).min(5);
        let wait = (1_000_i64 << exponent).min(MAX_BACKOFF_MS);
        let elapsed = now_ms.saturating_sub(state.last_failure_ms);
        (wait - elapsed).max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_up_to_the_limit_then_denies() {
        let limiter = RateLimiter::new(3, 60_000);
        for i in 0..3 {
            assert_eq!(limiter.check("ip", 1_000 + i), Decision::Allow);
        }
        match limiter.check("ip", 1_100) {
            Decision::Deny { retry_after_ms } => {
                assert!(retry_after_ms > 0 && retry_after_ms <= 60_000);
            }
            Decision::Allow => panic!("allowed despite exceeding the limit"),
        }
    }

    #[test]
    fn window_slides() {
        let limiter = RateLimiter::new(2, 1_000);
        assert_eq!(limiter.check("ip", 0), Decision::Allow);
        assert_eq!(limiter.check("ip", 500), Decision::Allow);
        assert!(matches!(limiter.check("ip", 900), Decision::Deny { .. }));
        // 第一条命中已经滑出窗口
        assert_eq!(limiter.check("ip", 1_001), Decision::Allow);
    }

    #[test]
    fn keys_are_independent() {
        let limiter = RateLimiter::new(1, 60_000);
        assert_eq!(limiter.check("a", 0), Decision::Allow);
        assert!(matches!(limiter.check("a", 0), Decision::Deny { .. }));
        assert_eq!(limiter.check("b", 0), Decision::Allow);
    }

    #[test]
    fn backoff_kicks_in_after_five_failures() {
        let limiter = RateLimiter::new(100, 60_000);
        for n in 1..=4 {
            assert_eq!(
                limiter.record_failure("ip", 0),
                0,
                "failure {n} should not back off"
            );
        }
        assert_eq!(
            limiter.record_failure("ip", 0),
            1_000,
            "the 5th failure starts a 1s backoff"
        );
        assert_eq!(
            limiter.record_failure("ip", 0),
            2_000,
            "the 6th failure backs off 2s"
        );
        assert_eq!(limiter.record_failure("ip", 0), 4_000);
    }

    #[test]
    fn backoff_is_capped_at_thirty_seconds() {
        let limiter = RateLimiter::new(100, 60_000);
        let mut wait = 0;
        for _ in 0..20 {
            wait = limiter.record_failure("ip", 0);
        }
        assert_eq!(wait, 30_000);
    }

    #[test]
    fn backoff_remaining_counts_down() {
        let limiter = RateLimiter::new(100, 60_000);
        for _ in 0..5 {
            limiter.record_failure("ip", 0);
        }
        assert_eq!(limiter.backoff_remaining("ip", 0), 1_000);
        assert_eq!(limiter.backoff_remaining("ip", 400), 600);
        assert_eq!(limiter.backoff_remaining("ip", 1_000), 0);
    }

    #[test]
    fn success_clears_failures() {
        let limiter = RateLimiter::new(100, 60_000);
        for _ in 0..6 {
            limiter.record_failure("ip", 0);
        }
        limiter.record_success("ip");
        assert_eq!(limiter.backoff_remaining("ip", 0), 0);
    }

    #[test]
    fn stale_failures_reset_after_an_hour() {
        let limiter = RateLimiter::new(100, 60_000);
        for _ in 0..6 {
            limiter.record_failure("ip", 0);
        }
        // 一小时后重新计数，第 1 次失败不该退避
        assert_eq!(limiter.record_failure("ip", FAILURE_RESET_MS + 1), 0);
    }
}
