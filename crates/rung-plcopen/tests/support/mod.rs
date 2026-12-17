//! Helpers shared by the integration tests: fixture loading and a small
//! builder for PLCopen XML, so each test can state its wiring in a few lines.
#![allow(dead_code)]

use rung_model::reader::{ReadError, ReadOptions, Reader, Source};
use rung_model::{Project, Routine};
use rung_plcopen::PlcopenReader;
use std::path::Path;

/// A fixture from this crate's own `tests/fixtures`.
pub(crate) fn own_fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A fixture from the repository's shared `tests/fixtures`.
pub(crate) fn shared_fixture(path: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(path);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub(crate) fn try_read(bytes: &[u8]) -> Result<Project, ReadError> {
    PlcopenReader.read(
        &Source::File {
            name: "test.xml",
            bytes,
        },
        &ReadOptions::default(),
    )
}

pub(crate) fn read(bytes: &[u8]) -> Project {
    try_read(bytes).unwrap_or_else(|e| panic!("{e}"))
}

pub(crate) fn read_str(xml: &str) -> Project {
    read(xml.as_bytes())
}

/// The routine `routine` of POU `pou`.
pub(crate) fn routine<'a>(project: &'a Project, pou: &str, routine: &str) -> &'a Routine {
    project
        .controller
        .programs
        .iter()
        .find(|p| p.name == pou)
        .unwrap_or_else(|| panic!("no POU {pou}"))
        .routine(routine)
        .unwrap_or_else(|| panic!("no routine {routine} in {pou}"))
}

/// The canonical line of every rung of a POU's own body.
pub(crate) fn rung_lines(project: &Project, pou: &str) -> Vec<String> {
    routine(project, pou, pou)
        .rungs()
        .iter()
        .map(|rung| rung.canonical_line())
        .collect()
}

/// Diagnostic codes, in order.
pub(crate) fn codes(project: &Project) -> Vec<&str> {
    project
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}

pub(crate) const NS_0201: &str = "http://www.plcopen.org/xml/tc6_0201";
pub(crate) const NS_0200: &str = "http://www.plcopen.org/xml/tc6_0200";

/// A whole project around `types` (the content of `<types>`) and
/// `instances` (the content of `<instances>`).
pub(crate) fn project_in(namespace: &str, types: &str, instances: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<project xmlns="{namespace}" xmlns:xhtml="http://www.w3.org/1999/xhtml">
  <fileHeader companyName="Test" productName="by hand" productVersion="1" creationDateTime="2026-11-30T12:00:00"/>
  <contentHeader name="TestProject"><coordinateInfo><fbd><scaling x="1" y="1"/></fbd><ld><scaling x="1" y="1"/></ld><sfc><scaling x="1" y="1"/></sfc></coordinateInfo></contentHeader>
  <types>{types}</types>
  <instances>{instances}</instances>
</project>"#
    )
}

pub(crate) fn project(types: &str) -> String {
    project_in(NS_0201, types, "<configurations/>")
}

/// A project with one program `P` whose body is `body` (`<LD>...</LD>`,
/// `<ST>...</ST>`, ...).
pub(crate) fn program(body: &str) -> String {
    project(&format!(
        r#"<dataTypes/><pous><pou name="P" pouType="program"><body>{body}</body></pou></pous>"#
    ))
}

/// A project with one ladder program `P` made of `elements`.
pub(crate) fn ladder(elements: &[String]) -> String {
    program(&format!("<LD>{}</LD>", elements.concat()))
}

/// `connection` elements from references written `"7"` or `"7.Q"`.
fn connections(refs: &[&str]) -> String {
    refs.iter()
        .map(|r| match r.split_once('.') {
            Some((id, formal)) => {
                format!(r#"<connection refLocalId="{id}" formalParameter="{formal}"/>"#)
            }
            None => format!(r#"<connection refLocalId="{r}"/>"#),
        })
        .collect()
}

pub(crate) fn left_rail(id: u32) -> String {
    format!(
        r#"<leftPowerRail localId="{id}"><position x="0" y="0"/><connectionPointOut formalParameter=""/></leftPowerRail>"#
    )
}

pub(crate) fn right_rail(id: u32, refs: &[&str]) -> String {
    format!(
        r#"<rightPowerRail localId="{id}"><position x="0" y="0"/><connectionPointIn>{}</connectionPointIn></rightPowerRail>"#,
        connections(refs)
    )
}

/// A contact or coil. `attrs` is extra attribute text such as `negated="true"`.
fn wire_element(tag: &str, id: u32, variable: &str, refs: &[&str], attrs: &str) -> String {
    format!(
        r#"<{tag} localId="{id}" {attrs}><position x="0" y="0"/><connectionPointIn>{}</connectionPointIn><connectionPointOut/><variable>{variable}</variable></{tag}>"#,
        connections(refs)
    )
}

pub(crate) fn contact(id: u32, variable: &str, refs: &[&str]) -> String {
    wire_element("contact", id, variable, refs, "")
}

pub(crate) fn contact_with(id: u32, variable: &str, refs: &[&str], attrs: &str) -> String {
    wire_element("contact", id, variable, refs, attrs)
}

pub(crate) fn coil(id: u32, variable: &str, refs: &[&str]) -> String {
    wire_element("coil", id, variable, refs, "")
}

pub(crate) fn coil_with(id: u32, variable: &str, refs: &[&str], attrs: &str) -> String {
    wire_element("coil", id, variable, refs, attrs)
}

pub(crate) fn in_variable(id: u32, expression: &str) -> String {
    format!(
        r#"<inVariable localId="{id}"><position x="0" y="0"/><connectionPointOut/><expression>{expression}</expression></inVariable>"#
    )
}

pub(crate) fn out_variable(id: u32, expression: &str, refs: &[&str]) -> String {
    format!(
        r#"<outVariable localId="{id}"><position x="0" y="0"/><connectionPointIn>{}</connectionPointIn><expression>{expression}</expression></outVariable>"#,
        connections(refs)
    )
}

/// A block. `inputs` are `(pin, references, extra attributes)`; `outputs`
/// are pin names.
pub(crate) fn block(
    id: u32,
    type_name: &str,
    instance: &str,
    inputs: &[(&str, &[&str], &str)],
    outputs: &[&str],
) -> String {
    let instance = if instance.is_empty() {
        String::new()
    } else {
        format!(r#" instanceName="{instance}""#)
    };
    let inputs: String = inputs
        .iter()
        .map(|(pin, refs, attrs)| {
            format!(
                r#"<variable formalParameter="{pin}" {attrs}><connectionPointIn>{}</connectionPointIn></variable>"#,
                connections(refs)
            )
        })
        .collect();
    let outputs: String = outputs
        .iter()
        .map(|pin| format!(r#"<variable formalParameter="{pin}"><connectionPointOut/></variable>"#))
        .collect();
    format!(
        r#"<block localId="{id}" typeName="{type_name}"{instance}><position x="0" y="0"/><inputVariables>{inputs}</inputVariables><inOutVariables/><outputVariables>{outputs}</outputVariables></block>"#
    )
}

pub(crate) fn jump(id: u32, label: &str, refs: &[&str]) -> String {
    format!(
        r#"<jump localId="{id}" label="{label}"><position x="0" y="0"/><connectionPointIn>{}</connectionPointIn></jump>"#,
        connections(refs)
    )
}

pub(crate) fn return_(id: u32, refs: &[&str]) -> String {
    format!(
        r#"<return localId="{id}"><position x="0" y="0"/><connectionPointIn>{}</connectionPointIn></return>"#,
        connections(refs)
    )
}
