//! 时间源。
//!
//! 全项目只有这一个地方读系统时钟。业务函数一律把 `now_ms` 当参数传进来，
//! 于是「30 天过期」「1 天后续期」这类规则可以在测试里瞬间跨越，不需要 sleep。

/// 当前 UTC Unix 时间，单位为毫秒。
///
/// 系统时钟早于 `UNIX_EPOCH` 时返回 `0`。
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}
