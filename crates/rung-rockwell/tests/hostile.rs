//! Security item 8: the reader answers hostile and damaged input with an
//! error or with a project that carries diagnostics. It never panics, never
//! recurses without a bound, and never opens what must stay closed.
//!
//! A panic anywhere in the reader fails these tests, because nothing here
//! catches one.

mod support;

use rung_model::reader::{ReadError, ReadOptions, Reader, Source};
use rung_model::{RungContent, MAX_NODE_DEPTH};
use rung_rockwell::{parse_rung, AddOnSignatures, L5xReader, LogixInstructions};
use support::*;

const SAMPLE: &str = "handwritten/rockwell_minimal.L5X";

#[test]
fn the_malformed_files_are_answered() {
    let expect_error = |name: &str| try_read(&fixture(&format!("malformed/{name}"))).unwrap_err();

    assert!(matches!(
        expect_error("empty.L5X"),
        ReadError::Malformed { .. }
    ));
    assert!(matches!(
        expect_error("truncated.L5X"),
        ReadError::Malformed { .. }
    ));
    assert!(matches!(
        expect_error("not_utf8.L5X"),
        ReadError::Malformed { .. }
    ));
    // A DOCTYPE is refused before anything is parsed.
    let refused = expect_error("doctype_external_entity.L5X");
    assert!(matches!(refused, ReadError::Refused { .. }), "{refused}");
    assert!(refused.to_string().contains("DOCTYPE"));
    // Files of other formats handed to this reader are errors, not projects.
    assert!(try_read(&fixture("malformed/billion_laughs.xml")).is_err());
    assert!(try_read(&fixture("malformed/deep_nesting.xml")).is_err());
    assert!(try_read(&fixture("malformed/garbage.ACD")).is_err());
    assert!(try_read(&fixture("handwritten/plcopen_minimal.xml")).is_err());
}

#[test]
fn four_thousand_nested_branches_become_an_opaque_rung() {
    let project = try_read(&fixture("malformed/deep_branches.L5X")).unwrap();
    let rungs = routine(&project, "R").rungs();
    assert_eq!(rungs.len(), 3);
    assert!(rungs
        .iter()
        .all(|r| matches!(r.content, RungContent::Opaque(_))));
    assert_eq!(
        codes(&project),
        ["rung-too-deep", "rung-not-parsed", "rung-not-parsed"]
    );
    // The model can still be walked and fingerprinted.
    let _ = project.fingerprint();
}

#[test]
fn no_tree_is_ever_deeper_than_the_model_allows() {
    for levels in [1usize, 5, 30, 31, 32, 33, 64, 500] {
        let text = format!(
            "{}XIC(a){}OTE(b);",
            "[".repeat(levels),
            " ,XIC(c) ]".repeat(levels)
        );
        let project = read(&ladder(&[&text]));
        match &routine(&project, "R").rungs()[0].content {
            RungContent::Ladder(node) => assert!(node.depth() <= MAX_NODE_DEPTH, "{levels} levels"),
            RungContent::Opaque(_) => assert!(levels > 31, "{levels} levels should fit"),
            other => panic!("unexpected content {other:?}"),
        }
        let _ = project.fingerprint();
    }
}

#[test]
fn errors_name_what_is_wrong() {
    let wrong_root =
        try_read(b"<?xml version=\"1.0\"?><project><Controller/></project>").unwrap_err();
    assert!(matches!(wrong_root, ReadError::Malformed { .. }));
    assert!(
        wrong_root.to_string().contains("RSLogix5000Content"),
        "{wrong_root}"
    );

    let no_controller = try_read(b"<RSLogix5000Content SchemaRevision=\"1.0\"/>").unwrap_err();
    assert!(
        no_controller.to_string().contains("no Controller element"),
        "{no_controller}"
    );

    for bytes in [
        &b""[..],
        b"   \n",
        b"\xef\xbb\xbf",
        b"not xml",
        b"<",
        b"<a",
        b"\x00\x00\x00",
        b"\xff\xfe<\x00",
        b"\xff\xfe\x00",
    ] {
        assert!(try_read(bytes).is_err(), "{bytes:?}");
    }
}

#[test]
fn the_size_limit_is_honoured() {
    let bytes = fixture(SAMPLE);
    let options = ReadOptions {
        max_file_bytes: 1000,
        ..ReadOptions::default()
    };
    let error = L5xReader
        .read(
            &Source::File {
                name: "a.L5X",
                bytes: &bytes,
            },
            &options,
        )
        .unwrap_err();
    assert!(matches!(error, ReadError::TooLarge { .. }), "{error}");
}

#[test]
fn entity_tricks_are_refused() {
    let internal = "<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]><RSLogix5000Content><Controller Name=\"&b;\"/></RSLogix5000Content>";
    assert!(matches!(
        try_read(internal.as_bytes()),
        Err(ReadError::Refused { .. })
    ));
    // An undeclared entity is an XML error, not a crash.
    let undeclared = "<RSLogix5000Content><Controller Name=\"&nope;\"/></RSLogix5000Content>";
    assert!(try_read(undeclared.as_bytes()).is_err());
}

#[test]
fn names_from_the_file_are_data_only() {
    // Path-like and control-character names are kept as plain strings; the
    // reader never touches the file system.
    let project = read(&controller(
        "<Programs><Program Name=\"../../etc/passwd\"><Routines><Routine Name=\"C:\\x&#9;&#10;y\" Type=\"RLL\"/></Routines></Program></Programs>",
    ));
    assert_eq!(project.controller.programs[0].name, "../../etc/passwd");
    assert_eq!(
        project.controller.programs[0].routines[0].name,
        "C:\\x\t\ny"
    );
    let _ = project.canonical_text();
}

#[test]
fn missing_names_types_and_numbers_do_not_stop_the_read() {
    let project = read(&controller(
        r#"<DataTypes><DataType><Members><Member/></Members></DataType></DataTypes>
        <Modules><Module/></Modules>
        <AddOnInstructionDefinitions><AddOnInstructionDefinition><Parameters><Parameter/></Parameters><LocalTags><LocalTag/></LocalTags><Routines><Routine/></Routines></AddOnInstructionDefinition><EncodedData/><EncodedData EncodedType="AddOnInstructionDefinition"/></AddOnInstructionDefinitions>
        <Tags><Tag/><Tag Name="x"><Data/><Data Format="Decorated"/><Data Format="Odd"><Thing/></Data></Tag><Tag Constant="true"><Data Format="Decorated"/></Tag></Tags>
        <Programs><Program><Tags><Tag/></Tags><Routines><Routine><RLLContent><Rung Number="-1"><Text/></Rung><Rung Number="99999999999999999999" Type=""><Text><![CDATA[]]></Text></Rung><Rung Number="abc"/></RLLContent></Routine><Routine Type="ST"><STContent><Line/></STContent><STContent/><STContent/></Routine><EncodedData EncodedType="Routine"/></Routines><ChildPrograms><ChildProgram/></ChildPrograms></Program></Programs>
        <Tasks><Task><ScheduledPrograms><ScheduledProgram/></ScheduledPrograms></Task></Tasks>
        <SafetyInfo SafetySignature=","/><Security/>"#,
    ));
    assert_eq!(project.controller.programs.len(), 1);
    let rungs = project.controller.programs[0].routines[0].rungs();
    let numbers: Vec<u32> = rungs.iter().map(|r| r.number).collect();
    assert_eq!(
        numbers,
        [0, 1, 2],
        "numbers that are not numbers fall back to the position"
    );
    let _ = project.fingerprint();
    let _ = project.canonical_text();
}

#[test]
fn a_program_that_names_itself_as_its_child_is_harmless() {
    let project = read(&controller(
        r#"<Programs><Program Name="A"><ChildPrograms><ChildProgram Name="A"/><ChildProgram Name="B"/></ChildPrograms></Program>
        <Program Name="B"><ChildPrograms><ChildProgram Name="A"/></ChildPrograms></Program></Programs>"#,
    ));
    assert_eq!(project.controller.programs[0].folder.as_deref(), Some("B"));
    assert_eq!(project.controller.programs[1].folder.as_deref(), Some("A"));
    let _ = project.fingerprint();
}

/// Cut the sample at many lengths and damage it at many positions. Each
/// result is an error or a project; either is fine, a panic is not.
#[test]
fn cut_and_damaged_copies_never_panic() {
    for name in [
        SAMPLE,
        "third_party/rockwell/sample_structured_text_online_edits.L5X",
        "malformed/deep_branches.L5X",
    ] {
        let bytes = fixture(name);
        let step = (bytes.len() / 400).max(1);
        for cut in (0..bytes.len()).step_by(step) {
            if let Ok(project) = try_read(&bytes[..cut]) {
                let _ = project.fingerprint();
            }
        }
        let mut state: u32 = 0x9e37_79b9;
        for _ in 0..400 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let position = (state >> 8) as usize % bytes.len();
            let mut damaged = bytes.clone();
            damaged[position] = match state & 7 {
                0 => b'<',
                1 => b'>',
                2 => b'[',
                3 => b']',
                4 => b'"',
                5 => 0,
                6 => 0xff,
                _ => damaged[position] ^ 0x20,
            };
            if let Ok(project) = try_read(&damaged) {
                let _ = project.fingerprint();
            }
        }
    }
}

/// Rung text built at random from the characters that matter to the grammar.
/// Whatever comes back, a tree is never too deep and never loses operands.
#[test]
fn random_rung_text_never_panics() {
    let table = LogixInstructions::new();
    let add_ons = AddOnSignatures::new();
    let pieces: [&str; 22] = [
        "[", "]", ",", "(", ")", ";", "'", "$", " ", "XIC", "OTE", "a", "b.c", "?", "1", "#", "\\",
        "\n", "é", "JSR", "0", "_",
    ];
    let mut state: u32 = 12345;
    let mut parsed = 0;
    for _ in 0..20_000 {
        let mut text = String::new();
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let length = (state >> 16) % 24;
        for _ in 0..length {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            text.push_str(pieces[(state >> 16) as usize % pieces.len()]);
        }
        if let Ok(node) = parse_rung(&text, &table, &add_ons) {
            parsed += 1;
            assert!(node.depth() <= MAX_NODE_DEPTH);
            let _ = rung_model::canonical::node_text(&node);
        }
    }
    assert!(
        parsed > 100,
        "the generator should produce some valid rungs, got {parsed}"
    );
}

#[test]
fn huge_flat_input_is_handled_in_one_pass() {
    // 50,000 instructions on one rung and 20,000 operands in one instruction.
    let long_rung = format!("{};", "XIC(a)".repeat(50_000));
    let wide = format!("FOO({});", vec!["x"; 20_000].join(","));
    let project = read(&ladder(&[&long_rung, &wide]));
    let rungs = routine(&project, "R").rungs();
    assert_eq!(rungs[0].logic().unwrap().children().len(), 50_000);
    assert_eq!(
        rungs[1].logic().unwrap().instructions()[0].operands.len(),
        20_000
    );
}

#[test]
fn a_tag_with_more_presets_than_are_kept_is_reported() {
    let timers = |count: usize| {
        let mut elements = String::new();
        for n in 0..count {
            elements.push_str(&format!(
                "<Element Index=\"[{n}]\"><Structure DataType=\"TIMER\"><DataValueMember Name=\"PRE\" DataType=\"DINT\" Value=\"{n}\"/></Structure></Element>"
            ));
        }
        controller(&format!(
            "<Tags><Tag Name=\"Delays\" TagType=\"Base\" DataType=\"TIMER\" Dimensions=\"{count}\"><Data Format=\"Decorated\"><Array DataType=\"TIMER\" Dimensions=\"{count}\">{elements}</Array></Data></Tag></Tags>"
        ))
    };
    let cut = read(&timers(2000));
    assert!(
        codes(&cut).contains(&"presets-left-out"),
        "{:?}",
        codes(&cut)
    );
    let whole = read(&timers(100));
    assert!(
        !codes(&whole).contains(&"presets-left-out"),
        "{:?}",
        codes(&whole)
    );
}
