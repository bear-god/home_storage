//! UTC 时间格式化。
//!
//! OSS 的 policy 与签名要求 ISO8601 形式的时间戳，对象 key 又按年月分目录。
//! 为了这两个用途引一个日期库不值当，所以这里手写「儒略日 → 年月日」的换算
//! （Howard Hinnant 的 `civil_from_days` 算法），并用已知时间点验证。

/// 把毫秒时间戳拆成 UTC 的 `(年, 月, 日, 时, 分, 秒, 毫秒)`。
pub fn split(ms: i64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    let hour = (rem / 3_600_000) as u32;
    let minute = ((rem % 3_600_000) / 60_000) as u32;
    let second = ((rem % 60_000) / 1_000) as u32;
    let milli = (rem % 1_000) as u32;
    (year, month, day, hour, minute, second, milli)
}

/// `20261207T080000Z`——`x-oss-date` 与 policy 里用的形式。
pub fn iso8601_basic(ms: i64) -> String {
    let (year, month, day, hour, minute, second, _) = split(ms);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}

/// `2026-12-07T16:00:00.000Z`——policy 里的 `expiration`。
pub fn iso8601_millis(ms: i64) -> String {
    let (year, month, day, hour, minute, second, milli) = split(ms);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milli:03}Z")
}

/// `20261207`——`Credential` 里用的日期。
pub fn date_part(ms: i64) -> String {
    let (year, month, day, _, _, _, _) = split(ms);
    format!("{year:04}{month:02}{day:02}")
}

/// 对象 key 的年月分段。
pub fn year_month(ms: i64) -> (i64, u32) {
    let (year, month, _, _, _, _, _) = split(ms);
    (year, month)
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_formats_as_expected() {
        assert_eq!(iso8601_basic(0), "19700101T000000Z");
        assert_eq!(iso8601_millis(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(date_part(0), "19700101");
    }

    /// `1_000_000_000` 秒是公认的换算基准点。
    #[test]
    fn famous_unix_timestamp_matches() {
        assert_eq!(iso8601_basic(1_000_000_000_000), "20010909T014640Z");
        assert_eq!(
            iso8601_millis(1_000_000_000_000),
            "2001-09-09T01:46:40.000Z"
        );
    }

    #[test]
    fn handles_leap_day() {
        // 2024-02-29T12:00:00Z
        assert_eq!(iso8601_basic(1_709_208_000_000), "20240229T120000Z");
    }

    #[test]
    fn year_month_splits_for_key_layout() {
        assert_eq!(year_month(1_000_000_000_000), (2001, 9));
    }

    #[test]
    fn milliseconds_are_preserved() {
        let (_, _, _, _, _, _, milli) = split(1_000_000_001_234);
        assert_eq!(milli, 234);
    }

    #[test]
    fn negative_time_does_not_panic() {
        let _ = iso8601_basic(-1);
        let _ = civil_from_days(-1);
    }
}
