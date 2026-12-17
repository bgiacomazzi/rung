//! `Comments.Dat`: rung comments and descriptions.
//!
//! `FA FA` body:
//! `u32` length, `u16`, record type `u16` at 6, `u16`, owner key `u32` at 10
//! (comment id times 0x10000 plus CIP class of the program or Add-On
//! Instruction). Types 1 and 2 then hold, counted from offset 14: 13 bytes,
//! a `u32`, 13 bytes, and NUL-terminated UTF-8 text.
//!
//! Versions up to 20 write the same record without the `u16` at offset 8,
//! so the owner key is at 8 and the rest two bytes earlier, and the text is
//! UTF-16 from offset 28 (29 from version 16 on).
//!
//! Inside those first 13 bytes, for text that belongs to a routine: class
//! 0x6D at 0, the routine's own id at 2 (the same two bytes as offset 2 of
//! the routine's main record), and for a rung comment a non-zero pair at 4
//! and 6. The `u16` at 6 equals the key of the rung's entry in
//! `RegnLink.Dat`; the later `u32` is not a rung index.
//!
//! A description of anything else is the same record with no rung pair. An
//! object's own description (a controller tag, a program, a task, a module)
//! has its own key at 10 and zeros for class and id. The description of a
//! tag inside a program or an Add-On Instruction has the owner's key at 10,
//! the tag class 0x6B at 14 and the tag's own id at 16.

use crate::bytes::{tail, u16_at, u32_at, utf16_until_nul, utf8_until_nul};
use crate::comps::ENCRYPTED_MARK;
use crate::dat::{records, MAGIC_FAFA};
use std::collections::HashMap;

const CLASS_ROUTINE: u16 = 0x6D;
/// CIP classes of what owns routines: a program, an Add-On Instruction.
const ROUTINE_OWNERS: [u16; 2] = [0x68, 0x338];
const TEXT_OFFSET: usize = 14 + 30;
/// Where the encryption mark sits in a record whose text is stored encrypted.
const CLOSED_AT: usize = 32;
/// Where text starts in the records of versions up to 15.
const OLD_TEXT_OFFSET: usize = 28;

/// Text attached to a routine or to one of its rungs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoutineText {
    /// Key of the owning program or Add-On Instruction.
    pub(crate) owner_key: u32,
    /// The routine's id within its owner.
    pub(crate) routine: u16,
    /// `Some(key)` for a rung comment, `None` for the routine description.
    pub(crate) rung_key: Option<u16>,
    /// The text.
    pub(crate) text: String,
}

/// Descriptions of things other than routines, by the key of the record.
#[derive(Debug, Default)]
pub(crate) struct Descriptions {
    by_key: HashMap<(u32, u16, u16), String>,
}

impl Descriptions {
    /// The description of the object whose own comment key is `key`.
    pub(crate) fn of(&self, key: u32) -> Option<&str> {
        self.within(key, 0, 0)
    }

    /// The description of the object of `class` with own id `id` inside the
    /// owner with comment key `owner_key`.
    pub(crate) fn within(&self, owner_key: u32, class: u16, id: u16) -> Option<&str> {
        self.by_key.get(&(owner_key, class, id)).map(String::as_str)
    }
}

/// What a `Comments.Dat` member holds.
#[derive(Debug, Default)]
pub(crate) struct RoutineTexts {
    pub(crate) texts: Vec<RoutineText>,
    /// Texts stored encrypted (source-protected or saved by versions 21 to
    /// 24). They are counted, not read.
    pub(crate) closed: usize,
    /// Read from the record shape of version 21 and later only.
    pub(crate) descriptions: Descriptions,
}

/// The two record shapes. Versions up to 20 lack the `u16` at offset 8, so
/// everything after it sits two bytes earlier, and their text is UTF-16.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// Versions 21 and later: class at 14, UTF-8 text at 44.
    Modern,
    /// Versions up to 20: class at 12, UTF-16 text at 28 (29 from version 16).
    Old,
}

impl Shape {
    fn class_at(self) -> usize {
        match self {
            Shape::Modern => 14,
            Shape::Old => 12,
        }
    }

    /// The shape most routine records of this file fit.
    fn detect(dat: &[u8]) -> Self {
        let (mut modern, mut old) = (0usize, 0usize);
        for record in records(dat).filter(|record| record.magic == MAGIC_FAFA) {
            // A routine's text: the routine class, after the key of an owner
            // that can hold routines. Both, so that an owner whose own id
            // happens to be 0x6D does not pass for the other shape.
            let class = |shape: Shape| {
                u16_at(record.body, shape.class_at()) == Some(CLASS_ROUTINE)
                    && u16_at(record.body, shape.class_at() - 4)
                        .is_some_and(|owner| ROUTINE_OWNERS.contains(&owner))
            };
            modern += usize::from(class(Shape::Modern));
            old += usize::from(class(Shape::Old));
        }
        if old > modern {
            Shape::Old
        } else {
            Shape::Modern
        }
    }
}

/// Reads the rung comments and descriptions of a `Comments.Dat` member.
/// Records of other types, and other properties of an object, are left alone.
pub(crate) fn routine_texts(dat: &[u8]) -> RoutineTexts {
    let shape = Shape::detect(dat);
    let mut out = RoutineTexts::default();
    for record in records(dat) {
        if record.magic != MAGIC_FAFA {
            continue;
        }
        let body = record.body;
        let at = shape.class_at();
        let (Some(kind), Some(owner_key), Some(class), Some(routine), Some(flag), Some(key)) = (
            u16_at(body, 6),
            u32_at(body, at - 4),
            u16_at(body, at),
            u16_at(body, at + 2),
            u16_at(body, at + 4),
            u16_at(body, at + 6),
        ) else {
            continue;
        };
        let of_routine = class == CLASS_ROUTINE;
        let described = shape == Shape::Modern && kind == 1 && flag == 0 && key == 0;
        if !(kind == 1 || kind == 2) || !(of_routine || described) {
            continue;
        }
        let text = match shape {
            Shape::Modern => {
                // Slot 1 is the description or comment itself; other slots
                // hold other properties of the same object.
                if u32_at(body, 27) != Some(1) || body.len() <= TEXT_OFFSET {
                    continue;
                }
                if body.get(CLOSED_AT..CLOSED_AT + ENCRYPTED_MARK.len())
                    == Some(&ENCRYPTED_MARK[..])
                {
                    out.closed += 1;
                    continue;
                }
                utf8_until_nul(tail(body, TEXT_OFFSET))
            }
            Shape::Old => {
                // The record states its own length (counting what follows
                // the length word); a record rewritten in place can be
                // shorter than its room. UTF-16 text is a whole number of
                // pairs, which tells the 28-byte head from the 29-byte one.
                let end = u32_at(body, 0)
                    .map_or(body.len(), |stated| (stated as usize).saturating_add(4))
                    .min(body.len());
                if end <= OLD_TEXT_OFFSET {
                    continue;
                }
                let start = OLD_TEXT_OFFSET + (end - OLD_TEXT_OFFSET) % 2;
                utf16_until_nul(body.get(start..end).unwrap_or(&[]))
            }
        };
        if !of_routine {
            out.descriptions
                .by_key
                .insert((owner_key, class, routine), text);
            continue;
        }
        let on_rung = flag != 0 || key != 0;
        out.texts.push(RoutineText {
            owner_key,
            routine,
            rung_key: on_rung.then_some(key),
            text,
        });
    }
    out
}

#[cfg(test)]
pub(crate) mod testing {
    //! Builds `Comments.Dat` records for unit tests.

    /// The body of a type-1 record for a routine.
    pub(crate) fn routine_text(
        owner_key: u32,
        routine: u16,
        rung_key: Option<u16>,
        text: &str,
    ) -> Vec<u8> {
        let mut body = vec![0u8; 44];
        body[6..8].copy_from_slice(&1u16.to_le_bytes());
        body[10..14].copy_from_slice(&owner_key.to_le_bytes());
        body[14..16].copy_from_slice(&0x6Du16.to_le_bytes());
        body[16..18].copy_from_slice(&routine.to_le_bytes());
        if let Some(key) = rung_key {
            body[18..20].copy_from_slice(&0xFF80u16.to_le_bytes());
            body[20..22].copy_from_slice(&key.to_le_bytes());
        }
        body[27..31].copy_from_slice(&1u32.to_le_bytes());
        body.extend_from_slice(text.as_bytes());
        body.push(0);
        let length = body.len() as u32;
        body[0..4].copy_from_slice(&length.to_le_bytes());
        body
    }

    /// The body of a type-1 record describing something that is not a
    /// routine: `class` and `id` are zero for an object's own description.
    pub(crate) fn description(owner_key: u32, class: u16, id: u16, text: &str) -> Vec<u8> {
        let mut body = routine_text(owner_key, id, None, text);
        body[14..16].copy_from_slice(&class.to_le_bytes());
        body
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{description, routine_text};
    use super::*;
    use crate::dat::testing::dat;

    #[test]
    fn descriptions_and_rung_comments_are_told_apart() {
        let mut other_class = routine_text(0x0007_0068, 5, None, "a tag description");
        other_class[14..16].copy_from_slice(&0x6Bu16.to_le_bytes());
        let mut other_slot = routine_text(0x0007_0068, 5, None, "a property");
        other_slot[27..31].copy_from_slice(&9u32.to_le_bytes());
        let file = dat(&[
            (
                MAGIC_FAFA,
                routine_text(0x0007_0068, 5, None, "What the routine does"),
            ),
            (
                MAGIC_FAFA,
                routine_text(0x0007_0068, 5, Some(0x0F83), "Start the motor"),
            ),
            (MAGIC_FAFA, other_class),
            (MAGIC_FAFA, other_slot),
            (MAGIC_FAFA, vec![0u8; 12]),
        ]);
        let read = routine_texts(&file);
        assert_eq!(
            read.descriptions.within(0x0007_0068, 0x6B, 5),
            Some("a tag description")
        );
        assert_eq!(read.descriptions.of(0x0007_0068), None);
        let texts = read.texts;
        assert_eq!(texts.len(), 2);
        assert_eq!(texts[0].rung_key, None);
        assert_eq!(texts[0].text, "What the routine does");
        assert_eq!(texts[1].rung_key, Some(0x0F83));
        assert_eq!((texts[1].owner_key, texts[1].routine), (0x0007_0068, 5));
    }

    #[test]
    fn descriptions_are_kept_by_owner_class_and_id() {
        let mut property = description(0x0089_006B, 0, 0, "not the description");
        property[27..31].copy_from_slice(&9u32.to_le_bytes());
        let mut closed = description(0x0002_0070, 0, 0, "xxxxxxxxxxxx");
        closed[32..35].copy_from_slice(&ENCRYPTED_MARK);
        let file = dat(&[
            (
                MAGIC_FAFA,
                description(0x0089_006B, 0, 0, "A controller tag"),
            ),
            (
                MAGIC_FAFA,
                description(0x0007_0068, 0x6B, 5, "A program tag"),
            ),
            (MAGIC_FAFA, description(0x0001_0070, 0, 0, "A task")),
            (MAGIC_FAFA, property),
            (MAGIC_FAFA, closed),
        ]);
        let read = routine_texts(&file);
        assert!(read.texts.is_empty());
        assert_eq!(read.closed, 1);
        assert_eq!(read.descriptions.of(0x0089_006B), Some("A controller tag"));
        assert_eq!(
            read.descriptions.within(0x0007_0068, 0x6B, 5),
            Some("A program tag")
        );
        assert_eq!(read.descriptions.of(0x0001_0070), Some("A task"));
        assert_eq!(read.descriptions.of(0x0002_0070), None);
        assert_eq!(read.descriptions.of(0x0007_0068), None);
    }

    #[test]
    fn the_older_record_shape_gives_no_descriptions() {
        // Descriptions in the older shape are not read.
        let mut tag = old_text(0x0089_006B, 0, None, "A controller tag", false);
        tag[12..14].copy_from_slice(&0u16.to_le_bytes());
        let file = dat(&[
            (
                MAGIC_FAFA,
                old_text(0x0007_0068, 5, None, "What it does", false),
            ),
            (MAGIC_FAFA, tag),
        ]);
        let read = routine_texts(&file);
        assert_eq!(read.texts.len(), 1);
        assert_eq!(read.descriptions.of(0x0089_006B), None);
    }

    #[test]
    fn text_without_a_terminator_is_still_bounded() {
        let mut body = routine_text(1, 2, None, "abc");
        body.pop();
        assert_eq!(
            routine_texts(&dat(&[(MAGIC_FAFA, body)])).texts[0].text,
            "abc"
        );
    }

    /// A record of versions up to 20: no word at 8, UTF-16 text after a head
    /// of 28 bytes, or 29 with `pad`.
    fn old_text(
        owner_key: u32,
        routine: u16,
        rung_key: Option<u16>,
        text: &str,
        pad: bool,
    ) -> Vec<u8> {
        let mut body = vec![0u8; if pad { 29 } else { 28 }];
        body[6..8].copy_from_slice(&1u16.to_le_bytes());
        body[8..12].copy_from_slice(&owner_key.to_le_bytes());
        body[12..14].copy_from_slice(&0x6Du16.to_le_bytes());
        body[14..16].copy_from_slice(&routine.to_le_bytes());
        if let Some(key) = rung_key {
            body[16..18].copy_from_slice(&0xFF80u16.to_le_bytes());
            body[18..20].copy_from_slice(&key.to_le_bytes());
        }
        body.extend(text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        let stated = (body.len() - 4) as u32;
        body[0..4].copy_from_slice(&stated.to_le_bytes());
        body
    }

    #[test]
    fn the_older_record_shape_is_read_with_either_head() {
        let mut reused = old_text(0x0007_0068, 5, Some(0x15D0), "Stop", false);
        // Rewritten in place: room is left over after the stated length.
        reused.extend_from_slice(&[0x55; 7]);
        let file = dat(&[
            (
                MAGIC_FAFA,
                old_text(0x0007_0068, 5, None, "What it does", false),
            ),
            (
                MAGIC_FAFA,
                old_text(0x0007_0068, 5, Some(0x0F83), "Start the motor", true),
            ),
            (MAGIC_FAFA, reused),
        ]);
        let texts = routine_texts(&file).texts;
        let got: Vec<(Option<u16>, &str)> = texts
            .iter()
            .map(|t| (t.rung_key, t.text.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (None, "What it does"),
                (Some(0x0F83), "Start the motor"),
                (Some(0x15D0), "Stop")
            ]
        );
        assert_eq!((texts[1].owner_key, texts[1].routine), (0x0007_0068, 5));
    }

    #[test]
    fn an_owner_numbered_like_the_routine_class_does_not_change_the_shape() {
        // Tag descriptions (class 0x6B) of a program whose own id is 0x6D:
        // the two bytes at 12 read 0x6D, as an older routine record's would.
        let mut tags: Vec<(u16, Vec<u8>)> = (0..5)
            .map(|_| {
                let mut body = routine_text(0x006D_0068, 5, None, "a tag description");
                body[14..16].copy_from_slice(&0x6Bu16.to_le_bytes());
                (MAGIC_FAFA, body)
            })
            .collect();
        tags.push((MAGIC_FAFA, routine_text(0x006D_0068, 5, Some(8), "Start")));
        let read = routine_texts(&dat(&tags));
        assert_eq!(read.texts.len(), 1);
        assert_eq!(read.texts[0].text, "Start");
    }

    #[test]
    fn encrypted_text_is_counted_not_read() {
        let mut closed = routine_text(0x0007_0068, 5, Some(9), "xxxxxxxxxxxx");
        closed[32..35].copy_from_slice(&ENCRYPTED_MARK);
        let file = dat(&[
            (MAGIC_FAFA, routine_text(0x0007_0068, 5, Some(8), "Start")),
            (MAGIC_FAFA, closed),
        ]);
        let read = routine_texts(&file);
        assert_eq!((read.texts.len(), read.closed), (1, 1));
    }
}
