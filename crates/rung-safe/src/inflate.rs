//! Bounded decompression, in memory only.
//!
//! Nothing here writes to disk. Every function takes the largest expanded size
//! it may produce and stops with [`SafeError::TooLarge`] as soon as the data
//! goes past it, so a small file cannot be made to fill memory.

use crate::SafeError;
use std::io::Read;

/// True when the bytes start with the gzip magic number `1f 8b`.
pub fn is_gzip(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b])
}

fn read_bounded(mut reader: impl Read, max_expanded: u64) -> Result<Vec<u8>, SafeError> {
    let mut out = Vec::new();
    let mut limited = (&mut reader).take(max_expanded.saturating_add(1));
    limited
        .read_to_end(&mut out)
        .map_err(|error| SafeError::Compressed {
            message: error.to_string(),
        })?;
    if out.len() as u64 > max_expanded {
        return Err(SafeError::TooLarge {
            what: "expanded data",
            limit: max_expanded,
        });
    }
    Ok(out)
}

/// Expands one gzip member to at most `max_expanded` bytes.
pub fn gunzip(bytes: &[u8], max_expanded: u64) -> Result<Vec<u8>, SafeError> {
    read_bounded(flate2::read::GzDecoder::new(bytes), max_expanded)
}

/// Expands a zlib stream to at most `max_expanded` bytes.
pub fn inflate_zlib(bytes: &[u8], max_expanded: u64) -> Result<Vec<u8>, SafeError> {
    read_bounded(flate2::read::ZlibDecoder::new(bytes), max_expanded)
}

/// Expands a raw deflate stream to at most `max_expanded` bytes.
pub fn inflate_raw(bytes: &[u8], max_expanded: u64) -> Result<Vec<u8>, SafeError> {
    read_bounded(flate2::read::DeflateDecoder::new(bytes), max_expanded)
}

/// A running allowance for an archive: how many members and how many
/// expanded bytes in total.
///
/// ```
/// use rung_safe::inflate::Budget;
/// let mut budget = Budget::new(2, 100);
/// budget.admit(60).unwrap();
/// assert_eq!(budget.remaining_bytes(), 40);
/// assert!(budget.admit(41).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Budget {
    max_members: usize,
    max_total_bytes: u64,
    members: usize,
    total_bytes: u64,
}

impl Budget {
    /// A budget of `max_members` members and `max_total_bytes` expanded bytes.
    pub fn new(max_members: usize, max_total_bytes: u64) -> Self {
        Self {
            max_members,
            max_total_bytes,
            members: 0,
            total_bytes: 0,
        }
    }

    /// Checks a member count declared by an archive before any member is read.
    pub fn check_member_count(&self, declared: usize) -> Result<(), SafeError> {
        if declared > self.max_members {
            return Err(SafeError::TooManyMembers {
                limit: self.max_members,
            });
        }
        Ok(())
    }

    /// Bytes still allowed.
    pub fn remaining_bytes(&self) -> u64 {
        self.max_total_bytes - self.total_bytes
    }

    /// Members admitted so far.
    pub fn members(&self) -> usize {
        self.members
    }

    /// Counts one member of `size` expanded bytes against the budget.
    pub fn admit(&mut self, size: u64) -> Result<(), SafeError> {
        if self.members >= self.max_members {
            return Err(SafeError::TooManyMembers {
                limit: self.max_members,
            });
        }
        if size > self.remaining_bytes() {
            return Err(SafeError::TooLarge {
                what: "expanded data",
                limit: self.max_total_bytes,
            });
        }
        self.members += 1;
        self.total_bytes += size;
        Ok(())
    }

    /// Expands one gzip member within what is left of the budget and counts it.
    pub fn gunzip(&mut self, bytes: &[u8]) -> Result<Vec<u8>, SafeError> {
        if self.members >= self.max_members {
            return Err(SafeError::TooManyMembers {
                limit: self.max_members,
            });
        }
        let out = gunzip(bytes, self.remaining_bytes()).map_err(|error| match error {
            SafeError::TooLarge { what, .. } => SafeError::TooLarge {
                what,
                limit: self.max_total_bytes,
            },
            other => other,
        })?;
        self.admit(out.len() as u64)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
    use flate2::Compression;
    use std::io::Write;

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn round_trips() {
        let data = b"XIC(a)OTE(b);".repeat(10);
        assert!(is_gzip(&gz(&data)));
        assert_eq!(gunzip(&gz(&data), 1000).unwrap(), data);
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(&data).unwrap();
        assert_eq!(inflate_zlib(&z.finish().unwrap(), 1000).unwrap(), data);
        let mut d = DeflateEncoder::new(Vec::new(), Compression::default());
        d.write_all(&data).unwrap();
        assert_eq!(inflate_raw(&d.finish().unwrap(), 1000).unwrap(), data);
    }

    #[test]
    fn exact_limit_is_allowed_one_more_is_not() {
        let data = vec![7u8; 4096];
        assert_eq!(gunzip(&gz(&data), 4096).unwrap().len(), 4096);
        assert_eq!(
            gunzip(&gz(&data), 4095).unwrap_err(),
            SafeError::TooLarge {
                what: "expanded data",
                limit: 4095
            }
        );
    }

    #[test]
    fn a_bomb_stops_at_the_cap() {
        // 16 MB of zeros compresses to a few kilobytes. The cap is 1 MB.
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&vec![0u8; 16 * 1024 * 1024]).unwrap();
        let bomb = encoder.finish().unwrap();
        assert!(bomb.len() < 200 * 1024);
        let error = gunzip(&bomb, 1024 * 1024).unwrap_err();
        assert!(matches!(error, SafeError::TooLarge { .. }));
    }

    #[test]
    fn damaged_data_is_an_error() {
        assert!(matches!(
            gunzip(b"not gzip at all", 100),
            Err(SafeError::Compressed { .. })
        ));
        let mut cut = gz(b"hello hello hello hello");
        cut.truncate(cut.len() - 6);
        assert!(gunzip(&cut, 100).is_err());
        assert!(gunzip(&[], 100).is_err());
        assert!(inflate_zlib(&[0xff, 0xff, 0xff], 100).is_err());
    }

    #[test]
    fn budget_caps_members_and_total() {
        let mut budget = Budget::new(2, 100);
        assert!(budget.check_member_count(2).is_ok());
        assert_eq!(
            budget.check_member_count(3).unwrap_err(),
            SafeError::TooManyMembers { limit: 2 }
        );
        assert_eq!(budget.gunzip(&gz(&[1u8; 60])).unwrap().len(), 60);
        assert!(matches!(
            budget.gunzip(&gz(&[1u8; 60])),
            Err(SafeError::TooLarge { limit: 100, .. })
        ));
        assert_eq!(budget.gunzip(&gz(&[1u8; 40])).unwrap().len(), 40);
        assert_eq!(budget.members(), 2);
        assert_eq!(
            budget.gunzip(&gz(&[])).unwrap_err(),
            SafeError::TooManyMembers { limit: 2 }
        );
    }
}
