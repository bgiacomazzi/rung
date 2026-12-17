//! Text forms for networks that are kept but not drawn.
//!
//! Two forms, both meant to come out the same for two exports of unchanged
//! logic:
//!
//! * [`graph_text`] for a `FlgNet` that parses but is not turned into a tree
//!   (FBD, or LAD that is not a series/parallel circuit): one line per
//!   instruction with its operands, then one line per connection. The `UId`
//!   counters of the file are replaced by positions in a structural order.
//! * [`xml_outline`] for everything else (GRAPH, anything unrecognised): the
//!   element tree as indented text without the `UId` and `ID` counters.
//!
//! Stability is best-effort. Two instructions that are identical in every
//! respect, neighbours included, are ordered as the file has them.

use crate::flgnet::{self, instruction, FlgNet, PowerInput, Source, Wiring};
use crate::xmlutil::{elements, local, text_of, XNode};
use rung_model::{canonical, sha256_hex, InstructionSet, Node};

/// Rounds of neighbourhood refinement when ordering instructions.
const REFINEMENT_ROUNDS: usize = 3;

/// The instruction-and-connection form of a parsed network.
pub(crate) fn graph_text(net: &FlgNet, wiring: &Wiring, table: &InstructionSet) -> String {
    let count = net.parts.len();
    let lines: Vec<String> = (0..count)
        .map(|index| {
            canonical::node_text(&Node::Instruction(instruction(
                net,
                wiring,
                index,
                PowerInput::InSeries,
                table,
            )))
        })
        .collect();

    // Connections as (source part or rail, source pin, sink part, sink pin).
    let mut links: Vec<(Option<usize>, &str, usize, &str)> = Vec::new();
    for (source, sinks) in &wiring.sinks {
        for (to, to_pin) in sinks {
            match source {
                Source::Rail => links.push((None, "", *to, to_pin)),
                Source::Out(from, from_pin) => links.push((Some(*from), from_pin, *to, to_pin)),
            }
        }
    }

    // Order instructions by what they are and what they connect to, not by
    // where the file happens to list them.
    let mut keys: Vec<String> = lines.clone();
    for _ in 0..REFINEMENT_ROUNDS {
        let mut around: Vec<Vec<String>> = vec![Vec::new(); count];
        for (from, from_pin, to, to_pin) in &links {
            let from_key = from
                .and_then(|index| keys.get(index))
                .map(String::as_str)
                .unwrap_or("rail");
            if let Some(list) = around.get_mut(*to) {
                list.push(format!("in {to_pin} {from_pin} {from_key}"));
            }
            if let (Some(from), Some(to_key)) = (from, keys.get(*to)) {
                if let Some(list) = around.get_mut(*from) {
                    list.push(format!("out {from_pin} {to_pin} {to_key}"));
                }
            }
        }
        keys = keys
            .iter()
            .zip(around.iter_mut())
            .map(|(key, list)| {
                list.sort();
                sha256_hex(format!("{key}\n{}", list.join("\n")).as_bytes())
            })
            .collect();
    }
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|a, b| {
        let line = |index: &usize| lines.get(*index).map(String::as_str).unwrap_or("");
        let key = |index: &usize| keys.get(*index).map(String::as_str).unwrap_or("");
        line(a)
            .cmp(line(b))
            .then_with(|| key(a).cmp(key(b)))
            .then_with(|| a.cmp(b))
    });
    let mut position = vec![0usize; count];
    for (place, index) in order.iter().enumerate() {
        if let Some(slot) = position.get_mut(*index) {
            *slot = place + 1;
        }
    }

    let mut out = String::new();
    for label in &net.labels {
        out.push_str(&format!("label {label}\n"));
    }
    for (place, index) in order.iter().enumerate() {
        out.push_str(&format!(
            "n{} {}\n",
            place + 1,
            lines.get(*index).map(String::as_str).unwrap_or("")
        ));
    }
    let place_of = |index: usize| position.get(index).copied().unwrap_or(0);
    let mut wires: Vec<(usize, &str, usize, &str)> = links
        .iter()
        .map(|(from, from_pin, to, to_pin)| {
            (
                from.map(place_of).unwrap_or(0),
                *from_pin,
                place_of(*to),
                *to_pin,
            )
        })
        .collect();
    wires.sort_by(|a, b| {
        (a.0, a.2)
            .cmp(&(b.0, b.2))
            .then_with(|| flgnet::pin_order(a.1, b.1))
            .then_with(|| flgnet::pin_order(a.3, b.3))
    });
    for (from, from_pin, to, to_pin) in wires {
        if from == 0 {
            out.push_str(&format!("rail -> n{to}.{to_pin}\n"));
        } else {
            out.push_str(&format!("n{from}.{from_pin} -> n{to}.{to_pin}\n"));
        }
    }
    out
}

/// Most lines an outline may have before it is cut short.
const MAX_OUTLINE_LINES: usize = 200_000;

/// The element tree as indented text. `UId` and `ID` attributes are left out
/// unless `keep_ids` is set (for a damaged network, where they are all there
/// is to go on). A nested `FlgNet` that parses is written in its
/// [`graph_text`] form, because its wires mean nothing without the counters.
pub(crate) fn xml_outline(node: XNode<'_, '_>, keep_ids: bool, table: &InstructionSet) -> String {
    let mut out = String::new();
    let mut lines = 0usize;
    outline(node, 0, keep_ids, table, &mut out, &mut lines);
    out
}

fn outline(
    node: XNode<'_, '_>,
    depth: usize,
    keep_ids: bool,
    table: &InstructionSet,
    out: &mut String,
    lines: &mut usize,
) {
    if *lines >= MAX_OUTLINE_LINES {
        return;
    }
    *lines += 1;
    let indent = "  ".repeat(depth.min(64));
    out.push_str(&indent);
    out.push_str(local(node));
    let mut attributes: Vec<(&str, &str)> = node
        .attributes()
        .map(|attribute| (attribute.name(), attribute.value()))
        .filter(|(name, _)| keep_ids || !matches!(*name, "UId" | "ID"))
        .collect();
    attributes.sort();
    for (name, value) in attributes {
        out.push_str(&format!(" {name}={}", quoted(value)));
    }
    let text = text_of(node);
    if !text.trim().is_empty() {
        out.push_str(&format!(": {}", quoted(text.trim())));
    }
    out.push('\n');

    if !keep_ids && local(node) == "FlgNet" {
        if let Ok(net) = flgnet::parse(node) {
            if let Ok(wiring) = flgnet::classify(&net) {
                for line in graph_text(&net, &wiring, table).lines() {
                    out.push_str(&indent);
                    out.push_str("  ");
                    out.push_str(line);
                    out.push('\n');
                    *lines += 1;
                }
                return;
            }
        }
        // A network that does not parse keeps its counters.
        for child in elements(node) {
            outline(child, depth + 1, true, table, out, lines);
        }
        return;
    }
    for child in elements(node) {
        // Titles and comments are documentation, not logic.
        if !keep_ids && matches!(local(child), "Comment" | "Title" | "MultilingualText") {
            continue;
        }
        outline(child, depth + 1, keep_ids, table, out, lines);
    }
}

/// Text between double quotes with `\\`, `"` and control characters
/// escaped. Written out here rather than with `{:?}` so the result never
/// changes with the compiler's Unicode tables.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (0x7f..=0x9f).contains(&(c as u32)) => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::flgnet_xml;
    use rung_safe::xml::{self, XmlLimits};

    fn graph(xml_text: &str) -> String {
        let doc = xml::parse(xml_text, &XmlLimits::default()).unwrap();
        let net = flgnet::parse(doc.root_element()).unwrap();
        let wiring = flgnet::classify(&net).unwrap();
        graph_text(&net, &wiring, &crate::instructions::table())
    }

    /// `q := (a AND b) OR NOT c` drawn as function blocks.
    const FBD: &str = "
        acc a #a
        acc b #b
        acc c #c
        acc q #q
        part and A tv=Card:2
        part or O tv=Card:2 neg=in2
        part out Coil
        wire a and.in1
        wire b and.in2
        wire and.out or.in1
        wire c or.in2
        wire or.out out.in
        wire q out.operand";

    #[test]
    fn instructions_then_connections() {
        assert_eq!(
            graph(&flgnet_xml(FBD, 0, false)),
            "n1 A{Card=2}(in1:=#a,in2:=#b)\nn2 Coil(#q)\nn3 O{Card=2}(in2:=!#c)\nn1.out -> n3.in1\nn3.out -> n2.in\n"
        );
    }

    #[test]
    fn numbering_and_order_of_the_file_do_not_show() {
        let first = graph(&flgnet_xml(FBD, 0, false));
        assert_eq!(first, graph(&flgnet_xml(FBD, 300, false)));
        assert_eq!(first, graph(&flgnet_xml(FBD, 5, true)));
    }

    #[test]
    fn equal_instructions_are_told_apart_by_their_neighbours() {
        // Two identical contacts; one feeds a set coil, the other a reset coil.
        let spec = "
            acc a #a
            acc b #a
            acc x #x
            acc y #x
            part c1 Contact
            part c2 Contact
            part s SCoil
            part r RCoil
            part j O
            wire rail c1.in c2.in
            wire a c1.operand
            wire b c2.operand
            wire c1.out s.in j.in1
            wire c2.out r.in j.in2
            wire x s.operand
            wire y r.operand";
        let first = graph(&flgnet_xml(spec, 0, false));
        assert_eq!(first, graph(&flgnet_xml(spec, 40, true)));
        assert!(
            first.contains("n1 Contact(#a)\nn2 Contact(#a)\n"),
            "{first}"
        );
    }

    #[test]
    fn outline_drops_counters_and_documentation() {
        let text = r#"<Graph><Sequence><Title><MultiLanguageText Lang="en-US">Doc</MultiLanguageText></Title>
            <Step Number="1" Name="S&quot;1" UId="7"><Comment>x</Comment></Step><LinkType>Direct</LinkType></Sequence></Graph>"#;
        let doc = xml::parse(text, &XmlLimits::default()).unwrap();
        let table = crate::instructions::table();
        assert_eq!(
            xml_outline(doc.root_element(), false, &table),
            "Graph\n  Sequence\n    Step Name=\"S\\\"1\" Number=\"1\"\n    LinkType: \"Direct\"\n"
        );
        assert!(xml_outline(doc.root_element(), true, &table).contains("UId=\"7\""));
    }
}
