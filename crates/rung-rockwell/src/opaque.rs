//! Text forms for content that is kept but not drawn: function block
//! diagrams, sequential function charts, tag values kept as part of the
//! program, and source-protected content.

use crate::xmlutil::{elements, text_of};
use rung_safe::xml::roxmltree::Node;

/// The XML parser already refuses documents nested deeper than its own limit
/// (128 by default). This second limit keeps the two recursive walks in this
/// module safe even if that limit is ever raised.
const MAX_WALK_DEPTH: usize = 160;

/// Attributes that only say where something sits on a sheet.
const LAYOUT_ATTRIBUTES: &[&str] = &["X", "Y", "SheetSize", "SheetOrientation"];

/// Elements that are notes on a sheet, not logic.
const LAYOUT_ELEMENTS: &[&str] = &["TextBox", "Attachment"];

/// A function block diagram or sequential function chart as text: one line
/// per element with its attributes sorted by name, children indented, text
/// content on `|` lines.
///
/// Positions, sheet size and orientation, text boxes and attachments are left
/// out, so moving a block on the sheet is not a change. Element `ID`s are
/// kept because wires refer to them; if the editor renumbers them, the text
/// changes although the logic did not. That limit is stated in the
/// diagnostic that goes with every such routine.
pub(crate) fn chart_text(content: Node<'_, '_>) -> String {
    let mut out = String::new();
    write_element(content, 0, true, &mut out);
    out
}

/// Any XML subtree as text, nothing left out. Used for values in formats that
/// have no simpler form.
pub(crate) fn subtree_text(node: Node<'_, '_>) -> String {
    let mut out = String::new();
    write_element(node, 0, false, &mut out);
    out
}

fn write_element(node: Node<'_, '_>, depth: usize, drop_layout: bool, out: &mut String) {
    let indent = "  ".repeat(depth);
    if depth > MAX_WALK_DEPTH {
        out.push_str(&indent);
        out.push_str("...\n");
        return;
    }
    let name = node.tag_name().name();
    out.push_str(&indent);
    out.push_str(name);

    let mut attributes: Vec<(&str, &str)> = node
        .attributes()
        .map(|a| (a.name(), a.value()))
        .filter(|(key, _)| !(drop_layout && LAYOUT_ATTRIBUTES.contains(key)))
        .filter(|(key, _)| *key != "OnlineEditType")
        .collect();
    attributes.sort_unstable();
    for (key, value) in attributes {
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        push_escaped(value, out);
        out.push('"');
    }
    out.push('\n');

    let mut has_children = false;
    for child in elements(node) {
        has_children = true;
        if drop_layout && LAYOUT_ELEMENTS.contains(&child.tag_name().name()) {
            continue;
        }
        write_element(child, depth + 1, drop_layout, out);
    }
    if !has_children {
        let text = text_of(node);
        for line in text.trim().lines() {
            out.push_str(&indent);
            out.push_str("  | ");
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
}

fn push_escaped(value: &str, out: &mut String) {
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            other => out.push(other),
        }
    }
}

/// A value in "decorated" form as one compact line:
/// `45.0`, `[1,2,3]`, `{PRE=3000,ACC=0}`.
pub(crate) fn decorated_text(node: Node<'_, '_>) -> String {
    let mut out = String::new();
    write_decorated(node, 0, &mut out);
    out
}

fn write_decorated(node: Node<'_, '_>, depth: usize, out: &mut String) {
    if depth > MAX_WALK_DEPTH {
        out.push_str("...");
        return;
    }
    let name = node.tag_name().name();
    let is_array = name.starts_with("Array");
    let is_structure = name.starts_with("Structure");
    let children: Vec<Node<'_, '_>> = elements(node).collect();
    if children.is_empty() {
        match node.attribute("Value") {
            Some(value) => out.push_str(value),
            None => out.push_str(text_of(node).trim()),
        }
        return;
    }
    // An array element that holds a structure has the structure as its only child.
    if !is_array && !is_structure {
        for (index, child) in children.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write_decorated(*child, depth + 1, out);
        }
        return;
    }
    out.push(if is_array { '[' } else { '{' });
    for (index, child) in children.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        if is_structure {
            out.push_str(child.attribute("Name").unwrap_or(""));
            out.push('=');
        }
        write_decorated(*child, depth + 1, out);
    }
    out.push(if is_array { ']' } else { '}' });
}

/// A stable stand-in for content that must stay closed: the SHA-256 of the
/// encoded text with white space removed. Nothing is decoded.
///
/// Two exports of the same protected content may not give the same encoded
/// text, so an unchanged routine may show a different value. That limit is
/// stated in the diagnostic.
pub(crate) fn encoded_identity(node: Node<'_, '_>) -> String {
    let mut body = String::new();
    for part in node.descendants().filter(|n| n.is_text()) {
        if let Some(text) = part.text() {
            body.extend(text.chars().filter(|c| !c.is_whitespace()));
        }
    }
    format!("sha256:{}", rung_model::sha256_hex(body.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_safe::xml::{parse, XmlLimits};

    fn on_root(xml: &str, f: fn(Node<'_, '_>) -> String) -> String {
        let document = parse(xml, &XmlLimits::default()).unwrap();
        f(document.root_element())
    }

    const SHEET: &str = r#"<FBDContent SheetSize="Letter" SheetOrientation="Landscape">
        <Sheet Number="1">
          <IRef ID="0" X="100" Y="120" Operand="In"/>
          <Block Y="5" X="9" Type="PIDE" ID="1" Operand="PIDE_01"/>
          <Wire FromID="0" ToID="1" ToParam="PV"/>
          <TextBox ID="9" X="1" Y="1"><Text><![CDATA[a note]]></Text></TextBox>
        </Sheet></FBDContent>"#;

    #[test]
    fn chart_text_drops_layout_and_sorts_attributes() {
        let text = on_root(SHEET, chart_text);
        assert_eq!(
            text,
            "FBDContent\n  Sheet Number=\"1\"\n    IRef ID=\"0\" Operand=\"In\"\n    Block ID=\"1\" Operand=\"PIDE_01\" Type=\"PIDE\"\n    Wire FromID=\"0\" ToID=\"1\" ToParam=\"PV\"\n"
        );
    }

    #[test]
    fn moving_a_block_is_not_a_change_and_rewiring_is() {
        let moved = SHEET
            .replace("X=\"100\" Y=\"120\"", "X=\"400\" Y=\"20\"")
            .replace("Letter", "A4");
        assert_eq!(on_root(SHEET, chart_text), on_root(&moved, chart_text));
        let rewired = SHEET.replace("ToParam=\"PV\"", "ToParam=\"SPProg\"");
        assert_ne!(on_root(SHEET, chart_text), on_root(&rewired, chart_text));
    }

    #[test]
    fn text_inside_a_chart_is_kept() {
        let xml = "<SFCContent><Transition ID=\"1\"><Condition><STContent><Line Number=\"0\"><![CDATA[a > \"b\"]]></Line></STContent></Condition></Transition></SFCContent>";
        let text = on_root(xml, chart_text);
        assert!(
            text.contains("        Line Number=\"0\"\n          | a > \"b\"\n"),
            "{text}"
        );
    }

    #[test]
    fn attribute_values_cannot_forge_lines() {
        let xml = "<A v=\"x&#10;B y=&quot;1&quot; \\\"/>";
        assert_eq!(
            on_root(xml, subtree_text),
            "A v=\"x\\nB y=\\\"1\\\" \\\\\"\n"
        );
    }

    #[test]
    fn decorated_values_are_compact() {
        assert_eq!(
            on_root(
                r#"<DataValue DataType="REAL" Radix="Float" Value="60.0"/>"#,
                decorated_text
            ),
            "60.0"
        );
        assert_eq!(
            on_root(
                r#"<Structure DataType="TIMER"><DataValueMember Name="PRE" Value="3000"/><DataValueMember Name="ACC" Value="0"/></Structure>"#,
                decorated_text
            ),
            "{PRE=3000,ACC=0}"
        );
        assert_eq!(
            on_root(
                r#"<Array DataType="DINT" Dimensions="2"><Element Index="[0]" Value="1"/><Element Index="[1]" Value="2"/></Array>"#,
                decorated_text
            ),
            "[1,2]"
        );
        assert_eq!(
            on_root(
                r#"<Structure DataType="U"><ArrayMember Name="A" Dimensions="1"><Element Index="[0]"><Structure DataType="V"><DataValueMember Name="x" Value="7"/></Structure></Element></ArrayMember></Structure>"#,
                decorated_text
            ),
            "{A=[{x=7}]}"
        );
    }

    #[test]
    fn encoded_identity_ignores_line_wrapping_only() {
        let one = on_root(
            "<EncodedData>\nAAAA\nBBBB\n</EncodedData>",
            encoded_identity,
        );
        let two = on_root("<EncodedData>AAAABBBB</EncodedData>", encoded_identity);
        let other = on_root("<EncodedData>AAAABBBC</EncodedData>", encoded_identity);
        assert_eq!(one, two);
        assert_ne!(one, other);
        assert!(one.starts_with("sha256:") && one.len() == 7 + 64);
    }
}
