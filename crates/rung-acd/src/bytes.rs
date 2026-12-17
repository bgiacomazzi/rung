//! Bounds-checked reads. Every offset in an ACD comes from the file, so
//! nothing here indexes or slices without a check. The little-endian
//! numbers are read by `rung_safe::bytes`; the text forms are the ACD's own.

pub(crate) use rung_safe::bytes::{span, u16_at, u32_at};

/// Everything from `offset` on; empty when `offset` is past the end.
pub(crate) fn tail(bytes: &[u8], offset: usize) -> &[u8] {
    bytes.get(offset..).unwrap_or(&[])
}

/// UTF-16LE text up to the first NUL code unit (or the end). Unpaired
/// surrogates become U+FFFD.
pub(crate) fn utf16_until_nul(bytes: &[u8]) -> String {
    let units = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// All of `bytes` as UTF-16LE with trailing NULs removed.
pub(crate) fn utf16_trimmed(bytes: &[u8]) -> String {
    let units = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
    let text: String = char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    text.trim_end_matches('\0').to_string()
}

/// Bytes up to the first NUL as UTF-8, invalid sequences replaced.
pub(crate) fn utf8_until_nul(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(bytes.get(..end).unwrap_or(&[])).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stop_at_the_end() {
        let bytes = [1u8, 2, 3, 4, 5];
        assert_eq!(u16_at(&bytes, 0), Some(0x0201));
        assert_eq!(u16_at(&bytes, 4), None);
        assert_eq!(u32_at(&bytes, 1), Some(0x0504_0302));
        assert_eq!(u32_at(&bytes, 2), None);
        assert_eq!(u32_at(&bytes, usize::MAX), None);
        assert_eq!(span(&bytes, 3, 2), Some(&bytes[3..5]));
        assert_eq!(span(&bytes, 3, 3), None);
        assert_eq!(span(&bytes, usize::MAX, 2), None);
        assert_eq!(tail(&bytes, 4), &[5]);
        assert_eq!(tail(&bytes, 9), &[] as &[u8]);
    }

    #[test]
    fn text_is_decoded_leniently() {
        let name = [b'A', 0, b'b', 0, 0, 0, b'x', 0];
        assert_eq!(utf16_until_nul(&name), "Ab");
        assert_eq!(utf16_until_nul(&[b'A', 0, b'b']), "A");
        assert_eq!(utf16_until_nul(&[0x00, 0xd8, b'a', 0]), "\u{fffd}a");
        assert_eq!(utf16_trimmed(&[b'N', 0, b';', 0, 0, 0, 0, 0]), "N;");
        assert_eq!(utf8_until_nul(b"abc\0def"), "abc");
        assert_eq!(utf8_until_nul(&[0xff, b'a']), "\u{fffd}a");
    }
}
