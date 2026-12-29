//! 时间线分页游标。
//!
//! 排序键是 `COALESCE(taken_at, created_at)`（#8），所以游标必须同时带时间戳与 id：
//! 只带时间戳会在同一毫秒内多张照片时漏行或重复。
//!
//! 编码成 base64 是为了让前端**不要去解析它**——契约里写明它是不可解释的串（#10）。

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    /// 排序时间戳，毫秒 epoch。
    pub sort_ts: i64,
    /// 同一时间戳下的次序，通常是 ULID。
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorError {
    InvalidBase64,
    NotUtf8,
    Malformed,
    InvalidTimestamp,
    InvalidId,
}

impl fmt::Display for CursorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            CursorError::InvalidBase64 => "cursor is not valid base64url",
            CursorError::NotUtf8 => "cursor content is not valid UTF-8",
            CursorError::Malformed => "cursor is missing the separator",
            CursorError::InvalidTimestamp => "cursor timestamp is invalid",
            CursorError::InvalidId => "cursor id is invalid",
        };
        f.write_str(text)
    }
}

impl std::error::Error for CursorError {}

/// id 只允许 URL 安全字符，且长度有限——避免把任意串塞进游标再回灌到 SQL。
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Cursor {
    pub fn new(sort_ts: i64, id: impl Into<String>) -> Self {
        Self {
            sort_ts,
            id: id.into(),
        }
    }

    pub fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(format!("{}:{}", self.sort_ts, self.id))
    }

    pub fn decode(raw: &str) -> Result<Self, CursorError> {
        let bytes = URL_SAFE_NO_PAD
            .decode(raw)
            .map_err(|_| CursorError::InvalidBase64)?;
        let text = String::from_utf8(bytes).map_err(|_| CursorError::NotUtf8)?;
        let (ts, id) = text.split_once(':').ok_or(CursorError::Malformed)?;

        let sort_ts = ts
            .parse::<i64>()
            .map_err(|_| CursorError::InvalidTimestamp)?;
        if !valid_id(id) {
            return Err(CursorError::InvalidId);
        }

        Ok(Self {
            sort_ts,
            id: id.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for (ts, id) in [
            (1_717_660_800_000_i64, "01JB0000000000000000000001"),
            (0, "a"),
            (-1, "x-y_z"),
        ] {
            let cursor = Cursor::new(ts, id);
            assert_eq!(Cursor::decode(&cursor.encode()), Ok(cursor));
        }
    }

    #[test]
    fn rejects_non_base64() {
        assert_eq!(
            Cursor::decode("!!!not base64!!!"),
            Err(CursorError::InvalidBase64)
        );
    }

    #[test]
    fn rejects_missing_separator() {
        let raw = URL_SAFE_NO_PAD.encode("12345");
        assert_eq!(Cursor::decode(&raw), Err(CursorError::Malformed));
    }

    #[test]
    fn rejects_bad_timestamp() {
        let raw = URL_SAFE_NO_PAD.encode("abc:01JB");
        assert_eq!(Cursor::decode(&raw), Err(CursorError::InvalidTimestamp));
    }

    #[test]
    fn rejects_bad_id() {
        let too_long = "x".repeat(65);
        for id in ["", "has space", "has:colon", too_long.as_str()] {
            let raw = URL_SAFE_NO_PAD.encode(format!("1:{id}"));
            assert_eq!(Cursor::decode(&raw), Err(CursorError::InvalidId), "{id:?}");
        }
    }

    /// 篡改过的游标必须是可预期的错误，而不是 panic。
    #[test]
    fn tampered_input_never_panics() {
        let raw = Cursor::new(1, "01JB").encode();
        for cut in 0..raw.len() {
            let _ = Cursor::decode(&raw[..cut]);
        }
    }
}
