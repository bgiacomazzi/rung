//! Shared helpers for the reader's tests.
#![allow(dead_code)]

use rung_model::reader::{ReadError, ReadOptions, Reader, Source};
use rung_model::{Project, Routine};
use rung_rockwell::L5xReader;
use std::path::PathBuf;

pub(crate) fn fixture_path(relative: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(relative)
}

pub(crate) fn fixture(relative: &str) -> Vec<u8> {
    let path = fixture_path(relative);
    std::fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

pub(crate) fn fixture_text(relative: &str) -> String {
    String::from_utf8(fixture(relative)).expect("the fixture is UTF-8")
}

pub(crate) fn try_read(bytes: &[u8]) -> Result<Project, ReadError> {
    L5xReader.read(
        &Source::File {
            name: "test.L5X",
            bytes,
        },
        &ReadOptions::default(),
    )
}

pub(crate) fn read(text: &str) -> Project {
    try_read(text.as_bytes()).unwrap_or_else(|error| panic!("the reader refused the file: {error}"))
}

/// A whole-controller export around `body`, which goes inside `<Controller>`.
pub(crate) fn controller(body: &str) -> String {
    wrap(
        "SoftwareRevision=\"36.00\" TargetType=\"Controller\" ContainsContext=\"false\"",
        body,
    )
}

pub(crate) fn wrap(root_attributes: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<RSLogix5000Content SchemaRevision=\"1.0\" {root_attributes}>\n<Controller Use=\"Target\" Name=\"C\">\n{body}\n</Controller>\n</RSLogix5000Content>\n"
    )
}

/// One program `P` holding the given routine elements.
pub(crate) fn program(routines: &str) -> String {
    controller(&format!(
        "<Programs><Program Name=\"P\"><Routines>{routines}</Routines></Program></Programs>"
    ))
}

/// One ladder routine `R` in program `P` with one rung per text given.
pub(crate) fn ladder(rungs: &[&str]) -> String {
    let mut body = String::new();
    for (number, text) in rungs.iter().enumerate() {
        body.push_str(&format!(
            "<Rung Number=\"{number}\" Type=\"N\"><Text><![CDATA[{text}]]></Text></Rung>"
        ));
    }
    program(&format!(
        "<Routine Name=\"R\" Type=\"RLL\"><RLLContent>{body}</RLLContent></Routine>"
    ))
}

pub(crate) fn routine<'a>(project: &'a Project, name: &str) -> &'a Routine {
    let found = project.find_routines(name);
    assert_eq!(found.len(), 1, "expected one routine named {name}");
    found[0].routine
}

pub(crate) fn rung_lines(project: &Project, routine_name: &str) -> Vec<String> {
    routine(project, routine_name)
        .rungs()
        .iter()
        .map(|r| r.canonical_line())
        .collect()
}

pub(crate) fn codes(project: &Project) -> Vec<&str> {
    project
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}
