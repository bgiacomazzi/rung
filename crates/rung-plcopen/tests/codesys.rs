//! The CODESYS dialect: network markers, zero coordinates, one shared rail,
//! the declaration as plain text. The fixture is hand-written from notes on
//! one real export; it is not a CODESYS export.

mod support;

use rung_model::{Language, Severity};
use support::*;

const FIXTURE: &str = "codesys_dialect.xml";

#[test]
fn networks_are_split_at_the_markers() {
    let bytes = own_fixture(FIXTURE);
    assert!(
        bytes.starts_with(&[0xef, 0xbb, 0xbf]),
        "the fixture keeps its byte order mark"
    );
    let project = read(&bytes);
    assert_eq!(
        rung_lines(&project, "PLC_PRG"),
        vec![
            "[contact(Start),contact(Motor)] contact{negated=true}(Stop) [coil(Motor),coil{latch=set}(Running)]",
            "label Timing contact(Motor) TON@RunTimer{power_in=IN,power_out=Q}(IN:=,PT:=T#5s,Q=>,ET=>Elapsed) coil(AtSpeed)",
            "contact{edge=rising}(Enable) AND{power_in=In1,power_out=`   `}(In1:=,In2:=???,`   `=>) coil{negated=true}(Ready)",
            "[contact(Reset_PB),contact(Auto_Reset)] coil{latch=reset}(Faulted)",
            "",
        ]
    );
    assert_eq!(
        routine(&project, "PLC_PRG", "PLC_PRG").language,
        Language::Ladder
    );
}

#[test]
fn titles_comments_and_labels_go_to_the_network_they_precede() {
    let project = read(&own_fixture(FIXTURE));
    let rungs = routine(&project, "PLC_PRG", "PLC_PRG").rungs();
    type Shown<'a> = (u32, Option<&'a str>, Option<&'a str>, Option<&'a str>);
    let shown: Vec<Shown<'_>> = rungs
        .iter()
        .map(|r| {
            (
                r.number,
                r.label.as_deref(),
                r.title.as_deref(),
                r.comment.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        vec![
            (1, None, Some("Motor run"), Some("Start/stop seal-in.")),
            (2, Some("Timing"), None, None),
            (3, None, None, Some("Result pin has no name.")),
            (4, None, Some("Fault reset"), None),
            // An empty network is still a network the editor shows.
            (5, None, None, Some("Spare network.")),
        ]
    );
}

#[test]
fn the_declaration_is_kept_as_the_text_the_user_typed() {
    let project = read(&own_fixture(FIXTURE));
    let program = &project.controller.programs[0];
    let declaration = program.declaration.as_deref().unwrap();
    assert!(
        declaration.starts_with("PROGRAM PLC_PRG\nVAR\n\tStart, Stop : BOOL; // push buttons\n"),
        "{declaration:?}"
    );
    assert!(declaration.ends_with("END_VAR"));
    assert!(!declaration.contains('\r'));
    // The structured interface is still read for the tag list.
    assert_eq!(program.tags.len(), 12);
    assert_eq!(program.tags[10].name, "RunTimer");
    assert_eq!(program.tags[10].data_type, "TON");
}

#[test]
fn known_vendor_data_is_quiet_and_the_branch_mode_is_reported() {
    let project = read(&own_fixture(FIXTURE));
    assert_eq!(codes(&project), vec!["ladder-branch-mode"]);
    let note = &project.diagnostics[0];
    assert_eq!(note.severity, Severity::Warning);
    assert_eq!(note.location.rung, Some(4));
    assert!(note.message.contains("\"sce\""));
    assert_eq!(project.source.software.as_deref(), Some("CODESYS"));
    assert_eq!(
        project.source.software_version.as_deref(),
        Some("CODESYS V3.5 SP15")
    );
    assert_eq!(project.source.schema_version.as_deref(), Some("tc6_0200"));
}

#[test]
fn object_ids_and_timestamps_do_not_reach_the_fingerprint() {
    let text = String::from_utf8(own_fixture(FIXTURE)).unwrap();
    let again = text
        .replace(
            "5b1f3a52-7b63-4c0e-9d0a-0f6d3f3c0a11",
            "00000000-1111-2222-3333-444444444444",
        )
        .replace("2026-11-30T16:00:00.0000000", "2027-02-01T09:00:00.0000000")
        .replace("CODESYS V3.5 SP15", "CODESYS V3.5 SP19");
    assert_ne!(text, again);
    let (first, second) = (read_str(&text), read_str(&again));
    assert_eq!(first.fingerprint(), second.fingerprint());
    assert!(!first.canonical_text().contains("5b1f3a52"));
}

#[test]
fn a_comment_change_is_not_a_logic_change_but_a_label_change_is() {
    let text = String::from_utf8(own_fixture(FIXTURE)).unwrap();
    let recommented = text
        .replace("Start/stop seal-in.", "Seal-in circuit.")
        .replace("Motor run", "Run");
    let relabelled = text.replace("label=\"Timing\"", "label=\"Timer\"");
    let (first, second, third) = (
        read_str(&text),
        read_str(&recommented),
        read_str(&relabelled),
    );
    assert_eq!(first.fingerprint(), second.fingerprint());
    assert_ne!(first.fingerprint(), third.fingerprint());
}

#[test]
fn elements_before_the_first_marker_are_a_network_of_their_own() {
    let marker = r#"<vendorElement localId="50"><position x="0" y="0"/><alternativeText><xhtml xmlns="http://www.w3.org/1999/xhtml">Second</xhtml></alternativeText><addData><data name="http://www.3s-software.com/plcopenxml/fbdelementtype" handleUnknown="implementation"><ElementType xmlns="">networktitle</ElementType></data></addData></vendorElement>"#;
    let project = read_str(&ladder(&[
        left_rail(0),
        contact(1, "a", &["0"]),
        coil(2, "b", &["1"]),
        marker.to_string(),
        contact(3, "c", &["0"]),
        coil(4, "d", &["3"]),
    ]));
    assert_eq!(
        rung_lines(&project, "P"),
        vec!["contact(a) coil(b)", "contact(c) coil(d)"]
    );
    let rungs = routine(&project, "P", "P").rungs();
    assert_eq!(rungs[0].title, None);
    assert_eq!(rungs[1].title.as_deref(), Some("Second"));
}

#[test]
fn an_unknown_vendor_element_makes_its_network_opaque() {
    let marker = |id: u32| {
        format!(
            r#"<vendorElement localId="{id}"><position x="0" y="0"/><alternativeText><xhtml xmlns="http://www.w3.org/1999/xhtml"/></alternativeText><addData><data name="http://www.3s-software.com/plcopenxml/fbdelementtype" handleUnknown="implementation"><ElementType xmlns="">networktitle</ElementType></data></addData></vendorElement>"#
        )
    };
    let unknown = r#"<vendorElement localId="7"><position x="3" y="4"/><alternativeText><xhtml xmlns="http://www.w3.org/1999/xhtml">Mystery</xhtml></alternativeText><addData><data name="urn:other:thing" handleUnknown="preserve"><Thing xmlns="" power="9"/></data></addData></vendorElement>"#;
    let project = read_str(&ladder(&[
        left_rail(0),
        marker(1),
        contact(2, "a", &["0"]),
        unknown.to_string(),
        coil(3, "b", &["2"]),
        marker(4),
        contact(5, "c", &["0"]),
        coil(6, "d", &["5"]),
    ]));
    let lines = rung_lines(&project, "P");
    assert_eq!(
        lines[0],
        "opaque Graph unrecognised `n1 contact a <- rail\\nvendorElement id=n2\\n  alternativeText\\n    xhtml\\n      | Mystery\\n  addData\\n    data handleUnknown=\"preserve\" name=\"urn:other:thing\"\\n      Thing power=\"9\"\\nn3 coil b <- n1`"
    );
    assert_eq!(lines[1], "contact(c) coil(d)");
    assert_eq!(codes(&project), vec!["ladder-unrecognised", "vendor-data"]);
}
