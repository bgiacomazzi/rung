//! The record framing shared by every `.Dat` member.
//!
//! Layout: a header of `u32` words, of which word 3 is the offset
//! of the first record; then records of `u16` magic, `u32` length (counting
//! those six bytes), body.
//!
//! Word 2 is not the end of the records. In files that were edited after
//! their last compaction, records lie past it (a controller's whole tag
//! collection can), so the walk goes on for as long
//! as the bytes frame as records.

use crate::bytes::{span, u16_at, u32_at};

/// A header record.
pub(crate) const MAGIC_FEFE: u16 = 0xFEFE;
/// The usual record.
pub(crate) const MAGIC_FAFA: u16 = 0xFAFA;
/// The second record shape in `Comps.Dat`.
pub(crate) const MAGIC_FDFD: u16 = 0xFDFD;
/// Another shape; skipped.
pub(crate) const MAGIC_FBBF: u16 = 0xFBBF;

const RECORD_HEAD: usize = 6;

/// One record: its magic and the bytes after the six-byte head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Record<'a> {
    pub(crate) magic: u16,
    pub(crate) body: &'a [u8],
}

/// Walks the records of one `.Dat` member. Stops quietly at the first thing
/// that is not a record; a damaged tail loses records, it does not fail.
pub(crate) fn records(dat: &[u8]) -> Records<'_> {
    let position = u32_at(dat, 12).map_or(usize::MAX, |first| first as usize);
    Records {
        dat,
        position,
        end: dat.len(),
    }
}

/// The record count the header states (word 5).
pub(crate) fn stated_records(dat: &[u8]) -> Option<u32> {
    u32_at(dat, 20)
}

/// Iterator returned by [`records`].
#[derive(Debug)]
pub(crate) struct Records<'a> {
    dat: &'a [u8],
    position: usize,
    end: usize,
}

impl<'a> Iterator for Records<'a> {
    type Item = Record<'a>;

    fn next(&mut self) -> Option<Record<'a>> {
        let magic = u16_at(self.dat, self.position)?;
        if !matches!(magic, MAGIC_FEFE | MAGIC_FAFA | MAGIC_FDFD | MAGIC_FBBF) {
            return None;
        }
        let length = u32_at(self.dat, self.position.checked_add(2)?)? as usize;
        if length < RECORD_HEAD {
            return None;
        }
        let next = self.position.checked_add(length)?;
        if next > self.end {
            return None;
        }
        let body = span(self.dat, self.position + RECORD_HEAD, length - RECORD_HEAD)?;
        self.position = next;
        Some(Record { magic, body })
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! Builds `.Dat` members for unit tests.
    use super::*;

    /// A `.Dat` member holding `records` (magic, body).
    pub(crate) fn dat(records: &[(u16, Vec<u8>)]) -> Vec<u8> {
        let first = 32usize;
        let mut out = vec![0u8; first];
        for (magic, body) in records {
            out.extend_from_slice(&magic.to_le_bytes());
            out.extend_from_slice(&((body.len() + RECORD_HEAD) as u32).to_le_bytes());
            out.extend_from_slice(body);
        }
        let last = (out.len() - 1) as u32;
        out[8..12].copy_from_slice(&last.to_le_bytes());
        out[12..16].copy_from_slice(&(first as u32).to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testing::dat;
    use super::*;

    #[test]
    fn records_are_walked_in_order() {
        let file = dat(&[
            (MAGIC_FEFE, vec![1]),
            (MAGIC_FAFA, vec![2, 3]),
            (MAGIC_FDFD, vec![]),
        ]);
        let got: Vec<(u16, Vec<u8>)> = records(&file).map(|r| (r.magic, r.body.to_vec())).collect();
        assert_eq!(
            got,
            vec![
                (MAGIC_FEFE, vec![1]),
                (MAGIC_FAFA, vec![2, 3]),
                (MAGIC_FDFD, vec![])
            ]
        );
    }

    #[test]
    fn records_past_header_word_two_are_walked() {
        let mut file = dat(&[(MAGIC_FAFA, vec![1; 4]), (MAGIC_FAFA, vec![2; 4])]);
        // Word 2 points at the end of the first record only.
        file[8..12].copy_from_slice(&(32u32 + 10 - 1).to_le_bytes());
        // Then bytes that are not a record.
        file.extend_from_slice(&[0u8; 12]);
        assert_eq!(records(&file).count(), 2);
    }

    #[test]
    fn damage_ends_the_walk() {
        assert_eq!(records(&[]).count(), 0);
        assert_eq!(records(&[0u8; 16]).count(), 0);
        let mut file = dat(&[(MAGIC_FAFA, vec![9; 4]), (MAGIC_FAFA, vec![9; 4])]);
        // A length that runs past the end.
        let second = 32 + 10;
        file[second + 2..second + 6].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(records(&file).count(), 1);
        // A length too small to move forward must not loop for ever.
        file[second + 2..second + 6].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(records(&file).count(), 1);
        // A first-record offset past the end.
        file[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(records(&file).count(), 0);
    }
}
