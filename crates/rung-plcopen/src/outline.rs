//! A normalised text outline of an XML subtree, for opaque blocks.
//!
//! Used for content that is kept and compared but not understood (SFC bodies,
//! vendor elements, anything unrecognised). The outline leaves out what
//! changes between two exports of the same logic: coordinates, sizes, global
//! ids and CODESYS object ids. Local ids are replaced by numbers handed out in
//! document order, so the text does not depend on the editor's counters.
//!
//! The outline is stable when the editor writes elements in the same order.
//! If an editor reorders elements on export without a logic change the text
//! changes too; the diagnostics that go with these blocks say so.

use crate::dom::{self, Xml};
use std::collections::HashMap;

/// Local ids renumbered `n1`, `n2`, ... in the order they are first met.
#[derive(Debug, Default)]
pub(crate) struct IdMap<'d> {
    numbers: HashMap<&'d str, usize>,
}

impl<'d> IdMap<'d> {
    /// Numbers every `localId` under `nodes` in document order.
    pub(crate) fn in_document_order<'i: 'd>(nodes: impl Iterator<Item = Xml<'d, 'i>>) -> Self {
        let mut map = Self::default();
        for node in nodes {
            for descendant in node.descendants() {
                if let Some(id) = descendant.attribute("localId") {
                    map.assign(id.trim());
                }
            }
        }
        map
    }

    /// Gives `id` the next number unless it has one.
    pub(crate) fn assign(&mut self, id: &'d str) {
        let next = self.numbers.len() + 1;
        self.numbers.entry(id).or_insert(next);
    }

    /// Gives `id` this number.
    pub(crate) fn set(&mut self, id: &'d str, number: usize) {
        self.numbers.insert(id, number);
    }

    /// `n7` for a known id, `?` for a reference to nothing.
    pub(crate) fn name(&self, id: &str) -> String {
        match self.numbers.get(id.trim()) {
            Some(number) => format!("n{number}"),
            None => "?".to_string(),
        }
    }
}

/// Elements that only say where something is drawn.
fn is_layout_element(name: &str) -> bool {
    matches!(
        name,
        "position" | "relPosition" | "coordinateInfo" | "pageSize"
    )
}

/// Attributes that only say where or how large something is drawn, or that
/// are generated identifiers.
fn is_volatile_attribute(name: &str) -> bool {
    matches!(name, "height" | "width" | "globalId")
}

/// CODESYS writes a GUID per object under this `addData` name.
fn is_object_id(node: Xml<'_, '_>) -> bool {
    dom::local_name(node) == "data"
        && node
            .attribute("name")
            .is_some_and(|name| name.ends_with("/objectid"))
}

/// Escapes a value for one line of outline or netlist text.
pub(crate) fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

/// Appends the outline of `node` to `out`, one element per line, indented
/// two spaces per level starting at `indent`.
///
/// Recursion is as deep as the XML, which `rung_safe::xml::parse` caps.
pub(crate) fn write(node: Xml<'_, '_>, ids: &IdMap<'_>, indent: usize, out: &mut String) {
    if !node.is_element() || is_layout_element(dom::local_name(node)) || is_object_id(node) {
        return;
    }
    for _ in 0..indent {
        out.push_str("  ");
    }
    out.push_str(dom::local_name(node));
    let mut attributes: Vec<(&str, String)> = Vec::new();
    for attribute in node.attributes() {
        let name = attribute.name();
        if is_volatile_attribute(name) {
            continue;
        }
        match name {
            "localId" => attributes.push(("id", ids.name(attribute.value()))),
            "refLocalId" => attributes.push(("ref", ids.name(attribute.value()))),
            _ => attributes.push((name, format!("\"{}\"", escape(attribute.value())))),
        }
    }
    attributes.sort();
    for (name, value) in attributes {
        out.push(' ');
        out.push_str(name);
        out.push('=');
        out.push_str(&value);
    }
    out.push('\n');
    for child in node.children() {
        if child.is_element() {
            write(child, ids, indent + 1, out);
        } else if child.is_text() {
            let text = child.text().unwrap_or("");
            for line in rung_model::text::split_lines(text) {
                if line.trim().is_empty() {
                    continue;
                }
                for _ in 0..=indent {
                    out.push_str("  ");
                }
                out.push_str("| ");
                out.push_str(&line);
                out.push('\n');
            }
        }
    }
}

/// The outline of every element child of `parent`, with ids numbered in
/// document order.
pub(crate) fn of_children(parent: Xml<'_, '_>) -> String {
    let ids = IdMap::in_document_order(dom::elements(parent));
    let mut out = String::new();
    for child in dom::elements(parent) {
        write(child, &ids, 0, &mut out);
    }
    out
}

/// The outline of one element, with ids numbered in document order.
pub(crate) fn of_element(node: Xml<'_, '_>) -> String {
    let ids = IdMap::in_document_order(std::iter::once(node));
    let mut out = String::new();
    write(node, &ids, 0, &mut out);
    out
}
