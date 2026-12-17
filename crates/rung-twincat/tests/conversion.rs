//! Ladder conversion: what becomes a tree, what stays text, and that every
//! modifier the file states is part of the rung fingerprint.

mod common;
use common::*;
use rung_model::{Language, OpaqueReason, Project, RoutineBody, RungContent, Severity, Symbol};

fn ladder(networks_json: &str) -> Project {
    read_bytes("P.TcPOU", pou("P", &ladder_body(networks_json)).as_bytes()).unwrap()
}

fn classic(view: &str, networks_xml: &str) -> Project {
    read_bytes(
        "P.TcPOU",
        pou("P", &nwl_body(view, networks_xml)).as_bytes(),
    )
    .unwrap()
}

fn lines(project: &Project) -> Vec<String> {
    rung_lines(routine(project, "P", "P"))
}

fn network(elements: &str) -> String {
    format!("{{\"$type\": \"Network\", \"Id\": \"AbCd1234\", \"Sequence\": {{\"$type\": \"Sequence\", \"Elements\": [{elements}]}}}}")
}

fn element(kind: &str, expression: &str, modifier: &str) -> String {
    let modifier = if modifier.is_empty() {
        String::new()
    } else {
        format!(", \"Modifier\": {{\"$type\": \"Modifier\", {modifier}}}")
    };
    format!("{{\"$type\": \"{kind}\", \"Operand\": {{\"$type\": \"Operand\", \"Expression\": \"{expression}\"{modifier}}}}}")
}

#[test]
fn every_new_ladder_modifier_changes_the_fingerprint() {
    let rung = |contact_modifier: &str, coil_modifier: &str| {
        let project = ladder(&network(&format!(
            "{}, {}",
            element("Contact", "a", contact_modifier),
            element("Coil", "b", coil_modifier)
        )));
        routine(&project, "P", "P").rungs()[0].clone()
    };
    let plain = rung("", "");
    assert_eq!(plain.canonical_line(), "contact(a) coil(b)");
    let variants = [
        rung("\"Negation\": true", ""),
        rung("", "\"Negation\": true"),
        rung("", "\"Storage\": 1"),
        rung("", "\"Storage\": 2"),
        rung("", "\"Storage\": 2, \"Negation\": true"),
    ];
    let mut seen = vec![plain.fingerprint()];
    for variant in &variants {
        let fingerprint = variant.fingerprint();
        assert!(!seen.contains(&fingerprint), "{}", variant.canonical_line());
        seen.push(fingerprint);
    }
    assert_eq!(
        variants[0].canonical_line(),
        "contact{negated=true}(a) coil(b)"
    );
    assert_eq!(
        variants[2].canonical_line(),
        "contact(a) coil{storage=1}(b)"
    );
    // "Negation": false written out is the same as leaving it out.
    assert_eq!(
        rung("\"Negation\": false", "").fingerprint(),
        plain.fingerprint()
    );
}

#[test]
fn storage_is_kept_as_the_number_and_said() {
    let project = ladder(&network(&element("Coil", "b", "\"Storage\": 1")));
    let rung = &routine(&project, "P", "P").rungs()[0];
    let instruction = rung.logic().unwrap().instructions()[0].clone();
    assert_eq!(
        instruction.attrs.get("storage").map(String::as_str),
        Some("1")
    );
    // No latch symbol is claimed while the meaning of 1 and 2 is not known.
    assert_eq!(instruction.symbol, Symbol::COIL);
    assert_eq!(codes(&project), vec!["storage-not-labelled"]);
    assert_eq!(project.diagnostics[0].severity, Severity::Warning);
}

#[test]
fn block_modifiers_change_the_fingerprint() {
    let block = |extra: &str, input: &str| {
        let project = ladder(&network(&format!(
            "{{\"$type\": \"Block\", \"BlockType\": \"TON\", \"Instance\": {{\"$type\": \"Operand\", \"Expression\": \"T1\"}}{extra}, \
             \"Inputs\": [{{\"$type\": \"Input\", \"Pin\": {{\"$type\": \"Pin\", \"Name\": \"IN\"}}, \"Sequence\": {{\"$type\": \"Sequence\"}}}}, \
             {{\"$type\": \"Input\", \"Pin\": {{\"$type\": \"Pin\", \"Name\": \"PT\"}}, \"Sequence\": {{\"$type\": \"Sequence\", \"Elements\": [{input}]}}}}], \
             \"Outputs\": [{{\"$type\": \"Output\", \"Pin\": {{\"$type\": \"Pin\", \"Name\": \"Q\"}}}}]}}"
        )));
        routine(&project, "P", "P").rungs()[0].clone()
    };
    let base = block("", &element("InVariable", "T#5S", ""));
    assert_eq!(base.canonical_line(), "TON@T1(IN:=,PT:=T#5S,Q=>)");
    for other in [
        block(", \"En\": true", &element("InVariable", "T#5S", "")),
        block(", \"Eno\": true", &element("InVariable", "T#5S", "")),
        block("", &element("InVariable", "T#6S", "")),
        block("", &element("InVariable", "T#5S", "\"Negation\": true")),
    ] {
        assert_ne!(
            other.fingerprint(),
            base.fingerprint(),
            "{}",
            other.canonical_line()
        );
    }
}

#[test]
fn unknown_new_ladder_content_stays_text_with_a_diagnostic() {
    let good = network(&element("Contact", "a", ""));
    let unknown = network("{\"$type\": \"Jump\", \"Label\": \"L1\"}");
    let edge = network("{\"$type\": \"Contact\", \"Edge\": 1, \"Operand\": {\"$type\": \"Operand\", \"Expression\": \"a\"}}");
    let open = network(&format!(
        "{{\"$type\": \"ParallelOpen\", \"Branches\": [{{\"$type\": \"Sequence\"}}, {{\"$type\": \"Sequence\"}}]}}, {}",
        element("Coil", "x", "")
    ));
    let project = ladder(&format!("{good}, {unknown}, {edge}, {open}, {good}"));
    let body = routine(&project, "P", "P");
    let rungs = body.rungs();
    assert_eq!(rungs.len(), 5);
    assert!(matches!(rungs[0].content, RungContent::Ladder(_)));
    assert!(matches!(rungs[4].content, RungContent::Ladder(_)));
    for (index, reason) in [
        (1, OpaqueReason::Unrecognised),
        (2, OpaqueReason::Unrecognised),
        (3, OpaqueReason::NotSeriesParallel),
    ] {
        match &rungs[index].content {
            RungContent::Opaque(block) => {
                assert_eq!(block.kind, "LADDER");
                assert_eq!(block.reason, reason);
                // The random network id is not in the kept text.
                assert!(!block.text.contains("AbCd1234"), "{}", block.text);
                assert!(block.text.contains("\"$type\": \"Network\""));
            }
            other => panic!("rung {index}: {other:?}"),
        }
        assert_eq!(rungs[index].source_id.as_deref(), Some("AbCd1234"));
    }
    assert_eq!(
        codes(&project),
        vec!["opaque-network", "opaque-network", "not-series-parallel"]
    );
    let rung_numbers: Vec<Option<u32>> = project
        .diagnostics
        .iter()
        .map(|d| d.location.rung)
        .collect();
    assert_eq!(rung_numbers, vec![Some(2), Some(3), Some(4)]);
    assert!(project
        .diagnostics
        .iter()
        .all(|d| d.severity == Severity::Warning));
    // A network kept as text does not disturb its neighbours.
    assert_eq!(rungs[0].fingerprint(), rungs[4].fingerprint());
}

#[test]
fn new_ladder_body_that_is_not_the_expected_json() {
    for (json, code) in [
        ("{\"$type\": \"SomethingElse\"}", "unreadable-ladder"),
        ("[1, 2, 3]", "unreadable-ladder"),
        (
            "{\"$type\": \"LadderDataModel\", \"Networks\": 5}",
            "unreadable-ladder",
        ),
        ("{ not json", "unreadable-ladder"),
        ("", "unreadable-ladder"),
    ] {
        let body = format!(
            "<LADDER><XmlArchive><Data><o t=\"LadderImplementationObject\"><v n=\"ModelJson\">\"{}\"</v></o></Data></XmlArchive></LADDER>",
            json.replace('<', "&lt;")
        );
        let project = read_bytes("P.TcPOU", pou("P", &body).as_bytes()).unwrap();
        assert!(
            matches!(routine(&project, "P", "P").body, RoutineBody::Opaque(_)),
            "{json}"
        );
        assert_eq!(codes(&project), vec![code], "{json}");
        assert_eq!(project.diagnostics[0].severity, Severity::Error);
    }
    // No ModelJson at all, and an empty model.
    let project = read_bytes(
        "P.TcPOU",
        pou("P", "<LADDER><XmlArchive><Data /></XmlArchive></LADDER>").as_bytes(),
    )
    .unwrap();
    assert!(matches!(
        routine(&project, "P", "P").body,
        RoutineBody::Opaque(_)
    ));
    let project = ladder("");
    assert_eq!(routine(&project, "P", "P").body, RoutineBody::Rungs(vec![]));
    let empty_network =
        ladder("{\"$type\": \"Network\", \"Id\": \"x\", \"Sequence\": {\"$type\": \"Sequence\"}}");
    assert_eq!(lines(&empty_network), vec![""]);
}

fn contact_assign(contact_flags: i64, coil_flags: i64, assign_flags: i64) -> String {
    let rvalue = nwl_operand_item(
        " n=\"RValue\" t=\"BoxTreeOperand\"",
        "Stop",
        true,
        contact_flags,
    );
    nwl_network(
        &nwl_assign(&rvalue, "Healthy", coil_flags, assign_flags),
        "",
        "",
    )
}

#[test]
fn classic_contact_and_coil() {
    let project = classic("Ld", &contact_assign(0, 0, 0));
    assert_eq!(lines(&project), vec!["contact(Stop) coil(Healthy)"]);
    let negated = classic("Ld", &contact_assign(1, 0, 0));
    assert_eq!(
        lines(&negated),
        vec!["contact{negated=true}(Stop) coil(Healthy)"]
    );
    assert_ne!(
        routine(&project, "P", "P").rungs()[0].fingerprint(),
        routine(&negated, "P", "P").rungs()[0].fingerprint()
    );
}

#[test]
fn classic_flags_with_unknown_meaning_stay_text() {
    // Set and reset coils, negated coils and edge contacts are presumably
    // other flag values. None is guessed.
    for (network, what) in [
        (contact_assign(16, 0, 0), "contact flag 16"),
        (contact_assign(2, 0, 0), "contact flag 2"),
        (contact_assign(0, 1, 0), "coil flag 1"),
        (contact_assign(0, 0, 4), "assignment flag 4"),
        (contact_assign(-1, 0, 0), "negative flag"),
    ] {
        let project = classic("Ld", &network);
        let rung = &routine(&project, "P", "P").rungs()[0];
        match &rung.content {
            RungContent::Opaque(block) => {
                assert_eq!(block.kind, "NWL", "{what}");
                assert_eq!(block.reason, OpaqueReason::Unrecognised);
                assert!(
                    block.text.contains("v n=\"Operand\" = \"Stop\""),
                    "{}",
                    block.text
                );
                // Archive id counters are renumbered, not kept.
                assert!(
                    !block.text.contains("9L") && block.text.contains("#1"),
                    "{}",
                    block.text
                );
            }
            other => panic!("{what}: {other:?}"),
        }
        // The comment is still shown on a network kept as text.
        assert_eq!(rung.comment.as_deref(), Some("why"));
        assert_eq!(codes(&project), vec!["opaque-network"], "{what}");
        assert_eq!(project.diagnostics[0].location.rung, Some(1));
    }
    let bad_flag =
        contact_assign(0, 0, 0).replacen("<v n=\"Flags\">0</v>", "<v n=\"Flags\">many</v>", 1);
    assert!(matches!(
        routine(&classic("Ld", &bad_flag), "P", "P").rungs()[0].content,
        RungContent::Opaque(_)
    ));
}

#[test]
fn classic_shapes_the_reader_does_not_know_stay_text() {
    let plain = contact_assign(0, 0, 0);
    let connectors = nwl_network(
        &nwl_assign(
            &nwl_operand_item(" n=\"RValue\" t=\"BoxTreeOperand\"", "a", true, 0),
            "b",
            0,
            0,
        ),
        "<o><v n=\"Id\">1L</v></o>",
        "",
    );
    let commented_out = plain.replace(
        "<v n=\"Label\">",
        "<v n=\"OutCommented\">true</v><v n=\"Label\">",
    );
    let il = plain.replace("<v n=\"ILActive\">false</v>", "<v n=\"ILActive\">true</v>");
    let il_lines = plain.replace(
        "<l2 n=\"ILLines\" />",
        "<l2 n=\"ILLines\"><v>\"LD a\"</v></l2>",
    );
    let unknown_field = plain.replace("<v n=\"Label\">", "<v n=\"Shiny\">1</v><v n=\"Label\">");
    let unknown_operand_field =
        plain.replace("<v n=\"LValue\">", "<v n=\"Edge\">1</v><v n=\"LValue\">");
    let two_items = plain.replace(
        "</o></l2><l2 n=\"Connectors\">",
        "</o><o /></l2><l2 n=\"Connectors\">",
    );
    let or_inputs = format!(
        "{}{}",
        nwl_operand_item(" t=\"BoxTreeOperand\"", "a", true, 0),
        nwl_operand_item(" t=\"BoxTreeOperand\"", "b", true, 0)
    );
    let or_box = nwl_network(
        &nwl_assign(
            &nwl_box(
                " n=\"RValue\" t=\"BoxTreeBox\"",
                "OR",
                "Or",
                &[],
                &or_inputs,
            ),
            "c",
            0,
            0,
        ),
        "",
        "",
    );
    let number = nwl_network(
        &nwl_assign(
            &nwl_operand_item(" n=\"RValue\" t=\"BoxTreeOperand\"", "n", false, 0),
            "b",
            0,
            0,
        ),
        "",
        "",
    );
    for (network, what) in [
        (connectors, "connectors"),
        (commented_out, "commented out"),
        (il, "IL active"),
        (il_lines, "IL lines"),
        (unknown_field, "unknown network field"),
        (unknown_operand_field, "unknown operand field"),
        (two_items, "two items"),
        (or_box, "OR box"),
        (number, "non-boolean condition"),
    ] {
        let project = classic("Ld", &format!("{plain}{network}{plain}"));
        let rungs = routine(&project, "P", "P").rungs();
        assert_eq!(rungs.len(), 3, "{what}");
        assert!(matches!(rungs[0].content, RungContent::Ladder(_)), "{what}");
        assert!(
            matches!(rungs[1].content, RungContent::Opaque(_)),
            "{what}: {}",
            rungs[1].canonical_line()
        );
        assert!(matches!(rungs[2].content, RungContent::Ladder(_)), "{what}");
        assert_eq!(
            codes(&project),
            vec!["opaque-network", "classic-ladder-best-effort"],
            "{what}"
        );
        assert_eq!(project.diagnostics[0].location.rung, Some(2), "{what}");
    }
}

#[test]
fn classic_and_box_is_a_series_and_a_box_takes_power_on_its_first_input() {
    let and_inputs = format!(
        "{}{}",
        nwl_operand_item(" t=\"BoxTreeOperand\"", "a", true, 0),
        nwl_operand_item(" t=\"BoxTreeOperand\"", "b", true, 1)
    );
    let and_box = nwl_box(" t=\"BoxTreeBox\"", "AND", "And", &[], &and_inputs);
    // AND feeding a coil.
    let assign = nwl_network(
        &nwl_assign(
            &and_box.replacen("<o t=", "<o n=\"RValue\" t=", 1),
            "c",
            0,
            0,
        ),
        "",
        "",
    );
    // AND feeding the EN pin of an operator box with one more data input.
    let sub_inputs = format!(
        "{and_box}{}<n />",
        nwl_operand_item(" t=\"BoxTreeOperand\"", "n", false, 0)
    );
    let sub = nwl_network(
        &format!(
            "<l2 n=\"NetworkItems\" cet=\"BoxTreeBox\">{}</l2>",
            nwl_box("", "SUB", "Sub", &["EN"], &sub_inputs)
        ),
        "",
        "",
    );
    // A box in a data input feeds that pin as a sub-rung.
    let nested_inputs = format!(
        "{}{and_box}",
        nwl_operand_item(" t=\"BoxTreeOperand\"", "x", false, 0)
    );
    let nested = nwl_network(
        &format!(
            "<l2 n=\"NetworkItems\" cet=\"BoxTreeBox\">{}</l2>",
            nwl_box("", "SEL", "None", &[], &nested_inputs)
        ),
        "",
        "",
    );
    let empty = nwl_network("<l2 n=\"NetworkItems\" />", "", "");
    let project = classic("Ld", &format!("{assign}{sub}{nested}{empty}"));
    assert_eq!(
        lines(&project),
        vec![
            "contact(a) contact{negated=true}(b) coil(c)",
            "contact(a) contact{negated=true}(b) SUB(EN:=,:=n,:=)",
            "SEL(:=x,:=<contact(a) contact{negated=true}(b)>)",
            "",
        ]
    );
    assert_eq!(codes(&project), vec!["classic-ladder-best-effort"]);
}

#[test]
fn classic_view_other_than_ladder_is_kept_whole_as_text() {
    for (view, language) in [
        ("Fbd", Language::FunctionBlock),
        ("Il", Language::InstructionList),
        ("Zz", Language::Other("NWL".into())),
    ] {
        let project = classic(view, &contact_assign(0, 0, 0));
        let body = routine(&project, "P", "P");
        assert_eq!(body.language, language);
        assert!(
            matches!(&body.body, RoutineBody::Opaque(block) if block.kind == "NWL" && !block.text.contains("TypeList"))
        );
        assert_eq!(codes(&project), vec!["opaque-network-list"]);
    }
    // No archive where one is expected (as Base64 storage would look).
    let project = read_bytes("P.TcPOU", pou("P", "<NWL>QUJDREVGRw==</NWL>").as_bytes()).unwrap();
    assert!(
        matches!(&routine(&project, "P", "P").body, RoutineBody::Opaque(block) if block.text.contains("QUJDREVGRw=="))
    );
}

#[test]
fn classic_boxes_nested_too_deep_stay_text() {
    // Each level is a box in the second (data) input of the one above.
    let mut inner = nwl_operand_item(" t=\"BoxTreeOperand\"", "x", false, 0);
    for _ in 0..40 {
        let inputs = format!(
            "{}{inner}",
            nwl_operand_item(" t=\"BoxTreeOperand\"", "y", false, 0)
        );
        inner = nwl_box(" t=\"BoxTreeBox\"", "ADD", "Add", &[], &inputs);
    }
    let network = nwl_network(&format!("<l2 n=\"NetworkItems\">{inner}</l2>"), "", "");
    let project = classic("Ld", &network);
    let rung = &routine(&project, "P", "P").rungs()[0];
    assert!(matches!(rung.content, RungContent::Opaque(_)));
    assert!(
        project.diagnostics[0]
            .message
            .contains("nested more than 64"),
        "{}",
        project.diagnostics[0].message
    );
}
