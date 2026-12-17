//! `Comps.Dat`: the tree of every named object in the project.
//!
//! Offsets below count from the start of the record body (after the six-byte
//! record head).
//!
//! `FA FA`: `u32` length, then a 144-byte header (flags `u16` at 8, record
//! type `u16` at 10, object id `u32` at 16, parent id `u32` at 20, UTF-16LE
//! name in the 124 bytes from 24), then the payload up to the stored length.
//! `FD FD`: the same fields at the same offsets with the length word zero;
//! the payload runs to four bytes before the end of the record.
//! Versions up to 23 use a shorter header; see [`Layout`].
//!
//! The payload of an object: two `u32`, `u16` version, `u16` class, `u16`
//! comment id, a 60-byte main record, `u32` length, `u32` count, then
//! attributes of `u32` id, `u32` length, bytes.

use crate::bytes::{span, u16_at, u32_at, utf16_until_nul};
use crate::dat::{records, MAGIC_FAFA, MAGIC_FDFD};
use std::collections::HashMap;
use std::ops::Range;

/// Record type of an ordinary object (as opposed to a collection node).
pub(crate) const RECORD_OBJECT: u16 = 256;

const MAIN_OFFSET: usize = 14;
const MAIN_LEN: usize = 60;
/// The main record of version 2 files: four bytes shorter, with no language word.
const MAIN_LEN_V2: usize = 56;
const ATTRS_OFFSET: usize = 82;
/// A length word counts the bytes after itself. That holds for the record
/// length at 0 and for the attribute block length.
const LENGTH_WORD: usize = 4;

/// Bytes that open an encrypted block. Versions 21.03 to 24 store every
/// attribute block (and every rung) this way; later versions only what is
/// source-protected. The block is never decoded.
pub(crate) const ENCRYPTED_MARK: [u8; 3] = [0xAA, 0x96, 0xAA];

/// Where the fields of a record sit. Versions up to 23 leave out four
/// reserved bytes before the object id, keep the name in 82 bytes instead of
/// 124, and have no two leading words in the payload, so the payload (as
/// [`Rx`] reads it) starts 54 bytes earlier and its first eight bytes overlap
/// the end of the name field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    /// Version 24 and later.
    Modern,
    /// Version 23 and earlier.
    Legacy,
}

impl Layout {
    const fn id(self) -> usize {
        match self {
            Layout::Modern => 16,
            Layout::Legacy => 12,
        }
    }

    const fn name(self) -> (usize, usize) {
        match self {
            Layout::Modern => (24, 124),
            Layout::Legacy => (20, 82),
        }
    }

    const fn payload(self) -> usize {
        match self {
            Layout::Modern => 148,
            Layout::Legacy => 94,
        }
    }

    /// The layout most `FA FA` records of this member are in: the modern one
    /// has zeros where the legacy one has the object id.
    fn detect(data: &[u8]) -> Self {
        let (mut zero, mut other) = (0usize, 0usize);
        for record in records(data).filter(|r| r.magic == MAGIC_FAFA).take(4096) {
            match u32_at(record.body, 12) {
                Some(0) => zero += 1,
                Some(_) => other += 1,
                None => {}
            }
        }
        if other > zero {
            Layout::Legacy
        } else {
            Layout::Modern
        }
    }
}

/// One object of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Comp {
    pub(crate) id: u32,
    pub(crate) parent: u32,
    pub(crate) name: String,
    pub(crate) record_type: u16,
    /// An `FA FA` record. An object that exists only as `FD FD` records has
    /// been deleted: it still gives its name to text that refers to it, but
    /// it is not listed under its parent.
    live: bool,
    payload: Range<usize>,
}

impl Comp {
    /// An ordinary object rather than a collection node. The high byte of the
    /// record type says which; the low byte holds state flags (a routine
    /// with pending changes has type 259, an Add-On Instruction tag 260), so
    /// only the high byte is compared.
    pub(crate) fn is_object(&self) -> bool {
        self.record_type >> 8 == RECORD_OBJECT >> 8
    }
}

/// The object tree, with children in file order.
#[derive(Debug, Default)]
pub(crate) struct Comps {
    data: Vec<u8>,
    by_id: HashMap<u32, Comp>,
    children: HashMap<u32, Vec<u32>>,
    /// The record layout of this file.
    pub(crate) layout: Option<Layout>,
}

impl Comps {
    /// Reads every record of a `Comps.Dat` member.
    pub(crate) fn parse(data: Vec<u8>) -> Self {
        let layout = Layout::detect(&data);
        let mut by_id: HashMap<u32, Comp> = HashMap::new();
        let mut order: Vec<u32> = Vec::new();
        let base = data.as_ptr() as usize;
        for record in records(&data) {
            let body = record.body;
            let start = body.as_ptr() as usize - base;
            if !matches!(record.magic, MAGIC_FAFA | MAGIC_FDFD) {
                continue;
            }
            let Some((id, parent, name, record_type, payload)) =
                parse_record(body, record.magic, layout)
            else {
                continue;
            };
            let comp = Comp {
                id,
                parent,
                name,
                record_type,
                live: record.magic == MAGIC_FAFA,
                payload: start + payload.start..start + payload.end,
            };
            // The same id can occur more than once. The `FA FA` record is the
            // current one; of two of a kind the longer is the whole one.
            match by_id.get(&id) {
                Some(existing)
                    if (existing.live, existing.payload.len())
                        >= (comp.live, comp.payload.len()) => {}
                Some(_) => {
                    by_id.insert(id, comp);
                }
                None => {
                    order.push(id);
                    by_id.insert(id, comp);
                }
            }
        }
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for id in order {
            if let Some(comp) = by_id.get(&id).filter(|comp| comp.live) {
                children.entry(comp.parent).or_default().push(id);
            }
        }
        Self {
            data,
            by_id,
            children,
            layout: Some(layout),
        }
    }

    /// Number of objects read.
    pub(crate) fn len(&self) -> usize {
        self.by_id.len()
    }

    /// The object with this id.
    pub(crate) fn get(&self, id: u32) -> Option<&Comp> {
        self.by_id.get(&id)
    }

    /// The name of the object with this id.
    pub(crate) fn name(&self, id: u32) -> Option<&str> {
        self.by_id.get(&id).map(|comp| comp.name.as_str())
    }

    /// Children of `parent` in file order.
    pub(crate) fn children(&self, parent: u32) -> impl Iterator<Item = &Comp> {
        self.children
            .get(&parent)
            .into_iter()
            .flatten()
            .filter_map(|id| self.by_id.get(id))
    }

    /// The child of `parent` with exactly this name.
    pub(crate) fn child_named(&self, parent: u32, name: &str) -> Option<&Comp> {
        self.children(parent).find(|comp| comp.name == name)
    }

    /// The ordinary objects inside the collection `collection` of `owner`.
    pub(crate) fn members(&self, owner: u32, collection: &str) -> Vec<&Comp> {
        match self.child_named(owner, collection) {
            Some(node) => self.children(node.id).collect(),
            None => Vec::new(),
        }
    }

    /// The payload bytes of an object.
    pub(crate) fn payload(&self, comp: &Comp) -> &[u8] {
        self.data.get(comp.payload.clone()).unwrap_or(&[])
    }

    /// Objects whose attribute block is stored encrypted.
    pub(crate) fn encrypted(&self) -> usize {
        self.by_id
            .values()
            .filter(|comp| self.rx(comp).is_some_and(|rx| rx.encrypted))
            .count()
    }

    /// The decoded payload of an object, when it is long enough to have one.
    pub(crate) fn rx(&self, comp: &Comp) -> Option<Rx<'_>> {
        Rx::parse(self.payload(comp))
    }
}

type Parsed = (u32, u32, String, u16, Range<usize>);

/// One record. An `FA FA` record states its own length; an `FD FD` record
/// leaves that word zero and runs to the end of the record.
fn parse_record(body: &[u8], magic: u16, layout: Layout) -> Option<Parsed> {
    let record_type = u16_at(body, 10)?;
    let id = u32_at(body, layout.id())?;
    let parent = u32_at(body, layout.id() + 4)?;
    let (name_at, name_len) = layout.name();
    let name = utf16_until_nul(span(body, name_at, name_len)?);
    // A record rewritten in place can be shorter than the room it has.
    let end = if magic == MAGIC_FAFA {
        (u32_at(body, 0)? as usize)
            .saturating_add(LENGTH_WORD)
            .min(body.len())
    } else {
        body.len()
    };
    let start = layout.payload();
    let payload = if end > start { start..end } else { 0..0 };
    Some((id, parent, name, record_type, payload))
}

/// The decoded payload of one object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rx<'a> {
    /// CIP class: 0x68 program, 0x6B tag, 0x6C data type, 0x70 task, ...
    pub(crate) class: u16,
    /// With the class, the key of this object's records in `Comments.Dat`.
    pub(crate) comment_id: u16,
    /// The main record: 60 bytes, or 56 in a version 2 file.
    pub(crate) main: &'a [u8],
    /// Attributes, when the payload's own length field checks out.
    attrs: Vec<(u32, &'a [u8])>,
    /// False when the attribute list did not match its stated length, which
    /// is what an unknown version looks like.
    pub(crate) attrs_ok: bool,
    /// The attribute block is stored encrypted and was not read.
    pub(crate) encrypted: bool,
}

impl<'a> Rx<'a> {
    fn parse(payload: &'a [u8]) -> Option<Self> {
        let class = u16_at(payload, 10)?;
        let comment_id = u16_at(payload, 12)?;
        // The main record is 60 bytes; in version 2 it is 56 (no language
        // word). The attribute block's own length word says which fits.
        let fits = |main_len: usize| {
            let stated = u32_at(payload, MAIN_OFFSET + main_len).map(|v| v as usize);
            stated.is_some()
                && stated
                    == payload
                        .len()
                        .checked_sub(MAIN_OFFSET + main_len + LENGTH_WORD)
        };
        let main_len = if !fits(MAIN_LEN) && fits(MAIN_LEN_V2) {
            MAIN_LEN_V2
        } else {
            MAIN_LEN
        };
        let main = span(payload, MAIN_OFFSET, main_len)?;
        let encrypted = payload.get(78..81) == Some(&ENCRYPTED_MARK[..]);
        let attrs_ok = !encrypted && fits(main_len);
        let mut attrs = Vec::new();
        if attrs_ok {
            let shift = MAIN_LEN - main_len;
            let count = u32_at(payload, 78 - shift).unwrap_or(0) as usize;
            let mut position = ATTRS_OFFSET - shift;
            for _ in 0..count {
                let (Some(id), Some(length)) =
                    (u32_at(payload, position), u32_at(payload, position + 4))
                else {
                    break;
                };
                let Some(value) = span(payload, position + 8, length as usize) else {
                    break;
                };
                attrs.push((id, value));
                position += 8 + length as usize;
            }
        }
        Some(Self {
            class,
            comment_id,
            main,
            attrs,
            attrs_ok,
            encrypted,
        })
    }

    /// The value of attribute `id`.
    pub(crate) fn attr(&self, id: u32) -> Option<&'a [u8]> {
        self.attrs
            .iter()
            .find(|(attr, _)| *attr == id)
            .map(|(_, value)| *value)
    }

    /// The key under which `Comments.Dat` files this object's text.
    pub(crate) fn comment_key(&self) -> u32 {
        (u32::from(self.comment_id) << 16) | u32::from(self.class)
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! Builds `Comps.Dat` records for unit tests.
    use super::*;

    /// A payload with the given class, comment id, main record and attributes.
    pub(crate) fn payload(
        class: u16,
        comment_id: u16,
        main: &[u8],
        attrs: &[(u32, Vec<u8>)],
    ) -> Vec<u8> {
        let mut out = vec![0u8; 10];
        out.extend_from_slice(&class.to_le_bytes());
        out.extend_from_slice(&comment_id.to_le_bytes());
        let mut main60 = main.to_vec();
        main60.resize(MAIN_LEN, 0);
        out.extend_from_slice(&main60);
        let mut list = Vec::new();
        for (id, value) in attrs {
            list.extend_from_slice(&id.to_le_bytes());
            list.extend_from_slice(&(value.len() as u32).to_le_bytes());
            list.extend_from_slice(value);
        }
        // The length counts what follows it: the count word and the list.
        out.extend_from_slice(&((list.len() + 4) as u32).to_le_bytes());
        out.extend_from_slice(&(attrs.len() as u32).to_le_bytes());
        out.extend_from_slice(&list);
        out
    }

    /// The body of an `FA FA` record.
    pub(crate) fn fafa(
        id: u32,
        parent: u32,
        name: &str,
        record_type: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        let mut body = vec![0u8; Layout::Modern.payload()];
        body[10..12].copy_from_slice(&record_type.to_le_bytes());
        body[16..20].copy_from_slice(&id.to_le_bytes());
        body[20..24].copy_from_slice(&parent.to_le_bytes());
        for (i, unit) in name.encode_utf16().take(61).enumerate() {
            body[24 + i * 2..26 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        body.extend_from_slice(payload);
        let stored = (body.len() - LENGTH_WORD) as u32;
        body[0..4].copy_from_slice(&stored.to_le_bytes());
        body
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{fafa, payload};
    use super::*;
    use crate::dat::testing::dat;

    #[test]
    fn the_shorter_main_record_of_version_two_is_recognised() {
        // The 60-byte shape, then the same payload with four bytes of the
        // main record taken out.
        let long = payload(0x68, 7, &[0xAB; 60], &[(0x12D, vec![5, 0, 0, 0])]);
        let mut short = long.clone();
        short.drain(MAIN_OFFSET + 48..MAIN_OFFSET + 52);
        let rx = Rx::parse(&long).unwrap();
        assert_eq!((rx.main.len(), rx.attrs_ok), (60, true));
        let rx = Rx::parse(&short).unwrap();
        assert_eq!((rx.main.len(), rx.attrs_ok), (56, true));
        assert_eq!(rx.attr(0x12D), Some(&[5u8, 0, 0, 0][..]));
    }

    #[test]
    fn the_tree_is_read_in_file_order() {
        let p = payload(0x68, 7, &[], &[(0x12D, vec![5, 0, 0, 0])]);
        let file = dat(&[
            (MAGIC_FAFA, fafa(1, 0, "Controller", RECORD_OBJECT, &p)),
            (MAGIC_FAFA, fafa(2, 1, "RxProgramCollection", 0, &[])),
            (MAGIC_FAFA, fafa(4, 2, "Zeta", RECORD_OBJECT, &p)),
            (MAGIC_FAFA, fafa(3, 2, "Alpha", RECORD_OBJECT, &p)),
        ]);
        let comps = Comps::parse(file);
        assert_eq!(comps.len(), 4);
        assert_eq!(comps.name(3), Some("Alpha"));
        let names: Vec<&str> = comps
            .members(1, "RxProgramCollection")
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(names, vec!["Zeta", "Alpha"]);
        let rx = comps.rx(comps.get(4).unwrap()).unwrap();
        assert_eq!(rx.class, 0x68);
        assert_eq!(rx.comment_key(), 0x0007_0068);
        assert!(rx.attrs_ok);
        assert_eq!(rx.attr(0x12D), Some(&[5u8, 0, 0, 0][..]));
        assert_eq!(rx.attr(0xFFFF), None);
        // The last attribute of a record is as whole as the first.
        let two = payload(0x68, 7, &[], &[(1, vec![1]), (2, vec![2, 2])]);
        assert!(comps.rx(comps.get(2).unwrap()).is_none());
        let comps = Comps::parse(dat(&[(MAGIC_FAFA, fafa(1, 0, "C", RECORD_OBJECT, &two))]));
        let rx = comps.rx(comps.get(1).unwrap()).unwrap();
        assert!(rx.attrs_ok);
        assert_eq!(rx.attr(2), Some(&[2u8, 2][..]));
    }

    #[test]
    fn state_flags_in_the_record_type_do_not_hide_an_object() {
        let p = payload(0x6D, 1, &[], &[]);
        let comps = Comps::parse(dat(&[
            (MAGIC_FAFA, fafa(1, 0, "Plain", RECORD_OBJECT, &p)),
            (MAGIC_FAFA, fafa(2, 0, "Flagged", RECORD_OBJECT | 3, &p)),
            (MAGIC_FAFA, fafa(3, 0, "Collection", 0, &[])),
            (MAGIC_FAFA, fafa(4, 0, "OtherKind", 0x0500, &p)),
        ]));
        let objects: Vec<&str> = comps
            .children(0)
            .filter(|c| c.is_object())
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(objects, vec!["Plain", "Flagged"]);
    }

    #[test]
    fn the_longer_duplicate_wins() {
        let short = payload(0x6D, 1, &[], &[]);
        let long = payload(0x6D, 1, &[], &[(1, vec![0; 40])]);
        let file = dat(&[
            (MAGIC_FAFA, fafa(9, 0, "First", RECORD_OBJECT, &long)),
            (MAGIC_FAFA, fafa(9, 0, "Second", RECORD_OBJECT, &short)),
        ]);
        let comps = Comps::parse(file);
        assert_eq!(comps.len(), 1);
        assert_eq!(comps.name(9), Some("First"));
    }

    /// A record in the layout of versions up to 23, built byte by byte: id at
    /// 12, parent at 16, name in 82 bytes from 20, class at 104, comment id at
    /// 106, main record at 108, attribute block length at 168.
    fn legacy_record(
        id: u32,
        parent: u32,
        name: &str,
        class: u16,
        attrs: &[(u32, Vec<u8>)],
    ) -> Vec<u8> {
        let mut body = vec![0u8; 168];
        body[10..12].copy_from_slice(&RECORD_OBJECT.to_le_bytes());
        body[12..16].copy_from_slice(&id.to_le_bytes());
        body[16..20].copy_from_slice(&parent.to_le_bytes());
        for (i, unit) in name.encode_utf16().enumerate() {
            body[20 + i * 2..22 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        body[104..106].copy_from_slice(&class.to_le_bytes());
        body[106..108].copy_from_slice(&3u16.to_le_bytes());
        body[108 + 0x30] = 1;
        body.extend_from_slice(&payload(class, 3, &[], attrs)[74..]);
        let stored = (body.len() - LENGTH_WORD) as u32;
        body[0..4].copy_from_slice(&stored.to_le_bytes());
        body
    }

    #[test]
    fn the_layout_of_versions_up_to_23_is_read() {
        let file = dat(&[
            (
                MAGIC_FAFA,
                legacy_record(0x1111_1111, 0, "Plant", 0x8E, &[]),
            ),
            (
                MAGIC_FAFA,
                legacy_record(
                    0x2222_2222,
                    0x1111_1111,
                    "Main",
                    0x6D,
                    &[(0x12D, vec![9, 0, 0, 0])],
                ),
            ),
        ]);
        let comps = Comps::parse(file);
        assert_eq!(comps.layout, Some(Layout::Legacy));
        assert_eq!(comps.len(), 2);
        let main = comps.get(0x2222_2222).unwrap();
        assert_eq!((main.name.as_str(), main.parent), ("Main", 0x1111_1111));
        let rx = comps.rx(main).unwrap();
        assert_eq!((rx.class, rx.comment_id), (0x6D, 3));
        assert_eq!(rx.main[0x30], 1);
        assert!(rx.attrs_ok && !rx.encrypted);
        assert_eq!(rx.attr(0x12D), Some(&[9u8, 0, 0, 0][..]));
    }

    #[test]
    fn an_fdfd_record_is_an_old_copy_or_a_deleted_object() {
        let p = payload(0x6C, 2, &[], &[(0x67, vec![0, 0, 0, 0])]);
        let long = payload(0x6C, 2, &[], &[(0x67, vec![0; 40])]);
        let dead = |id: u32, name: &str, payload: &[u8]| {
            let mut body = fafa(id, 1, name, RECORD_OBJECT, payload);
            body[0..4].copy_from_slice(&0u32.to_le_bytes());
            body
        };
        let comps = Comps::parse(dat(&[
            (MAGIC_FAFA, fafa(1, 0, "C", RECORD_OBJECT, &p)),
            (MAGIC_FDFD, dead(7, "Deleted", &p)),
            (MAGIC_FDFD, dead(8, "OldName", &long)),
            (MAGIC_FAFA, fafa(8, 1, "NewName", RECORD_OBJECT, &p)),
        ]));
        // The payload of an FD FD record sits where an FA FA record has it.
        let rx = comps.rx(comps.get(7).unwrap()).unwrap();
        assert!(rx.attrs_ok);
        assert_eq!(rx.class, 0x6C);
        assert_eq!(rx.attr(0x67), Some(&[0u8, 0, 0, 0][..]));
        // A deleted object keeps its name for references and leaves the tree.
        assert_eq!(comps.name(7), Some("Deleted"));
        assert_eq!(comps.name(8), Some("NewName"));
        let listed: Vec<&str> = comps.children(1).map(|c| c.name.as_str()).collect();
        assert_eq!(listed, vec!["NewName"]);
    }

    #[test]
    fn an_encrypted_attribute_block_is_flagged_and_left_alone() {
        let mut p = payload(0x6B, 1, &[], &[(1, vec![7; 16])]);
        p[78..81].copy_from_slice(&ENCRYPTED_MARK);
        let comps = Comps::parse(dat(&[(MAGIC_FAFA, fafa(5, 0, "T", RECORD_OBJECT, &p))]));
        let rx = comps.rx(comps.get(5).unwrap()).unwrap();
        assert!(rx.encrypted && !rx.attrs_ok);
        assert_eq!(rx.attr(1), None);
    }

    #[test]
    fn a_wrong_attribute_length_is_noticed() {
        let mut p = payload(0x6B, 1, &[], &[(1, vec![0; 8])]);
        p[74..78].copy_from_slice(&3u32.to_le_bytes());
        let comps = Comps::parse(dat(&[(MAGIC_FAFA, fafa(5, 0, "T", RECORD_OBJECT, &p))]));
        let rx = comps.rx(comps.get(5).unwrap()).unwrap();
        assert!(!rx.attrs_ok);
        assert_eq!(rx.attr(1), None);
    }

    #[test]
    fn short_and_hostile_records_are_skipped() {
        let mut huge = fafa(
            6,
            0,
            "Huge",
            RECORD_OBJECT,
            &payload(0x6B, 1, &[], &[(1, vec![0; 8])]),
        );
        // Attribute length far past the record.
        let at = Layout::Modern.payload() + ATTRS_OFFSET + 4;
        huge[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let file = dat(&[
            (MAGIC_FAFA, vec![0u8; 10]),
            (MAGIC_FDFD, vec![0u8; 30]),
            (MAGIC_FAFA, huge),
        ]);
        let comps = Comps::parse(file);
        assert_eq!(comps.len(), 1);
        let rx = comps.rx(comps.get(6).unwrap()).unwrap();
        assert_eq!(rx.attr(1), None);
    }
}
