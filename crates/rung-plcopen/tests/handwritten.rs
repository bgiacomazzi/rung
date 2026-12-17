//! The hand-written standard-dialect sample and the third-party file.

mod support;

use rung_model::{
    DateKind, ExportKind, Language, ProgramKind, RoutineBody, Severity, SourceFormat, TagUsage,
    TaskKind,
};
use support::*;

const SAMPLE: &str = "handwritten/plcopen_minimal.xml";

fn sample_text() -> String {
    String::from_utf8(shared_fixture(SAMPLE)).unwrap()
}

#[test]
fn the_sample_reads_into_two_rungs_and_a_text_function() {
    let project = read(&shared_fixture(SAMPLE));
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
    assert_eq!(
        rung_lines(&project, "MotorLadder"),
        vec![
            "[contact(Start),contact(Motor)] contact{negated=true}(Stop) coil(Motor)",
            "contact(Motor) TON@RunTimer{power_in=IN,power_out=Q}(IN:=,PT:=T#5s,Q=>,ET=>) coil(AtSpeed)",
        ]
    );
    let ladder = routine(&project, "MotorLadder", "MotorLadder");
    assert_eq!(ladder.language, Language::Ladder);
    assert_eq!(ladder.source_language.as_deref(), Some("LD"));
    assert_eq!(
        ladder.rungs().iter().map(|r| r.number).collect::<Vec<_>>(),
        vec![1, 2]
    );

    let function = routine(&project, "SpeedScale", "SpeedScale");
    assert_eq!(function.language, Language::StructuredText);
    assert_eq!(
        function.lines(),
        [
            "IF Raw < 0 THEN",
            "  SpeedScale := 0.0;",
            "ELSE",
            "  SpeedScale := INT_TO_REAL(Raw) / 32767.0 * Span;",
            "END_IF;",
        ]
    );
}

#[test]
fn the_sample_keeps_what_the_editor_shows() {
    let project = read(&shared_fixture(SAMPLE));
    assert_eq!(project.source.format, SourceFormat::PlcopenXml);
    assert_eq!(project.source.reader, "plcopen-xml");
    assert_eq!(project.source.schema_version.as_deref(), Some("tc6_0201"));
    assert_eq!(project.source.software.as_deref(), Some("hand-written"));
    assert_eq!(project.source.export, ExportKind::Full);
    assert_eq!(project.controller.name, "plcopen_minimal");

    let programs = &project.controller.programs;
    assert_eq!(
        programs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        vec!["MotorLadder", "SpeedScale"]
    );
    assert_eq!(programs[0].kind, ProgramKind::Program);
    assert_eq!(programs[1].kind, ProgramKind::Function);

    let tags: Vec<(&str, &str, &TagUsage)> = programs[0]
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.data_type.as_str(), &t.usage))
        .collect();
    assert_eq!(
        tags,
        vec![
            ("Start", "BOOL", &TagUsage::Input),
            ("Stop", "BOOL", &TagUsage::Input),
            ("Motor", "BOOL", &TagUsage::Output),
            ("AtSpeed", "BOOL", &TagUsage::Output),
            ("RunTimer", "TON", &TagUsage::Local),
        ]
    );
    let function_tags = &programs[1].tags;
    assert_eq!(function_tags[0].name, "SpeedScale");
    assert_eq!(function_tags[0].usage, TagUsage::Return);
    assert_eq!(function_tags[0].data_type, "REAL");
    assert_eq!(function_tags[2].name, "Span");
    assert_eq!(function_tags[2].initial_value.as_deref(), Some("1500.0"));

    let task = &project.controller.tasks[0];
    assert_eq!(task.name, "MainTask");
    assert_eq!(task.kind, TaskKind::Periodic);
    assert_eq!(task.rate.as_deref(), Some("T#20ms"));
    assert_eq!(task.priority.as_deref(), Some("1"));
    assert_eq!(task.programs, vec!["MotorLadder"]);
}

#[test]
fn timestamps_are_counted_and_kept_out_of_the_fingerprint() {
    let project = read(&shared_fixture(SAMPLE));
    assert_eq!(project.source.omitted.timestamps, 2);
    assert_eq!(
        project
            .source
            .properties
            .get("creationDateTime")
            .map(String::as_str),
        Some("2026-11-30T15:00:00")
    );
    assert!(!project.canonical_text().contains("2026"));
}

fn header_dates(
    file_header: &str,
    content_header: &str,
) -> Vec<(DateKind, String, String, Option<String>)> {
    let xml = format!(
        "<project xmlns=\"http://www.plcopen.org/xml/tc6_0200\"><fileHeader companyName=\"\" productName=\"CODESYS\" productVersion=\"CODESYS V3.5 SP22 Patch 4\" {file_header}/><contentHeader name=\"Cell.project\" {content_header}/></project>"
    );
    let project = read_str(&xml);
    assert_eq!(project.source.software.as_deref(), Some("CODESYS"));
    assert_eq!(
        project.source.software_version.as_deref(),
        Some("CODESYS V3.5 SP22 Patch 4")
    );
    assert_eq!(project.source.schema_version.as_deref(), Some("tc6_0200"));
    assert_eq!(project.controller.name, "Cell.project");
    project
        .source
        .dates
        .iter()
        .map(|d| {
            (
                d.kind,
                d.name.clone(),
                d.written.clone(),
                d.time.map(|t| t.to_string()),
            )
        })
        .collect()
}

#[test]
fn the_header_dates_are_kept_as_written_with_the_zone_the_file_gave_or_none() {
    assert_eq!(
        header_dates(
            "creationDateTime=\"2026-11-17T11:34:27.7732845\"",
            "modificationDateTime=\"2026-11-17T11:32:40.2156498\""
        ),
        [
            (
                DateKind::Created,
                "fileHeader creationDateTime".to_string(),
                "2026-11-17T11:34:27.7732845".to_string(),
                Some("2026-11-17T11:34:27".to_string())
            ),
            (
                DateKind::Modified,
                "contentHeader modificationDateTime".to_string(),
                "2026-11-17T11:32:40.2156498".to_string(),
                Some("2026-11-17T11:32:40".to_string())
            ),
        ]
    );
    assert_eq!(
        header_dates("creationDateTime=\"2026-07-23T22:04:36.214256+00:00\"", ""),
        [(
            DateKind::Created,
            "fileHeader creationDateTime".to_string(),
            "2026-07-23T22:04:36.214256+00:00".to_string(),
            Some("2026-07-23T22:04:36Z".to_string())
        )]
    );
}

#[test]
fn a_header_without_dates_gives_none_and_a_broken_one_is_kept_without_a_time() {
    assert!(header_dates("", "").is_empty());
    assert!(header_dates("creationDateTime=\"\"", "modificationDateTime=\"\"").is_empty());
    assert_eq!(
        header_dates(
            "creationDateTime=\"not a date\"",
            "modificationDateTime=\"2026-02-30T99:00:00\""
        ),
        [
            (
                DateKind::Created,
                "fileHeader creationDateTime".to_string(),
                "not a date".to_string(),
                None
            ),
            (
                DateKind::Modified,
                "contentHeader modificationDateTime".to_string(),
                "2026-02-30T99:00:00".to_string(),
                None
            ),
        ]
    );
    assert!(
        read_str("<project xmlns=\"http://www.plcopen.org/xml/tc6_0201\"/>")
            .source
            .dates
            .is_empty()
    );
}

/// Renumbers every `localId` and `refLocalId` with `f`.
fn renumber(xml: &str, f: impl Fn(u64) -> u64) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(at) = rest.find("ocalId=\"") {
        let start = at + "ocalId=\"".len();
        out.push_str(&rest[..start]);
        let end = start + rest[start..].find('"').unwrap();
        let id: u64 = rest[start..end].parse().unwrap();
        out.push_str(&f(id).to_string());
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

#[test]
fn a_second_export_of_the_same_logic_has_the_same_fingerprint() {
    let original = sample_text();
    let first = read_str(&original);

    // Other timestamps, other tool version, other local ids, the drawing
    // moved sideways and stretched, the older namespace, a byte order mark
    // and CRLF line ends.
    let mut second = original
        .replace("2026-11-30T15:00:00", "2027-01-05T08:30:00")
        .replace("productVersion=\"1\"", "productVersion=\"2\"")
        .replace("tc6_0201", "tc6_0200")
        .replace("height=\"15\"", "height=\"19\"")
        .replace(" x=\"60\"", " x=\"75\"")
        .replace(" x=\"140\"", " x=\"190\"")
        .replace('\n', "\r\n");
    second = renumber(&second, |id| 1000 - id * 7);
    assert_ne!(original, second);
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend_from_slice(second.as_bytes());
    let second = read(&bytes);

    assert_eq!(first.fingerprint(), second.fingerprint());
    assert_eq!(first.canonical_text(), second.canonical_text());
    assert_eq!(second.source.schema_version.as_deref(), Some("tc6_0200"));
}

#[test]
fn a_logic_change_changes_the_fingerprint() {
    let original = sample_text();
    let changed = original.replace(
        "<expression>T#5s</expression>",
        "<expression>T#6s</expression>",
    );
    assert_ne!(original, changed);
    let (first, second) = (read_str(&original), read_str(&changed));
    assert_ne!(first.fingerprint(), second.fingerprint());
    // Only the timer rung differs.
    let (a, b) = (
        routine(&first, "MotorLadder", "MotorLadder"),
        routine(&second, "MotorLadder", "MotorLadder"),
    );
    assert_eq!(a.rungs()[0].fingerprint(), b.rungs()[0].fingerprint());
    assert_ne!(a.rungs()[1].fingerprint(), b.rungs()[1].fingerprint());
}

#[test]
fn rungs_follow_the_drawing_not_the_file_order() {
    // Move the second rung above the first on the sheet: it becomes rung 1.
    let moved = sample_text()
        .replace(" y=\"140\"", " y=\"1\"")
        .replace(" y=\"152\"", " y=\"2\"")
        .replace(" y=\"185\"", " y=\"3\"")
        .replace(" y=\"130\"", " y=\"4\"");
    let project = read_str(&moved);
    let lines = rung_lines(&project, "MotorLadder");
    assert!(
        lines[0].starts_with("contact(Motor) TON@RunTimer"),
        "{lines:?}"
    );
    assert!(
        lines[1].starts_with("[contact(Start),contact(Motor)]"),
        "{lines:?}"
    );
}

#[test]
fn branch_legs_follow_the_drawing_top_to_bottom() {
    // Swap the heights of the two parallel contacts of rung 1.
    let swapped = sample_text()
        .replace(
            "<position x=\"60\" y=\"32\"/>",
            "<position x=\"60\" y=\"SWAP\"/>",
        )
        .replace(
            "<position x=\"60\" y=\"72\"/>",
            "<position x=\"60\" y=\"32\"/>",
        )
        .replace(
            "<position x=\"60\" y=\"SWAP\"/>",
            "<position x=\"60\" y=\"72\"/>",
        );
    let project = read_str(&swapped);
    assert_eq!(
        rung_lines(&project, "MotorLadder")[0],
        "[contact(Motor),contact(Start)] contact{negated=true}(Stop) coil(Motor)"
    );
}

#[test]
fn the_third_party_file_reads_with_prefixed_names() {
    let project = read(&shared_fixture(
        "third_party/plcopen/suifei_v201-project.xml",
    ));
    assert_eq!(project.controller.name, "V201Example");
    assert_eq!(project.controller.data_types.len(), 1);
    assert_eq!(project.controller.data_types[0].name, "Count");
    assert_eq!(
        project.controller.data_types[0].base_type.as_deref(),
        Some("INT")
    );
    assert_eq!(
        routine(&project, "Counter", "Counter").lines(),
        ["count := count + 1;"]
    );
    let fbd = routine(&project, "Process", "Process");
    assert_eq!(fbd.language, Language::FunctionBlock);
    assert_eq!(fbd.body, RoutineBody::Empty);
    // The vendor data it carries is reported, not interpreted.
    assert_eq!(codes(&project), vec!["vendor-data"]);
    assert_eq!(project.diagnostics[0].severity, Severity::Warning);
    assert!(project.diagnostics[0]
        .message
        .contains("urn:example:metadata"));
    assert!(!project.canonical_text().contains("not interpreted"));
}
