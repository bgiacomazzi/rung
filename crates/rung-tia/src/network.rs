//! LAD and FBD networks: from the stored form to the form of an export.
//!
//! A stored network is close to what an export holds: parts, operands and
//! the wires between them. The differences:
//!
//! | stored | export |
//! |---|---|
//! | `Part@Gate`, `Negated@PinName`, `@DisableENO` | `Part@Name`, `Negated@Name`, `@DisabledENO` |
//! | `ORef@RefId`: an operand by its number in the reference table | `Access` with the operand written out |
//! | `CRef` with `CodeBlock@RefId`, `Instance@RefId` | `Call/CallInfo` with name, block kind, instance, parameters |
//! | `LRef@RefId`: an instruction of the library, by number | `Part` with the instruction's name and type parameters |
//! | `OCon`, `PCon@PinName` | `IdentCon`, `NameCon@Name` |
//!
//! The text written here is handed to the SimaticML reader, so a network
//! read from a project and the same network read from an export go through
//! one piece of code. A network with anything this module does not know is
//! refused with a reason and shown as not understood, never guessed.
//!
//! Not stored with the network: the version number of a library
//! instruction (the table holds an identifier for it instead), so the parts
//! written here carry no `Version`.

use crate::ident::{Entry, Kind, Table, MAX_INDEX_DEPTH};
use rung_safe::xml::elements;
use rung_safe::xml::{self, roxmltree, XmlLimits};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

/// Longest text the indexes of one path step may be written as. An index
/// is an entry of the table, which may have indexes of its own, so a small
/// table can ask for a great deal.
const MAX_INDEX_BYTES: usize = 4 * 1024 * 1024;

/// How long the text written for one network may get. An operand is an
/// entry of the reference table written out, once for every place that
/// names it, so a short network can ask for any amount of text: one long
/// entry, named many times.
#[derive(Debug)]
pub struct Room {
    bytes: usize,
    over: Cell<bool>,
}

impl Room {
    /// Room for `bytes` of text.
    pub fn new(bytes: usize) -> Self {
        Self {
            bytes,
            over: Cell::new(false),
        }
    }

    /// True when a network was refused because its text did not fit.
    pub fn over(&self) -> bool {
        self.over.get()
    }

    /// Appends `text` to `out` when the two together fit. Otherwise the
    /// network is refused, and that it was for its length is recorded.
    pub(crate) fn add(&self, out: &mut String, text: &str) -> Result<(), String> {
        if out.len().saturating_add(text.len()) > self.bytes {
            self.over.set(true);
            return Err(
                "a network whose operands, written out, are longer than the project may expand to"
                    .to_string(),
            );
        }
        out.push_str(text);
        Ok(())
    }
}

/// Writes text for an attribute value or element content.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            c if (c as u32) < 0x20 => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

fn text_of(node: Node<'_, '_>) -> String {
    node.children()
        .filter(|child| child.is_text())
        .filter_map(|child| child.text())
        .collect()
}

fn number(node: Node<'_, '_>, name: &str) -> Option<u32> {
    node.attribute(name)
        .and_then(|text| text.trim().parse().ok())
}

fn component(name: &str, extra: &str, inner: &str) -> String {
    format!(
        "<Component Name=\"{}\"{extra}>{inner}</Component>",
        escape(name)
    )
}

/// The `Component` elements of a path, with array indexes written as nested
/// operands.
fn path_xml(entry: &Entry, table: &Table, depth: usize, room: &Room) -> Result<String, String> {
    let mut out = String::new();
    let last = entry.path.len().saturating_sub(1);
    for (position, step) in entry.path.iter().enumerate() {
        let mut extra = String::new();
        let mut inner = String::new();
        if !step.indexes.is_empty() {
            extra.push_str(" AccessModifier=\"Array\"");
            for index in &step.indexes {
                room.add(
                    &mut inner,
                    &access_xml(table, *index, None, depth + 1, room)?,
                )?;
                if inner.len() > MAX_INDEX_BYTES {
                    return Err("an array index is longer than this reader writes".to_string());
                }
            }
        }
        if position == last {
            extra.push_str(&modifiers(entry));
        }
        room.add(&mut out, &component(&step.name, &extra, &inner))?;
    }
    Ok(out)
}

fn modifiers(entry: &Entry) -> String {
    let mut extra = String::new();
    if let Some(slice) = &entry.slice {
        extra.push_str(&format!(" SliceAccessModifier=\"{}\"", escape(slice)));
    }
    if entry.periphery {
        extra.push_str(" SimpleAccessModifier=\"Periphery\"");
    }
    extra
}

/// Scope and `Component` elements of an entry that names a variable.
fn symbol(
    entry: &Entry,
    table: &Table,
    depth: usize,
    room: &Room,
) -> Result<(&'static str, String), String> {
    match entry.kind {
        Kind::Tag => {
            // A tag of a structured type continues with a path below the tag.
            let below = if entry
                .path
                .first()
                .is_some_and(|step| step.name == entry.name)
            {
                &entry.path[1..]
            } else {
                &entry.path[..]
            };
            if below.is_empty() {
                return Ok((
                    "GlobalVariable",
                    component(&entry.name, &modifiers(entry), ""),
                ));
            }
            let rest = Entry {
                path: below.to_vec(),
                ..entry.clone()
            };
            Ok((
                "GlobalVariable",
                format!(
                    "{}{}",
                    component(&entry.name, "", ""),
                    path_xml(&rest, table, depth, room)?
                ),
            ))
        }
        Kind::Global | Kind::Local => {
            let scope = if entry.kind == Kind::Global {
                "GlobalVariable"
            } else {
                "LocalVariable"
            };
            if entry.path.is_empty() {
                if entry.name.is_empty() {
                    return Err("an operand without a name".to_string());
                }
                return Ok((scope, component(&entry.name, &modifiers(entry), "")));
            }
            Ok((scope, path_xml(entry, table, depth, room)?))
        }
        Kind::Block | Kind::DataBlock => Ok(("GlobalVariable", component(&entry.name, "", ""))),
        _ => Err(format!(
            "a reference of the kind `{}` where a variable is expected",
            entry.element
        )),
    }
}

/// An operand in the form of an export.
pub fn access_xml(
    table: &Table,
    reference: u32,
    uid: Option<&str>,
    depth: usize,
    room: &Room,
) -> Result<String, String> {
    if depth > MAX_INDEX_DEPTH {
        return Err("array indexes are nested too deeply".to_string());
    }
    let entry = table
        .get(reference)
        .ok_or_else(|| format!("reference {reference} is not in the block's reference table"))?;
    let uid = uid
        .map(|uid| format!(" UId=\"{}\"", escape(uid)))
        .unwrap_or_default();
    let (scope, inner) = match entry.kind {
        Kind::Literal => {
            let (ty, value) = entry.literal.clone().ok_or("a literal without a value")?;
            (
                "LiteralConstant",
                format!(
                    "<Constant><ConstantType>{}</ConstantType><ConstantValue>{}</ConstantValue></Constant>",
                    escape(&ty),
                    escape(&value)
                ),
            )
        }
        Kind::LocalConstant => (
            "LocalConstant",
            format!("<Constant Name=\"{}\"/>", escape(&entry.name)),
        ),
        Kind::GlobalConstant => (
            "GlobalConstant",
            format!("<Constant Name=\"{}\"/>", escape(&entry.name)),
        ),
        Kind::Label => (
            "Label",
            format!("<Label Name=\"{}\"/>", escape(&entry.name)),
        ),
        // A place in a data block given by block number and offset, with
        // no name stored (`%DB3.DBW4`).
        Kind::Global | Kind::Tag if entry.absolute.is_some() => {
            let (offset, bits) = entry.absolute.unwrap_or_default();
            let kind = match bits {
                1 => "Bool",
                8 => "Byte",
                16 => "Word",
                32 => "DWord",
                _ => return Err(format!("an addressed operand of {bits} bits")),
            };
            let place = if entry.kind == Kind::Global {
                let block = entry
                    .base
                    .and_then(|base| table.get(base))
                    .and_then(|block| block.block_number)
                    .ok_or("an addressed operand whose block has no number")?;
                format!("Area=\"DB\" Type=\"{kind}\" BlockNumber=\"{block}\"")
            } else {
                // The stored area names; `Data` and `XData` are read as the
                // open data block and the open instance data block.
                let area = match entry.area.as_str() {
                    "Input" | "Output" | "Memory" if !entry.periphery => entry.area.as_str(),
                    "Data" => "DB",
                    "XData" => "DI",
                    other => return Err(format!("an addressed operand in the area `{other}`")),
                };
                format!("Area=\"{area}\" Type=\"{kind}\"")
            };
            (
                "Address",
                format!("<Address {place} BitOffset=\"{offset}\"/>"),
            )
        }
        _ => {
            let (scope, components) = symbol(entry, table, depth, room)?;
            (scope, format!("<Symbol>{components}</Symbol>"))
        }
    };
    Ok(format!("<Access Scope=\"{scope}\"{uid}>{inner}</Access>"))
}

/// The instance of a call in the form of an export.
pub(crate) fn instance_xml(table: &Table, reference: u32, room: &Room) -> Result<String, String> {
    let entry = table
        .get(reference)
        .ok_or_else(|| format!("instance {reference} is not in the block's reference table"))?;
    let (scope, components) = symbol(entry, table, 0, room)?;
    Ok(format!(
        "<Instance Scope=\"{scope}\">{components}</Instance>"
    ))
}

/// Children shared by parts, calls and library instructions.
fn details(node: Node<'_, '_>, table: &Table, what: &str, room: &Room) -> Result<String, String> {
    let mut out = String::new();
    for detail in elements(node) {
        match detail.tag_name().name() {
            "TemplateValue" => out.push_str(&format!(
                "<TemplateValue Name=\"{}\" Type=\"{}\">{}</TemplateValue>",
                escape(detail.attribute("Name").unwrap_or("")),
                escape(detail.attribute("Type").unwrap_or("")),
                escape(text_of(detail).trim())
            )),
            "Negated" => out.push_str(&format!(
                "<Negated Name=\"{}\"/>",
                escape(
                    detail
                        .attribute("PinName")
                        .or(detail.attribute("Name"))
                        .unwrap_or("")
                )
            )),
            "Equation" => {
                if elements(detail).next().is_some() {
                    return Err(format!("a structured equation in {what}"));
                }
                out.push_str(&format!(
                    "<Equation>{}</Equation>",
                    escape(&text_of(detail))
                ));
            }
            "Instance" => {
                let reference = number(detail, "RefId")
                    .ok_or_else(|| format!("an instance without a reference in {what}"))?;
                room.add(&mut out, &instance_xml(table, reference, room)?)?;
            }
            "AutomaticTyped" | "Invisible" | "CodeBlock" | "Comment" => {}
            other => return Err(format!("`{other}` inside {what}")),
        }
    }
    Ok(out)
}

/// State kept across the networks of one block: how many uses of each
/// library instruction were met so far, per network.
#[derive(Debug, Default)]
pub struct Uses {
    seen: HashMap<(u32, Option<i64>), usize>,
}

/// Rewrites one stored network in the form of an export. A network with
/// nothing on it gives an empty text.
pub fn convert(
    stored: &str,
    table: &Table,
    network: Option<i64>,
    uses: &mut Uses,
    room: &Room,
) -> Result<String, String> {
    let limits = XmlLimits {
        max_bytes: 64 * 1024 * 1024,
        max_depth: 64,
        max_elements: 1_000_000,
    };
    let document = xml::parse(stored, &limits).map_err(|error| error.to_string())?;
    let root = document.root_element();
    if root.tag_name().name() != "FlgNet" {
        return Err(format!(
            "a network document named `{}`",
            root.tag_name().name()
        ));
    }
    let mut labels = String::new();
    let mut parts = String::new();
    let mut wires = String::new();
    // Operands that stand for nothing: a place on the diagram left empty.
    let mut empty: HashSet<&str> = HashSet::new();
    for section in elements(root) {
        match section.tag_name().name() {
            "Labels" => {
                for label in elements(section) {
                    let entry = number(label, "RefId").and_then(|reference| table.get(reference));
                    let name = entry
                        .map(|entry| entry.name.as_str())
                        .ok_or("a label that is not in the reference table")?;
                    let declaration = format!(
                        "<LabelDeclaration UId=\"{}\"><Label Name=\"{}\"/></LabelDeclaration>",
                        escape(label.attribute("UId").unwrap_or("")),
                        escape(name)
                    );
                    room.add(&mut labels, &declaration)?;
                }
            }
            "Parts" => {
                for part in elements(section) {
                    let uid = part.attribute("UId").unwrap_or("");
                    let eno = if part
                        .attribute("DisableENO")
                        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                    {
                        " DisabledENO=\"true\""
                    } else {
                        ""
                    };
                    let written = match part.tag_name().name() {
                        "Part" => {
                            let name = part.attribute("Gate").ok_or("a part without a name")?;
                            let inner = details(part, table, "a part", room)?;
                            format!(
                                "<Part Name=\"{}\" UId=\"{}\"{eno}>{inner}</Part>",
                                escape(name),
                                escape(uid)
                            )
                        }
                        "ORef" => {
                            if let Some(other) = elements(part).next() {
                                return Err(format!(
                                    "an operand given as `{}`",
                                    other.tag_name().name()
                                ));
                            }
                            match number(part, "RefId") {
                                Some(reference) => {
                                    access_xml(table, reference, Some(uid), 0, room)?
                                }
                                None => {
                                    empty.insert(uid);
                                    String::new()
                                }
                            }
                        }
                        "LRef" => {
                            let reference = number(part, "RefId")
                                .ok_or("an instruction without a reference")?;
                            let entry = table
                                .get(reference)
                                .filter(|entry| entry.kind == Kind::Instruction)
                                .ok_or("an instruction that is not in the reference table")?;
                            let position = uses.seen.entry((reference, network)).or_insert(0);
                            let usage = entry
                                .uses
                                .iter()
                                .filter(|usage| usage.network == network)
                                .nth(*position);
                            *position += 1;
                            let mut inner = details(part, table, "an instruction", room)?;
                            for (name, value) in
                                usage.map(|usage| usage.templates.as_slice()).unwrap_or(&[])
                            {
                                inner.push_str(&format!(
                                    "<TemplateValue Name=\"{}\" Type=\"Type\">{}</TemplateValue>",
                                    escape(name),
                                    escape(value)
                                ));
                            }
                            format!(
                                "<Part Name=\"{}\" UId=\"{}\"{eno}>{inner}</Part>",
                                escape(&entry.name),
                                escape(uid)
                            )
                        }
                        "CRef" => {
                            let block = elements(part)
                                .find(|detail| detail.tag_name().name() == "CodeBlock")
                                .and_then(|detail| number(detail, "RefId"))
                                .and_then(|reference| table.get(reference))
                                .ok_or("a call whose block is not in the reference table")?;
                            let mut info = String::new();
                            let mut outside = String::new();
                            for detail in elements(part) {
                                match detail.tag_name().name() {
                                    "CodeBlock" => {}
                                    "Instance" => {
                                        let reference = number(detail, "RefId")
                                            .ok_or("an instance without a reference")?;
                                        room.add(
                                            &mut info,
                                            &instance_xml(table, reference, room)?,
                                        )?;
                                    }
                                    "Negated" => outside.push_str(&format!(
                                        "<Negated Name=\"{}\"/>",
                                        escape(detail.attribute("PinName").unwrap_or(""))
                                    )),
                                    "AutomaticTyped" | "Invisible" | "Comment" => {}
                                    other => return Err(format!("`{other}` inside a call")),
                                }
                            }
                            let interface =
                                number(part, "RefId").and_then(|reference| table.get(reference));
                            for (name, section) in interface
                                .map(|entry| entry.parameters.as_slice())
                                .unwrap_or(&[])
                            {
                                info.push_str(&format!(
                                    "<Parameter Name=\"{}\" Section=\"{}\"/>",
                                    escape(name),
                                    escape(section)
                                ));
                            }
                            format!(
                                "<Call UId=\"{}\"{eno}><CallInfo Name=\"{}\" BlockType=\"{}\">{info}</CallInfo>{outside}</Call>",
                                escape(uid),
                                escape(&block.name),
                                escape(&block.block_type)
                            )
                        }
                        other => return Err(format!("`{other}` among the parts")),
                    };
                    room.add(&mut parts, &written)?;
                }
            }
            "Wires" => {}
            other => return Err(format!("`{other}` in the network")),
        }
    }
    for section in elements(root).filter(|section| section.tag_name().name() == "Wires") {
        for wire in elements(section) {
            let mut ends = Vec::new();
            for (position, end) in elements(wire).enumerate() {
                let uid = end.attribute("UId").unwrap_or("");
                match end.tag_name().name() {
                    "Powerrail" => ends.push("<Powerrail/>".to_string()),
                    "Openbranch" => ends.push("<Openbranch/>".to_string()),
                    "OpenCon" => ends.push(format!("<OpenCon UId=\"{}\"/>", escape(uid))),
                    "OCon" if empty.contains(uid) => {
                        // An empty place fed by an output is an output left
                        // open; an empty place that feeds an input is nothing.
                        if position > 0 {
                            ends.push(format!("<OpenCon UId=\"{}\"/>", escape(uid)));
                        }
                    }
                    "OCon" => ends.push(format!("<IdentCon UId=\"{}\"/>", escape(uid))),
                    "PCon" => ends.push(format!(
                        "<NameCon UId=\"{}\" Name=\"{}\"/>",
                        escape(uid),
                        escape(end.attribute("PinName").unwrap_or(""))
                    )),
                    other => return Err(format!("`{other}` on a wire")),
                }
            }
            if ends.len() >= 2 {
                wires.push_str(&format!("<Wire>{}</Wire>", ends.concat()));
            }
        }
    }
    // A network with nothing on it is stored as a rail and an open branch.
    if parts.is_empty() && empty.is_empty() {
        return Ok(String::new());
    }
    let labels = if labels.is_empty() {
        String::new()
    } else {
        format!("<Labels>{labels}</Labels>")
    };
    Ok(format!(
        "<FlgNet>{labels}<Parts>{parts}</Parts><Wires>{wires}</Wires></FlgNet>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ident::tests::TABLE;

    fn table() -> Table {
        Table::read(&[TABLE.to_string()])
    }

    #[test]
    fn operands_are_written_out() {
        let table = table();
        assert_eq!(
            access_xml(&table, 1, Some("21"), 0, &Room::new(usize::MAX)).unwrap(),
            "<Access Scope=\"GlobalVariable\" UId=\"21\"><Symbol><Component Name=\"Start PB\" SliceAccessModifier=\"x0\" SimpleAccessModifier=\"Periphery\"></Component></Symbol></Access>"
        );
        let member = access_xml(&table, 2, None, 0, &Room::new(usize::MAX)).unwrap();
        assert!(member.contains("<Component Name=\"Speed\" AccessModifier=\"Array\"><Access Scope=\"LocalVariable\"><Symbol><Component Name=\"index\">"), "{member}");
        assert!(access_xml(&table, 4, None, 0, &Room::new(usize::MAX))
            .unwrap()
            .contains("<ConstantValue>T#5s</ConstantValue>"));
        assert!(access_xml(&table, 9, None, 0, &Room::new(usize::MAX))
            .unwrap()
            .contains("Scope=\"LocalConstant\"><Constant Name=\"LIMIT\"/>"));
        assert!(access_xml(&table, 10, None, 0, &Room::new(usize::MAX)).is_err());
        assert!(access_xml(&table, 99, None, 0, &Room::new(usize::MAX)).is_err());
    }

    #[test]
    fn a_stored_network_becomes_an_export_network() {
        let stored = r#"<FlgNet xmlns="http://www.siemens.com/automation/2015/FunctionLadderDiagram" Version="14.0.0.2" Lang="LAD_CLASSIC">
          <Parts>
            <Part UId="21" Gate="Contact"><Negated PinName="operand" /></Part>
            <LRef UId="22" RefId="8" EN="false" ENO="false"><Instance RefId="7" /></LRef>
            <CRef UId="23" RefId="6"><CodeBlock RefId="5" /><Instance RefId="7" /></CRef>
            <ORef UId="24" RefId="1" /><ORef UId="25" /><ORef UId="26" />
          </Parts>
          <Wires>
            <Wire UId="30"><Powerrail /><PCon UId="21" PinName="in" /></Wire>
            <Wire UId="31"><OCon UId="24" /><PCon UId="21" PinName="operand" /></Wire>
            <Wire UId="32"><PCon UId="21" PinName="out" /><PCon UId="22" PinName="IN" /></Wire>
            <Wire UId="33"><OCon UId="25" /><PCon UId="22" PinName="PT" /></Wire>
            <Wire UId="34"><PCon UId="22" PinName="ET" /><OCon UId="26" /></Wire>
          </Parts>
        </FlgNet>"#;
        // The fixture above closes `Wires` wrongly on purpose: not well-formed.
        assert!(convert(
            stored,
            &table(),
            Some(1),
            &mut Uses::default(),
            &Room::new(usize::MAX)
        )
        .is_err());
        let stored = stored.replace("</Parts>\n        </FlgNet>", "</Wires>\n        </FlgNet>");
        let out = convert(
            &stored,
            &table(),
            Some(1),
            &mut Uses::default(),
            &Room::new(usize::MAX),
        )
        .unwrap();
        assert!(
            out.contains("<Part Name=\"Contact\" UId=\"21\"><Negated Name=\"operand\"/></Part>"),
            "{out}"
        );
        assert!(out.contains("<Part Name=\"TON\" UId=\"22\"><Instance Scope=\"GlobalVariable\"><Component Name=\"Motor_DB\"></Component></Instance><TemplateValue Name=\"time_type\" Type=\"Type\">Time</TemplateValue></Part>"), "{out}");
        assert!(out.contains("<Call UId=\"23\"><CallInfo Name=\"Motor\" BlockType=\"FB\"><Instance Scope=\"GlobalVariable\"><Component Name=\"Motor_DB\"></Component></Instance><Parameter Name=\"run\" Section=\"Input\"/><Parameter Name=\"done\" Section=\"Output\"/></CallInfo></Call>"), "{out}");
        // The empty input place leaves no wire; the empty output place is an open output.
        assert!(!out.contains("UId=\"25\""), "{out}");
        assert!(
            out.contains("<Wire><NameCon UId=\"22\" Name=\"ET\"/><OpenCon UId=\"26\"/></Wire>"),
            "{out}"
        );
    }

    #[test]
    fn a_network_with_nothing_on_it_is_empty() {
        let stored =
            "<FlgNet><Parts/><Wires><Wire><Powerrail/><Openbranch/></Wire></Wires></FlgNet>";
        assert_eq!(
            convert(
                stored,
                &table(),
                None,
                &mut Uses::default(),
                &Room::new(usize::MAX)
            )
            .unwrap(),
            ""
        );
    }

    #[test]
    fn unknown_things_are_refused() {
        let table = table();
        for stored in [
            "<Other/>",
            "<FlgNet><Parts><Mystery UId=\"1\"/></Parts></FlgNet>",
            "<FlgNet><Parts><ORef UId=\"1\" RefId=\"77\"/></Parts></FlgNet>",
            "<FlgNet><Parts><ORef UId=\"1\"><AbsoluteReference/></ORef></Parts></FlgNet>",
            "<FlgNet><Parts/><Wires><Wire><Strange/></Wire></Wires></FlgNet>",
        ] {
            assert!(
                convert(
                    stored,
                    &table,
                    None,
                    &mut Uses::default(),
                    &Room::new(usize::MAX)
                )
                .is_err(),
                "{stored}"
            );
        }
    }

    /// A table of one long name and one entry of a thousand path steps,
    /// each with that name as its index.
    fn long_table() -> Table {
        let steps = "<AO N=\"s\" RIDI=\"1\" />".repeat(1000);
        Table::read(&[format!(
            "<IdentXmlPart><LocalConstant><ID N=\"{}\" S=\"Local\" RID=\"1\"></ID></LocalConstant>\
             <InterfaceAccess><ID N=\"\" S=\"Local\" RID=\"2\"></ID><SSD S=\"T\"><AOS>{steps}</AOS></SSD></InterfaceAccess></IdentXmlPart>",
            "a".repeat(100_000)
        )])
    }

    #[test]
    fn a_long_operand_named_many_times_is_given_up_for_its_length() {
        // Half a megabyte of network that would be written as a gigabyte.
        let table = long_table();
        let stored = format!(
            "<FlgNet><Parts>{}</Parts><Wires /></FlgNet>",
            "<ORef UId=\"21\" RefId=\"1\" />".repeat(10_000)
        );
        let room = Room::new(4 * 1024 * 1024);
        assert!(convert(&stored, &table, None, &mut Uses::default(), &room).is_err());
        assert!(room.over());
        // The same network with room for it is read.
        let few = format!(
            "<FlgNet><Parts>{}</Parts><Wires /></FlgNet>",
            "<ORef UId=\"21\" RefId=\"1\" />".repeat(3)
        );
        let room = Room::new(4 * 1024 * 1024);
        assert!(convert(&few, &table, None, &mut Uses::default(), &room).is_ok());
        assert!(!room.over());
    }

    #[test]
    fn one_operand_with_a_long_index_at_every_step_is_given_up_for_its_length() {
        // One reference that would be written as a hundred megabytes.
        let room = Room::new(4 * 1024 * 1024);
        assert!(access_xml(&long_table(), 2, None, 0, &room).is_err());
        assert!(room.over());
    }
}
