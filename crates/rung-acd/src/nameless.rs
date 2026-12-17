//! `Nameless.Dat`: objects without names that hang below routines. This is
//! where structured text source lives, and where the sheets and charts of the
//! graphical languages keep their parts.
//!
//! `FA FA` body: `u32` length, `u32`, parent id at 8, object id at 12, kind
//! `u16` at 16.
//!
//! Structured text: below
//! the routine sits a content object, below it one object per stored version
//! of the text, below that an index object whose body lists line object ids
//! in source order, and the line objects are the index object's children. A
//! line holds `FF FE FF`, a one-byte length in UTF-16 units, then the text.

use crate::bytes::{span, tail, u16_at, u32_at};
use crate::dat::{records, MAGIC_FAFA};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Where the list of line ids can start in an index object. Versions up to
/// 20 write a `u16` count at 20 and the ids from 22; later ones put four
/// more bytes before the count, so their ids start at 26. Reading from 22
/// serves both: what is not the id of a line below the index is passed over.
const INDEX_IDS_OFFSET: usize = 22;
const LINE_MARK: [u8; 3] = [0xFF, 0xFE, 0xFF];
const LINE_BODY_OFFSET: usize = 16;
/// A length byte of 255 announces a `u16` length. The text then ends exactly
/// where the object ends.
const LONG_LINE: u8 = 0xFF;

/// Most objects visited when walking below one routine.
const MAX_WALK: usize = 200_000;

/// The objects of `Nameless.Dat`.
#[derive(Debug, Default)]
pub(crate) struct Nameless {
    data: Vec<u8>,
    bodies: HashMap<u32, Range<usize>>,
    children: HashMap<u32, Vec<u32>>,
}

/// Structured text recovered for one routine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StSource {
    /// The lines, with `@id@` references still in them.
    pub(crate) lines: Vec<String>,
    /// Other stored versions that also hold text (pending or test edits).
    pub(crate) other_versions: usize,
}

/// Why structured text could not be recovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StProblem {
    /// No text objects were found below the routine.
    NotFound,
    /// A line uses the long length encoding this reader has not verified.
    LongLine,
}

impl Nameless {
    /// Reads a `Nameless.Dat` member.
    pub(crate) fn parse(data: Vec<u8>) -> Self {
        let mut bodies = HashMap::new();
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        let base = data.as_ptr() as usize;
        for record in records(&data) {
            if record.magic != MAGIC_FAFA {
                continue;
            }
            let (Some(parent), Some(id)) = (u32_at(record.body, 8), u32_at(record.body, 12)) else {
                continue;
            };
            let start = record.body.as_ptr() as usize - base;
            if bodies
                .insert(id, start..start + record.body.len())
                .is_none()
            {
                children.entry(parent).or_default().push(id);
            }
        }
        Self {
            data,
            bodies,
            children,
        }
    }

    /// Number of objects read.
    pub(crate) fn len(&self) -> usize {
        self.bodies.len()
    }

    fn body(&self, id: u32) -> &[u8] {
        self.bodies
            .get(&id)
            .and_then(|range| self.data.get(range.clone()))
            .unwrap_or(&[])
    }

    fn kids(&self, id: u32) -> &[u32] {
        self.children.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Every object below `root`, parents before children, in file order.
    /// Bounded, and safe against a parent loop in the file.
    pub(crate) fn descendants(&self, root: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut stack: Vec<u32> = self.kids(root).iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            if out.len() >= MAX_WALK || !seen.insert(id) {
                continue;
            }
            out.push(id);
            stack.extend(self.kids(id).iter().rev().copied());
        }
        out
    }

    /// The structured text source below `routine`.
    pub(crate) fn structured_text(&self, routine: u32) -> Result<StSource, StProblem> {
        let mut versions: Vec<Vec<String>> = Vec::new();
        for content in self.kids(routine) {
            for version in self.kids(*content) {
                for index in self.kids(*version) {
                    if self.kids(*index).is_empty() {
                        continue;
                    }
                    let lines = self.lines_of(*index)?;
                    if !lines.is_empty() {
                        versions.push(lines);
                    }
                }
            }
        }
        let mut versions = versions.into_iter();
        match versions.next() {
            Some(lines) => Ok(StSource {
                lines,
                other_versions: versions.count(),
            }),
            None => Err(StProblem::NotFound),
        }
    }

    fn lines_of(&self, index: u32) -> Result<Vec<String>, StProblem> {
        let line_ids: HashSet<u32> = self.kids(index).iter().copied().collect();
        let body = self.body(index);
        let mut seen = HashSet::new();
        let mut lines = Vec::new();
        let mut position = INDEX_IDS_OFFSET;
        while let Some(id) = u32_at(body, position) {
            position += 4;
            // The same line can be listed twice; an id that is not a child
            // points at something that is not a source line.
            if !line_ids.contains(&id) || !seen.insert(id) {
                continue;
            }
            if let Some(text) = line_text(self.body(id))? {
                lines.push(text);
            }
        }
        Ok(lines)
    }
}

fn line_text(body: &[u8]) -> Result<Option<String>, StProblem> {
    // The mark is looked for after the ids, which could contain its bytes.
    let body = tail(body, LINE_BODY_OFFSET);
    let Some(mark) = body
        .windows(LINE_MARK.len())
        .position(|window| window == LINE_MARK)
    else {
        return Ok(None);
    };
    let Some(length) = body.get(mark + LINE_MARK.len()).copied() else {
        return Ok(None);
    };
    let (start, length) = if length == LONG_LINE {
        // A count of 255 or more: the byte is FF and a `u16` count follows.
        let Some(long) = u16_at(body, mark + LINE_MARK.len() + 1) else {
            return Ok(None);
        };
        if long == u16::MAX {
            // A still longer form may exist; none was seen, so none is guessed.
            return Err(StProblem::LongLine);
        }
        if usize::from(long) < usize::from(LONG_LINE) {
            // The long form is only written for long text. This is some
            // other object whose bytes happen to hold the mark.
            return Ok(None);
        }
        (mark + LINE_MARK.len() + 3, usize::from(long))
    } else {
        (mark + LINE_MARK.len() + 1, usize::from(length))
    };
    let Some(raw) = span(body, start, length * 2) else {
        return Ok(None);
    };
    let units = raw
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
    Ok(Some(
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect(),
    ))
}

#[cfg(test)]
pub(crate) mod testing {
    //! Builds `Nameless.Dat` records for unit tests.

    /// The body of one record with `rest` after the 16-byte head.
    pub(crate) fn object(id: u32, parent: u32, rest: &[u8]) -> Vec<u8> {
        let mut body = vec![0u8; 8];
        body.extend_from_slice(&parent.to_le_bytes());
        body.extend_from_slice(&id.to_le_bytes());
        body.extend_from_slice(rest);
        body
    }

    /// An index object listing `lines`.
    pub(crate) fn index(id: u32, parent: u32, lines: &[u32]) -> Vec<u8> {
        let mut rest = vec![0xD2, 0x07, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF];
        rest.extend_from_slice(&(lines.len() as u16).to_le_bytes());
        for line in lines {
            rest.extend_from_slice(&line.to_le_bytes());
        }
        object(id, parent, &rest)
    }

    /// A line object holding `text`.
    pub(crate) fn line(id: u32, parent: u32, text: &str) -> Vec<u8> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut rest = vec![0xD1, 0x07, 2, 0, 1, 0, 0, 0, 0xFF, 0xFE, 0xFF];
        if units.len() < 255 {
            rest.push(units.len() as u8);
        } else {
            rest.push(0xFF);
            rest.extend_from_slice(&(units.len() as u16).to_le_bytes());
        }
        rest.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        object(id, parent, &rest)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{index, line, object};
    use super::*;
    use crate::dat::testing::dat;

    fn fafa(bodies: Vec<Vec<u8>>) -> Vec<u8> {
        dat(&bodies
            .into_iter()
            .map(|body| (MAGIC_FAFA, body))
            .collect::<Vec<_>>())
    }

    #[test]
    fn lines_come_out_in_index_order() {
        let file = fafa(vec![
            object(10, 1, &[]),
            object(11, 10, &[]),
            // Stored out of order, listed in order, one id listed twice, one unknown.
            line(21, 12, "b := 2;"),
            line(20, 12, "a := @0000002a@;"),
            line(22, 12, ""),
            index(12, 11, &[20, 21, 20, 999, 22]),
        ]);
        let nameless = Nameless::parse(file);
        assert_eq!(nameless.len(), 6);
        let st = nameless.structured_text(1).unwrap();
        assert_eq!(st.lines, vec!["a := @0000002a@;", "b := 2;", ""]);
        assert_eq!(st.other_versions, 0);
        assert_eq!(nameless.structured_text(2), Err(StProblem::NotFound));
    }

    #[test]
    fn a_second_version_with_text_is_counted() {
        let file = fafa(vec![
            object(10, 1, &[]),
            object(11, 10, &[]),
            index(12, 11, &[20]),
            line(20, 12, "x := 1;"),
            object(13, 10, &[]),
            index(14, 13, &[30]),
            line(30, 14, "x := 2;"),
        ]);
        let st = Nameless::parse(file).structured_text(1).unwrap();
        assert_eq!(st.lines, vec!["x := 1;"]);
        assert_eq!(st.other_versions, 1);
    }

    #[test]
    fn the_older_index_keeps_its_first_line() {
        // Versions up to 20: the count comes straight after the object's
        // own four bytes, and the ids after the count.
        let mut rest = vec![0xD2, 0x07, 0, 0];
        rest.extend_from_slice(&2u16.to_le_bytes());
        rest.extend_from_slice(&20u32.to_le_bytes());
        rest.extend_from_slice(&21u32.to_le_bytes());
        let file = fafa(vec![
            object(10, 1, &[]),
            object(11, 10, &[]),
            object(12, 11, &rest),
            line(20, 12, "a := 1;"),
            line(21, 12, "b := 2;"),
        ]);
        assert_eq!(
            Nameless::parse(file).structured_text(1).unwrap().lines,
            ["a := 1;", "b := 2;"]
        );
    }

    #[test]
    fn a_line_of_255_characters_or_more_has_a_two_byte_count() {
        let text = "a := b; ".repeat(40);
        assert!(text.len() >= 255);
        let file = fafa(vec![
            object(10, 1, &[]),
            object(11, 10, &[]),
            index(12, 11, &[20, 21]),
            line(20, 12, &text),
            line(21, 12, "c := 1;"),
        ]);
        assert_eq!(
            Nameless::parse(file).structured_text(1).unwrap().lines,
            [text.as_str(), "c := 1;"]
        );
    }

    #[test]
    fn a_count_form_never_seen_is_reported_not_guessed() {
        let mut long = line(20, 12, &"x".repeat(300));
        let mark = long.windows(3).position(|w| w == LINE_MARK).unwrap();
        long[mark + 4] = 0xFF;
        long[mark + 5] = 0xFF;
        let file = fafa(vec![
            object(10, 1, &[]),
            object(11, 10, &[]),
            index(12, 11, &[20]),
            long,
        ]);
        assert_eq!(
            Nameless::parse(file).structured_text(1),
            Err(StProblem::LongLine)
        );
    }

    #[test]
    fn a_cut_line_is_left_out() {
        let mut cut = line(20, 12, "abcdef");
        cut.truncate(cut.len() - 4);
        let file = fafa(vec![
            object(10, 1, &[]),
            object(11, 10, &[]),
            index(12, 11, &[20, 21]),
            cut,
            line(21, 12, "ok"),
        ]);
        assert_eq!(
            Nameless::parse(file).structured_text(1).unwrap().lines,
            vec!["ok"]
        );
    }

    #[test]
    fn walking_survives_a_parent_loop() {
        let file = fafa(vec![
            object(2, 1, &[]),
            object(3, 2, &[]),
            object(2, 3, &[]),
            object(4, 3, &[]),
        ]);
        let nameless = Nameless::parse(file);
        assert_eq!(nameless.descendants(1), vec![2, 3, 4]);
        assert!(nameless.descendants(77).is_empty());
    }
}
