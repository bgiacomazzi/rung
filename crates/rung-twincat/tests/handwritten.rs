//! The hand-written samples: what is read, and what never reaches the
//! compared text.

mod common;
use common::*;
use rung_model::reader::{Reader, Sniff, Source};
use rung_model::{
    Convention, ExportKind, Language, ProgramKind, RoutineBody, RoutineKind, SourceFormat, TagUsage,
};
use rung_twincat::TwincatReader;

const MAIN: &str = "handwritten/twincat_minimal/MAIN.TcPOU";
const LADDER: &str = "handwritten/twincat_minimal/MotorLadder.TcPOU";
const NWL: &str = "handwritten/twincat_minimal/StopInverted_NWL.TcPOU";

#[test]
fn structured_text_pou_with_child_routines() {
    let project = read_fixture(MAIN);
    assert_eq!(project.source.format, SourceFormat::Twincat);
    assert_eq!(project.source.convention, Convention::Iec);
    assert_eq!(project.source.export, ExportKind::Partial("POU".into()));
    assert_eq!(project.source.software.as_deref(), Some("TwinCAT"));
    assert_eq!(
        project.source.software_version.as_deref(),
        Some("3.1.4024.12")
    );
    assert_eq!(project.source.schema_version.as_deref(), Some("1.1.0.1"));
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);

    let program = &project.controller.programs[0];
    assert_eq!(program.name, "MAIN");
    assert_eq!(program.kind, ProgramKind::Program);
    assert_eq!(program.main_routine.as_deref(), Some("MAIN"));
    assert!(program
        .declaration
        .as_deref()
        .unwrap()
        .starts_with("PROGRAM MAIN\nVAR\n\tbStart      : BOOL;"));
    let tags: Vec<&str> = program.tags.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        tags,
        vec!["bStart", "bStop", "bMotor", "fbRunTimer", "nStarts"]
    );
    assert_eq!(program.tags[3].data_type, "TON");
    assert_eq!(program.tags[3].usage, TagUsage::Local);

    let names: Vec<(&str, &RoutineKind)> = program
        .routines
        .iter()
        .map(|r| (r.name.as_str(), &r.kind))
        .collect();
    assert_eq!(
        names,
        vec![
            ("MAIN", &RoutineKind::Routine),
            ("ResetCounter", &RoutineKind::Action),
            ("CountStart", &RoutineKind::Method),
            ("Running.Get", &RoutineKind::PropertyGet),
        ]
    );
    let main = routine(&project, "MAIN", "MAIN");
    assert_eq!(main.language, Language::StructuredText);
    assert_eq!(main.source_language.as_deref(), Some("ST"));
    assert_eq!(
        main.lines(),
        [
            "bMotor := (bStart OR bMotor) AND NOT bStop;",
            "fbRunTimer(IN := bMotor, PT := T#5S);",
            "ResetCounter();"
        ]
    );
    assert_eq!(routine(&project, "MAIN", "ResetCounter").declaration, None);
    assert_eq!(
        routine(&project, "MAIN", "ResetCounter").lines()[1],
        "\tnStarts := 0;"
    );
    assert_eq!(
        routine(&project, "MAIN", "CountStart")
            .declaration
            .as_deref(),
        Some("METHOD CountStart : UDINT\nVAR_INPUT\n\tbEdge : BOOL;\nEND_VAR")
    );
    // The property's own declaration leads its accessor's.
    assert_eq!(
        routine(&project, "MAIN", "Running.Get")
            .declaration
            .as_deref(),
        Some("PROPERTY Running : BOOL\nVAR\nEND_VAR")
    );
    assert_eq!(
        routine(&project, "MAIN", "Running.Get").lines(),
        ["Running := bMotor;"]
    );
}

#[test]
fn guids_line_ids_and_product_version_are_not_compared() {
    let original = String::from_utf8(bytes_of(MAIN)).unwrap();
    let base = read_bytes("MAIN.TcPOU", original.as_bytes()).unwrap();
    let text = base.canonical_text();
    for volatile in ["LineId", "11111111", "555555555501", "3.1.4024", "1.1.0.1"] {
        assert!(
            !text.contains(volatile),
            "{volatile} is in the compared text"
        );
    }

    let resaved = original
        .replace("11111111-2222-4333-8444", "aaaaaaaa-bbbb-4ccc-8ddd")
        .replace(
            "<LineId Id=\"2\" Count=\"2\" />",
            "<LineId Id=\"3001\" Count=\"7\" /><LineId Id=\"9\" Count=\"1\" />",
        )
        .replace(" ProductVersion=\"3.1.4024.12\"", "");
    assert_ne!(resaved, original);
    let again = read_bytes("MAIN.TcPOU", resaved.as_bytes()).unwrap();
    assert_eq!(again.fingerprint(), base.fingerprint());
    assert_eq!(again.source.software_version, None);

    // Real files have a byte order mark and CRLF line ends.
    let mut windows = vec![0xef, 0xbb, 0xbf];
    windows.extend(original.replace('\n', "\r\n").into_bytes());
    assert_eq!(
        read_bytes("MAIN.TcPOU", &windows).unwrap().fingerprint(),
        base.fingerprint()
    );

    // And a real change is seen.
    let edited = original.replace("nStarts := 0;", "nStarts := 1;");
    assert_ne!(
        read_bytes("MAIN.TcPOU", edited.as_bytes())
            .unwrap()
            .fingerprint(),
        base.fingerprint()
    );
    let declared = original.replace("nStarts     : UDINT;", "nStarts     : DINT;");
    assert_ne!(
        read_bytes("MAIN.TcPOU", declared.as_bytes())
            .unwrap()
            .fingerprint(),
        base.fingerprint()
    );
}

#[test]
fn new_ladder_becomes_the_tree() {
    let project = read_fixture(LADDER);
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
    let body = routine(&project, "MotorLadder", "MotorLadder");
    assert_eq!(body.language, Language::Ladder);
    assert_eq!(body.source_language.as_deref(), Some("LADDER"));
    assert_eq!(
        rung_lines(body),
        vec![
            "[contact(Start),contact(Motor)] contact{negated=true}(Stop) coil(Motor)",
            "contact(Motor) TON@RunTimer(IN:=,PT:=T#5S,Q=>) coil(AtSpeed)",
        ]
    );
    let rungs = body.rungs();
    assert_eq!((rungs[0].number, rungs[1].number), (1, 2));
    assert_eq!(
        rungs[0].comment.as_deref(),
        Some("Seal-in: (Start OR Motor) AND NOT Stop")
    );
    assert_eq!(rungs[0].source_id.as_deref(), Some("TvSmpl01"));
    assert_eq!(project.rung_count(), 2);
}

#[test]
fn network_ids_and_archive_noise_are_not_compared() {
    let original = String::from_utf8(bytes_of(LADDER)).unwrap();
    let base = read_bytes("MotorLadder.TcPOU", original.as_bytes()).unwrap();
    assert!(!base.canonical_text().contains("TvSmpl"));
    assert!(!base.canonical_text().contains("f0fda5b8"));
    let resaved = original
        .replace("TvSmpl01", "Zq81LmNo")
        .replace("TvSmpl02", "A0000000")
        .replace(
            "f0fda5b8-8c48-4377-bbd5-c49444e4d26e",
            "00000000-8c48-4377-bbd5-c49444e4d26e",
        )
        .replace("Seal-in:", "Latch:");
    let again = read_bytes("MotorLadder.TcPOU", resaved.as_bytes()).unwrap();
    assert_eq!(again.fingerprint(), base.fingerprint());
    assert_eq!(
        routine(&again, "MotorLadder", "MotorLadder").rungs()[0]
            .comment
            .as_deref()
            .map(|c| &c[..6]),
        Some("Latch:")
    );
}

#[test]
fn classic_ladder_known_shape_becomes_the_tree() {
    let project = read_fixture(NWL);
    let body = routine(&project, "StopInverted_NWL", "StopInverted_NWL");
    assert_eq!(body.language, Language::Ladder);
    assert_eq!(body.source_language.as_deref(), Some("NWL"));
    assert_eq!(
        rung_lines(body),
        vec!["contact{negated=true}(Stop) coil(Healthy)"]
    );
    assert_eq!(
        body.rungs()[0].comment.as_deref(),
        Some("Healthy when Stop is not pressed")
    );
    assert_eq!(body.rungs()[0].number, 1);
    // Best-effort is said, once per routine.
    assert_eq!(codes(&project), vec!["classic-ladder-best-effort"]);

    // Archive id counters and the type list are not compared.
    let original = String::from_utf8(bytes_of(NWL)).unwrap();
    let resaved = original
        .replace(">7L<", ">70L<")
        .replace(">8L<", ">81L<")
        .replace(">9L<", ">92L<")
        .replace(">10L<", ">103L<")
        .replace(">11L<", ">114L<")
        .replace("{9873c309", "{00000000");
    assert_ne!(resaved, original);
    assert_eq!(
        read_bytes("x.TcPOU", resaved.as_bytes())
            .unwrap()
            .fingerprint(),
        project.fingerprint()
    );
    // The negation flag is.
    let plain = original.replace("<v n=\"Flags\">1</v>", "<v n=\"Flags\">0</v>");
    assert_ne!(
        read_bytes("x.TcPOU", plain.as_bytes())
            .unwrap()
            .fingerprint(),
        project.fingerprint()
    );
}

#[test]
fn sniffing() {
    let reader = TwincatReader;
    for (file, expected) in [
        (MAIN, Sniff::Yes),
        (LADDER, Sniff::Yes),
        ("malformed/empty.TcPOU", Sniff::Maybe),
    ] {
        let bytes = bytes_of(file);
        let name = file.rsplit('/').next().unwrap();
        assert_eq!(
            reader.sniff(&Source::File {
                name,
                bytes: &bytes
            }),
            expected,
            "{file}"
        );
    }
    let bytes = bytes_of(MAIN);
    // Content decides, whatever the name.
    assert_eq!(
        reader.sniff(&Source::File {
            name: "export.xml",
            bytes: &bytes
        }),
        Sniff::Yes
    );
    let mut marked = vec![0xef, 0xbb, 0xbf];
    marked.extend_from_slice(&bytes);
    assert_eq!(
        reader.sniff(&Source::File {
            name: "a.xml",
            bytes: &marked
        }),
        Sniff::Yes
    );
    let utf16: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain(
            "<TcPlcObject Version=\"1.1.0.1\">"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        )
        .collect();
    assert_eq!(
        reader.sniff(&Source::File {
            name: "a.xml",
            bytes: &utf16
        }),
        Sniff::Yes
    );
    for other in [
        "handwritten/plcopen_minimal.xml",
        "handwritten/rockwell_minimal.L5X",
    ] {
        let bytes = bytes_of(other);
        assert_eq!(
            reader.sniff(&Source::File {
                name: "x.xml",
                bytes: &bytes
            }),
            Sniff::No,
            "{other}"
        );
    }
    assert_eq!(
        reader.sniff(&Source::File {
            name: "notes.txt",
            bytes: b"hello"
        }),
        Sniff::No
    );
    assert_eq!(
        reader.sniff(&Source::File {
            name: "P.plcproj",
            bytes: b""
        }),
        Sniff::Maybe
    );
    assert!(reader.implemented());
    assert_eq!(rung_twincat::readers().len(), 1);
}

#[test]
fn other_object_kinds() {
    let dut = "<TcPlcObject Version=\"1.1.0.1\"><DUT Name=\"ST_Axis\" Id=\"{1}\"><Declaration><![CDATA[TYPE ST_Axis :\r\nSTRUCT\r\n\tfPos : LREAL; // position\r\n\tbHomed : BOOL;\r\nEND_STRUCT\r\nEND_TYPE\r\n]]></Declaration></DUT></TcPlcObject>";
    let project = read_bytes("ST_Axis.TcDUT", dut.as_bytes()).unwrap();
    let data_type = &project.controller.data_types[0];
    assert_eq!(data_type.name, "ST_Axis");
    assert_eq!(data_type.kind, rung_model::DataTypeKind::Struct);
    assert_eq!(data_type.declaration.as_deref(), Some("TYPE ST_Axis :\nSTRUCT\n\tfPos : LREAL; // position\n\tbHomed : BOOL;\nEND_STRUCT\nEND_TYPE"));
    assert_eq!(data_type.members.len(), 2);
    assert_eq!(
        data_type.members[0].description.as_deref(),
        Some("position")
    );
    assert_eq!(project.source.export, ExportKind::Partial("DUT".into()));

    let gvl = "<TcPlcObject Version=\"1.1.0.1\"><GVL Name=\"GVL_IO\" Id=\"{1}\"><Declaration><![CDATA[{attribute 'qualified_only'}\nVAR_GLOBAL\n\tbEstop AT %I* : BOOL;\nEND_VAR\nVAR_GLOBAL CONSTANT\n\tcMax : INT := 3;\nEND_VAR]]></Declaration></GVL></TcPlcObject>";
    let project = read_bytes("GVL_IO.TcGVL", gvl.as_bytes()).unwrap();
    let list = &project.controller.programs[0];
    assert_eq!(list.kind, ProgramKind::Other("GVL".into()));
    assert!(list.routines.is_empty());
    assert_eq!(list.tags[0].address.as_deref(), Some("%I*"));
    assert_eq!(list.tags[0].usage, TagUsage::Global);
    assert!(list.tags[1].constant);
    assert_eq!(list.tags[1].initial_value.as_deref(), Some("3"));

    let pou = "<TcPlcObject Version=\"1.1.0.1\"><POU Name=\"FB_A\" Id=\"{1}\" SpecialFunc=\"None\"><Declaration><![CDATA[FUNCTION_BLOCK FB_A]]></Declaration><Implementation><ST><![CDATA[]]></ST></Implementation>\
        <Folder Name=\"Stuff\" Id=\"{2}\" />\
        <Property Name=\"Value\" Id=\"{3}\" FolderPath=\"Stuff\\\"><Declaration><![CDATA[PROPERTY Value : INT]]></Declaration>\
          <Get Name=\"Get\" Id=\"{4}\"><Declaration><![CDATA[]]></Declaration><Implementation><ST><![CDATA[Value := 1;]]></ST></Implementation></Get>\
          <Set Name=\"Set\" Id=\"{5}\"><Declaration><![CDATA[VAR\nEND_VAR]]></Declaration><Implementation><ST><![CDATA[n := Value;]]></ST></Implementation></Set></Property>\
        <Property Name=\"Bare\" Id=\"{6}\"><Declaration><![CDATA[PROPERTY Bare : BOOL]]></Declaration></Property>\
        <Method Name=\"Chart\" Id=\"{7}\"><Declaration><![CDATA[METHOD Chart]]></Declaration><Implementation><SFC><XmlArchive><Data><o t=\"SFCObject\"><v n=\"Id\">4L</v><v n=\"Name\">\"Init\"</v></o></Data><TypeList><Type n=\"x\">y</Type></TypeList></XmlArchive></SFC></Implementation></Method>\
        <Transition Name=\"T1\" Id=\"{8}\"><Implementation><ST><![CDATA[x > 1]]></ST></Implementation></Transition>\
        <Gadget Name=\"G\" Id=\"{9}\"><Inner a=\"1\">text</Inner></Gadget>\
        </POU></TcPlcObject>";
    let project = read_bytes("FB_A.TcPOU", pou.as_bytes()).unwrap();
    let program = &project.controller.programs[0];
    assert_eq!(program.kind, ProgramKind::FunctionBlock);
    let kinds: Vec<(&str, &RoutineKind)> = program
        .routines
        .iter()
        .map(|r| (r.name.as_str(), &r.kind))
        .collect();
    let property = RoutineKind::Other("Property".into());
    let gadget = RoutineKind::Other("Gadget".into());
    assert_eq!(
        kinds,
        vec![
            ("FB_A", &RoutineKind::Routine),
            ("Value.Get", &RoutineKind::PropertyGet),
            ("Value.Set", &RoutineKind::PropertySet),
            ("Bare", &property),
            ("Chart", &RoutineKind::Method),
            ("T1", &RoutineKind::Transition),
            ("G", &gadget),
        ]
    );
    assert_eq!(
        routine(&project, "FB_A", "FB_A").body,
        RoutineBody::Text(vec![])
    );
    assert_eq!(
        routine(&project, "FB_A", "Value.Get").folder.as_deref(),
        Some("Stuff")
    );
    assert_eq!(
        routine(&project, "FB_A", "Value.Get")
            .declaration
            .as_deref(),
        Some("PROPERTY Value : INT")
    );
    assert_eq!(
        routine(&project, "FB_A", "Value.Set")
            .declaration
            .as_deref(),
        Some("PROPERTY Value : INT\nVAR\nEND_VAR")
    );
    assert_eq!(routine(&project, "FB_A", "Bare").body, RoutineBody::Empty);
    let chart = routine(&project, "FB_A", "Chart");
    assert_eq!(chart.language, Language::SequentialChart);
    match &chart.body {
        RoutineBody::Opaque(block) => {
            assert_eq!(block.kind, "SFC");
            assert!(
                block.text.contains("v n=\"Name\" = \"Init\""),
                "{}",
                block.text
            );
            assert!(block.text.contains("v n=\"Id\" = #1"));
            assert!(!block.text.contains("TypeList") && !block.text.contains("4L"));
        }
        other => panic!("{other:?}"),
    }
    match &routine(&project, "FB_A", "G").body {
        RoutineBody::Opaque(block) => {
            assert_eq!(block.text, "Gadget Name=\"G\"\n  Inner a=\"1\" = text")
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(codes(&project), vec!["opaque-body", "unknown-element"]);
}
