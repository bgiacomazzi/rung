//! Helpers for TwinCAT's XML and its `XmlArchive` serialisation.
//!
//! Graphical bodies are stored as an archive of `o` (object), `v` (value),
//! `l2`/`l` (list), `d` (dictionary) and `n` (null) elements, each naming its
//! field with an `n` attribute.

use rung_model::reader::ReadError;
pub(crate) use rung_safe::xml::elements;
use rung_safe::xml::roxmltree::Node;
use std::collections::HashMap;

/// The element's name without a namespace.
pub(crate) fn tag<'a>(node: Node<'a, '_>) -> &'a str {
    node.tag_name().name()
}

/// First element child with this name.
pub(crate) fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    elements(node).find(|c| tag(*c) == name)
}

/// The text directly inside `node` (text and CDATA sections, joined).
pub(crate) fn text_of(node: Node<'_, '_>) -> String {
    let mut out = String::new();
    for part in node.children().filter(Node::is_text) {
        out.push_str(part.text().unwrap_or(""));
    }
    out
}

/// The archive child of `object` whose field name (`n` attribute) is `name`.
pub(crate) fn field<'a, 'i>(object: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    elements(object).find(|c| c.attribute("n") == Some(name))
}

/// An archive scalar as text: white space around it is dropped, and so is
/// one pair of double quotes, which the archive puts around strings. Nothing
/// inside the quotes is unescaped.
pub(crate) fn scalar(text: &str) -> &str {
    let trimmed = text.trim();
    trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(trimmed)
}

/// A text form of an XML subtree that is the same for two saves of unchanged
/// content, as far as is known: one line per element, attributes sorted,
/// object GUIDs (`Id` attributes) left out, archive `Id` counters renumbered
/// in order of appearance, and `TypeList` and `LineIds` left out.
pub(crate) fn stable_dump(node: Node<'_, '_>) -> String {
    let mut out = String::new();
    let mut ids = HashMap::new();
    dump(node, 0, &mut ids, &mut out);
    out
}

/// The most bytes of indentation [`stable_dump`] writes for parts of the
/// document below `root`, whichever parts are kept as text: two for every
/// level an element lies below `root`. A line of the text form is otherwise
/// no longer than its element is in the file, so this is all a file gains
/// in the text form: a file of a few megabytes, nested as deep as the
/// loader lets it, would be kept as sixty times its size.
fn indentation(root: Node<'_, '_>) -> u64 {
    let (mut depth, mut bytes) = (0u64, 0u64);
    let mut node = root;
    loop {
        bytes += 2 * depth;
        if let Some(inner) = node.first_element_child() {
            node = inner;
            depth += 1;
            continue;
        }
        // The next element in document order: a later sibling of this one
        // or of the nearest element above that has one.
        loop {
            if node == root {
                return bytes;
            }
            if let Some(next) = node.next_sibling_element() {
                node = next;
                break;
            }
            let Some(above) = node.parent() else {
                return bytes;
            };
            node = above;
            depth -= 1;
        }
    }
}

/// Counts the indentation the text forms of the parts of one file can hold
/// against `room`, the bytes a project may still expand to. A file that
/// does not fit is refused before any of it is kept as text.
pub(crate) fn admit_text_forms(
    root: Node<'_, '_>,
    file: &str,
    room: &mut u64,
) -> Result<(), ReadError> {
    match room.checked_sub(indentation(root)) {
        Some(left) => {
            *room = left;
            Ok(())
        }
        None => Err(ReadError::TooLarge {
            message: format!("{file} nests more elements than the project may expand to when they are kept as text"),
        }),
    }
}

fn dump(node: Node<'_, '_>, depth: usize, ids: &mut HashMap<String, usize>, out: &mut String) {
    let name = tag(node);
    if name == "TypeList" || name == "LineIds" {
        return;
    }
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push_str(name);
    let mut attributes: Vec<(&str, &str)> = node
        .attributes()
        .map(|a| (a.name(), a.value()))
        .filter(|(key, _)| *key != "Id" && *key != "space")
        .collect();
    attributes.sort_unstable();
    for (key, value) in attributes {
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        push_escaped(value, out);
        out.push('"');
    }
    let text = text_of(node);
    let text = text.trim();
    if !text.is_empty() {
        out.push_str(" = ");
        if name == "v" && node.attribute("n") == Some("Id") {
            let next = ids.len() + 1;
            let number = *ids.entry(text.to_string()).or_insert(next);
            out.push_str(&format!("#{number}"));
        } else {
            push_escaped(text, out);
        }
    }
    out.push('\n');
    // The XML loader caps nesting (128 levels), which bounds this recursion.
    for inner in elements(node) {
        dump(inner, depth + 1, ids, out);
    }
}

fn push_escaped(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            other => out.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_safe::xml::{self, XmlLimits};

    #[test]
    fn scalars_lose_one_pair_of_quotes() {
        assert_eq!(scalar("\"Ld\""), "Ld");
        assert_eq!(scalar("  \"\"\n"), "");
        assert_eq!(scalar("\"'C:\\'\""), "'C:\\'");
        assert_eq!(scalar("14L"), "14L");
        assert_eq!(scalar("\""), "\"");
        assert_eq!(scalar("\"a \"b\" c\""), "a \"b\" c");
    }

    #[test]
    fn dump_drops_ids_and_type_list() {
        let a = "<X Id=\"{1}\" b=\"2\" a=\"1\"><o><v n=\"Id\">7L</v><v n=\"Ref\">7L</v><v n=\"Id\">9L</v>\
                 <v n=\"T\">a\nb</v></o><TypeList><Type n=\"x\">y</Type></TypeList><LineIds/></X>";
        let b = a
            .replace("{1}", "{2}")
            .replace("7L", "70L")
            .replace("9L", "71L");
        let limits = XmlLimits::default();
        let doc_a = xml::parse(a, &limits).unwrap();
        let text = stable_dump(doc_a.root_element());
        assert_eq!(text, "X a=\"1\" b=\"2\"\n  o\n    v n=\"Id\" = #1\n    v n=\"Ref\" = 7L\n    v n=\"Id\" = #2\n    v n=\"T\" = a\\nb\n");
        let doc_b = xml::parse(&b, &limits).unwrap();
        assert_eq!(stable_dump(doc_b.root_element()).replace("70L", "7L"), text);
    }

    #[test]
    fn deep_nesting_is_counted_before_it_is_written_as_text() {
        // 100 levels with 20,000 elements at the bottom: 100 kB of file
        // whose text form is four megabytes of indentation.
        let text = format!(
            "{}{}{}",
            "<a>".repeat(100),
            "<b/>".repeat(20_000),
            "</a>".repeat(100)
        );
        let doc = xml::parse(&text, &XmlLimits::default()).unwrap();
        let counted = indentation(doc.root_element());
        let written = stable_dump(doc.root_element());
        assert_eq!(counted, 2 * (20_000 * 100 + 99 * 100 / 2));
        assert_eq!(
            counted as usize,
            written.len() - written.replace(' ', "").len()
        );
        let mut room = counted - 1;
        assert!(matches!(
            admit_text_forms(doc.root_element(), "a.TcPOU", &mut room),
            Err(ReadError::TooLarge { .. })
        ));
        let mut room = counted + 5;
        assert!(admit_text_forms(doc.root_element(), "a.TcPOU", &mut room).is_ok());
        assert_eq!(room, 5);
    }
}
