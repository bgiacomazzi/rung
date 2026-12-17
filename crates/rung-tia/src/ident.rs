//! The reference table of a block.
//!
//! A network does not name its operands. It holds numbers, and the block
//! keeps a table that says what each number stands for: a tag, a member of
//! a data block, a variable of the block's interface, a constant, another
//! block, an instruction. The table is stored as several small XML
//! documents (`IdentXmlPart`), each with a few entries; an entry's kind is
//! its element name and its number is `ID@RID`.
//!
//! Names in the table are stored with the `_xHHHH_` escape for characters
//! XML names do not allow; they are decoded here.

use rung_safe::xml::elements;
use rung_safe::xml::{self, roxmltree, XmlLimits};
use std::collections::HashMap;

/// Most entries kept from one block's table.
pub const MAX_ENTRIES: usize = 2_000_000;
/// Deepest nesting of array indexes followed when an operand is written.
pub const MAX_INDEX_DEPTH: usize = 8;

/// What an entry stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A PLC tag.
    Tag,
    /// A member of a data block (or the block itself), by path.
    Global,
    /// A variable of the block's own interface, by path.
    Local,
    /// A value written in the network.
    Literal,
    /// A constant of the block's interface.
    LocalConstant,
    /// A user constant of a tag table.
    GlobalConstant,
    /// A code block (`FB`, `FC`, `OB`).
    Block,
    /// A data block or a data type, by name.
    DataBlock,
    /// An instruction of the instruction library.
    Instruction,
    /// The parameters of a called block.
    CallInterface,
    /// A jump label.
    Label,
    /// An expression (an array index that is not a plain operand).
    Expression,
    /// Anything else; the element name is kept in `Entry::element`.
    Other,
}

/// One step of a path: a name and the entries that index it, if it is an
/// array element.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    /// Member name.
    pub name: String,
    /// Reference numbers of the index operands.
    pub indexes: Vec<u32>,
}

/// One use of an instruction: the network it is in and the values chosen
/// for the instruction's type parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstructionUse {
    /// The network's id.
    pub network: Option<i64>,
    /// Name and value of each type parameter.
    pub templates: Vec<(String, String)>,
}

/// One entry of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// What it stands for.
    pub kind: Kind,
    /// The element name as stored.
    pub element: String,
    /// `ID@N`: the name of a tag, constant, block, instruction or label.
    pub name: String,
    /// The path of a `Global` or `Local` entry.
    pub path: Vec<Step>,
    /// A slice on the operand (`x0`, `b1`, `w0`, `d0`).
    pub slice: Option<String>,
    /// True for peripheral access (`:P`).
    pub periphery: bool,
    /// Type and text of a literal.
    pub literal: Option<(String, String)>,
    /// Block kind of a block (`FB`, `FC`, `OB`, `DB`).
    pub block_type: String,
    /// Name and section of each parameter (instruction or called block).
    pub parameters: Vec<(String, String)>,
    /// Uses of an instruction, in stored order.
    pub uses: Vec<InstructionUse>,
    /// The memory area of a tag (`Input`, `Output`, `Memory`, ...).
    pub area: String,
    /// For a member of a data block: the entry of the data block.
    pub base: Option<u32>,
    /// The number of a block, as stored with the entry or as the linked
    /// block has it now.
    pub block_number: Option<i64>,
    /// Bit offset and size in bits of an operand that is addressed and
    /// carries no name: `DB3.DBW4` is offset 32, size 16, below block 3;
    /// `MW10` is offset 80, size 16, in the area `Memory`.
    pub absolute: Option<(u64, u32)>,
}

impl Entry {
    fn new(kind: Kind, element: &str) -> Self {
        Entry {
            kind,
            element: element.to_string(),
            name: String::new(),
            path: Vec::new(),
            slice: None,
            periphery: false,
            literal: None,
            block_type: String::new(),
            parameters: Vec::new(),
            uses: Vec::new(),
            area: String::new(),
            base: None,
            block_number: None,
            absolute: None,
        }
    }
}

/// The table: entries by reference number.
#[derive(Debug, Default)]
pub struct Table {
    entries: HashMap<u32, Entry>,
    /// Documents that could not be parsed.
    pub unread: usize,
    /// True when the documents hold more entries than [`MAX_ENTRIES`] and
    /// the rest was not read.
    pub cut: bool,
    /// Members of data blocks whose block has another name now than the
    /// table's documents say.
    pub renamed_bases: usize,
}

/// The UTF-16 unit of an `_xHHHH_` escape at the start of `text`.
fn escaped_unit(text: &str) -> Option<u16> {
    let hex = text
        .strip_prefix("_x")?
        .get(..4)
        .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))?;
    if text.as_bytes().get(6) != Some(&b'_') {
        return None;
    }
    u16::from_str_radix(hex, 16).ok()
}

/// Length of an `_xHHHH_` escape in bytes.
const ESCAPE_LEN: usize = 7;

/// Decodes the `_xHHHH_` escape. Each escape is one UTF-16 unit, so a
/// character outside the basic plane is two escapes in a row, which become
/// that one character. Half of such a pair on its own becomes U+FFFD.
pub fn unescape(text: &str) -> String {
    if !text.contains("_x") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(unit) = escaped_unit(tail) else {
            out.push_str("_x");
            rest = &tail[2..];
            continue;
        };
        rest = &tail[ESCAPE_LEN..];
        let pair =
            escaped_unit(rest).and_then(|second| char::decode_utf16([unit, second]).next()?.ok());
        match pair.filter(|_| (0xd800..0xdc00).contains(&unit)) {
            Some(character) => {
                out.push(character);
                rest = &rest[ESCAPE_LEN..];
            }
            None => out.push(char::from_u32(u32::from(unit)).unwrap_or('\u{fffd}')),
        }
    }
    out.push_str(rest);
    out
}

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    elements(node).find(|child| child.tag_name().name() == name)
}

fn attribute(node: Node<'_, '_>, name: &str) -> String {
    unescape(node.attribute(name).unwrap_or(""))
}

fn kind_of(element: &str) -> Kind {
    match element {
        "SimpleAccess" | "StructuredTagAccess" => Kind::Tag,
        "GlobalAccess" => Kind::Global,
        "InterfaceAccess" | "MultInstAccess" => Kind::Local,
        "LiteralConstant" => Kind::Literal,
        "LocalConstant" => Kind::LocalConstant,
        "GlobalConstant" => Kind::GlobalConstant,
        "FBBlock" | "FCBlock" | "OBBlock" => Kind::Block,
        "AufDBBlock" | "DepDBBlock" | "DataTypeBlock" | "GlobalDBBlock" | "DBBlock" => {
            Kind::DataBlock
        }
        "Instruction" => Kind::Instruction,
        "BlockInterfaceInfo" => Kind::CallInterface,
        "Label" => Kind::Label,
        "Expression" => Kind::Expression,
        _ => Kind::Other,
    }
}

fn numbers(text: &str) -> Vec<u32> {
    text.split(',')
        .filter_map(|piece| piece.trim().parse().ok())
        .collect()
}

fn read_entry(node: Node<'_, '_>) -> Option<(u32, Entry)> {
    let element = node.tag_name().name();
    let id = child(node, "ID")?;
    let number: u32 = id.attribute("RID")?.trim().parse().ok()?;
    let mut entry = Entry::new(kind_of(element), element);
    entry.name = attribute(id, "N");
    let mut bits = None;
    let mut offset = None;
    for part in elements(node) {
        match part.tag_name().name() {
            "OD" => {
                bits = part
                    .attribute("S")
                    .and_then(|text| text.trim().parse::<u32>().ok())
            }
            // The path: one step per level.
            "SSD" => {
                // An offset counts when no member is named with it.
                if part.attribute("MID").unwrap_or("").is_empty() {
                    offset = part
                        .attribute("AO")
                        .and_then(|text| text.trim().parse::<u64>().ok());
                }
                if let Some(slice) = part
                    .attribute("AM")
                    .filter(|slice| !slice.is_empty() && *slice != "None")
                {
                    entry.slice = Some(slice.to_string());
                }
                if let Some(steps) = child(part, "AOS") {
                    for step in elements(steps).filter(|step| step.tag_name().name() == "AO") {
                        entry.path.push(Step {
                            name: attribute(step, "N"),
                            indexes: numbers(step.attribute("RIDI").unwrap_or("")),
                        });
                    }
                }
            }
            "SAD" => {
                entry.area = attribute(part, "R");
                entry.periphery = part
                    .attribute("SAM")
                    .is_some_and(|mode| mode.starts_with("Periph"));
            }
            "CD" => {
                if let Some(value) = child(part, "CB") {
                    entry.literal = Some((attribute(value, "T"), attribute(value, "SV")));
                }
            }
            "BAD" => {
                entry.base = part
                    .attribute("BIRID")
                    .and_then(|text| text.trim().parse().ok())
            }
            "TOD" => {
                entry.block_type = attribute(part, "BT");
                entry.block_number = part
                    .attribute("N")
                    .and_then(|text| text.trim().parse().ok());
            }
            "BIID" => {
                if entry.block_type.is_empty() {
                    entry.block_type = attribute(part, "BT");
                }
                if let Some(list) = child(part, "BPIL") {
                    for parameter in elements(list) {
                        entry
                            .parameters
                            .push((attribute(parameter, "N"), attribute(parameter, "S")));
                    }
                }
            }
            "INSTD" => {
                if let Some(list) = child(part, "LPI") {
                    for parameter in elements(list) {
                        entry
                            .parameters
                            .push((attribute(parameter, "N"), attribute(parameter, "S")));
                    }
                }
                if let Some(list) = child(part, "IUS") {
                    for usage in elements(list) {
                        entry.uses.push(InstructionUse {
                            network: usage
                                .attribute("NId")
                                .and_then(|text| text.trim().parse().ok()),
                            templates: elements(usage)
                                .filter(|value| value.tag_name().name() == "TV")
                                .map(|value| (attribute(value, "N"), attribute(value, "V")))
                                .collect(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    if entry.name.is_empty() && entry.path.is_empty() {
        entry.absolute = offset.zip(bits);
    }
    // A pointer written as an address (`P#DB1.DBX0.0 BYTE 8`) is a literal.
    if element == "Address" && entry.literal.is_some() {
        entry.kind = Kind::Literal;
    }
    Some((number, entry))
}

impl Table {
    /// Reads the documents of one block's table. A document that is not
    /// well-formed is counted and skipped.
    pub fn read(documents: &[String]) -> Self {
        let mut table = Table::default();
        let limits = XmlLimits {
            max_bytes: 64 * 1024 * 1024,
            max_depth: 64,
            max_elements: 2_000_000,
        };
        for text in documents {
            let Ok(document) = xml::parse(text, &limits) else {
                table.unread += 1;
                continue;
            };
            for node in elements(document.root_element()) {
                if table.entries.len() >= MAX_ENTRIES {
                    table.cut = true;
                    return table;
                }
                if let Some((number, entry)) = read_entry(node) {
                    table.entries.insert(number, entry);
                }
            }
        }
        table
    }

    /// Applies the links of the table to objects of the project: the name
    /// of a linked tag, constant or block is the object's name now. A
    /// number the documents have no entry for gets one.
    pub fn link(&mut self, links: &[crate::stored::Link]) {
        for link in links {
            let kind = match (link.block_kind.as_str(), link.constant) {
                _ if link.instruction => Kind::Instruction,
                _ if link.label => Kind::Label,
                ("OB" | "FB" | "FC", _) => Kind::Block,
                ("", true) => Kind::GlobalConstant,
                ("", false) => Kind::Tag,
                _ => Kind::DataBlock,
            };
            let room = self.entries.len() < MAX_ENTRIES;
            match self.entries.get_mut(&link.number) {
                Some(entry) => {
                    let same_family = matches!(
                        (entry.kind, kind),
                        (Kind::Tag, Kind::Tag)
                            | (Kind::GlobalConstant, Kind::GlobalConstant)
                            | (Kind::Block | Kind::DataBlock, Kind::Block | Kind::DataBlock)
                    );
                    if same_family && !link.name.is_empty() {
                        if entry
                            .path
                            .first()
                            .is_some_and(|step| step.name == entry.name)
                        {
                            entry.path[0].name = link.name.clone();
                        }
                        entry.name = link.name.clone();
                        if !link.block_kind.is_empty() {
                            entry.block_type = link.block_kind.clone();
                        }
                        if link.block_number.is_some() {
                            entry.block_number = link.block_number;
                        }
                    }
                }
                None if room => {
                    let mut entry = Entry::new(kind, "Link");
                    entry.name = link.name.clone();
                    entry.block_type = link.block_kind.clone();
                    entry.block_number = link.block_number;
                    self.entries.insert(link.number, entry);
                }
                None => {}
            }
        }
        // A member of a data block starts with the block's name as it is now.
        let renamed: Vec<(u32, String)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.kind == Kind::Global && !entry.path.is_empty())
            .filter_map(|(number, entry)| {
                let base = self.entries.get(&entry.base?)?;
                (base.element == "Link" || base.kind == Kind::DataBlock)
                    .then(|| (*number, base.name.clone()))
                    .filter(|(_, name)| !name.is_empty() && *name != entry.path[0].name)
            })
            .collect();
        self.renamed_bases = renamed.len();
        for (number, name) in renamed {
            if let Some(entry) = self.entries.get_mut(&number) {
                entry.path[0].name = name;
            }
        }
    }

    /// The entry with this reference number.
    pub fn get(&self, number: u32) -> Option<&Entry> {
        self.entries.get(&number)
    }

    /// How many entries the table has.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True for a table without entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A hand-written table in the stored form: a tag, a data block member
    /// with an index, a local, a literal, a call and a timer.
    pub(crate) const TABLE: &str = r#"<?xml version="1.0" encoding="utf-8"?><IdentXmlPart xmlns="http://schemas.siemens.com/Simatic/ES/14/IdentManager/IdentXmlPart.xsd">
<SimpleAccess><ID N="Start_x0020_PB" S="Global" RID="1" IS="1"></ID><SD /><SSD S="U" AM="x0"><AOS /></SSD><SAD R="Input" SAM="Peripherie" /></SimpleAccess>
<GlobalAccess><ID N="" S="Global" RID="2"></ID><SSD S="D"><AOS><AO N="Data" RIDI="" /><AO N="Speed" RIDI="3" /></AOS></SSD></GlobalAccess>
<InterfaceAccess><ID N="" S="Local" RID="3"></ID><SSD S="T"><AOS><AO N="index" RIDI="" /></AOS></SSD></InterfaceAccess>
<LiteralConstant><ID N="" S="Constant" RID="4"></ID><CD CF="Time"><CB ST="Number" T="Time" SV="T_x0023_5s" V="5000" /></CD></LiteralConstant>
<FBBlock><ID N="Motor" S="Global" RID="5"></ID><TOD N="7" BT="FB" /></FBBlock>
<BlockInterfaceInfo><ID N="" S="BlockInterfaceInfo" RID="6"></ID><BIID TORID="5" BT="FB"><BPIL><BPI N="run" S="Input" /><BPI N="done" S="Output" /></BPIL></BIID></BlockInterfaceInfo>
<AufDBBlock><ID N="Motor_DB" S="Global" RID="7"></ID><TOD N="3" BT="DB" /></AufDBBlock>
<Instruction><ID N="TON" S="Instruction" RID="8"></ID><INSTD V="x" DN="IEC_Timer_0"><LPI><LP N="IN" S="Input" /><LP N="Q" S="Output" /></LPI><IUS><IU NId="1"><TV N="time_type" V="Time" T="type" /></IU></IUS></INSTD></Instruction>
<LocalConstant><ID N="LIMIT" S="Local" RID="9"></ID></LocalConstant>
<Oddity><ID N="x" RID="10"></ID></Oddity>
</IdentXmlPart>"#;

    #[test]
    fn entries_are_read_by_number() {
        let table = Table::read(&[TABLE.to_string(), "<broken".to_string()]);
        assert_eq!((table.len(), table.unread), (10, 1));
        let tag = table.get(1).unwrap();
        assert_eq!(
            (
                tag.kind,
                tag.name.as_str(),
                tag.slice.as_deref(),
                tag.periphery
            ),
            (Kind::Tag, "Start PB", Some("x0"), true)
        );
        let member = table.get(2).unwrap();
        assert_eq!(member.path.len(), 2);
        assert_eq!(
            member.path[1],
            Step {
                name: "Speed".into(),
                indexes: vec![3]
            }
        );
        assert_eq!(
            table.get(4).unwrap().literal,
            Some(("Time".into(), "T#5s".into()))
        );
        assert_eq!(
            table.get(6).unwrap().parameters,
            vec![
                ("run".into(), "Input".into()),
                ("done".into(), "Output".into())
            ]
        );
        assert_eq!(
            table.get(8).unwrap().uses[0].templates,
            vec![("time_type".into(), "Time".into())]
        );
        assert_eq!(table.get(10).unwrap().kind, Kind::Other);
        assert!(table.get(11).is_none());
    }

    #[test]
    fn links_give_the_names_of_today() {
        use crate::stored::Link;
        let mut table = Table::read(&[TABLE.to_string()]);
        let link = |number, name: &str, kind: &str| Link {
            number,
            name: name.into(),
            block_kind: kind.into(),
            constant: false,
            instruction: false,
            label: false,
            block_number: None,
        };
        let jump = Link {
            label: true,
            ..link(22, "Done", "")
        };
        let timer = Link {
            instruction: true,
            ..link(23, "TON", "")
        };
        table.link(&[
            link(1, "Start", ""),
            link(5, "Drive", "FB"),
            link(20, "Fresh", ""),
            link(21, "Recipe", "DB"),
            link(4, "Wrong", ""),
            jump,
            timer,
        ]);
        assert_eq!(
            (
                table.get(22).unwrap().kind,
                table.get(22).unwrap().name.as_str()
            ),
            (Kind::Label, "Done")
        );
        assert_eq!(
            (
                table.get(23).unwrap().kind,
                table.get(23).unwrap().name.as_str()
            ),
            (Kind::Instruction, "TON")
        );
        assert_eq!(table.get(1).unwrap().name, "Start");
        assert_eq!(
            (
                table.get(5).unwrap().name.as_str(),
                table.get(5).unwrap().kind
            ),
            ("Drive", Kind::Block)
        );
        assert_eq!(
            (
                table.get(20).unwrap().kind,
                table.get(20).unwrap().name.as_str()
            ),
            (Kind::Tag, "Fresh")
        );
        assert_eq!(table.get(21).unwrap().kind, Kind::DataBlock);
        // A link never turns a literal into a tag.
        assert_eq!(table.get(4).unwrap().kind, Kind::Literal);
    }

    #[test]
    fn escapes_are_decoded() {
        assert_eq!(unescape("a_x0020_b"), "a b");
        assert_eq!(unescape("_x0035_4"), "54");
        assert_eq!(unescape("plain_x"), "plain_x");
        assert_eq!(unescape("_xZZZZ_"), "_xZZZZ_");
        assert_eq!(unescape("_x00e9"), "_x00e9");
        // Two escapes in a row that are the halves of one character.
        assert_eq!(unescape("_xD83D__xDE00_"), "\u{1f600}");
        assert_eq!(unescape("a_xD83D__xDE00_b_x0020_c"), "a\u{1f600}b c");
        // Half a pair on its own, or the halves the wrong way round, cannot be a character.
        assert_eq!(unescape("_xD83D_"), "\u{fffd}");
        assert_eq!(unescape("_xD83D_x"), "\u{fffd}x");
        assert_eq!(unescape("_xDE00__xD83D_"), "\u{fffd}\u{fffd}");
        assert_eq!(unescape("_xD83D__x0041_"), "\u{fffd}A");
        assert_eq!(unescape("_xD83D__xDE0"), "\u{fffd}_xDE0");
    }
}
