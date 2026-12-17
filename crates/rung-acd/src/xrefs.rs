//! `XRefs.Dat`: the project's own cross-reference table.
//!
//! After the header records come entries of 46 bytes (38 up to version 12): `u16` state (0 for a live
//! entry), referencer id `u32` at 2, referencee id `u32` at 6. When the referencer is the
//! id of a rung's text region, the referencees are the objects the rung
//! names. The reader does not build anything from this table. It is read
//! only to check what was recovered against a second record in the same file.

use crate::bytes::{span, u16_at, u32_at};
use crate::dat::MAGIC_FEFE;
use std::collections::{HashMap, HashSet};

/// Entry sizes: versions up to 12, and later ones.
const ENTRY_LENS: [usize; 2] = [38, 46];

/// Referencer id to the ids it references.
#[derive(Debug, Default)]
pub(crate) struct XRefs {
    by_referencer: HashMap<u32, HashSet<u32>>,
    pub(crate) entries: usize,
}

impl XRefs {
    /// Reads an `XRefs.Dat` member. `None` when the header is not the shape
    /// this reader knows.
    pub(crate) fn parse(dat: &[u8]) -> Option<Self> {
        let end = dat.len();
        let mut position = u32_at(dat, 12)? as usize;
        // Header records come first; how many differs by version (three in
        // most files, four in some from version 36 on). The first one is as
        // long as one entry: 38 bytes up to version 12, 46 after.
        let mut entry_len = None;
        while u16_at(dat, position) == Some(MAGIC_FEFE) {
            let length = u32_at(dat, position.checked_add(2)?)? as usize;
            if length < 6 {
                return None;
            }
            entry_len.get_or_insert(length);
            position = position.checked_add(length)?;
        }
        let entry_len = entry_len.filter(|length| ENTRY_LENS.contains(length))?;
        let mut out = XRefs::default();
        while position.checked_add(entry_len)? <= end {
            let entry = span(dat, position, entry_len)?;
            position += entry_len;
            // Unused space after the entries is zero.
            if entry.iter().all(|byte| *byte == 0) {
                continue;
            }
            if u16_at(entry, 0) != Some(0) {
                continue;
            }
            let (Some(from), Some(to)) = (u32_at(entry, 2), u32_at(entry, 6)) else {
                continue;
            };
            out.entries += 1;
            out.by_referencer.entry(from).or_default().insert(to);
        }
        Some(out)
    }

    /// What `referencer` references; `None` when it has no entry at all.
    pub(crate) fn of(&self, referencer: u32) -> Option<&HashSet<u32>> {
        self.by_referencer.get(&referencer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(entries: &[(u16, u32, u32)]) -> Vec<u8> {
        sized(46, 3, entries)
    }

    /// A table whose entries are `entry_len` long, after `headers` records.
    fn sized(entry_len: usize, headers: usize, entries: &[(u16, u32, u32)]) -> Vec<u8> {
        let mut out = vec![0u8; 32];
        for index in 0..headers {
            // The first header record is as long as an entry.
            let length = if index == 0 { entry_len } else { 10 };
            out.extend_from_slice(&MAGIC_FEFE.to_le_bytes());
            out.extend_from_slice(&(length as u32).to_le_bytes());
            out.extend_from_slice(&vec![0; length - 6]);
        }
        for (state, from, to) in entries {
            let mut entry = vec![0xEEu8; entry_len];
            entry[0..2].copy_from_slice(&state.to_le_bytes());
            entry[2..6].copy_from_slice(&from.to_le_bytes());
            entry[6..10].copy_from_slice(&to.to_le_bytes());
            out.extend_from_slice(&entry);
        }
        out.extend_from_slice(&[0u8; 100]);
        out[12..16].copy_from_slice(&32u32.to_le_bytes());
        out
    }

    #[test]
    fn the_older_entry_size_and_a_fourth_header_record_are_read() {
        let old = XRefs::parse(&sized(38, 3, &[(0, 7, 1), (0, 7, 2), (0, 8, 1)])).unwrap();
        assert_eq!(old.entries, 3);
        assert_eq!(old.of(7).unwrap().len(), 2);
        let four = XRefs::parse(&sized(46, 4, &[(0, 7, 1), (0, 8, 1)])).unwrap();
        assert_eq!(four.entries, 2);
        // An entry size never seen is not guessed at.
        assert!(XRefs::parse(&sized(40, 3, &[(0, 7, 1)])).is_none());
    }

    #[test]
    fn live_entries_are_grouped_by_referencer() {
        let dat = table(&[(0, 7, 1), (0, 7, 2), (0xFFFF, 7, 3), (0, 8, 1)]);
        let xrefs = XRefs::parse(&dat).unwrap();
        assert_eq!(xrefs.entries, 3);
        assert_eq!(xrefs.of(7).unwrap().len(), 2);
        assert!(xrefs.of(7).unwrap().contains(&2));
        assert!(!xrefs.of(7).unwrap().contains(&3));
        assert!(xrefs.of(9).is_none());
    }

    #[test]
    fn a_strange_header_is_not_read() {
        assert!(XRefs::parse(&[]).is_none());
        assert!(XRefs::parse(&[0u8; 64]).is_none());
        let mut dat = table(&[(0, 1, 2)]);
        dat.truncate(dat.len() - 103);
        assert_eq!(XRefs::parse(&dat).unwrap().entries, 0);
    }
}
