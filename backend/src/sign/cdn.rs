//! 媒体域名的 Type A 鉴权 URL：读路径走 CDN Type A 鉴权，媒体子域由 ESA
//! 边缘函数完成校验（票据 #3）。
//!
//! ```text
//! auth_key = <ts>-<rand>-<uid>-md5(<encoded_path>-<ts>-<rand>-<uid>-<PrivateKey>)
//! ```
//!
//! 两个容易写错的点，都来自实际验收时的坑：
//!
//! 1. 参与 md5 的 URI 必须是**百分号编码后**的 pathname（中文文件名尤其致命）；
//! 2. 签名参数不进 CDN 的缓存键，所以 `rand` 每次随机不会伤命中率——但也意味着
//!    **不要**把业务参数混进媒体 URL。

use md5::{Digest, Md5};

use super::v4::to_hex;

/// 把对象 key 转成参与签名的 URI：以 `/` 开头，非 unreserved 字符百分号编码，
/// 保留 `/`、`-`、`.`、`_`、`~`（与 ESA 边缘函数里的实现一致）。
pub fn encode_path(object_key: &str) -> String {
    let mut out = String::with_capacity(object_key.len() + 1);
    out.push('/');
    for byte in object_key.trim_start_matches('/').bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(char::from(byte));
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// 计算 `auth_key` 的值。`path` 必须是 [`encode_path`] 编码后的路径，`timestamp`
/// 是秒级 Unix 时间戳；`uid` 固定为 `"0"`，与 ESA 边缘函数一致。
pub fn auth_key(path: &str, timestamp: i64, rand: &str, uid: &str, private_key: &str) -> String {
    let to_hash = format!("{path}-{timestamp}-{rand}-{uid}-{private_key}");
    let digest = Md5::digest(to_hash.as_bytes());
    format!("{timestamp}-{rand}-{uid}-{}", to_hex(&digest))
}

/// 拼出可直接放进 `<img src>` / `<video src>` 的 HTTPS 鉴权 URL，`uid` 固定为 `"0"`。
pub fn signed_url(
    host: &str,
    object_key: &str,
    timestamp: i64,
    rand: &str,
    private_key: &str,
) -> String {
    let path = encode_path(object_key);
    let signature = auth_key(&path, timestamp, rand, "0", private_key);
    format!("https://{host}{path}?auth_key={signature}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 阿里云文档「鉴权方式 A」的示例向量。
    #[test]
    fn matches_the_official_type_a_vector() {
        assert_eq!(
            auth_key(
                "/video/standard/test.mp4",
                1_444_435_200,
                "0",
                "0",
                "aliyuncdnexp1234"
            ),
            "1444435200-0-0-23bf85053008f5c0e791667a313e28ce"
        );
    }

    #[test]
    fn path_encoding_keeps_slashes_and_escapes_special_chars() {
        assert_eq!(
            encode_path("originals/2026/12/01JB.jpg"),
            "/originals/2026/12/01JB.jpg"
        );
        // 与 `scripts/verify_media_domain.py` 的 `quote(..., safe="/-_.~")` 保持一致。
        assert_eq!(encode_path("originals/a+b.png"), "/originals/a%2Bb.png");
        assert_eq!(encode_path("/a b"), "/a%20b");
    }

    #[test]
    fn signed_url_has_the_expected_shape() {
        let url = signed_url(
            "media-home-storage.beargod.cool",
            "originals/2026/12/x.jpg",
            1_700_000_000,
            "abc123",
            "secret",
        );
        assert!(url.starts_with(
            "https://media-home-storage.beargod.cool/originals/2026/12/x.jpg?auth_key=1700000000-abc123-0-"
        ));
    }

    #[test]
    fn different_timestamps_produce_different_signatures() {
        let a = auth_key("/a", 1, "r", "0", "k");
        let b = auth_key("/a", 2, "r", "0", "k");
        assert_ne!(a, b);
    }
}
