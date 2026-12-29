//! 媒体类型规则：白名单、大小上限、magic bytes、`taken_at` 钳制。
//!
//! 全部依据 #12 与 #8。这一层是纯函数，服务端所有「能不能收」的判断都从这里走，
//! 端点里不再各写一份。

/// 单文件上限：10 GiB。
pub const MAX_BYTES: i64 = 10 * 1024 * 1024 * 1024;
/// 超过这个大小改走分片上传（#2）。
pub const SINGLE_PATH_LIMIT: i64 = 100 * 1024 * 1024;
/// 分片大小（#2）。
pub const PART_SIZE: i64 = 8 * 1024 * 1024;

/// 允许上传的类型。**只有照片与视频**（#12）。
pub const ALLOWED_TYPES: [&str; 9] = [
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "image/heic",
    "image/heif",
    "video/mp4",
    "video/quicktime",
    "video/webm",
];

/// `taken_at` 允许的最早时间：1990-01-01。
const TAKEN_AT_FLOOR_MS: i64 = 631_152_000_000;
/// `taken_at` 允许的最晚时间：现在 + 1 天（容忍时区与相机时钟偏差）。
const TAKEN_AT_CEILING_SKEW_MS: i64 = 24 * 60 * 60 * 1000;

/// 上传路径：单次直传或分片直传，由文件大小经 [`mode_for`] 选出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadMode {
    /// `≤ SINGLE_PATH_LIMIT`：走 PostObject，policy 把大小钉死。
    Single,
    /// 更大：走 STS + 分片，由浏览器自己调 OSS。
    Multipart,
}

impl UploadMode {
    /// API 响应里表示上传模式的稳定字符串：`"single"` 或 `"multipart"`。
    pub fn as_str(self) -> &'static str {
        match self {
            UploadMode::Single => "single",
            UploadMode::Multipart => "multipart",
        }
    }
}

/// 判断类型是否在 [`ALLOWED_TYPES`] 白名单内；精确匹配，不做大小写或参数归一化。
pub fn is_allowed_type(content_type: &str) -> bool {
    ALLOWED_TYPES.contains(&content_type)
}

/// 判断大小是否在 `1..=MAX_BYTES` 内；0 与负数都不合法。
pub fn is_allowed_size(size: i64) -> bool {
    size > 0 && size <= MAX_BYTES
}

/// 按大小选上传路径：不超过 [`SINGLE_PATH_LIMIT`]（含等于）走单次直传，更大走分片。
pub fn mode_for(size: i64) -> UploadMode {
    if size > SINGLE_PATH_LIMIT {
        UploadMode::Multipart
    } else {
        UploadMode::Single
    }
}

/// 校验对象开头的魔数是否与申报的类型相符。
///
/// 只用于**抓谎**：客户端声称 `image/jpeg` 却传了一个 HTML 文件时挡住它。
/// 不匹配就是 `magic_mismatch`（#12）。
pub fn magic_matches(content_type: &str, prefix: &[u8]) -> bool {
    match content_type {
        "image/jpeg" => prefix.starts_with(&[0xFF, 0xD8, 0xFF]),
        "image/png" => prefix.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
        "image/gif" => prefix.starts_with(b"GIF8"),
        "image/webp" => prefix.starts_with(b"RIFF") && prefix.get(8..12) == Some(b"WEBP"),
        "image/heic" | "image/heif" => is_ftyp(prefix) && is_heif_brand(prefix),
        "video/mp4" | "video/quicktime" => is_ftyp(prefix),
        "video/webm" => prefix.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]),
        // 不在白名单里的类型不该走到这里；判为不匹配更安全。
        _ => false,
    }
}

fn is_ftyp(prefix: &[u8]) -> bool {
    prefix.get(4..8) == Some(b"ftyp")
}

fn is_heif_brand(prefix: &[u8]) -> bool {
    matches!(
        prefix.get(8..12),
        Some(b"heic") | Some(b"heix") | Some(b"hevc") | Some(b"mif1") | Some(b"msf1")
    )
}

/// 把客户端上报的拍摄时间钳制到合理区间（#8）。
///
/// 不钳制的话，一条伪造的未来时间戳能把照片钉在时间线顶部，还会污染游标。
///
/// # Panics
///
/// 当 `now_ms` 早于 `1989-12-31T00:00:00Z` 时，钳制区间上下界倒置，`i64::clamp` 会 panic；
/// 传入当前时间不会触发。
pub fn clamp_taken_at(value: i64, now_ms: i64) -> i64 {
    let ceiling = now_ms.saturating_add(TAKEN_AT_CEILING_SKEW_MS);
    value.clamp(TAKEN_AT_FLOOR_MS, ceiling)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_matches_the_decision() {
        for allowed in ALLOWED_TYPES {
            assert!(is_allowed_type(allowed), "{allowed} must be allowed");
        }
        for denied in [
            "text/html",
            "image/svg+xml",
            "application/pdf",
            "application/zip",
            "application/x-msdownload",
            "",
        ] {
            assert!(!is_allowed_type(denied), "{denied} must not be allowed");
        }
    }

    #[test]
    fn size_bounds() {
        assert!(!is_allowed_size(0));
        assert!(!is_allowed_size(-1));
        assert!(is_allowed_size(1));
        assert!(is_allowed_size(MAX_BYTES));
        assert!(!is_allowed_size(MAX_BYTES + 1));
    }

    #[test]
    fn threshold_splits_the_two_paths() {
        assert_eq!(mode_for(1), UploadMode::Single);
        assert_eq!(mode_for(SINGLE_PATH_LIMIT), UploadMode::Single);
        assert_eq!(mode_for(SINGLE_PATH_LIMIT + 1), UploadMode::Multipart);
    }

    #[test]
    fn recognises_real_headers() {
        assert!(magic_matches("image/jpeg", &[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(magic_matches(
            "image/png",
            &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
        ));
        assert!(magic_matches("image/gif", b"GIF89a"));
        assert!(magic_matches("image/webp", b"RIFF\x00\x00\x00\x00WEBPVP8 "));
        assert!(magic_matches("video/webm", &[0x1A, 0x45, 0xDF, 0xA3, 0x01]));
    }

    #[test]
    fn recognises_ftyp_based_containers() {
        let mut mp4 = Vec::from(*b"\x00\x00\x00\x18ftypisom");
        mp4.resize(16, 0);
        assert!(magic_matches("video/mp4", &mp4));
        assert!(magic_matches("video/quicktime", &mp4));

        let mut heic = Vec::from(*b"\x00\x00\x00\x18ftypheic");
        heic.resize(16, 0);
        assert!(magic_matches("image/heic", &heic));

        // ftyp 但 brand 不是 HEIF 系列：不该被当成 HEIC
        let mut isom = Vec::from(*b"\x00\x00\x00\x18ftypisom");
        isom.resize(16, 0);
        assert!(!magic_matches("image/heic", &isom));
    }

    #[test]
    fn rejects_html_disguised_as_an_image() {
        assert!(!magic_matches("image/jpeg", b"<!doctype html>"));
        assert!(!magic_matches("image/png", b"<html>"));
    }

    #[test]
    fn unknown_types_never_match() {
        assert!(!magic_matches("text/html", b"<!doctype html>"));
    }

    #[test]
    fn taken_at_is_clamped_on_both_ends() {
        let now = 1_767_225_600_000;
        assert_eq!(clamp_taken_at(0, now), TAKEN_AT_FLOOR_MS);
        assert_eq!(
            clamp_taken_at(now + 10 * 24 * 3600 * 1000, now),
            now + TAKEN_AT_CEILING_SKEW_MS
        );
        let normal = now - 1_000;
        assert_eq!(clamp_taken_at(normal, now), normal);
    }
}
