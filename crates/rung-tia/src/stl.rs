//! STL networks: from the stored form to the `StatementList` of an export.
//!
//! A stored STL network is a `Statements` document, one `Statement` per
//! line:
//!
//! * `Token@DispName` is the instruction as the editor shows it; a second
//!   token or a `UserToken` continues it (`L DINO`, `NOP 0`);
//! * `OpdAccess@RefId` is an operand, by its number in the block's
//!   reference table;
//! * `Label` holds the operand of a jump label and a `:` token;
//! * a call is `CALL`, the block, for a function block a `,` token and its
//!   instance data block, then `CallInfo` holding one `ParaExpression` per
//!   parameter. A parameter is named by its `DispName` or, without one, by
//!   `FPNum`: its place, counted from 1, in the parameter list of the
//!   reference table entry `CallInfo@RefId` names. A library instruction
//!   that the table does not hold is named by the `DispName` of its
//!   operand, and its `TemplateParameter` children carry the types chosen
//!   for it;
//! * a `Token` with only `Kw` set to `,`, `[` or `]` is that mark: an
//!   address through a register is the instruction, the area and width
//!   (`DBW`, `W`, nothing for a bit), `[`, the register, `,`, a pointer
//!   constant, `]`; an address through a pointer in a variable is the
//!   area and width, `[`, the variable, `]`;
//! * `LC@DispName` is the comment at the end of the line; a statement with
//!   nothing else is a comment line, a statement with nothing at all an
//!   empty line.
//!
//! The export form is written so that the SimaticML reader gives the same
//! line for a statement of a project as for the same statement of an
//! export: the instruction in the editor's own word, which that reader
//! passes on, and operands, calls and indirect addresses as the elements
//! an export has for them.
//!
//! A statement with anything else in it is refused: the network is then
//! shown as not understood.

use crate::ident::{Kind, Table};
use crate::network::{access_xml, escape, instance_xml, Room};
use crate::scl::entry_name;
use rung_safe::xml::elements;
use rung_safe::xml::{self, roxmltree, XmlLimits};

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

fn reference(node: Node<'_, '_>) -> Result<u32, String> {
    node.attribute("RefId")
        .and_then(|text| text.trim().parse().ok())
        .ok_or_else(|| "an operand without a reference".to_string())
}

/// The name of an entry that is written as a word, not as a variable: a
/// label, a block, an instruction.
fn word(table: &Table, number: u32) -> Result<String, String> {
    let entry = table
        .get(number)
        .ok_or_else(|| format!("reference {number} is not in the block's reference table"))?;
    entry_name(entry, 0)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "an operand without a name".to_string())
}

fn token(text: &str) -> String {
    format!("<StlToken Text=\"{}\"/>", escape(text))
}

fn comment_xml(text: &str) -> String {
    format!("<LineComment><Text>{}</Text></LineComment>", escape(text))
}

enum Piece<'a, 'i> {
    Word(&'a str),
    Mark(&'a str),
    Operand(Node<'a, 'i>),
}

/// Area and width of the word before the bracket of an indirect address,
/// as an export names them: `DBW` is a word of the open data block, `W` a
/// word of whatever area the pointer names, no word at all a bit.
fn area_and_width(word: &str) -> Option<(&'static str, &'static str)> {
    let areas = [
        ("DB", "DB"),
        ("DI", "DI"),
        ("PI", "PeripheryInput"),
        ("PQ", "PeripheryOutput"),
        ("L", "Local"),
        ("M", "Memory"),
        ("I", "Input"),
        ("Q", "Output"),
        ("", "None"),
    ];
    match word {
        "DB" => return Some(("DB", "Block")),
        "DI" => return Some(("DI", "Block")),
        _ => {}
    }
    for (letters, area) in areas {
        let Some(rest) = word.strip_prefix(letters) else {
            continue;
        };
        let in_block = matches!(letters, "DB" | "DI");
        let width = match rest {
            "X" if in_block => "Bit",
            "" if !in_block => "Bit",
            "B" => "Byte",
            "W" => "Word",
            "D" => "Double",
            _ => continue,
        };
        return Some((area, width));
    }
    None
}

/// The bit offset of a pointer constant `P#byte.bit`.
fn pointer_offset(table: &Table, number: u32) -> Option<u64> {
    let (_, text) = table.get(number)?.literal.as_ref()?;
    let (byte, bit) = text
        .trim()
        .strip_prefix("P#")
        .or_else(|| text.trim().strip_prefix("p#"))?
        .split_once('.')?;
    let (byte, bit) = (byte.parse::<u64>().ok()?, bit.parse::<u64>().ok()?);
    (bit < 8)
        .then(|| byte.checked_mul(8)?.checked_add(bit))
        .flatten()
}

/// `[AR1, P#2.0]` or `[#pointer]` after the area word, as an export's
/// `Indirect` operand.
fn indirect(
    area_word: &str,
    inside: &[Piece<'_, '_>],
    table: &Table,
    room: &Room,
) -> Result<String, String> {
    let (area, width) =
        area_and_width(area_word).ok_or_else(|| format!("an indirect address in `{area_word}`"))?;
    let inner = match inside {
        [Piece::Word(register @ ("AR1" | "AR2")), Piece::Mark(","), Piece::Operand(pointer)]
            if width != "Block" =>
        {
            let offset = pointer_offset(table, reference(*pointer)?)
                .ok_or("a register address whose offset is not a pointer constant")?;
            return Ok(format!("<Access Scope=\"Address\"><Indirect Area=\"{area}\" Width=\"{width}\" Register=\"{register}\" BitOffset=\"{offset}\"/></Access>"));
        }
        [Piece::Operand(pointer)] if area != "None" => {
            access_xml(table, reference(*pointer)?, None, 1, room)?
        }
        _ => return Err("an indirect address of a form this reader does not know".to_string()),
    };
    Ok(format!("<Access Scope=\"Address\"><Indirect Area=\"{area}\" Width=\"{width}\">{inner}</Indirect></Access>"))
}

/// A call as an export's `CallInfo` or `Instruction` operand.
fn call_xml(
    target: Node<'_, '_>,
    instance: Option<Node<'_, '_>>,
    call: Node<'_, '_>,
    table: &Table,
    room: &Room,
) -> Result<String, String> {
    let entry = table.get(reference(target)?);
    let mut inner = String::new();
    let (element, name) = match entry {
        // A library instruction the table does not hold carries its name.
        None => (
            "Instruction",
            target
                .attribute("DispName")
                .filter(|name| !name.is_empty())
                .ok_or("a call whose target is not in the block's reference table")?
                .to_string(),
        ),
        Some(entry) => match entry.kind {
            Kind::Instruction => ("Instruction", entry.name.clone()),
            Kind::Block => ("CallInfo", entry.name.clone()),
            // A call through an instance of the block's own interface.
            Kind::Local | Kind::Global | Kind::Tag if instance.is_none() => {
                inner.push_str(&instance_xml(table, reference(target)?, room)?);
                ("CallInfo", String::new())
            }
            _ => return Err(format!("a call of a `{}`", entry.element)),
        },
    };
    if name.is_empty() && inner.is_empty() {
        return Err("a call without a name".to_string());
    }
    if let Some(instance) = instance {
        room.add(
            &mut inner,
            &instance_xml(table, reference(instance)?, room)?,
        )?;
    }
    let listed = call
        .attribute("RefId")
        .and_then(|text| text.trim().parse().ok())
        .and_then(|number| table.get(number));
    for part in elements(call) {
        match part.tag_name().name() {
            "TemplateParameter" => {
                let key = part
                    .attribute("Name")
                    .ok_or("a template value without a name")?;
                inner.push_str(&format!(
                    "<TemplateValue Name=\"{}\" Type=\"Type\">{}</TemplateValue>",
                    escape(key),
                    escape(part.attribute("Value").unwrap_or(""))
                ));
            }
            // The word between two template values.
            "Token" if part.attribute("Type") == Some("LinkingWord") => {}
            "ParaExpression" => {
                let name = match part.attribute("DispName").filter(|name| !name.is_empty()) {
                    Some(name) => name.to_string(),
                    None => {
                        let place = part
                            .attribute("FPNum")
                            .and_then(|text| text.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        let found = place
                            .checked_sub(1)
                            .and_then(|index| listed?.parameters.get(index));
                        found
                            .map(|(name, _)| name.clone())
                            .ok_or("a call parameter that is not in the reference table")?
                    }
                };
                let mut value = String::new();
                for piece in elements(part) {
                    match piece.tag_name().name() {
                        "OpdAccess" if value.is_empty() => {
                            value = access_xml(table, reference(piece)?, None, 0, room)?
                        }
                        "LC" => {
                            value.push_str(&comment_xml(piece.attribute("DispName").unwrap_or("")))
                        }
                        _ => return Err("a call parameter that is not one operand".to_string()),
                    }
                }
                room.add(
                    &mut inner,
                    &format!("<Parameter Name=\"{}\">{value}</Parameter>", escape(&name)),
                )?;
            }
            "LC" => inner.push_str(&comment_xml(part.attribute("DispName").unwrap_or(""))),
            other => return Err(format!("`{other}` in a call")),
        }
    }
    Ok(format!(
        "<Access Scope=\"Call\"><{element} Name=\"{}\">{inner}</{element}></Access>",
        escape(&name)
    ))
}

/// One stored statement as a statement of an export.
fn statement(node: Node<'_, '_>, table: &Table, room: &Room) -> Result<String, String> {
    let mut out = String::new();
    let mut label = String::new();
    let mut pieces: Vec<Piece<'_, '_>> = Vec::new();
    let mut call = None;
    let mut comment = None;
    for part in elements(node) {
        match part.tag_name().name() {
            "Label" => {
                let operand = elements(part)
                    .find(|inner| inner.tag_name().name() == "OpdAccess")
                    .ok_or("a label without a name")?;
                label = format!(
                    "<LabelDeclaration><Label Name=\"{}\"/></LabelDeclaration>",
                    escape(&word(table, reference(operand)?)?)
                );
            }
            // Punctuation: the comma between a called block and its
            // instance, the brackets of an indirect address.
            "Token" if part.attribute("DispName").is_none() => match part.attribute("Kw") {
                Some(mark @ ("," | "[" | "]")) => pieces.push(Piece::Mark(mark)),
                _ => return Err("an instruction without a name".to_string()),
            },
            "Token" | "UserToken" => pieces.push(Piece::Word(
                part.attribute("DispName")
                    .ok_or("an instruction without a name")?,
            )),
            "OpdAccess" => pieces.push(Piece::Operand(part)),
            "CallInfo" if call.is_none() => call = Some(part),
            "LC" if comment.is_none() => comment = Some(part.attribute("DispName").unwrap_or("")),
            other => return Err(format!("`{other}` in a statement")),
        }
    }
    let comment = comment.map(comment_xml).unwrap_or_default();
    out.push_str("<StlStatement>");
    out.push_str(&label);
    // The instruction: the words up to the first operand or mark.
    let words: Vec<&str> = pieces
        .iter()
        .map_while(|piece| {
            if let Piece::Word(text) = piece {
                Some(*text)
            } else {
                None
            }
        })
        .collect();
    let rest = &pieces[words.len()..];
    let body = if let Some(call) = call {
        let (target, instance) = match rest {
            [Piece::Operand(target)] => (*target, None),
            [Piece::Operand(target), Piece::Mark(","), Piece::Operand(instance)] => {
                (*target, Some(*instance))
            }
            _ => return Err("a call of a form this reader does not know".to_string()),
        };
        format!(
            "{}{}",
            token(&words.join(" ")),
            call_xml(target, instance, call, table, room)?
        )
    } else {
        match rest {
            [] if words.is_empty() && !comment.is_empty() => {
                format!("{comment}{}", token("COMMENT"))
            }
            [] if words.is_empty() => String::new(),
            [] => token(&words.join(" ")),
            [Piece::Operand(operand)] => {
                let number = reference(*operand)?;
                // An instruction named where an operand stands is a word.
                if table
                    .get(number)
                    .is_some_and(|entry| entry.kind == Kind::Instruction)
                {
                    token(&format!("{} {}", words.join(" "), word(table, number)?))
                } else {
                    format!(
                        "{}{}",
                        token(&words.join(" ")),
                        access_xml(table, number, None, 0, room)?
                    )
                }
            }
            [Piece::Mark("["), inside @ .., Piece::Mark("]")] if !words.is_empty() => {
                // The last word before the bracket is the area, unless it
                // is the instruction itself (a bit through a register).
                let (instruction, area) = match words.as_slice() {
                    [first @ .., area] if !first.is_empty() => (first.join(" "), *area),
                    _ => (words.join(" "), ""),
                };
                format!(
                    "{}{}",
                    token(&instruction),
                    indirect(area, inside, table, room)?
                )
            }
            _ => return Err("a statement of a form this reader does not know".to_string()),
        }
    };
    out.push_str(&body);
    // A comment line has its comment before the token already.
    if !(rest.is_empty() && words.is_empty()) {
        out.push_str(&comment);
    }
    out.push_str("</StlStatement>");
    Ok(out)
}

/// Rewrites one stored STL network in the form of an export. A network
/// without statements gives an empty text.
pub fn convert(stored: &str, table: &Table, room: &Room) -> Result<String, String> {
    let limits = XmlLimits {
        max_bytes: 64 * 1024 * 1024,
        max_depth: 32,
        max_elements: 2_000_000,
    };
    let document = xml::parse(stored, &limits).map_err(|error| error.to_string())?;
    let root = document.root_element();
    if root.tag_name().name() != "Statements" {
        return Err(format!(
            "a network document named `{}`",
            root.tag_name().name()
        ));
    }
    let mut out = String::new();
    for node in elements(root) {
        if node.tag_name().name() != "Statement" {
            return Err(format!("`{}` in a statement list", node.tag_name().name()));
        }
        room.add(&mut out, &statement(node, table, room)?)?;
    }
    if out.is_empty() {
        return Ok(out);
    }
    Ok(format!("<StatementList>{out}</StatementList>"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ident::tests::TABLE;

    #[test]
    fn statements_become_export_statements() {
        let table = Table::read(&[TABLE.to_string()]);
        // Hand-written in the stored form.
        let stored = r#"<Statements Version="14.0.0.0"><Statement TokenProperty="1"><Token Kw="1" DispName="A" /><OpdAccess NumBLs="1" RefId="3" /></Statement>
            <Statement><Token Kw="7" DispName="=" /><OpdAccess RefId="1" /></Statement></Statements>"#;
        let out = convert(stored, &table, &Room::new(usize::MAX)).unwrap();
        assert!(out.starts_with("<StatementList><StlStatement><StlToken Text=\"A\"/><Access Scope=\"LocalVariable\"><Symbol><Component Name=\"index\">"), "{out}");
        assert!(
            out.contains("<StlToken Text=\"=\"/><Access Scope=\"GlobalVariable\">"),
            "{out}"
        );
        assert_eq!(
            convert("<Statements/>", &table, &Room::new(usize::MAX)).unwrap(),
            ""
        );
    }

    #[test]
    fn what_is_not_known_is_refused() {
        let table = Table::read(&[TABLE.to_string()]);
        for stored in [
            "<FlgNet/>",
            "<Statements><Other/></Statements>",
            "<Statements><Statement><Strange/></Statement></Statements>",
            "<Statements><Statement><Token DispName=\"L\"/><OpdAccess RefId=\"77\"/></Statement></Statements>",
            "<Statements><Statement><Token DispName=\"L\"/><Token Kw=\"{\"/></Statement></Statements>",
            "<Statements><Statement><Token DispName=\"L\"/><OpdAccess RefId=\"1\"/><OpdAccess RefId=\"3\"/></Statement></Statements>",
            "<Statements><Statement><Token DispName=\"L\"/><OpdAccess RefId=\"1\"/><Token DispName=\"X\"/></Statement></Statements>",
            "<Statements><Statement><Token DispName=\"CALL\"/><OpdAccess RefId=\"5\"/><CallInfo RefId=\"6\"><ParaExpression FPNum=\"9\"><OpdAccess RefId=\"1\"/></ParaExpression></CallInfo></Statement></Statements>",
            "<Statements><Statement><Token DispName=\"CALL\"/><OpdAccess RefId=\"0\"/><CallInfo RefId=\"0\"/></Statement></Statements>",
            // An indirect address in an area word that does not exist, and
            // one whose offset is not a pointer constant.
            "<Statements><Statement><Token DispName=\"L\"/><Token DispName=\"ZZ\"/><Token Kw=\"[\"/><OpdAccess RefId=\"1\"/><Token Kw=\"]\"/></Statement></Statements>",
            "<Statements><Statement><Token DispName=\"L\"/><Token DispName=\"W\"/><Token Kw=\"[\"/><Token DispName=\"AR1\"/><Token Kw=\",\"/><OpdAccess RefId=\"4\"/><Token Kw=\"]\"/></Statement></Statements>",
        ] {
            assert!(convert(stored, &table, &Room::new(usize::MAX)).is_err(), "{stored}");
        }
    }

    /// The lines the SimaticML reader gives for a stored network.
    fn lines(stored: &str, table: &Table) -> Vec<String> {
        let export = convert(stored, table, &Room::new(usize::MAX)).unwrap();
        let document = format!(
            r#"<Document><SW.Blocks.FC ID="0"><AttributeList><Name>F</Name><ProgrammingLanguage>STL</ProgrammingLanguage></AttributeList><ObjectList>
            <SW.Blocks.CompileUnit ID="1" CompositionName="CompileUnits"><AttributeList><NetworkSource>{export}</NetworkSource><ProgrammingLanguage>STL</ProgrammingLanguage></AttributeList></SW.Blocks.CompileUnit>
            </ObjectList></SW.Blocks.FC></Document>"#
        );
        use rung_model::reader::{ReadOptions, Reader, Source};
        let source = Source::File {
            name: "F.xml",
            bytes: document.as_bytes(),
        };
        let project = rung_siemens::SiemensReader
            .read(&source, &ReadOptions::default())
            .unwrap();
        let rung_model::RoutineBody::Rungs(rungs) =
            &project.controller.programs[0].routines[0].body
        else {
            panic!("networks expected")
        };
        match &rungs[0].content {
            rung_model::RungContent::Text { lines, .. } => lines.clone(),
            other => panic!(
                "lines expected, got {other:?} with {:?}",
                project.diagnostics
            ),
        }
    }

    #[test]
    fn labels_jumps_calls_comments_and_indirect_addresses() {
        let more =
            r#"<IdentXmlPart><Label><ID N="Done" S="Label" RID="11"></ID></Label></IdentXmlPart>"#;
        let pointer = r#"<IdentXmlPart><LiteralConstant><ID N="" S="Constant" RID="12"></ID><CD CF="Pointer"><CB ST="Number" T="Pointer" SV="P_x0023_2.4" V="0" /></CD></LiteralConstant></IdentXmlPart>"#;
        // A word of data block 3 by its place, no name stored.
        let addressed = r#"<IdentXmlPart><GlobalAccess><ID N="" S="Global" RID="13"></ID><OD S="16" /><SD /><SSD S="U" AA="C" AO="32" SO="0" MID=""><AOS /></SSD><BAD BIRID="7" /></GlobalAccess></IdentXmlPart>"#;
        // A word of the open instance data block and a memory bit, no tag.
        let areas = r#"<IdentXmlPart><SimpleAccess><ID N="" S="Global" RID="14"></ID><OD S="16" /><SD /><SSD S="U" AA="undef" AO="48" SO="0" MID=""><AOS /></SSD><SAD R="XData" SAM="None" /></SimpleAccess>
            <SimpleAccess><ID N="" S="Global" RID="15"></ID><OD S="1" /><SD /><SSD S="U" AA="C" AO="83" SO="0" MID=""><AOS /></SSD><SAD R="Memory" SAM="None" /></SimpleAccess></IdentXmlPart>"#;
        let table = Table::read(&[
            TABLE.to_string(),
            more.to_string(),
            pointer.to_string(),
            addressed.to_string(),
            areas.to_string(),
        ]);
        assert!(
            table.get(12).is_some_and(|entry| entry.literal.is_some()),
            "the pointer constant of this test is not read as a literal"
        );
        // Hand-written in the stored form.
        let stored = r#"<Statements>
            <Statement><Label><OpdAccess RefId="11" /><Token Kw=":" /></Label><Token Kw="239" DispName="NOP" /><UserToken Type="Constant" DispName="0" /></Statement>
            <Statement><Token DispName="L" /><Token Type="PartialKeyword" DispName="DINO" /><LC DispName=" which block" /></Statement>
            <Statement><Token DispName="JC" /><OpdAccess RefId="11" /></Statement>
            <Statement><Token DispName="T" /><OpdAccess RefId="13" /></Statement>
            <Statement><Token DispName="L" /><OpdAccess RefId="14" /></Statement>
            <Statement><Token DispName="A" /><OpdAccess RefId="15" /></Statement>
            <Statement />
            <Statement><LC DispName=" a line of words" /></Statement>
            <Statement><Token DispName="T" /><Token Type="PartialKeyword" DispName="DID" /><Token Kw="[" /><Token Type="PartialKeyword" DispName="AR1" /><Token Kw="," /><OpdAccess RefId="12" /><Token Kw="]" /></Statement>
            <Statement><Token DispName="A" /><Token Kw="[" /><Token Type="PartialKeyword" DispName="AR2" /><Token Kw="," /><OpdAccess RefId="12" /><Token Kw="]" /></Statement>
            <Statement><Token DispName="L" /><Token Type="PartialKeyword" DispName="DBW" /><Token Kw="[" /><OpdAccess RefId="3" /><Token Kw="]" /></Statement>
            <Statement><Token DispName="OPN" /><Token Type="PartialKeyword" DispName="DB" /><Token Kw="[" /><OpdAccess RefId="3" /><Token Kw="]" /></Statement>
            <Statement><Token DispName="CALL" /><OpdAccess RefId="5" /><Token Kw="," /><OpdAccess RefId="7" />
              <CallInfo RefId="6"><ParaExpression FPNum="1"><OpdAccess RefId="2" /><LC DispName=" why" /></ParaExpression><ParaExpression FPNum="2" /></CallInfo><LC DispName=" start it" /></Statement>
            <Statement><Token DispName="CALL" /><OpdAccess RefId="0" DispName="SCALE_X" />
              <CallInfo RefId="0" DispName="SCALE_X"><TemplateParameter Type="Type" Name="src_type" Value="Real" /><Token Type="LinkingWord" DispName="TO" /><TemplateParameter Type="Type" Name="dest_type" Value="Int" />
              <ParaExpression FPNum="1" DispName="VALUE"><OpdAccess RefId="3" /></ParaExpression></CallInfo></Statement>
            </Statements>"#;
        let parameters = table
            .get(6)
            .map(|entry| entry.parameters.clone())
            .unwrap_or_default();
        assert!(
            parameters.len() >= 2,
            "the call entry of the shared table has two parameters"
        );
        assert_eq!(
            lines(stored, &table),
            vec![
                "Done: NOP 0".to_string(),
                "L DINO // which block".to_string(),
                "JC Done".to_string(),
                "T %DB3.DBW4".to_string(),
                "L %DIW6".to_string(),
                "A %M10.3".to_string(),
                String::new(),
                "// a line of words".to_string(),
                "T DID [AR1, P#2.4]".to_string(),
                "A [AR2, P#2.4]".to_string(),
                "L DBW [#index]".to_string(),
                "OPN DB [#index]".to_string(),
                "CALL \"Motor\", \"Motor_DB\" // start it".to_string(),
                format!("    {} := \"Data\".Speed[#index] // why", parameters[0].0),
                format!("    {} :=", parameters[1].0),
                "CALL SCALE_X".to_string(),
                "    src_type := Real".to_string(),
                "    dest_type := Int".to_string(),
                "    VALUE := #index".to_string(),
            ]
        );
    }

    #[test]
    fn a_long_operand_named_many_times_is_given_up_for_its_length() {
        // Half a megabyte of statements that would be written as a gigabyte.
        let table = Table::read(&[format!(
            "<IdentXmlPart><LocalConstant><ID N=\"{}\" S=\"Local\" RID=\"1\"></ID></LocalConstant></IdentXmlPart>",
            "a".repeat(100_000)
        )]);
        let stored = format!(
            "<Statements>{}</Statements>",
            "<Statement><Token DispName=\"L\" /><OpdAccess RefId=\"1\" /></Statement>"
                .repeat(10_000)
        );
        let room = Room::new(4 * 1024 * 1024);
        assert!(convert(&stored, &table, &room).is_err());
        assert!(room.over());
    }
}
