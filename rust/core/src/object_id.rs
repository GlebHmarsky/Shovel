//! Git object ids as text: 40 hex digits for SHA-1 repositories, 64 for SHA-256.
//! Every check accepts either letter case; callers that need lowercase say so.

use std::ops::RangeBounds;

/// A full object id: 40 or 64 hex digits.
pub fn is_full(value: impl AsRef<[u8]>) -> bool {
    let value = value.as_ref();
    matches!(value.len(), 40 | 64) && is_hex(value)
}

/// Hex digits whose count lies in `len`, such as an abbreviated id (`4..`).
pub fn is_hex_len(value: impl AsRef<[u8]>, len: impl RangeBounds<usize>) -> bool {
    let value = value.as_ref();
    len.contains(&value.len()) && is_hex(value)
}

/// Only hex digits; true for an empty value.
pub fn is_hex(value: impl AsRef<[u8]>) -> bool {
    value.as_ref().iter().all(u8::is_ascii_hexdigit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_full_ids_of_both_formats_and_abbreviations_by_length() {
        let sha1 = "0123456789abcdefABCDEF0123456789abcdef01";
        let sha256 = "a".repeat(64);
        assert!(is_full(sha1) && is_full(&sha256) && is_full(sha1.as_bytes()));
        for bad in ["", &sha1[..39], &format!("{sha1}0"), &"a".repeat(63), &"a".repeat(65)] {
            assert!(!is_full(bad), "{bad}");
        }
        assert!(!is_full(sha1.replace('0', "g")) && !is_full(sha1.replace('0', " ")));
        assert!(!is_full(format!("+{}", &sha1[1..])));

        assert!(is_hex_len("abcd", 4..) && is_hex_len("ABCDEF1", 4..=128));
        assert!(!is_hex_len("abc", 4..) && !is_hex_len("a".repeat(129), 4..=128));
        assert!(!is_hex_len("", 1..) && is_hex_len("0", 1..));
        assert!(!is_hex_len("abcz", 4..));
        assert!(is_hex("") && is_hex("09afAF") && !is_hex("0x1"));
    }
}
