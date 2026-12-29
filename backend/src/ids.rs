//! 对象 id。
//!
//! 形状与 ULID 相同：26 个 Crockford base32 字符，前 10 位编码 48 位毫秒时间戳，
//! 其余 16 位是随机数。**不保证同一毫秒内单调递增**——我们的排序键是
//! `COALESCE(taken_at, created_at)`，id 只在同一时间戳内做次序（#8），
//! 所以单调性用不上，而随机后缀能让并发上传不互相冲突。

const CROCKFORD: [u8; 32] = *b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const ID_LEN: usize = 26;

/// 生成对象 id 时无法从操作系统取得随机熵。
#[derive(Debug)]
pub struct IdError;

impl std::fmt::Display for IdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("failed to get randomness from the OS")
    }
}

impl std::error::Error for IdError {}

/// 生成对象 id：前 6 字节编码 `now_ms`（负值按 0 钳制），后 10 字节取 OS 随机数，
/// 整体编码为 26 位 Crockford base32，形状与 ULID 相同。
///
/// # Errors
///
/// `getrandom` 失败（系统随机源不可用）时返回 [`IdError`]。
pub fn new_id(now_ms: i64) -> Result<String, IdError> {
    let mut random = [0u8; 10];
    getrandom::getrandom(&mut random).map_err(|_| IdError)?;
    Ok(from_parts(now_ms, &random))
}

fn from_parts(now_ms: i64, random: &[u8; 10]) -> String {
    let mut bytes = [0u8; 16];
    let timestamp = (now_ms.max(0) as u64) & 0xffff_ffff_ffff;
    bytes[..6].copy_from_slice(&timestamp.to_be_bytes()[2..]);
    bytes[6..].copy_from_slice(random);
    encode(bytes)
}

fn encode(bytes: [u8; 16]) -> String {
    let value = u128::from_be_bytes(bytes);
    let mut out = String::with_capacity(ID_LEN);
    for index in 0..ID_LEN {
        let shift = 5 * (ID_LEN - 1 - index);
        // 26 × 5 = 130 位，而值只有 128 位：最高那一位永远补 0。
        let digit = if shift >= 128 {
            0
        } else {
            ((value >> shift) & 0x1f) as usize
        };
        out.push(char::from(CROCKFORD[digit]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(seed: u8) -> [u8; 10] {
        [seed; 10]
    }

    #[test]
    fn has_ulid_shape() {
        let id = from_parts(1_767_225_600_000, &fixed(0));
        assert_eq!(id.len(), ID_LEN);
        assert!(
            id.bytes().all(|b| CROCKFORD.contains(&b)),
            "invalid character: {id}"
        );
    }

    #[test]
    fn first_char_is_limited_to_three_bits() {
        // 128 位值塞进 130 位的空间，首位只能取 0..7，也就是 '0'..'7'。
        for seed in 0..=255u8 {
            let id = from_parts(1_767_225_600_000, &fixed(seed));
            assert!(
                (b'0'..=b'7').contains(&id.as_bytes()[0]),
                "first char out of range: {id}"
            );
        }
    }

    #[test]
    fn sorts_by_timestamp_lexicographically() {
        let early = from_parts(1_000_000_000_000, &fixed(0));
        let late = from_parts(1_000_000_001_000, &fixed(0));
        assert!(early < late, "{early} must sort before {late}");
    }

    #[test]
    fn same_millisecond_differs_by_random_part() {
        let a = from_parts(1_767_225_600_000, &fixed(1));
        let b = from_parts(1_767_225_600_000, &fixed(2));
        assert_ne!(a, b);
    }

    #[test]
    fn negative_timestamp_is_clamped() {
        let id = from_parts(-5, &fixed(0));
        assert_eq!(id.len(), ID_LEN);
    }

    #[test]
    fn generated_ids_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..128 {
            assert!(seen.insert(new_id(1_767_225_600_000).unwrap()));
        }
    }
}
