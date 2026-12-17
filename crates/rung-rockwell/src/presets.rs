//! Timer and counter presets.
//!
//! Logix Designer writes every timer and counter on a rung as
//! `TON(Timer,?,?)`: the preset is not in the rung text, it is the `PRE`
//! member of the tag's value. The editor draws the preset in the box, and a
//! changed preset changes what the machine does, so `PRE` is read as part of
//! the tag's declaration (and so of the fingerprints) while everything else
//! in the value (`ACC`, the status bits) stays left out as runtime data.
//!
//! Presets are taken from the decorated form of the value only, where each
//! one is named. The L5K form is positional and is not interpreted here.
//!
//! A program can also write a preset at run time (`MOV(5000,Timer.PRE)`);
//! what is read here is what the file held when it was saved.

use crate::xmlutil::elements;
use rung_model::{Config, OperandKind, Program, Project, RoutineBody, RungContent, Tag};
use rung_safe::xml::roxmltree::Node;
use std::collections::HashMap;

/// The key of a preset in [`Tag::config`], after the path of the timer
/// inside the tag: `PRE`, `[3].PRE`, `StartDelay.PRE`.
pub(crate) const PRESET: &str = "PRE";

/// Presets kept per tag. A tag with more timers than this (a very large
/// array) keeps the first ones; the rest are left out like other values, and
/// the project says how many tags that happened to.
const MAX_PRESETS_PER_TAG: usize = 512;

/// Deepest structure nesting walked.
const MAX_DEPTH: usize = 32;

/// Longest path of a timer inside its tag that is followed. A path is
/// written out once for every preset under it; member names in a real
/// export are forty characters at most.
const MAX_PATH_BYTES: usize = 1024;

/// The instructions whose second operand is the preset of the structure in
/// their first operand.
const PRESET_INSTRUCTIONS: [&str; 6] = ["TON", "TOF", "RTO", "CTU", "CTD", "CTUD"];

fn has_preset(data_type: &str) -> bool {
    data_type.eq_ignore_ascii_case("TIMER") || data_type.eq_ignore_ascii_case("COUNTER")
}

/// The presets read from one tag value.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Presets {
    /// `(config key, value)` in file order.
    pub(crate) found: Vec<(String, String)>,
    /// Whether the value held more than was read: a preset past
    /// [`MAX_PRESETS_PER_TAG`], a structure nested past [`MAX_DEPTH`], or a
    /// path longer than [`MAX_PATH_BYTES`].
    pub(crate) cut_short: bool,
}

/// Every timer and counter preset in a decorated tag value.
pub(crate) fn read(decorated: Node<'_, '_>) -> Presets {
    let mut out = Presets::default();
    for node in elements(decorated) {
        walk(node, String::new(), 0, &mut out);
    }
    out
}

fn walk(node: Node<'_, '_>, path: String, depth: usize, out: &mut Presets) {
    if out.cut_short {
        return;
    }
    if depth > MAX_DEPTH || path.len() > MAX_PATH_BYTES {
        out.cut_short = true;
        return;
    }
    let element = node.tag_name().name();
    let named = |path: &str| match node.attribute("Name") {
        Some(name) if path.is_empty() => name.to_string(),
        Some(name) => format!("{path}.{name}"),
        None => path.to_string(),
    };
    match element {
        "Structure" | "StructureMember" => {
            let path = if element == "StructureMember" {
                named(&path)
            } else {
                path
            };
            if node.attribute("DataType").is_some_and(has_preset) {
                let preset = elements(node)
                    .find(|member| member.attribute("Name") == Some(PRESET))
                    .and_then(|member| member.attribute("Value"));
                if let Some(value) = preset {
                    if out.found.len() >= MAX_PRESETS_PER_TAG {
                        out.cut_short = true;
                        return;
                    }
                    let key = if path.is_empty() {
                        PRESET.to_string()
                    } else {
                        format!("{path}.{PRESET}")
                    };
                    out.found.push((key, value.trim().to_string()));
                }
                return;
            }
            for member in elements(node) {
                walk(member, path.clone(), depth + 1, out);
            }
        }
        "Array" | "ArrayMember" => {
            let path = if element == "ArrayMember" {
                named(&path)
            } else {
                path
            };
            for item in elements(node).filter(|item| item.tag_name().name() == "Element") {
                let Some(index) = item.attribute("Index") else {
                    continue;
                };
                for inner in elements(item) {
                    walk(inner, format!("{path}{index}"), depth + 1, out);
                }
            }
        }
        _ => {}
    }
}

/// Splits `Timers[3].Delay` into the tag name and the path inside the tag.
fn split_operand(text: &str) -> (&str, &str) {
    let end = text.find(['.', '[']).unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    (name, rest.strip_prefix('.').unwrap_or(rest))
}

/// The tags of one scope by name, letter case aside; of two with one name, the first.
type ByName<'a> = HashMap<String, &'a Tag>;

fn by_name(tags: &[Tag]) -> ByName<'_> {
    let mut found = ByName::with_capacity(tags.len());
    for tag in tags {
        found.entry(tag.name.to_ascii_lowercase()).or_insert(tag);
    }
    found
}

fn preset_of<'a>(tags: &ByName<'a>, operand: &str) -> Option<Option<&'a str>> {
    let (name, path) = split_operand(operand);
    let tag = *tags.get(&name.to_ascii_lowercase())?;
    let key = if path.is_empty() {
        PRESET.to_string()
    } else {
        format!("{path}.{PRESET}")
    };
    // The tag is declared in this scope: whether or not it has a preset, a
    // tag of the same name further out is not the one the rung means.
    Some(find_key(&tag.config, &key))
}

fn find_key<'a>(config: &'a Config, key: &str) -> Option<&'a str> {
    config
        .iter()
        .find(|(have, _)| have.eq_ignore_ascii_case(key))
        .map(|(_, value)| value.as_str())
}

/// Fills in what the editor shows for the `?` preset of each timer and
/// counter instruction in program routines, from the tag the instruction
/// names. Add-On Instruction routines are left alone: their timers are local
/// tags whose presets differ per instance.
pub(crate) fn show(project: &mut Project) {
    let controller = &mut project.controller;
    let controller_tags = &by_name(&controller.tags);
    for program in &mut controller.programs {
        let Program { tags, routines, .. } = program;
        let tags = &by_name(tags);
        for routine in routines {
            let RoutineBody::Rungs(rungs) = &mut routine.body else {
                continue;
            };
            for rung in rungs {
                if let RungContent::Ladder(node) = &mut rung.content {
                    show_in(node, tags, controller_tags, 0);
                }
            }
        }
    }
}

fn show_in(
    node: &mut rung_model::Node,
    program: &ByName<'_>,
    controller: &ByName<'_>,
    depth: usize,
) {
    if depth > rung_model::MAX_NODE_DEPTH {
        return;
    }
    match node {
        rung_model::Node::Series(children) | rung_model::Node::Parallel(children) => {
            for child in children {
                show_in(child, program, controller, depth + 1);
            }
        }
        rung_model::Node::Instruction(instruction) => {
            let mnemonic = instruction.canonical_mnemonic();
            if !PRESET_INSTRUCTIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(mnemonic))
            {
                return;
            }
            let Some(structure) = instruction
                .operands
                .first()
                .and_then(|operand| operand.text())
            else {
                return;
            };
            let preset = preset_of(program, structure)
                .unwrap_or_else(|| preset_of(controller, structure).flatten())
                .map(str::to_string);
            if let Some(operand) = instruction.operands.get_mut(1) {
                if operand.kind == OperandKind::Placeholder {
                    operand.shown = preset;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operands_split_into_tag_and_path() {
        assert_eq!(split_operand("T1"), ("T1", ""));
        assert_eq!(split_operand("Timers[3]"), ("Timers", "[3]"));
        assert_eq!(split_operand("Motor.Delay"), ("Motor", "Delay"));
        assert_eq!(split_operand("M[1,2].T"), ("M", "[1,2].T"));
        assert_eq!(split_operand(""), ("", ""));
    }

    #[test]
    fn presets_are_found_in_structures_and_arrays() {
        let xml = r#"<Data Format="Decorated"><Structure DataType="Motor">
            <DataValueMember Name="Speed" DataType="DINT" Value="7"/>
            <StructureMember Name="Delay" DataType="TIMER">
              <DataValueMember Name="PRE" DataType="DINT" Value="2500"/>
              <DataValueMember Name="ACC" DataType="DINT" Value="12"/>
            </StructureMember>
            <ArrayMember Name="Counts" DataType="COUNTER" Dimensions="2">
              <Element Index="[0]"><Structure DataType="COUNTER"><DataValueMember Name="PRE" Value="4"/></Structure></Element>
              <Element Index="[1]"><Structure DataType="COUNTER"><DataValueMember Name="PRE" Value="9"/></Structure></Element>
            </ArrayMember>
        </Structure></Data>"#;
        let document = rung_safe::xml::roxmltree::Document::parse(xml).unwrap();
        let found = read(document.root_element());
        assert!(!found.cut_short);
        let found = found.found;
        let expected: Vec<(String, String)> = [
            ("Delay.PRE", "2500"),
            ("Counts[0].PRE", "4"),
            ("Counts[1].PRE", "9"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        assert_eq!(found, expected);

        let plain = r#"<Data><Structure DataType="TIMER"><DataValueMember Name="PRE" Value="3000"/></Structure></Data>"#;
        let document = rung_safe::xml::roxmltree::Document::parse(plain).unwrap();
        assert_eq!(
            read(document.root_element()).found,
            vec![("PRE".to_string(), "3000".to_string())]
        );
    }

    fn timers(count: usize) -> String {
        let mut xml = String::from(r#"<Data><Array DataType="TIMER">"#);
        for n in 0..count {
            xml.push_str(&format!(
                r#"<Element Index="[{n}]"><Structure DataType="TIMER"><DataValueMember Name="PRE" Value="1"/></Structure></Element>"#
            ));
        }
        xml.push_str("</Array></Data>");
        xml
    }

    #[test]
    fn a_huge_array_of_timers_is_cut_and_says_so() {
        let xml = timers(2000);
        let document = rung_safe::xml::roxmltree::Document::parse(&xml).unwrap();
        let presets = read(document.root_element());
        assert_eq!(presets.found.len(), MAX_PRESETS_PER_TAG);
        assert!(presets.cut_short);

        // Exactly as many as are kept is not a cut.
        let xml = timers(MAX_PRESETS_PER_TAG);
        let document = rung_safe::xml::roxmltree::Document::parse(&xml).unwrap();
        let presets = read(document.root_element());
        assert_eq!(presets.found.len(), MAX_PRESETS_PER_TAG);
        assert!(!presets.cut_short);
    }

    #[test]
    fn a_structure_nested_too_deep_to_walk_says_so() {
        let levels = MAX_DEPTH + 2;
        let mut xml = String::from(r#"<Data><Structure DataType="Outer">"#);
        for level in 0..levels {
            xml.push_str(&format!(
                r#"<StructureMember Name="m{level}" DataType="Inner">"#
            ));
        }
        xml.push_str(r#"<StructureMember Name="Delay" DataType="TIMER"><DataValueMember Name="PRE" Value="5"/></StructureMember>"#);
        xml.push_str(&"</StructureMember>".repeat(levels));
        xml.push_str("</Structure></Data>");
        let document = rung_safe::xml::roxmltree::Document::parse(&xml).unwrap();
        let presets = read(document.root_element());
        assert!(presets.found.is_empty());
        assert!(presets.cut_short);
    }

    #[test]
    fn a_path_too_long_to_follow_says_so() {
        let long = "m".repeat(MAX_PATH_BYTES + 1);
        let xml = format!(
            r#"<Data><Structure DataType="Outer"><StructureMember Name="{long}" DataType="Inner"><StructureMember Name="Delay" DataType="TIMER"><DataValueMember Name="PRE" Value="5"/></StructureMember></StructureMember></Structure></Data>"#
        );
        let document = rung_safe::xml::roxmltree::Document::parse(&xml).unwrap();
        let presets = read(document.root_element());
        assert!(presets.found.is_empty());
        assert!(presets.cut_short);
    }
}
