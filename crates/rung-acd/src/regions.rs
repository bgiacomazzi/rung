//! `SbRegion.Dat` (the logic text) and `RegnLink.Dat` (which text belongs to
//! which routine, in what order).
//!
//! `SbRegion.Dat` `FA FA` body: `u32`
//! length, `u16`, region id `u32` at 6, a 41-byte ASCII kind at 10, text
//! length `u32` at 51, UTF-16LE text from 55. Kind `Rung NT` is one ladder
//! rung in neutral text; `REGION NT` is the compiled, ladder-like form of a
//! function block sheet, a chart or a structured text routine.
//!
//! `RegnLink.Dat`:
//! after the header records, 22-byte entries of a state byte (`FF` for a free
//! entry, which then holds the offset of the next free one; the header word
//! at 4 is the head of that list), a key at 6, owner id at 10, this region at 14, next
//! region at 18. The entry whose "this" equals the owner is the head of the
//! owner's chain; the chain ends at `FFFFFFFF`.
//!
//! The low 16 bits of the key at 6 are what `Comments.Dat` uses to name
//! a rung.

use crate::bytes::{span, u16_at, u32_at, utf16_trimmed, utf8_until_nul};
use crate::dat::{records, MAGIC_FAFA, MAGIC_FEFE};
use std::collections::{HashMap, HashSet};

const KIND_OFFSET: usize = 10;
const KIND_LEN: usize = 41;
const TEXT_LEN_OFFSET: usize = 51;
const TEXT_OFFSET: usize = 55;
const LINK_LEN: usize = 22;
const END_OF_CHAIN: u32 = 0xFFFF_FFFF;

/// Bytes at offset 1 of encrypted (source-protected) text.
const PROTECTED_MARK: [u8; 3] = [0xAA, 0x96, 0xAA];

/// The text stored for one region.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Region {
    /// `Rung NT`: a ladder rung with `@id@` references.
    pub(crate) rung: Option<String>,
    /// `REGION NT`: compiled form of non-ladder logic.
    pub(crate) compiled: Option<String>,
    /// The text is encrypted. It is never decoded.
    pub(crate) protected: bool,
}

/// All regions by id.
#[derive(Debug, Default)]
pub(crate) struct Regions {
    by_id: HashMap<u32, Region>,
}

impl Regions {
    /// Reads a `SbRegion.Dat` member.
    pub(crate) fn parse(dat: &[u8]) -> Self {
        let mut by_id: HashMap<u32, Region> = HashMap::new();
        for record in records(dat) {
            if record.magic != MAGIC_FAFA {
                continue;
            }
            let body = record.body;
            let (Some(id), Some(kind), Some(length)) = (
                u32_at(body, 6),
                span(body, KIND_OFFSET, KIND_LEN),
                u32_at(body, TEXT_LEN_OFFSET),
            ) else {
                continue;
            };
            let kind = utf8_until_nul(kind);
            if kind != "Rung NT" && kind != "REGION NT" {
                continue;
            }
            let Some(raw) = span(body, TEXT_OFFSET, length as usize) else {
                continue;
            };
            let region = by_id.entry(id).or_default();
            if raw.get(1..4) == Some(&PROTECTED_MARK[..]) {
                region.protected = true;
                continue;
            }
            let text = utf16_trimmed(raw);
            if kind == "Rung NT" {
                region.rung = Some(text);
            } else {
                region.compiled = Some(text);
            }
        }
        Self { by_id }
    }

    /// The region with this id.
    pub(crate) fn get(&self, id: u32) -> Option<&Region> {
        self.by_id.get(&id)
    }

    /// How many regions hold text.
    pub(crate) fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Ids of the regions that hold a ladder rung as readable text.
    pub(crate) fn rung_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.by_id
            .iter()
            .filter(|(_, region)| region.rung.is_some())
            .map(|(id, _)| *id)
    }

    /// Ids of the regions whose only text is stored encrypted. They may be
    /// rungs or structured text; nothing in the clear says which.
    pub(crate) fn closed_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.by_id
            .iter()
            .filter(|(_, region)| region.rung.is_none() && region.protected)
            .map(|(id, _)| *id)
    }
}

/// One step of an owner's chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Link {
    /// The region id.
    pub(crate) region: u32,
    /// The key `Comments.Dat` uses for this rung (low 16 bits).
    pub(crate) key: u16,
}

/// The ordered region chains of `RegnLink.Dat`.
#[derive(Debug, Default)]
pub(crate) struct Links {
    head: HashMap<u32, u32>,
    next: HashMap<(u32, u32), (u32, u16)>,
}

impl Links {
    /// Reads a `RegnLink.Dat` member. `None` when its header is not the
    /// shape this reader knows, so the caller can say so.
    pub(crate) fn parse(dat: &[u8]) -> Option<Self> {
        let pointer = u32_at(dat, 12)? as usize;
        if u16_at(dat, pointer)? != MAGIC_FEFE {
            return None;
        }
        let region = u32_at(dat, pointer.checked_add(2 + 16)?)? as usize;
        if u16_at(dat, region)? != MAGIC_FEFE {
            return None;
        }
        let header = u32_at(dat, region.checked_add(2)?)? as usize;
        let mut position = region.checked_add(header)?;
        // The entries run to the end of the member. The header's entry
        // counts say how many are live, not where the area ends: free
        // entries lie between live ones, and in a file that has been edited
        // a lot most of the area is free. Unused space is zero.
        let fits = dat.len().saturating_sub(position) / LINK_LEN;

        let mut links = Links::default();
        for _ in 0..fits {
            let Some(entry) = span(dat, position, LINK_LEN) else {
                break;
            };
            position += LINK_LEN;
            // A free entry starts with FF and a pointer to the next free one.
            let free = entry.first() == Some(&0xFF);
            let key = u16_at(entry, 6).unwrap_or(0);
            let owner = u32_at(entry, 10).unwrap_or(END_OF_CHAIN);
            let this = u32_at(entry, 14).unwrap_or(END_OF_CHAIN);
            let next = u32_at(entry, 18).unwrap_or(END_OF_CHAIN);
            let blank = entry.iter().all(|byte| *byte == 0);
            if free || blank || owner == END_OF_CHAIN {
                continue;
            }
            if this == owner {
                links.head.insert(owner, next);
            } else {
                links.next.insert((owner, this), (next, key));
            }
        }
        Some(links)
    }

    /// Whether `owner` has a chain at all (it may be empty).
    pub(crate) fn has(&self, owner: u32) -> bool {
        self.head.contains_key(&owner)
    }

    /// The regions of `owner` in order. A loop in the file ends the chain.
    pub(crate) fn chain(&self, owner: u32) -> Vec<Link> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut current = self.head.get(&owner).copied().unwrap_or(END_OF_CHAIN);
        while current != END_OF_CHAIN && seen.insert(current) {
            let (next, key) = self
                .next
                .get(&(owner, current))
                .copied()
                .unwrap_or((END_OF_CHAIN, 0));
            out.push(Link {
                region: current,
                key,
            });
            current = next;
        }
        out
    }
}

/// The `Region Map` object: the older record of rung order, used only when
/// `RegnLink.Dat` cannot be read. Entries of routine id, order, sequence,
/// region id from payload offset 0x4E.
pub(crate) fn region_map(payload: &[u8]) -> HashMap<u32, Vec<u32>> {
    let mut rows: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    let stated = u32_at(payload, 0x4A).map(|v| v as usize);
    // The length word counts the bytes after itself.
    if stated.is_some() && stated == payload.len().checked_sub(0x4A + 4) {
        let mut position = 0x4E;
        while let (Some(routine), Some(order), Some(region)) = (
            u32_at(payload, position),
            u32_at(payload, position + 4),
            u32_at(payload, position + 12),
        ) {
            rows.entry(routine).or_default().push((order, region));
            position += 16;
        }
    }
    rows.into_iter()
        .map(|(routine, mut list)| {
            list.sort_by_key(|(order, _)| *order);
            (
                routine,
                list.into_iter().map(|(_, region)| region).collect(),
            )
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod testing {
    //! Builds `SbRegion.Dat` and `RegnLink.Dat` content for unit tests.
    use super::*;

    /// The body of one `SbRegion.Dat` record.
    pub(crate) fn region(id: u32, kind: &str, text: &[u8]) -> Vec<u8> {
        let mut body = vec![0u8; TEXT_OFFSET];
        body[6..10].copy_from_slice(&id.to_le_bytes());
        body[KIND_OFFSET..KIND_OFFSET + kind.len()].copy_from_slice(kind.as_bytes());
        body[TEXT_LEN_OFFSET..TEXT_OFFSET].copy_from_slice(&(text.len() as u32).to_le_bytes());
        body.extend_from_slice(text);
        body
    }

    /// UTF-16LE bytes of `text` with a closing NUL.
    pub(crate) fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    /// A whole `RegnLink.Dat` member from (state, key, owner, this, next).
    pub(crate) fn regnlink(entries: &[(u16, u16, u32, u32, u32)]) -> Vec<u8> {
        let pointer = 132usize;
        let region = 176usize;
        let header = 66usize;
        let mut out = vec![0u8; region + header];
        out[12..16].copy_from_slice(&(pointer as u32).to_le_bytes());
        out[20..24].copy_from_slice(&(entries.len() as u32).to_le_bytes());
        out[pointer..pointer + 2].copy_from_slice(&MAGIC_FEFE.to_le_bytes());
        out[pointer + 18..pointer + 22].copy_from_slice(&(region as u32).to_le_bytes());
        out[region..region + 2].copy_from_slice(&MAGIC_FEFE.to_le_bytes());
        out[region + 2..region + 6].copy_from_slice(&(header as u32).to_le_bytes());
        for (state, key, owner, this, next) in entries {
            let mut entry = vec![0u8; LINK_LEN];
            entry[0..2].copy_from_slice(&state.to_le_bytes());
            entry[6..8].copy_from_slice(&key.to_le_bytes());
            entry[10..14].copy_from_slice(&owner.to_le_bytes());
            entry[14..18].copy_from_slice(&this.to_le_bytes());
            entry[18..22].copy_from_slice(&next.to_le_bytes());
            out.extend_from_slice(&entry);
        }
        // Unused space after the entries.
        out.extend_from_slice(&[0u8; 50]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{region, regnlink, utf16};
    use super::*;
    use crate::dat::testing::dat;

    #[test]
    fn live_links_are_found_among_free_entries_past_the_stated_count() {
        // Two live entries are stated; three free ones lie before the chain.
        let mut file = regnlink(&[
            (0x00FF, 0, 0, 0, 0),
            (0x00FF, 0, 0, 0, 0),
            (0x00FF, 0, 0, 0, 0),
            (0, 0, 7, 7, 100),
            (0, 0x11, 7, 100, 101),
            (0, 0x12, 7, 101, END_OF_CHAIN),
        ]);
        file[20..24].copy_from_slice(&2u32.to_le_bytes());
        let links = Links::parse(&file).unwrap();
        let chain: Vec<u32> = links.chain(7).iter().map(|l| l.region).collect();
        assert_eq!(chain, [100, 101]);
    }

    #[test]
    fn rung_and_compiled_text_are_kept_apart() {
        let file = dat(&[
            (
                MAGIC_FAFA,
                region(1, "Rung NT", &utf16("XIC(@0000000a@)OTE(b);")),
            ),
            (MAGIC_FAFA, region(2, "REGION NT", &utf16("MOV(a,b);"))),
            (MAGIC_FAFA, region(2, "REGION LE UID", &[1, 2, 3, 4])),
            (
                MAGIC_FAFA,
                region(3, "Rung NT", &[0x00, 0xAA, 0x96, 0xAA, 0x10, 0x20]),
            ),
            (MAGIC_FAFA, vec![0u8; 20]),
        ]);
        let regions = Regions::parse(&file);
        assert_eq!(regions.len(), 3);
        assert_eq!(
            regions.get(1).unwrap().rung.as_deref(),
            Some("XIC(@0000000a@)OTE(b);")
        );
        assert_eq!(
            regions.get(2).unwrap().compiled.as_deref(),
            Some("MOV(a,b);")
        );
        assert!(regions.get(2).unwrap().rung.is_none());
        let closed = regions.get(3).unwrap();
        assert!(closed.protected && closed.rung.is_none());
    }

    #[test]
    fn a_text_length_past_the_record_is_skipped() {
        let mut body = region(1, "Rung NT", &utf16("NOP();"));
        body[TEXT_LEN_OFFSET..TEXT_OFFSET].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Regions::parse(&dat(&[(MAGIC_FAFA, body)])).len(), 0);
    }

    #[test]
    fn chains_follow_the_links_and_skip_free_entries() {
        let file = regnlink(&[
            (0, 0, 7, 7, 30),
            (0xFFFF, 0, 7, 99, 98),
            (0, 0x0F83, 7, 30, 10),
            (0, 0xCEDA, 7, 10, 20),
            (0, 0xF335, 7, 20, END_OF_CHAIN),
            (0, 0, 8, 8, END_OF_CHAIN),
        ]);
        let links = Links::parse(&file).unwrap();
        let chain = links.chain(7);
        assert_eq!(
            chain.iter().map(|l| l.region).collect::<Vec<_>>(),
            vec![30, 10, 20]
        );
        assert_eq!(chain[0].key, 0x0F83);
        assert!(links.has(8) && links.chain(8).is_empty());
        assert!(!links.has(9) && links.chain(9).is_empty());
    }

    #[test]
    fn a_looping_chain_ends() {
        let file = regnlink(&[(0, 0, 7, 7, 1), (0, 1, 7, 1, 2), (0, 2, 7, 2, 1)]);
        let links = Links::parse(&file).unwrap();
        assert_eq!(links.chain(7).len(), 2);
    }

    #[test]
    fn an_unknown_header_is_reported_as_none() {
        assert!(Links::parse(&[]).is_none());
        assert!(Links::parse(&[0u8; 400]).is_none());
        let mut file = regnlink(&[(0, 0, 7, 7, 1)]);
        file[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        // A count far beyond the file is cut to what is there.
        assert_eq!(Links::parse(&file).unwrap().chain(7).len(), 1);
    }

    #[test]
    fn region_map_orders_by_its_order_column() {
        let mut payload = vec![0u8; 0x4E];
        for (routine, order, region) in [(5u32, 2u32, 22u32), (5, 1, 11), (6, 1, 33)] {
            payload.extend_from_slice(&routine.to_le_bytes());
            payload.extend_from_slice(&order.to_le_bytes());
            payload.extend_from_slice(&0u32.to_le_bytes());
            payload.extend_from_slice(&region.to_le_bytes());
        }
        // The length word counts the bytes after itself.
        let stated = (payload.len() - 0x4E) as u32;
        payload[0x4A..0x4E].copy_from_slice(&stated.to_le_bytes());
        let map = region_map(&payload);
        assert_eq!(map.get(&5), Some(&vec![11, 22]));
        assert_eq!(map.get(&6), Some(&vec![33]));
        assert!(region_map(&[0u8; 10]).is_empty());
    }
}
