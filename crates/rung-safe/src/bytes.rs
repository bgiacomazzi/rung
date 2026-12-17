//! Bounds-checked little-endian reads from a byte slice.
//!
//! Offsets and lengths in a binary project file come from the file, so
//! nothing here indexes without a check or adds without one. A read that
//! does not fit is `None`, never a panic.

/// `len` bytes from `offset`, or `None` when they are not all there.
pub fn span(bytes: &[u8], offset: usize, len: usize) -> Option<&[u8]> {
    bytes.get(offset..offset.checked_add(len)?)
}

/// The `N` bytes at `offset` as an array.
fn array<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
    span(bytes, offset, N)?.try_into().ok()
}

/// `u16` at `offset`, or `None` when the slice is too short.
pub fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    array(bytes, offset).map(u16::from_le_bytes)
}

/// `u32` at `offset`, or `None` when the slice is too short.
pub fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    array(bytes, offset).map(u32::from_le_bytes)
}

/// `u64` at `offset`, or `None` when the slice is too short.
pub fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    array(bytes, offset).map(u64::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stop_at_the_end() {
        let bytes = [1u8, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(u16_at(&bytes, 0), Some(0x0201));
        assert_eq!(u16_at(&bytes, 7), Some(0x0908));
        assert_eq!(u16_at(&bytes, 8), None);
        assert_eq!(u32_at(&bytes, 1), Some(0x0504_0302));
        assert_eq!(u32_at(&bytes, 6), None);
        assert_eq!(u64_at(&bytes, 1), Some(0x0908_0706_0504_0302));
        assert_eq!(u64_at(&bytes, 2), None);
        assert_eq!(u16_at(&bytes, usize::MAX), None);
        assert_eq!(u32_at(&bytes, usize::MAX - 1), None);
        assert_eq!(u64_at(&bytes, usize::MAX - 3), None);
        assert_eq!(span(&bytes, 7, 2), Some(&bytes[7..9]));
        assert_eq!(span(&bytes, 7, 3), None);
        assert_eq!(span(&bytes, usize::MAX, 2), None);
        assert_eq!(span(&bytes, 4, usize::MAX), None);
    }
}
