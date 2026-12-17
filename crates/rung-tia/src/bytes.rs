//! Bounded little-endian reads. Every offset and length in a project file
//! is untrusted; nothing here indexes without a check or adds without one.

/// A byte range that can only be read inside its bounds.
#[derive(Debug, Clone, Copy)]
pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    /// Number of bytes.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// True when there are no bytes.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `len` bytes from `offset`, when they are all there.
    pub fn slice(&self, offset: usize, len: usize) -> Option<&'a [u8]> {
        rung_safe::bytes::span(self.0, offset, len)
    }

    /// Everything from `offset` on.
    pub fn from(&self, offset: usize) -> Option<&'a [u8]> {
        self.0.get(offset..)
    }

    /// One byte.
    pub fn u8(&self, offset: usize) -> Option<u8> {
        self.0.get(offset).copied()
    }

    /// A 16-bit number.
    pub fn u16(&self, offset: usize) -> Option<u16> {
        rung_safe::bytes::u16_at(self.0, offset)
    }

    /// A 32-bit number.
    pub fn u32(&self, offset: usize) -> Option<u32> {
        rung_safe::bytes::u32_at(self.0, offset)
    }

    /// A 64-bit number.
    pub fn u64(&self, offset: usize) -> Option<u64> {
        rung_safe::bytes::u64_at(self.0, offset)
    }

    /// A 32-bit number used as an offset or a length.
    pub fn size(&self, offset: usize) -> Option<usize> {
        self.u32(offset)
            .and_then(|value| usize::try_from(value).ok())
    }

    /// A number of 7 bits per byte, low group first, the high bit set on
    /// every byte but the last. Returns the value and the offset after it.
    /// More than five bytes is refused: no length in a file needs them.
    pub fn varint(&self, offset: usize) -> Option<(usize, usize)> {
        let mut value: u64 = 0;
        for index in 0..5 {
            let byte = self.u8(offset.checked_add(index)?)?;
            value |= u64::from(byte & 0x7f) << (7 * index);
            if byte & 0x80 == 0 {
                return Some((usize::try_from(value).ok()?, offset + index + 1));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stay_inside() {
        let bytes = Bytes(&[1, 2, 3, 4, 5]);
        assert_eq!(bytes.u32(0), Some(0x0403_0201));
        assert_eq!(bytes.u32(2), None);
        assert_eq!(bytes.u16(3), Some(0x0504));
        assert_eq!(bytes.slice(4, usize::MAX), None);
        assert_eq!(bytes.slice(usize::MAX, 2), None);
        assert_eq!(bytes.u8(5), None);
    }

    #[test]
    fn varints() {
        assert_eq!(Bytes(&[0x05]).varint(0), Some((5, 1)));
        assert_eq!(Bytes(&[0x81, 0x01]).varint(0), Some((129, 2)));
        assert_eq!(Bytes(&[0x80]).varint(0), None);
        assert_eq!(Bytes(&[0xff, 0xff, 0xff, 0xff, 0xff, 0x01]).varint(0), None);
    }
}
