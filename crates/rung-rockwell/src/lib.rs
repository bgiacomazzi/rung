//! Reader for Rockwell Logix Designer XML exports (`.L5X`).
//!
//! Reads whole-controller exports and partial exports (a program, a routine,
//! a rung, an Add-On Instruction, a data type) into the neutral model:
//!
//! * Ladder routines become rung trees. The rung text grammar is in
//!   [`neutral`]; the instruction table and the Logix Designer version 36
//!   mnemonic aliases are in [`instructions`].
//! * Structured text stays text, one entry per source line.
//! * Function block diagrams and sequential function charts are kept as
//!   opaque blocks with a normalised text form, and a diagnostic says so.
//! * Source-protected routines and Add-On Instructions are shown as
//!   protected. Nothing is decoded.
//! * Rungs and routines saved with online edits in progress are marked and
//!   reported; nothing is dropped.
//! * Tag values saved from a running controller, timestamps and workstation
//!   details are left out, and counted.
//!
//! [`parse_rung`] and [`LogixInstructions`] are public so that other readers
//! of Logix rung text (the ACD reader) build identical trees.

mod instructions;
mod l5x;
mod neutral;
mod opaque;
mod presets;
mod xmlutil;

pub use instructions::{AddOnSignatures, Known, LogixInstructions, V36_RENAMES};
pub use neutral::{parse_rung_with, RungTextError, MAX_BRANCH_NESTING};

use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{Node, Project};

/// The reader's name in messages.
pub(crate) const NAME: &str = "Rockwell L5X";

/// Every reader this crate provides, for the registry in `rung-formats`.
pub fn readers() -> Vec<Box<dyn Reader>> {
    vec![Box::new(L5xReader)]
}

/// Parses one rung of Logix neutral text (`XIC(a)OTE(b);`) into a tree, with
/// roles, symbols, version 36 aliases and read/write hints filled in from
/// `table`, and Add-On Instruction calls recognised from `add_ons`.
///
/// An instruction that is in neither is kept as a plain box with its operands
/// as written. Text that does not follow the grammar is an error; the caller
/// keeps such a rung as an opaque block rather than guessing.
pub fn parse_rung(
    text: &str,
    table: &LogixInstructions,
    add_ons: &AddOnSignatures,
) -> Result<Node, RungTextError> {
    parse_rung_with(text, |mnemonic, operands| {
        table.build(mnemonic, operands, add_ons).0
    })
}

/// Reader for Rockwell Logix Designer XML exports (`.L5X`).
#[derive(Debug, Clone, Copy, Default)]
pub struct L5xReader;

impl Reader for L5xReader {
    fn id(&self) -> &'static str {
        "rockwell-l5x"
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["l5x"]
    }

    fn sniff(&self, source: &Source<'_>) -> Sniff {
        if source.bytes().is_none() {
            return Sniff::No;
        }
        if head_names_the_root(source.head(4096)) {
            Sniff::Yes
        } else if source.extension() == "l5x" {
            Sniff::Maybe
        } else {
            Sniff::No
        }
    }

    fn read(&self, source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError> {
        let Some(bytes) = source.bytes() else {
            return Err(ReadError::unsupported(
                NAME,
                "an L5X export is one file, not a folder",
            ));
        };
        l5x::read(bytes, options)
    }
}

/// True when the first bytes of a file contain the L5X root element. Works
/// for UTF-8 with or without a byte order mark and for UTF-16 with one.
fn head_names_the_root(head: &[u8]) -> bool {
    const ROOT: &[u8] = b"<RSLogix5000Content";
    let utf16 = head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]);
    if utf16 {
        // The root element name is ASCII, so dropping the zero bytes is enough
        // to find it in either byte order.
        let narrow: Vec<u8> = head.iter().copied().filter(|b| *b != 0).collect();
        return contains(&narrow, ROOT);
    }
    contains(head, ROOT)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sniff(name: &str, bytes: &[u8]) -> Sniff {
        L5xReader.sniff(&Source::File { name, bytes })
    }

    #[test]
    fn sniff_decides_on_content_first() {
        let l5x =
            b"<?xml version=\"1.0\"?>\n<!-- note -->\n<RSLogix5000Content SchemaRevision=\"1.0\">";
        assert_eq!(sniff("export.xml", l5x), Sniff::Yes);
        assert_eq!(sniff("export", l5x), Sniff::Yes);
        assert_eq!(
            sniff(
                "a.L5X",
                b"<project xmlns=\"http://www.plcopen.org/xml/tc6_0201\">"
            ),
            Sniff::Maybe
        );
        assert_eq!(sniff("a.L5X", b""), Sniff::Maybe);
        assert_eq!(sniff("a.xml", b"<project/>"), Sniff::No);
        assert_eq!(sniff("a.acd", b"\x00\x01"), Sniff::No);
    }

    #[test]
    fn sniff_skips_byte_order_marks() {
        let mut utf8 = vec![0xef, 0xbb, 0xbf];
        utf8.extend_from_slice(b"<?xml version=\"1.0\"?><RSLogix5000Content>");
        assert_eq!(sniff("a.xml", &utf8), Sniff::Yes);

        let text = "<?xml version=\"1.0\"?><RSLogix5000Content>";
        let mut utf16le = vec![0xff, 0xfe];
        utf16le.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(sniff("a.xml", &utf16le), Sniff::Yes);
        let mut utf16be = vec![0xfe, 0xff];
        utf16be.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(sniff("a.xml", &utf16be), Sniff::Yes);
    }

    #[test]
    fn a_folder_is_not_an_l5x() {
        let path = std::path::Path::new("/nonexistent/project");
        let source = Source::Folder { path };
        assert_eq!(L5xReader.sniff(&source), Sniff::No);
        assert!(matches!(
            L5xReader.read(&source, &ReadOptions::default()),
            Err(ReadError::Unsupported { .. })
        ));
    }

    #[test]
    fn the_registry_entry() {
        let all = readers();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id(), "rockwell-l5x");
        assert_eq!(all[0].name(), "Rockwell L5X");
        assert_eq!(all[0].extensions(), ["l5x"]);
        assert!(all[0].implemented());
    }

    #[test]
    fn parse_rung_fills_in_the_table() {
        let table = LogixInstructions::new();
        let node = parse_rung("XIC(a)EQ(b,1)MOVE(b,c);", &table, &AddOnSignatures::new()).unwrap();
        assert_eq!(
            rung_model::canonical::node_text(&node),
            "XIC(a) EQU(b,1) MOV(b,c)"
        );
        assert_eq!(node.instructions()[2].mnemonic, "MOVE");
    }
}
