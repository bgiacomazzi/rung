//! Files copied from RockwellAutomation/ra-logix-designer-vcs-custom-tools
//! (MIT). Origin and commit are in `tests/fixtures/third_party/README.md`.
//!
//! `minimal.L5X` is a real Logix Designer version 38 export. The `sample_*`
//! files were written by that tool's authors for their own tests; they are
//! useful because they were not written by us, not because they are ground
//! truth.

mod support;

use rung_model::reader::{Reader, Sniff, Source};
use rung_model::{ExportKind, Language, RoutineBody, TagUsage};
use rung_rockwell::L5xReader;
use support::*;

const FOLDER: &str = "third_party/rockwell";

fn open(name: &str) -> rung_model::Project {
    let bytes = fixture(&format!("{FOLDER}/{name}"));
    try_read(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn the_real_v38_export_starts_with_a_byte_order_mark_and_reads_clean() {
    let bytes = fixture(&format!("{FOLDER}/minimal.L5X"));
    assert!(
        bytes.starts_with(&[0xef, 0xbb, 0xbf]),
        "the fixture must keep its byte order mark"
    );
    assert_eq!(
        L5xReader.sniff(&Source::File {
            name: "minimal.L5X",
            bytes: &bytes
        }),
        Sniff::Yes
    );
    assert_eq!(
        L5xReader.sniff(&Source::File {
            name: "renamed.xml",
            bytes: &bytes
        }),
        Sniff::Yes
    );

    let project = try_read(&bytes).unwrap();
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
    assert_eq!(project.source.software_version.as_deref(), Some("38.00"));
    assert_eq!(project.source.export, ExportKind::Full);
    assert_eq!(project.controller.name, "minimal");
    assert_eq!(project.controller.processor.as_deref(), Some("1756-L85E"));
    assert_eq!(project.controller.revision.as_deref(), Some("38.11"));

    // <Routine Name="MainRoutine" Type="RLL"/>: a ladder routine with nothing in it.
    let main = routine(&project, "MainRoutine");
    assert_eq!(main.language, Language::Ladder);
    assert_eq!(main.body, RoutineBody::Empty);
    assert_eq!(project.controller.tasks[0].programs, ["MainProgram"]);
    assert_eq!(project.controller.modules[0].name, "Local");

    // The GUID and the dates are shown with the file and kept out of the fingerprint.
    assert!(project.source.properties.contains_key("DataExchangeId"));
    let canonical = project.canonical_text();
    assert!(!canonical.contains("94245A9D") && !canonical.contains("2026"));
    assert_eq!(project.source.omitted.timestamps, 3);
}

#[test]
fn structured_text_sample_keeps_awkward_lines_exactly() {
    let project = open("sample_structured_text.L5X");
    let edge = routine(&project, "AoiStEdgeCases");
    assert_eq!(
        edge.description.as_deref(),
        Some("Lines that stress XML escaping")
    );
    assert_eq!(
        edge.lines(),
        [
            "IF x < 5 AND y > 3 THEN",
            "s := 'A & B';",
            // These two contain "]]>", which the file splits over two CDATA sections.
            "IF a[b[i]]> 0 THEN",
            "tag := '<![CDATA[not really]]>';",
            "(* trailing spaces   *)",
        ]
    );
    let logic = routine(&project, "AoiStLogic");
    assert!(
        logic.lines().iter().any(|line| line.starts_with("    ")),
        "indentation is kept: {:?}",
        logic.lines()
    );
    assert_eq!(
        routine(&project, "ProgramStLogic").language,
        Language::StructuredText
    );
    assert!(!routine(&project, "ProgramStLogic").pending_edits);
}

#[test]
fn structured_text_online_edits_sample_is_flagged() {
    let project = open("sample_structured_text_online_edits.L5X");

    // Two typed contents, Original and Pending: the original is shown.
    let aoi = routine(&project, "AoiOnlineEdit");
    assert!(aoi.pending_edits);
    assert_eq!(
        aoi.lines(),
        ["Counter := Counter + 1;", "(* original logic *)"]
    );
    assert!(aoi
        .config
        .get("online_edit.Pending")
        .is_some_and(|text| text.contains("Counter := Counter + 2;")));

    // An untyped content beside a typed one: the untyped one is shown.
    let program = routine(&project, "ProgramOnlineEdit");
    assert!(program.pending_edits);
    assert_eq!(
        program.lines(),
        [
            "(* accepted content, no OnlineEditType *)",
            "StAoi(LocalCounter);"
        ]
    );
    assert_eq!(
        program
            .config
            .get("online_edit.Pending")
            .map(String::as_str),
        Some("(* pending content *)")
    );

    let online: Vec<_> = project
        .diagnostics
        .iter()
        .filter(|d| d.code == "online-edits")
        .collect();
    assert_eq!(online.len(), 2);
    assert_eq!(online[0].location.routine.as_deref(), Some("AoiOnlineEdit"));
    assert_eq!(online[1].location.program.as_deref(), Some("MainProgram"));
}

#[test]
fn add_on_instructions_keep_file_order_and_their_own_logic() {
    let project = open("sample_with_aoi_dependencies.L5X");
    let names: Vec<&str> = project
        .controller
        .add_ons
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["TopAOI", "IndependentAOI", "MiddleAOI", "ZBaseAOI"],
        "file order, not sorted"
    );
    for add_on in &project.controller.add_ons {
        assert_eq!(add_on.routines.len(), 1);
        assert_eq!(add_on.routines[0].rungs()[0].canonical_line(), "NOP()");
        assert_eq!(add_on.parameters[0].name, "EnableIn");
        assert_eq!(add_on.parameters[0].initial_value.as_deref(), Some("0"));
    }
    let top = &project.controller.add_ons[0];
    assert_eq!(top.parameters[2].name, "MiddleInst");
    assert_eq!(top.parameters[2].usage, TagUsage::InOut);
    assert_eq!(top.parameters[2].data_type, "MiddleAOI");

    assert_eq!(project.controller.data_types[0].name, "SimpleUDT");
    assert_eq!(project.controller.data_types[0].members.len(), 2);
    assert_eq!(project.controller.tags[0].name, "TopTag");
    assert_eq!(project.controller.tasks[0].rate.as_deref(), Some("10"));
    assert_eq!(project.rung_count(), 5);

    // These files use <AddOnInstruction>, not the documented element name.
    // That is said, once per definition, and nothing else is.
    assert!(
        project
            .diagnostics
            .iter()
            .all(|d| d.code == "aoi-element-name"),
        "{:?}",
        project.diagnostics
    );
    assert_eq!(project.diagnostics.len(), 4);
}

#[test]
fn every_copied_file_reads_and_gives_a_stable_fingerprint() {
    for name in [
        "minimal.L5X",
        "sample_no_dependencies.L5X",
        "sample_structured_text.L5X",
        "sample_structured_text_online_edits.L5X",
        "sample_with_aoi_dependencies.L5X",
    ] {
        let first = open(name);
        let second = open(name);
        assert_eq!(first, second, "{name}");
        assert_eq!(first.fingerprint(), second.fingerprint(), "{name}");
        assert!(
            first
                .diagnostics
                .iter()
                .all(|d| d.severity != rung_model::Severity::Error),
            "{name}"
        );

        // A later export of the same project: only the dates differ.
        let text = fixture_text(&format!("{FOLDER}/{name}"));
        let later = text
            .replace(" 2025\"", " 2031\"")
            .replace(" 2026\"", " 2031\"");
        assert_ne!(text, later, "{name}");
        assert_eq!(
            try_read(later.as_bytes()).unwrap().fingerprint(),
            first.fingerprint(),
            "{name}"
        );
    }
}
