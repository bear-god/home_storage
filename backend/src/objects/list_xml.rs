//! `ListObjectsV2` 响应的最小 XML 解析。
//!
//! 只取 `Key` / `Size` / `IsTruncated` / `NextContinuationToken` 四项。
//! 解析出的 `Key` 已经反转义（`&amp;` 之类），因为对象 key 理论上可以含这些字符。
//!
//! OSS 的错误响应是 `<Error><Code>…</Code><Message>…</Message></Error>`，
//! 这里同样只取这两个字段，方便把 403 的真实原因带进日志——否则排错时只能看到
//! 一句「签名失败」。

/// `ListObjectsV2` 一页的解析结果。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ListPage {
    /// 本页对象列表，顺序与响应中 `Contents` 的出现顺序一致。
    pub keys: Vec<ListedObject>,
    /// 服务端是否声明还有下一页（`IsTruncated`）。
    pub is_truncated: bool,
    /// 下一页的 continuation token；响应缺失或为空串时为 `None`。
    pub next_token: Option<String>,
}

/// 列举结果中的单个对象。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedObject {
    /// 已反转义 XML 实体的完整对象 key。
    pub key: String,
    /// 对象字节数；`Size` 缺失或无法解析时为 0。
    pub size: i64,
}

/// OSS 错误响应体 `<Error>` 中抽取的字段。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OssErrorBody {
    /// 错误码（如 `SignatureDoesNotMatch`）；响应缺少 `Code` 时为 `None`。
    pub code: Option<String>,
    /// 错误说明；响应缺少 `Message` 时为 `None`。
    pub message: Option<String>,
}

/// 反转义 XML 实体，只处理 OSS 会产生的五个；未知实体与缺少分号的 `&` 原样保留。
fn unescape(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(end) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..end];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                out.push_str(&tail[..=end]);
            }
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// 取出 `<tag>value</tag>` 的第一个值并反转义；标签不存在时返回 `None`。
fn first_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(unescape(&xml[start..end]))
}

/// 取出全部 `<block>…</block>` 片段；没有闭合标签的尾部片段被忽略。
fn blocks<'a>(xml: &'a str, block: &str) -> Vec<&'a str> {
    let open = format!("<{block}>");
    let close = format!("</{block}>");
    let mut out = Vec::new();
    let mut cursor = 0;
    while let Some(start) = xml[cursor..].find(&open) {
        let body_start = cursor + start + open.len();
        let Some(end) = xml[body_start..].find(&close) else {
            break;
        };
        out.push(&xml[body_start..body_start + end]);
        cursor = body_start + end + close.len();
    }
    out
}

/// 解析 `ListObjectsV2` 响应中的对象列表与分页信息。
///
/// 输入非法或字段缺失时不报错：`Size` 解析失败记为 0，`IsTruncated` 缺省为 `false`，
/// 空的 `NextContinuationToken` 视作 `None`；不完整的片段会被丢弃。
pub fn parse_list(xml: &str) -> ListPage {
    let keys = blocks(xml, "Contents")
        .into_iter()
        .filter_map(|block| {
            let key = first_tag(block, "Key")?;
            let size = first_tag(block, "Size")
                .and_then(|raw| raw.trim().parse::<i64>().ok())
                .unwrap_or(0);
            Some(ListedObject { key, size })
        })
        .collect();

    let is_truncated = first_tag(xml, "IsTruncated")
        .map(|value| value.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let next_token = first_tag(xml, "NextContinuationToken").filter(|value| !value.is_empty());

    ListPage {
        keys,
        is_truncated,
        next_token,
    }
}

/// 从 OSS `<Error>` 响应体提取 `Code` 与 `Message`；缺失字段对应 `None`。
pub fn parse_error(xml: &str) -> OssErrorBody {
    OssErrorBody {
        code: first_tag(xml, "Code"),
        message: first_tag(xml, "Message"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://doc.oss-cn-hangzhou.aliyuncs.com">
  <Name>media-home-storage</Name>
  <Prefix>originals/</Prefix>
  <MaxKeys>2</MaxKeys>
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>token-2</NextContinuationToken>
  <Contents>
    <Key>originals/2026/12/01JB</Key>
    <LastModified>2026-12-07T08:00:00.000Z</LastModified>
    <ETag>"F61A"</ETag>
    <Size>1024</Size>
  </Contents>
  <Contents>
    <Key>originals/2026/12/a&amp;b.jpg</Key>
    <Size>2048</Size>
  </Contents>
</ListBucketResult>"#;

    #[test]
    fn parses_keys_sizes_and_pagination() {
        let page = parse_list(SAMPLE);
        assert_eq!(page.keys.len(), 2);
        assert_eq!(page.keys[0].key, "originals/2026/12/01JB");
        assert_eq!(page.keys[0].size, 1024);
        assert_eq!(page.keys[1].key, "originals/2026/12/a&b.jpg");
        assert_eq!(page.keys[1].size, 2048);
        assert!(page.is_truncated);
        assert_eq!(page.next_token.as_deref(), Some("token-2"));
    }

    #[test]
    fn empty_result_is_not_truncated() {
        let xml = "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>";
        let page = parse_list(xml);
        assert!(page.keys.is_empty());
        assert!(!page.is_truncated);
        assert_eq!(page.next_token, None);
    }

    #[test]
    fn unescapes_the_five_entities() {
        assert_eq!(unescape("a&amp;b&lt;c&gt;d&quot;e&apos;f"), "a&b<c>d\"e'f");
        assert_eq!(unescape("a&nbsp;b"), "a&nbsp;b");
        assert_eq!(unescape("a & b"), "a & b");
    }

    #[test]
    fn parses_error_bodies() {
        let xml = "<Error><Code>SignatureDoesNotMatch</Code><Message>signature mismatch</Message></Error>";
        let error = parse_error(xml);
        assert_eq!(error.code.as_deref(), Some("SignatureDoesNotMatch"));
        assert_eq!(error.message.as_deref(), Some("signature mismatch"));
    }

    #[test]
    fn malformed_input_does_not_panic() {
        for xml in [
            "",
            "<ListBucketResult>",
            "<Contents><Key>a</Key>",
            "<Contents></Contents>",
        ] {
            let _ = parse_list(xml);
            let _ = parse_error(xml);
        }
    }
}
