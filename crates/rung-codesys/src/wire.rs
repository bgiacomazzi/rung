//! Reading bytes nobody trusts: every read is checked against what is left.

use std::cell::Cell;
use std::fmt;

/// Why a member could not be decoded. The message is for a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bad(pub String);

impl Bad {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Bad(message.into())
    }
}

impl fmt::Display for Bad {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub(crate) type Res<T> = Result<T, Bad>;

/// The bytes that one thing being decoded (the values of a member, a
/// table) may take in memory while it is held.
///
/// Decoded values and tables are larger than the bytes they are read from:
/// a count of a few bytes can ask for a list of that many values. Room is
/// made here before anything is allocated, so a count there is no room for
/// is refused while it is still a number.
///
/// The room starts as what is left of the project's [`Allowance`] and is
/// not taken from it: a member's values are dropped again when the member
/// has been read. What stays (text that is kept, the shared tables) is
/// taken from the allowance by whoever keeps it. Running out of room spends
/// the allowance for good, like a take that does not fit: the project is
/// then too large, not damaged.
#[derive(Debug)]
pub(crate) struct Room<'a> {
    left: u64,
    allowance: &'a Allowance,
}

impl<'a> Room<'a> {
    pub(crate) fn within(allowance: &'a Allowance) -> Self {
        Self {
            left: allowance.left(),
            allowance,
        }
    }

    /// Makes room for `count` things of `each` bytes.
    pub(crate) fn reserve(&mut self, count: usize, each: usize) -> Res<()> {
        let bytes = (count as u64).saturating_mul(each as u64);
        match self.left.checked_sub(bytes) {
            Some(left) => {
                self.left = left;
                Ok(())
            }
            None => {
                self.allowance.spend();
                Err(Bad::new(
                    "the project expands to more than the size allowed",
                ))
            }
        }
    }

    pub(crate) fn left(&self) -> u64 {
        self.left
    }
}

/// What reading one project may still expand, in bytes.
///
/// A project stores each string once and refers to it by number, so a few
/// bytes of a member can stand for a megabyte of text, as often as the
/// member likes. Every such reference, and every line written out for
/// content that is kept as text, is taken from this before it is copied.
/// Once a take fails the project is refused as too large.
#[derive(Debug)]
pub struct Allowance {
    total: u64,
    left: Cell<u64>,
    spent: Cell<bool>,
}

impl Allowance {
    pub fn new(bytes: u64) -> Self {
        Self {
            total: bytes,
            left: Cell::new(bytes),
            spent: Cell::new(false),
        }
    }

    /// The whole allowance, for a message.
    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn left(&self) -> u64 {
        self.left.get()
    }

    /// Takes `bytes`. False when that much is not left; the allowance is
    /// then spent for good.
    pub fn take(&self, bytes: usize) -> bool {
        match self.left.get().checked_sub(bytes as u64) {
            Some(left) if !self.spent.get() => {
                self.left.set(left);
                true
            }
            _ => {
                self.spent.set(true);
                false
            }
        }
    }

    /// True once a take has failed.
    pub fn is_spent(&self) -> bool {
        self.spent.get()
    }

    /// Spends the allowance for good, as a take that does not fit does.
    pub(crate) fn spend(&self) {
        self.spent.set(true);
    }
}

/// A position in a byte slice.
#[derive(Debug, Clone)]
pub(crate) struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    pub(crate) fn is_done(&self) -> bool {
        self.at == self.bytes.len()
    }

    pub(crate) fn take(&mut self, count: usize) -> Res<&'a [u8]> {
        let end = self
            .at
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len());
        let Some(end) = end else {
            return Err(Bad::new("the data ends inside a value"));
        };
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    pub(crate) fn byte(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }

    /// An unsigned number in groups of seven bits, low group first, at most
    /// 32 bits.
    pub(crate) fn varint(&mut self) -> Res<u32> {
        let mut value: u32 = 0;
        for shift in [0u32, 7, 14, 21, 28] {
            let byte = self.byte()?;
            let group = u32::from(byte & 0x7f);
            if shift == 28 && group > 0x0f {
                return Err(Bad::new("a number is larger than 32 bits"));
            }
            value |= group << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(Bad::new("a number is longer than five bytes"))
    }

    /// A count of things that each take at least `each` bytes: refused when
    /// what is left of the data could not hold them.
    pub(crate) fn count(&mut self, each: usize) -> Res<usize> {
        let count = self.varint()? as usize;
        if count.saturating_mul(each.max(1)) > self.remaining() {
            return Err(Bad::new("a count is larger than the data that follows it"));
        }
        Ok(count)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Res<[u8; N]> {
        let slice = self.take(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        Ok(out)
    }

    pub(crate) fn u32(&mut self) -> Res<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_are_low_group_first_and_bounded() {
        let mut cursor = Cursor::new(&[0x82, 0xb4, 0x01, 0x7f]);
        assert_eq!(cursor.varint().unwrap(), 23042);
        assert_eq!(cursor.varint().unwrap(), 127);
        assert!(cursor.varint().is_err());
        assert!(Cursor::new(&[0xff, 0xff, 0xff, 0xff, 0x7f])
            .varint()
            .is_err());
        assert!(Cursor::new(&[0xff, 0xff, 0xff, 0xff, 0xff, 0x01])
            .varint()
            .is_err());
        assert_eq!(
            Cursor::new(&[0xff, 0xff, 0xff, 0xff, 0x0f])
                .varint()
                .unwrap(),
            u32::MAX
        );
    }

    #[test]
    fn an_allowance_is_spent_for_good_by_the_take_that_does_not_fit() {
        let allowance = Allowance::new(10);
        assert!(allowance.take(4) && allowance.take(6));
        assert!(!allowance.is_spent());
        assert!(allowance.take(0));
        assert!(!allowance.take(1));
        assert!(allowance.is_spent() && !allowance.take(0));
        assert_eq!((allowance.total(), allowance.left()), (10, 0));
    }

    #[test]
    fn room_is_made_before_it_is_used() {
        let allowance = Allowance::new(100);
        let mut room = Room::within(&allowance);
        assert!(room.reserve(4, 20).is_ok());
        assert_eq!(room.left(), 20);
        // Room is not taken from the allowance.
        assert_eq!(allowance.left(), 100);
        assert!(!allowance.is_spent());
        // No room: the allowance is spent for good.
        assert!(room.reserve(3, 7).is_err());
        assert_eq!(room.left(), 20);
        assert!(allowance.is_spent() && !allowance.take(1));
        // A product past the largest number is too much, not a small number.
        assert!(Room::within(&Allowance::new(u64::from(u32::MAX)))
            .reserve(usize::MAX, usize::MAX)
            .is_err());
    }

    #[test]
    fn a_count_cannot_promise_more_than_is_there() {
        let mut cursor = Cursor::new(&[0x03, 1, 2, 3]);
        assert_eq!(cursor.count(1).unwrap(), 3);
        let mut cursor = Cursor::new(&[0x03, 1, 2, 3]);
        assert!(cursor.count(2).is_err());
        let mut cursor = Cursor::new(&[0xff, 0xff, 0xff, 0xff, 0x0f]);
        assert!(cursor.count(1).is_err());
    }
}
