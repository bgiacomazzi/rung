//! Block interfaces: from the stored form to the `Sections` of an export.
//!
//! A block's interface is a root document and a list of part documents.
//! In a code block the root's top members are the sections (`Input`,
//! `Output`, `InOut`, `Static`, `Temp`, `Constant`, `Return`); in a data
//! block or a PLC data type they are the members themselves. A member keeps
//! the members below it itself, or names by position (`SubPartIndex`) the
//! part document that holds them; a part is one `Member` element around
//! those members.
//!
//! A member has a name and a type. An elementary type is a number
//! (`RID="0x02000005"` is `Int`); a structure declared in place has a
//! number with the top bit set and no name; any other type is written out
//! in `Type`. `MFlags` bit 4 marks a member the system adds (the start
//! information of an organization block); an export marks those
//! informative, and so does this module.
//!
//! Start values are in a part document named `Values`: one `V` per value
//! with the path of member ids (`p="53:51"`) and the text (`v`). Member
//! comments are attributes of a comments object, named by the same path.
//! A member of a system type (`TON_TIME`) names a part that is the type's
//! own root document; its members are listed below the member as an export
//! lists them, without those marked hidden (`MFlags` bit 4 set and the low
//! three bits clear).

use crate::ident::unescape;
use crate::network::escape;
use crate::stored::StoredInterface;
use rung_safe::xml::{self, roxmltree, XmlLimits};

/// Deepest nesting of structures written out.
const MAX_DEPTH: usize = 24;
/// Most members written for one block.
const MAX_MEMBERS: usize = 500_000;
/// Longest document one interface is written as. A part can name itself,
/// so the members written are not bounded by what the file holds.
const MAX_OUT_BYTES: usize = 64 * 1024 * 1024;
/// Most bytes of member ids put on the path, over all members of one
/// interface. An id is not written out, so the cap on the document does
/// not count it, and a part that names itself can bring a long one back
/// any number of times.
const MAX_PATH_BYTES: usize = MAX_OUT_BYTES;

/// Elementary types by the low byte of their number (`0x020000NN`).
const ELEMENTARY: &[(u32, &str)] = &[
    (0x00, "Void"),
    (0x01, "Bool"),
    (0x02, "Byte"),
    (0x03, "Char"),
    (0x04, "Word"),
    (0x05, "Int"),
    (0x06, "DWord"),
    (0x07, "DInt"),
    (0x08, "Real"),
    (0x09, "Date"),
    (0x0a, "Time_Of_Day"),
    (0x0b, "Time"),
    (0x0c, "S5Time"),
    (0x0e, "Date_And_Time"),
    (0x13, "String"),
    (0x16, "Any"),
    (0x19, "Block_DB"),
    (0x1c, "Counter"),
    (0x1d, "Timer"),
    (0x30, "LReal"),
    (0x31, "ULInt"),
    (0x32, "LInt"),
    (0x33, "LWord"),
    (0x34, "USInt"),
    (0x35, "UInt"),
    (0x36, "UDInt"),
    (0x37, "SInt"),
    (0x3d, "WChar"),
    (0x3e, "WString"),
    (0x3f, "Variant"),
    (0x40, "LTime"),
    (0x41, "LTime_Of_Day"),
    (0x42, "LDT"),
    (0x43, "DTL"),
    (0x60, "Remote"),
    (0x90, "HW_ANY"),
    (0x93, "HW_DEVICE"),
    (0x95, "HW_IO"),
    (0x97, "HW_SUBMODULE"),
    (0x98, "HW_HSC"),
    (0x99, "HW_PWM"),
    (0x9a, "HW_PTO"),
    (0x9b, "HW_INTERFACE"),
    (0xaa, "CONN_OUC"),
    (0xad, "PORT"),
    (0xae, "RTM"),
    (0xd0, "DB_ANY"),
    (0xd1, "DB_WWW"),
];

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

fn members<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children()
        .filter(|child| child.is_element() && child.tag_name().name() == "Member")
}

fn hex(text: Option<&str>) -> Option<u32> {
    u32::from_str_radix(
        text?
            .trim()
            .trim_start_matches("0x")
            .trim_start_matches("0X"),
        16,
    )
    .ok()
}

/// The type name of a member, or an empty text when the file gives a
/// number this reader has no name for.
fn type_name(member: Node<'_, '_>) -> String {
    if let Some(written) = member.attribute("Type").filter(|text| !text.is_empty()) {
        return unescape(written);
    }
    let code = hex(member.attribute("RID"));
    let elementary = code
        .filter(|code| code & 0xffff_ff00 == 0x0200_0000)
        .and_then(|code| ELEMENTARY.iter().find(|(low, _)| *low == code & 0xff))
        .map(|(_, name)| name.to_string());
    match elementary {
        Some(name) => name,
        None if code.is_some_and(|code| code & 0x8000_0000 != 0) => "Struct".to_string(),
        None if members(member).next().is_some() || member.attribute("SubPartIndex").is_some() => {
            "Struct".to_string()
        }
        None => String::new(),
    }
}

/// True for a type whose members an export lists below the member: a
/// structure declared in place and a system type (`TON_TIME`, `TCON_Param`).
/// The members of a PLC data type (a quoted name) are listed with the type,
/// not with every variable of it.
fn lists_members(ty: &str) -> bool {
    let element = ty
        .rsplit_once(" of ")
        .map(|(_, element)| element)
        .filter(|_| ty.starts_with("Array["))
        .unwrap_or(ty);
    !element.starts_with('"')
}

struct Writer<'p> {
    parts: &'p [Option<roxmltree::Document<'p>>],
    values: std::collections::HashMap<&'p str, &'p str>,
    comments: std::collections::HashMap<&'p str, &'p crate::object::Texts>,
    out: String,
    /// The ids of the members from the top down to the one being written,
    /// with `:` between them: what comments and start values are filed by.
    path: String,
    /// Bytes put on the path so far.
    path_bytes: usize,
    written: usize,
    /// Members whose type has no name here.
    unnamed_types: usize,
    /// Above zero while writing the members of another type's root document.
    foreign: usize,
    /// True when a member was left out because the interface nests deeper,
    /// holds more members or is longer than this writer goes.
    cut: bool,
}

impl Writer<'_> {
    /// The members below a node: its own, then those of the part it names.
    fn below(&mut self, node: Node<'_, '_>, depth: usize) {
        for inner in members(node) {
            self.member(inner, depth);
        }
        // Inside the root document of another type the part numbers are
        // that type's own, not this interface's: they are not followed.
        if self.foreign > 0 {
            return;
        }
        let part = node
            .attribute("SubPartIndex")
            .and_then(|text| text.trim().parse::<usize>().ok())
            .and_then(|index| self.parts.get(index))
            .and_then(|part| part.as_ref());
        if let Some(part) = part {
            let foreign = part.root_element().tag_name().name() == "Root";
            if foreign || part.root_element().tag_name().name() == "Member" {
                self.foreign += usize::from(foreign);
                for inner in members(part.root_element()) {
                    // The root document of a block has its sections on top.
                    if foreign
                        && inner.attribute("RID").is_none()
                        && inner.attribute("Type").is_none()
                    {
                        for below in members(inner) {
                            self.member(below, depth);
                        }
                    } else {
                        self.member(inner, depth);
                    }
                }
                self.foreign -= usize::from(foreign);
            }
        }
    }

    fn member(&mut self, member: Node<'_, '_>, depth: usize) {
        if depth > MAX_DEPTH
            || self.written >= MAX_MEMBERS
            || self.out.len() >= MAX_OUT_BYTES
            || self.path_bytes >= MAX_PATH_BYTES
        {
            self.cut = true;
            return;
        }
        let flags = member
            .attribute("MFlags")
            .and_then(|text| text.trim().parse::<u32>().ok())
            .unwrap_or(0);
        // A member the editor does not show.
        if flags & 0x10 != 0 && flags & 0x07 == 0 {
            return;
        }
        self.written += 1;
        let ty = type_name(member);
        if ty.is_empty() {
            self.unnamed_types += 1;
        }
        let above = self.path.len();
        if above > 0 {
            self.path.push(':');
        }
        self.path.push_str(member.attribute("ID").unwrap_or(""));
        self.path_bytes = self.path_bytes.saturating_add(self.path.len() - above);
        let informative = flags & 0x10 != 0 && flags & 0x40 == 0;
        self.out.push_str(&format!(
            "<Member Name=\"{}\" Datatype=\"{}\"{}>",
            escape(&unescape(member.attribute("Name").unwrap_or(""))),
            escape(&ty),
            if informative {
                " Informative=\"true\""
            } else {
                ""
            }
        ));
        if let Some(texts) = self.comments.get(self.path.as_str()) {
            if texts.iter().any(|(_, text)| !text.trim().is_empty()) {
                self.out.push_str("<Comment>");
                for (language, text) in texts.iter() {
                    self.out.push_str(&format!(
                        "<MultiLanguageText Lang=\"{}\">{}</MultiLanguageText>",
                        crate::document::culture(*language),
                        escape(text)
                    ));
                }
                self.out.push_str("</Comment>");
            }
        }
        if let Some(value) = self.values.get(self.path.as_str()) {
            self.out
                .push_str(&format!("<StartValue>{}</StartValue>", escape(value)));
        }
        if lists_members(&ty) {
            self.below(member, depth + 1);
        }
        self.path.truncate(above);
        self.out.push_str("</Member>");
    }
}

/// What was written and what could not be.
#[derive(Debug, Default)]
pub(crate) struct Sections {
    /// A `Sections` element in the form of an export.
    pub xml: String,
    /// Members written.
    pub members: usize,
    /// Members whose type number has no name in this reader.
    pub unnamed_types: usize,
    /// Why the interface was not read, when it was not.
    pub problem: Option<String>,
    /// True when members were left out because the interface nests deeper,
    /// holds more members or is longer than is written.
    pub cut: bool,
}

/// Writes the interface of a block as the `Sections` of an export.
/// `kind` is the block kind: `DB` and `UDT` have members where code blocks
/// have sections. `Instance` writes the interface of a function block the
/// way its instance data block shows it: without the sections that are not
/// kept between calls.
pub(crate) fn sections(stored: &StoredInterface, kind: &str) -> Sections {
    let mut result = Sections {
        xml: "<Sections></Sections>".to_string(),
        ..Sections::default()
    };
    // An instance data block stores no interface of its own.
    let Some(root_text) = stored.root.as_ref().filter(|text| text.contains("<Root")) else {
        return result;
    };
    let limits = XmlLimits {
        max_bytes: 128 * 1024 * 1024,
        max_depth: 100,
        max_elements: 4_000_000,
    };
    let document = match xml::parse(root_text, &limits) {
        Ok(document) => document,
        Err(error) => {
            result.problem = Some(error.to_string());
            return result;
        }
    };
    // A part that does not parse is left out; its members are then missing.
    let mut parts = Vec::with_capacity(stored.parts.len());
    for part in &stored.parts {
        let parsed = part
            .as_deref()
            .filter(|text| text.contains('<'))
            .map(|text| xml::parse(text, &limits));
        if let Some(Err(error)) = &parsed {
            result.problem = Some(error.to_string());
        }
        parts.push(parsed.and_then(Result::ok));
    }
    let mut values = std::collections::HashMap::new();
    for part in parts
        .iter()
        .flatten()
        .filter(|part| part.root_element().tag_name().name() == "Values")
    {
        for value in part
            .root_element()
            .children()
            .filter(|node| node.is_element())
        {
            if let (Some(path), Some(text)) = (value.attribute("p"), value.attribute("v")) {
                values.insert(path, text);
            }
        }
    }
    let comments = stored
        .comments
        .iter()
        .map(|(path, texts)| (path.as_str(), texts))
        .collect();
    let mut writer = Writer {
        parts: &parts,
        values,
        comments,
        out: String::from("<Sections>"),
        path: String::new(),
        path_bytes: 0,
        written: 0,
        unnamed_types: 0,
        foreign: 0,
        cut: false,
    };
    let root = document.root_element();
    match kind {
        "DB" | "UDT" => {
            writer.out.push_str(if kind == "DB" {
                "<Section Name=\"Static\">"
            } else {
                "<Section Name=\"None\">"
            });
            writer.below(root, 0);
            writer.out.push_str("</Section>");
        }
        _ => {
            for section in members(root) {
                if kind == "Instance"
                    && matches!(
                        section.attribute("Name"),
                        Some("Temp" | "Constant" | "Return")
                    )
                {
                    continue;
                }
                writer.out.push_str(&format!(
                    "<Section Name=\"{}\">",
                    escape(section.attribute("Name").unwrap_or(""))
                ));
                writer.below(section, 0);
                writer.out.push_str("</Section>");
            }
        }
    }
    writer.out.push_str("</Sections>");
    result.xml = writer.out;
    result.members = writer.written;
    result.unnamed_types = writer.unnamed_types;
    result.cut = writer.cut;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_come_from_root_and_parts() {
        // Hand-written in the stored form.
        let stored = StoredInterface {
            root: Some(
                r#"<Root><Member ID="2" Name="Input" SubPartIndex="0" /><Member ID="3" Name="Static" SubPartIndex="1" />
                <Member ID="7" Name="Return"><Member ID="51" Name="Ret_Val" RID="0x02000000" /></Member></Root>"#
                    .to_string(),
            ),
            parts: vec![
                Some(r#"<Member><Member ID="55" Name="Run" RID="0x02000001" /><Member ID="56" Name="List" RID="0x02010005" Type="Array[0..3] of Int" /><Offsets/></Member>"#.to_string()),
                Some(r#"<Member><Member ID="57" Name="Drive" RID="0x92010000"><Member ID="58" Name="Speed" RID="0x02000008" /></Member><Member ID="59" Name="Odd" RID="0x020000fe" /></Member>"#.to_string()),
            ],
            comments: Vec::new(),
        };
        let out = sections(&stored, "FB");
        assert_eq!(
            out.xml,
            "<Sections><Section Name=\"Input\"><Member Name=\"Run\" Datatype=\"Bool\"></Member><Member Name=\"List\" Datatype=\"Array[0..3] of Int\"></Member></Section>\
<Section Name=\"Static\"><Member Name=\"Drive\" Datatype=\"Struct\"><Member Name=\"Speed\" Datatype=\"Real\"></Member></Member><Member Name=\"Odd\" Datatype=\"\"></Member></Section>\
<Section Name=\"Return\"><Member Name=\"Ret_Val\" Datatype=\"Void\"></Member></Section></Sections>"
        );
        assert_eq!((out.members, out.unnamed_types), (6, 1));
    }

    #[test]
    fn a_damaged_interface_is_reported() {
        let out = sections(
            &StoredInterface {
                root: Some("<Root><Member".to_string()),
                ..StoredInterface::default()
            },
            "FC",
        );
        assert!(out.problem.is_some());
        assert_eq!(out.xml, "<Sections></Sections>");
    }

    #[test]
    fn data_blocks_and_types_have_members_at_the_top() {
        // Hand-written in the stored form: a structure whose members are in
        // a part, a member of a named type whose expansion is not repeated,
        // a member the system adds, and a values part that is not members.
        let stored = StoredInterface {
            root: Some(
                r#"<Root><Member ID="51" Name="Speed" RID="0x02000008" /><Member ID="53" Name="Limits" RID="0x92010000" SubPartIndex="0" />
                <Member ID="54" Name="Axis" RID="0x12000001" Type="&quot;Axis_t&quot;" SubPartIndex="0" /><Member ID="55" Name="Start" RID="0x02000001" MFlags="23" /></Root>"#
                    .to_string(),
            ),
            parts: vec![
                Some(r#"<Member ParentId="53"><Member ID="51" Name="High" RID="0x02000008" /><Offsets/></Member>"#.to_string()),
                Some(r#"<Values><V p="51" v="1.0" /></Values>"#.to_string()),
            ],
            comments: vec![("53:51".to_string(), vec![(1033, "Upper limit".to_string())])],
        };
        assert_eq!(
            sections(&stored, "DB").xml,
            "<Sections><Section Name=\"Static\"><Member Name=\"Speed\" Datatype=\"Real\"><StartValue>1.0</StartValue></Member>\
<Member Name=\"Limits\" Datatype=\"Struct\"><Member Name=\"High\" Datatype=\"Real\"><Comment><MultiLanguageText Lang=\"en-US\">Upper limit</MultiLanguageText></Comment></Member></Member>\
<Member Name=\"Axis\" Datatype=\"&quot;Axis_t&quot;\"></Member><Member Name=\"Start\" Datatype=\"Bool\" Informative=\"true\"></Member></Section></Sections>"
        );
        assert!(sections(&stored, "UDT")
            .xml
            .starts_with("<Sections><Section Name=\"None\">"));
    }

    #[test]
    fn a_system_type_lists_the_members_its_own_root_holds() {
        // Hand-written in the stored form: a timer whose type comes with its
        // own root document, a library block whose root has only sections
        // (their members are not in this interface), and two values parts
        // of which the later one counts.
        let stored = StoredInterface {
            root: Some(
                r#"<Root><Member ID="5" Name="Static" SubPartIndex="0" /></Root>"#.to_string(),
            ),
            parts: vec![
                Some(r#"<Member><Member ID="53" Name="Delay" RID="0x0200001f" Type="TON_TIME" SubPartIndex="1" /><Member ID="54" Name="Edge" RID="0x0200001f" Type="R_TRIG" SubPartIndex="2" /></Member>"#.to_string()),
                Some(r#"<Root><Member ID="51" Name="PT" RID="0x0200000b" SubPartIndex="0" /><Member ID="52" Name="Q" RID="0x02000001" MFlags="16" /></Root>"#.to_string()),
                Some(r#"<Root InterfaceGuid="g"><Member ID="2" Name="Input" SubPartIndex="0" /><Member ID="5" Name="Static" SubPartIndex="1" /></Root>"#.to_string()),
                Some(r#"<Values><V p="53:51" v="T#1s" /></Values>"#.to_string()),
                Some(r#"<Values><V p="53:51" v="T#5s" /></Values>"#.to_string()),
            ],
            comments: Vec::new(),
        };
        assert_eq!(
            sections(&stored, "FB").xml,
            "<Sections><Section Name=\"Static\"><Member Name=\"Delay\" Datatype=\"TON_TIME\"><Member Name=\"PT\" Datatype=\"Time\"><StartValue>T#5s</StartValue></Member></Member>\
<Member Name=\"Edge\" Datatype=\"R_TRIG\"></Member></Section></Sections>"
        );
    }

    #[test]
    fn long_member_ids_in_a_part_that_names_itself_are_cut_short() {
        // A part of two structures that both name the part again: half a
        // million members before the member cap, every one with the ids of
        // all above it on its path.
        let id = "9".repeat(20_000);
        let stored = StoredInterface {
            root: Some(
                r#"<Root><Member ID="1" Name="Static" SubPartIndex="0" /></Root>"#.to_string(),
            ),
            parts: vec![Some(format!(
                r#"<Member><Member ID="{id}" Name="a" RID="0x92010000" SubPartIndex="0" /><Member ID="{id}" Name="b" RID="0x92010000" SubPartIndex="0" /></Member>"#
            ))],
            comments: Vec::new(),
        };
        let out = sections(&stored, "FB");
        assert!(out.cut);
        assert!(out.members < MAX_MEMBERS / 100, "{} members", out.members);
    }
}
