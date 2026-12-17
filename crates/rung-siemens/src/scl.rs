//! SCL networks: source text rebuilt from the token stream.
//!
//! `StructuredText` is not text. It is a flat stream of tokens, blanks, line
//! breaks and operands. The text is rebuilt with one walk in document order;
//! every `UId` is ignored.
//!
//! Three things are best-effort and are reported when they occur:
//! comments marked `Inserted` (written here as `(* ... *)`), calls to user
//! blocks without an instance (`CallInfo`, the name is written as the file
//! has it), and elements this walk does not know (their children are walked,
//! the element itself adds nothing).

use crate::access::has_quotes;
use crate::flgnet::NetError;
use crate::xmlutil::{child, child_text, elements, is_true, local, text_of, XNode};
use std::collections::BTreeSet;

/// Longest text one network may rebuild to.
const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
/// Most blanks one element may ask for.
const MAX_BLANKS: usize = 4096;
/// Most line breaks one element may ask for. A line of the text is kept
/// as a string of its own, which takes far more room than the break does,
/// so this is held well below the blanks. Source text with twenty blank
/// lines in a row is rare.
const MAX_LINE_BREAKS: usize = 256;

/// The rebuilt text and what was best-effort in it.
#[derive(Debug, Default)]
pub(crate) struct SclText {
    pub text: String,
    /// Plain words for each best-effort construct met.
    pub notes: BTreeSet<String>,
}

/// Rebuilds the source text of a `StructuredText` element.
pub(crate) fn reconstruct(structured_text: XNode<'_, '_>) -> Result<SclText, NetError> {
    let mut out = SclText::default();
    for item in elements(structured_text) {
        emit(item, &mut out)?;
    }
    Ok(out)
}

fn push(out: &mut SclText, text: &str) -> Result<(), NetError> {
    if out.text.len().saturating_add(text.len()) > MAX_TEXT_BYTES {
        return Err(NetError::Unrecognised(
            "the network's text is larger than this reader rebuilds".into(),
        ));
    }
    out.text.push_str(text);
    Ok(())
}

fn repeat(node: XNode<'_, '_>, most: usize) -> usize {
    node.attribute("Num")
        .and_then(|text| text.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .min(most)
}

fn emit_children(node: XNode<'_, '_>, out: &mut SclText) -> Result<(), NetError> {
    for item in elements(node) {
        emit(item, out)?;
    }
    Ok(())
}

fn emit(node: XNode<'_, '_>, out: &mut SclText) -> Result<(), NetError> {
    match local(node) {
        "Token" => push(out, node.attribute("Text").unwrap_or("")),
        "Blank" => push(out, &" ".repeat(repeat(node, MAX_BLANKS))),
        "NewLine" => push(out, &"\n".repeat(repeat(node, MAX_LINE_BREAKS))),
        "Text" => push(out, &text_of(node)),
        "LineComment" => emit_comment(node, out),
        "Access" => emit_access(node, out),
        "Symbol" => emit_children(node, out),
        "Component" => {
            let name = node.attribute("Name").unwrap_or("");
            if has_quotes(node) {
                push(out, &format!("\"{name}\""))?;
            } else {
                push(out, name)?;
            }
            emit_children(node, out)
        }
        "Constant" => {
            if let Some(value) = child_text(node, "ConstantValue") {
                push(out, &value)
            } else {
                push(out, node.attribute("Name").unwrap_or(""))
            }
        }
        "CallInfo" => match child(node, "Instance") {
            Some(instance) => emit_instance_call(node, instance, out),
            None => {
                out.notes.insert(
                    "a call to a user block, whose name is written as the file has it".into(),
                );
                emit_named(node, out)
            }
        },
        "Instruction" | "Parameter" | "Label" | "PredefinedVariable" => emit_named(node, out),
        // Settings of the element above, not text.
        "AttributeList" | "BooleanAttribute" | "StringAttribute" | "IntegerAttribute"
        | "ConstantType" | "TemplateValue" => Ok(()),
        other => {
            out.notes.insert(format!(
                "an element named {other}, which adds nothing to the text"
            ));
            emit_children(node, out)
        }
    }
}

/// An element whose `Name` is part of the text, followed by its children.
fn emit_named(node: XNode<'_, '_>, out: &mut SclText) -> Result<(), NetError> {
    if let Some(name) = node.attribute("Name") {
        if has_quotes(node) {
            push(out, &format!("\"{name}\""))?;
        } else {
            push(out, name)?;
        }
    }
    emit_children(node, out)
}

/// A call through an instance: the text names the instance, a variable of
/// the block (`#Motor(`) or a data block (`"Motor_DB"(`), not the block the
/// call info also names.
fn emit_instance_call(
    call: XNode<'_, '_>,
    instance: XNode<'_, '_>,
    out: &mut SclText,
) -> Result<(), NetError> {
    let local_variable = instance.attribute("Scope") == Some("LocalVariable");
    if local_variable {
        push(out, "#")?;
    }
    for (index, item) in elements(instance).enumerate() {
        // A data block is written between quotes whether or not the file
        // says so on the component.
        if index == 0 && !local_variable && local(item) == "Component" && !has_quotes(item) {
            push(
                out,
                &format!("\"{}\"", item.attribute("Name").unwrap_or("")),
            )?;
            emit_children(item, out)?;
        } else {
            emit(item, out)?;
        }
    }
    for item in elements(call).filter(|item| local(*item) != "Instance") {
        emit(item, out)?;
    }
    Ok(())
}

fn emit_comment(node: XNode<'_, '_>, out: &mut SclText) -> Result<(), NetError> {
    let inserted = node.attribute("Inserted").is_some_and(is_true);
    if !inserted {
        push(out, "//")?;
        return emit_children(node, out);
    }
    out.notes
        .insert("a comment inside a line, written here between (* and *)".into());
    push(out, "(*")?;
    emit_children(node, out)?;
    if !node.attribute("NoClosingBracket").is_some_and(is_true) {
        push(out, "*)")?;
    }
    Ok(())
}

fn emit_access(node: XNode<'_, '_>, out: &mut SclText) -> Result<(), NetError> {
    match node.attribute("Scope").unwrap_or("") {
        "LocalVariable" => {
            push(out, "#")?;
            emit_children(node, out)
        }
        "LocalConstant" => {
            push(out, "#")?;
            match child(node, "Constant").and_then(|constant| constant.attribute("Name")) {
                Some(name) => push(out, name),
                None => emit_children(node, out),
            }
        }
        "GlobalConstant" => {
            match child(node, "Constant").and_then(|constant| constant.attribute("Name")) {
                Some(name) => push(out, &format!("\"{name}\"")),
                None => emit_children(node, out),
            }
        }
        // Global variables, literals, calls, expressions, labels: the
        // children carry everything.
        _ => emit_children(node, out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_safe::xml::{self, XmlLimits};

    fn rebuild(body: &str) -> SclText {
        let text = format!("<StructuredText>{body}</StructuredText>");
        let doc = xml::parse(&text, &XmlLimits::default()).unwrap();
        reconstruct(doc.root_element()).unwrap()
    }

    #[test]
    fn tokens_blanks_and_operands() {
        let out = rebuild(
            r##"<Access Scope="LocalVariable" UId="21"><Symbol><Component Name="a"/><Token Text="."/><Component Name="b"/></Symbol></Access>
            <Blank/><Token Text=":="/><Blank Num="2"/>
            <Access Scope="GlobalVariable"><Symbol><Component Name="DB"><BooleanAttribute Name="HasQuotes">true</BooleanAttribute></Component><Token Text="."/><Component Name="x"/></Symbol></Access>
            <Blank/><Token Text="+"/><Blank/>
            <Access Scope="LiteralConstant"><Constant><ConstantType>Int</ConstantType><ConstantValue>16#81</ConstantValue></Constant></Access>
            <Token Text=";"/><NewLine/>
            <Access Scope="LocalConstant"><Constant Name="LIMIT"/></Access><NewLine Num="2"/>
            <Access Scope="GlobalConstant"><Constant Name="PI"/></Access>"##,
        );
        assert_eq!(out.text, "#a.b :=  \"DB\".x + 16#81;\n#LIMIT\n\n\"PI\"");
        assert!(out.notes.is_empty());
    }

    #[test]
    fn calls_parameters_regions_and_comments() {
        let out = rebuild(
            r##"<Token Text="REGION"/><Blank/><Text>Alarm handling</Text><NewLine/>
            <Access Scope="LocalVariable"><Symbol><Component Name="t"/></Symbol></Access>
            <Access Scope="Call"><Instruction><Token Text="("/><Parameter Name="IN"><Blank/><Token Text=":="/><Blank/>
              <Access Scope="LocalVariable"><Symbol><Component Name="run"/></Symbol></Access></Parameter><Token Text=")"/></Instruction></Access>
            <Token Text=";"/><Blank/><LineComment><Text> start the timer</Text></LineComment><NewLine/>
            <Access Scope="Call"><Instruction Name="PEEK_BOOL"><Token Text="("/><Token Text=")"/></Instruction></Access>"##,
        );
        assert_eq!(
            out.text,
            "REGION Alarm handling\n#t(IN := #run); // start the timer\nPEEK_BOOL()"
        );
        assert!(out.notes.is_empty());
    }

    #[test]
    fn best_effort_constructs_are_noted() {
        let out = rebuild(
            r##"<LineComment Inserted="true"><Text>why</Text></LineComment>
            <Access Scope="Call"><CallInfo Name="FC_Scale" BlockType="FC"><Token Text="("/><Token Text=")"/></CallInfo></Access>
            <Mystery><Token Text="x"/></Mystery>"##,
        );
        assert_eq!(out.text, "(*why*)FC_Scale()x");
        assert_eq!(out.notes.len(), 3);
    }

    #[test]
    fn a_call_through_an_instance_names_the_instance() {
        // Built here in the form exports have.
        let out = rebuild(
            r##"<Access Scope="Call"><CallInfo Name="Motor" BlockType="FB"><Instance Scope="LocalVariable"><Component Name="Pump1"/></Instance>
              <Token Text="("/><Parameter Name="Run"><Token Text=":="/><Access Scope="LocalVariable"><Symbol><Component Name="go"/></Symbol></Access></Parameter><Token Text=")"/></CallInfo></Access>
            <Token Text=";"/><NewLine/>
            <Access Scope="Call"><CallInfo BlockType="FB" Name="Motor"><Instance Scope="GlobalVariable"><Component Name="Pump2_DB"/></Instance><Token Text="("/><Token Text=")"/></CallInfo></Access>
            <Token Text=";"/><NewLine/>
            <Access Scope="Call"><CallInfo Name="Motor" BlockType="FB"><Instance Scope="LocalVariable"><Component Name="Pumps"><Token Text="["/><Access Scope="LiteralConstant"><Constant><ConstantValue>0</ConstantValue></Constant></Access><Token Text="]"/></Component></Instance><Token Text="("/><Token Text=")"/></CallInfo></Access>"##,
        );
        assert_eq!(out.text, "#Pump1(Run:=#go);\n\"Pump2_DB\"();\n#Pumps[0]()");
        assert!(out.notes.is_empty());
    }

    #[test]
    fn hostile_repeat_counts_are_capped() {
        // A count that is no number is one; a count past the cap is the cap.
        let out = rebuild(
            r#"<Blank Num="99999999999999999999"/><NewLine Num="4000000000"/><Blank Num="-3"/><Blank Num="5000"/>"#,
        );
        assert_eq!(out.text.matches('\n').count(), MAX_LINE_BREAKS);
        assert_eq!(out.text.len(), 1 + MAX_LINE_BREAKS + 1 + MAX_BLANKS);
    }
}
