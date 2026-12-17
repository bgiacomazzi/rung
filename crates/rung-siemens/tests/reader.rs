//! The reader's public behaviour on fixture files.

use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{
    DateKind, ExportKind, Language, ProgramKind, Project, RoutineBody, RungContent, Severity,
    SourceFormat, TagUsage,
};
use rung_siemens::SiemensReader;
use std::path::{Path, PathBuf};

fn shared_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn own_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn read_bytes(name: &str, bytes: &[u8]) -> Result<Project, ReadError> {
    SiemensReader.read(&Source::File { name, bytes }, &ReadOptions::default())
}

fn read_file(path: &Path) -> Project {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let name = path.file_name().unwrap().to_str().unwrap();
    read_bytes(name, &bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn read_folder(path: &Path) -> Project {
    SiemensReader
        .read(&Source::Folder { path }, &ReadOptions::default())
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn motor_start() -> String {
    std::fs::read_to_string(shared_fixtures().join("handwritten/siemens_minimal/FC_MotorStart.xml"))
        .unwrap()
}

fn rung_lines(project: &Project) -> Vec<String> {
    project
        .routines()
        .iter()
        .flat_map(|r| r.routine.rungs().iter().map(|rung| rung.canonical_line()))
        .collect()
}

fn codes(project: &Project) -> Vec<&str> {
    project
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}

// ---------------------------------------------------------------------------
// The hand-written SimaticML sample
// ---------------------------------------------------------------------------

#[test]
fn the_ladder_sample_reads_as_the_editor_shows_it() {
    let project = read_bytes("FC_MotorStart.xml", motor_start().as_bytes()).unwrap();
    assert_eq!(
        rung_lines(&project),
        vec![
            "[Contact(#Start),Contact(#Run)] Contact(!#Fault) Coil(#Run)",
            "Contact(#Run) TON@`#StartDelay`{time_type=Time,version=1.0}(PT:=T#5s,ET=>) Coil(#Running)",
        ]
    );
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);

    let source = &project.source;
    assert_eq!(source.format, SourceFormat::SiemensSimaticMl);
    assert_eq!(source.convention, rung_model::Convention::Siemens);
    assert_eq!(source.software.as_deref(), Some("TIA Portal"));
    assert_eq!(source.software_version.as_deref(), Some("V16"));
    assert_eq!(
        source.schema_version.as_deref(),
        Some("FlgNet/v4, Interface/v4")
    );
    assert_eq!(
        source.export,
        ExportKind::Partial("SW.Blocks.FC".to_string())
    );
    assert_eq!(source.omitted.timestamps, 1);
    assert_eq!(
        source.properties.get("Created").map(String::as_str),
        Some("2026-11-30T20:00:00.0000000Z")
    );
    assert!(source
        .properties
        .get("InstalledProducts")
        .is_some_and(|p| p.contains("STEP 7 Professional V16 Update 3")));
    assert_eq!(source.dates.len(), 1);
    assert_eq!(
        (
            source.dates[0].kind,
            source.dates[0].name.as_str(),
            source.dates[0].written.as_str()
        ),
        (
            DateKind::Exported,
            "DocumentInfo Created",
            "2026-11-30T20:00:00.0000000Z"
        )
    );
    assert_eq!(
        source.dates[0].time.unwrap().to_string(),
        "2026-11-30T20:00:00Z"
    );

    let program = &project.controller.programs[0];
    assert_eq!(
        (program.name.as_str(), &program.kind),
        ("FC_MotorStart", &ProgramKind::Function)
    );
    assert_eq!(
        program.description.as_deref(),
        Some("Motor start with seal-in and on-delay\nHand-written sample for Rung tests. Not exported from TIA Portal.")
    );
    let config: Vec<(&str, &str)> = program
        .config
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        config,
        vec![
            ("AutoNumber", "false"),
            ("IsIECCheckEnabled", "false"),
            ("MemoryLayout", "Optimized"),
            ("Number", "10"),
            ("SetENOAutomatically", "false"),
        ]
    );
    let tags: Vec<(&str, &str, &TagUsage)> = program
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.data_type.as_str(), &t.usage))
        .collect();
    assert_eq!(
        tags,
        vec![
            ("Start", "Bool", &TagUsage::Input),
            ("Fault", "Bool", &TagUsage::Input),
            ("Running", "Bool", &TagUsage::Output),
            ("Run", "Bool", &TagUsage::InOut),
            ("StartDelay", "TON_TIME", &TagUsage::InOut),
            ("Ret_Val", "Void", &TagUsage::Return),
        ]
    );
    assert_eq!(
        program.tags[0].description.as_deref(),
        Some("Start pushbutton")
    );

    let routine = &program.routines[0];
    assert_eq!(
        (routine.name.as_str(), &routine.language, routine.safety),
        ("FC_MotorStart", &Language::Ladder, false)
    );
    let rungs = routine.rungs();
    assert_eq!((rungs[0].number, rungs[1].number), (1, 2));
    assert_eq!(rungs[0].title.as_deref(), Some("Seal-in"));
    assert_eq!(
        rungs[0].comment.as_deref(),
        Some("Start or Run seals in; Fault drops it.")
    );
    assert_eq!(rungs[1].title.as_deref(), Some("Running after 5 s"));
    assert_eq!(rungs[1].comment, None);

    // Drawing hints: a normally closed contact, a timer box with its instance.
    let instructions = rungs[0].logic().unwrap().instructions();
    assert_eq!(instructions[2].symbol, rung_model::Symbol::NC_CONTACT);
    assert_eq!(instructions[3].symbol, rung_model::Symbol::COIL);
    assert_eq!(
        instructions[3].operands[0].effective_access(),
        rung_model::Access::Write
    );
    let timer = rungs[1].logic().unwrap().instructions()[1];
    assert_eq!(timer.instance.as_deref(), Some("#StartDelay"));
    assert_eq!(timer.operands[0].kind, rung_model::OperandKind::Literal);
}

/// Adds `by` to every `UId="..."` in the text.
fn shift_uids(text: &str, by: u32) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("UId=\"") {
        let (before, after) = rest.split_at(at + 5);
        out.push_str(before);
        let end = after.find('"').unwrap();
        let number: u32 = after[..end].parse().unwrap();
        out.push_str(&(number + by).to_string());
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

#[test]
fn the_export_date_is_shown_and_is_not_logic() {
    let original = motor_start();
    let stamp = "<Created>2026-11-30T20:00:00.0000000Z</Created>";
    assert!(original.contains(stamp));
    let base = read_bytes("FC.xml", original.as_bytes()).unwrap();

    let later = read_bytes(
        "FC.xml",
        original
            .replace(stamp, "<Created>2027-01-05T08:00:00.5+01:00</Created>")
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        later.source.dates[0].time.unwrap().to_string(),
        "2027-01-05T08:00:00+01:00"
    );
    assert_eq!(later.fingerprint(), base.fingerprint());

    let broken = read_bytes(
        "FC.xml",
        original
            .replace(stamp, "<Created>30.11.2026 20:00</Created>")
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(broken.source.dates[0].written, "30.11.2026 20:00");
    assert_eq!(broken.source.dates[0].time, None);

    for without in [
        original.replace(stamp, ""),
        original.replace(stamp, "<Created> </Created>"),
    ] {
        let project = read_bytes("FC.xml", without.as_bytes()).unwrap();
        assert!(project.source.dates.is_empty());
        assert_eq!(project.fingerprint(), base.fingerprint());
    }

    // Source text states no date and no version.
    let scl = read_file(&shared_fixtures().join("handwritten/siemens_minimal/FB_Latch.scl"));
    assert!(scl.source.dates.is_empty());
    assert_eq!(scl.source.software_version, None);
}

#[test]
fn a_second_export_of_the_same_logic_has_the_same_fingerprint() {
    let original = motor_start();
    let first = read_bytes("a.xml", original.as_bytes()).unwrap();

    // Another day, another TIA Portal version, other counters, other words
    // in the comments, a byte order mark and CRLF line ends.
    let mut second = shift_uids(&original, 37)
        .replace("2026-11-30T20:00:00.0000000Z", "2027-02-01T08:15:00.0000000Z")
        .replace("<Engineering version=\"V16\" />", "<Engineering version=\"V18\" />")
        .replace("/SW/Interface/v4", "/SW/Interface/v5")
        .replace("/SW/NetworkSource/FlgNet/v4", "/SW/NetworkSource/FlgNet/v5")
        .replace(" ID=\"", " ID=\"7")
        .replace("<Text>Seal-in</Text>", "<Text>Selbsthaltung</Text>")
        .replace("Start pushbutton", "Start button, panel 2")
        .replace(
            "<AutoNumber>false</AutoNumber>",
            "<AutoNumber>false</AutoNumber><CodeModifiedDate>2027-01-31T10:00:00Z</CodeModifiedDate><CompileDate>2027-01-31T10:00:01Z</CompileDate><IsConsistent>true</IsConsistent>",
        )
        .replace('\n', "\r\n");
    second.insert(0, '\u{feff}');
    let second = read_bytes("b.xml", second.as_bytes()).unwrap();

    assert_eq!(first.fingerprint(), second.fingerprint());
    assert_eq!(first.canonical_text(), second.canonical_text());
    assert_eq!(second.source.software_version.as_deref(), Some("V18"));
    assert_eq!(second.source.omitted.timestamps, 3);
    assert_eq!(codes(&second), vec!["untested-version"]);
    assert_eq!(
        second.controller.programs[0].routines[0].rungs()[0]
            .title
            .as_deref(),
        Some("Selbsthaltung")
    );
}

#[test]
fn each_modifier_changes_the_rung_fingerprint() {
    let original = motor_start();
    let base = read_bytes("a.xml", original.as_bytes()).unwrap();
    let rungs_of = |project: &Project| project.controller.programs[0].routines[0].rungs().to_vec();
    let base_rungs = rungs_of(&base);

    let changes: [(&str, &str, &str, usize); 9] = [
        (
            "negation",
            "<Part Name=\"Contact\" UId=\"28\">\n      <Negated Name=\"operand\" />\n    </Part>",
            "<Part Name=\"Contact\" UId=\"28\" />",
            0,
        ),
        (
            "coil kind",
            "<Part Name=\"Coil\" UId=\"29\" />",
            "<Part Name=\"SCoil\" UId=\"29\" />",
            0,
        ),
        (
            "edge contact",
            "<Part Name=\"Contact\" UId=\"25\" />",
            "<Part Name=\"PContact\" UId=\"25\" />",
            0,
        ),
        (
            "operand",
            "<Component Name=\"Fault\" />",
            "<Component Name=\"Fault2\" />",
            0,
        ),
        (
            "template value",
            "Type=\"Type\">Time<",
            "Type=\"Type\">LTime<",
            1,
        ),
        (
            "instruction version",
            "<Part Name=\"TON\" Version=\"1.0\"",
            "<Part Name=\"TON\" Version=\"1.1\"",
            1,
        ),
        (
            "instance",
            "<Component Name=\"StartDelay\" />\n      </Instance>",
            "<Component Name=\"OtherDelay\" />\n      </Instance>",
            1,
        ),
        (
            "literal",
            "<ConstantValue>T#5s</ConstantValue>",
            "<ConstantValue>T#6s</ConstantValue>",
            1,
        ),
        (
            "disabled ENO",
            "<Part Name=\"TON\" Version=\"1.0\" UId=\"25\">",
            "<Part Name=\"TON\" Version=\"1.0\" UId=\"25\" DisabledENO=\"true\">",
            1,
        ),
    ];
    for (what, from, to, rung) in changes {
        assert!(
            original.contains(from),
            "the sample no longer holds the text for `{what}`"
        );
        let changed = read_bytes("b.xml", original.replacen(from, to, 1).as_bytes()).unwrap();
        let changed_rungs = rungs_of(&changed);
        assert_ne!(
            base_rungs[rung].fingerprint(),
            changed_rungs[rung].fingerprint(),
            "{what}"
        );
        assert_eq!(
            base_rungs[1 - rung].fingerprint(),
            changed_rungs[1 - rung].fingerprint(),
            "{what}: other rung"
        );
    }

    // Reversing the inputs of the OR join swaps the legs.
    let swapped = original
        .replace(
            "<NameCon UId=\"27\" Name=\"in1\" />",
            "<NameCon UId=\"27\" Name=\"inX\" />",
        )
        .replace(
            "<NameCon UId=\"27\" Name=\"in2\" />",
            "<NameCon UId=\"27\" Name=\"in1\" />",
        )
        .replace(
            "<NameCon UId=\"27\" Name=\"inX\" />",
            "<NameCon UId=\"27\" Name=\"in2\" />",
        );
    let swapped = read_bytes("c.xml", swapped.as_bytes()).unwrap();
    assert_eq!(
        rung_lines(&swapped)[0],
        "[Contact(#Run),Contact(#Start)] Contact(!#Fault) Coil(#Run)"
    );
}

#[test]
fn the_dangling_wire_sample_is_kept_as_an_opaque_network() {
    let path = shared_fixtures().join("malformed/simaticml_dangling_wire.xml");
    let project = read_file(&path);
    assert_eq!(codes(&project), vec!["malformed-network"]);
    let rung = &project.controller.programs[0].routines[0].rungs()[0];
    assert!(
        matches!(&rung.content, RungContent::Opaque(block) if block.text.contains("NameCon Name=\"out\" UId=\"999\""))
    );
    let _ = project.fingerprint();
}

// ---------------------------------------------------------------------------
// Source text
// ---------------------------------------------------------------------------

#[test]
fn the_scl_sample_keeps_declaration_and_body_as_text() {
    let path = shared_fixtures().join("handwritten/siemens_minimal/FB_Latch.scl");
    let project = read_file(&path);
    assert_eq!(project.source.format, SourceFormat::SiemensSource);
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
    let program = &project.controller.programs[0];
    assert_eq!(
        (program.name.as_str(), &program.kind),
        ("FB_Latch", &ProgramKind::FunctionBlock)
    );
    assert_eq!(program.description.as_deref(), Some("Latch with on-delay"));
    let declaration = program.declaration.as_deref().unwrap();
    assert!(
        declaration.starts_with("{ S7_Optimized_Access := 'TRUE' }\nAUTHOR : rung"),
        "{declaration}"
    );
    assert!(declaration.ends_with("   END_VAR"), "{declaration}");
    assert!(!declaration.contains("TITLE"));

    let tags: Vec<(&str, &str, &TagUsage, Option<&str>)> = program
        .tags
        .iter()
        .map(|t| {
            (
                t.name.as_str(),
                t.data_type.as_str(),
                &t.usage,
                t.initial_value.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        tags,
        vec![
            ("Set", "Bool", &TagUsage::Input, None),
            ("Reset", "Bool", &TagUsage::Input, None),
            ("Delay", "Time", &TagUsage::Input, Some("T#2s")),
            ("Q", "Bool", &TagUsage::Output, None),
            ("latched", "Bool", &TagUsage::Static, None),
            ("delayTimer", "TON_TIME", &TagUsage::Static, None),
        ]
    );
    assert_eq!(
        program.tags[0].description.as_deref(),
        Some("Request to latch")
    );
    assert_eq!(
        program.tags[5]
            .config
            .get("InstructionName")
            .map(String::as_str),
        Some("TON_TIME")
    );

    let routine = &program.routines[0];
    assert_eq!(routine.language, Language::StructuredText);
    let lines = routine.lines();
    assert_eq!(
        lines.first().map(String::as_str),
        Some("\t// Reset wins over Set")
    );
    assert_eq!(
        lines.last().map(String::as_str),
        Some("\t#Q := #delayTimer.Q;")
    );
    assert_eq!(lines.len(), 10);
}

#[test]
fn byte_order_mark_and_line_ends_do_not_change_source_text() {
    let path = shared_fixtures().join("handwritten/siemens_minimal/FB_Latch.scl");
    let text = std::fs::read_to_string(&path).unwrap();
    let as_generated = format!("\u{feff}{}", text.replace('\n', "\r\n"));
    let plain = read_bytes("FB_Latch.scl", text.as_bytes()).unwrap();
    let generated = read_bytes("FB_Latch.scl", as_generated.as_bytes()).unwrap();
    assert_eq!(plain.fingerprint(), generated.fingerprint());
    // UTF-16 with a byte order mark reads the same too.
    let mut utf16 = vec![0xff, 0xfe];
    utf16.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(
        SiemensReader.sniff(&Source::File {
            name: "FB_Latch.scl",
            bytes: &utf16
        }),
        Sniff::Yes
    );
    assert_eq!(
        read_bytes("FB_Latch.scl", &utf16).unwrap().fingerprint(),
        plain.fingerprint()
    );
}

#[test]
fn one_source_file_can_hold_several_blocks() {
    let project = read_file(&own_fixtures().join("source_minimal/Blocks.scl"));
    let programs = &project.controller.programs;
    assert_eq!(programs.len(), 2);

    let function = &programs[0];
    assert_eq!(
        (function.name.as_str(), &function.kind),
        ("FC_Scale", &ProgramKind::Function)
    );
    assert_eq!(
        function.config.get("ReturnType").map(String::as_str),
        Some("Real")
    );
    assert_eq!(function.description.as_deref(), Some("Scale a raw value"));
    let usages: Vec<(&str, &TagUsage)> = function
        .tags
        .iter()
        .map(|t| (t.name.as_str(), &t.usage))
        .collect();
    assert_eq!(
        usages,
        vec![
            ("raw", &TagUsage::Input),
            ("span", &TagUsage::Input),
            ("ratio", &TagUsage::Temp),
            ("RAW_MAX", &TagUsage::Constant)
        ]
    );
    assert_eq!(
        function.tags[0].description.as_deref(),
        Some("Raw value from the card")
    );
    assert_eq!(
        function.tags[1].external_access.as_deref(),
        Some("ExternalAccessible=false,ExternalVisible=false,ExternalWritable=false")
    );
    assert!(function.tags[3].constant);
    assert_eq!(function.routines[0].lines().len(), 3);

    let data_block = &programs[1];
    assert_eq!(
        (data_block.name.as_str(), &data_block.kind),
        ("DB_Settings", &ProgramKind::DataBlock)
    );
    assert!(data_block.routines.is_empty());
    assert!(data_block
        .declaration
        .as_deref()
        .unwrap()
        .contains("BEGIN\n   limits.low := 5.0;"));
    assert_eq!(data_block.tags[0].members.len(), 2);
    assert_eq!(
        data_block.tags[0].members[1].initial_value.as_deref(),
        Some("80.0")
    );
    assert_eq!(
        data_block.tags[1].initial_value.as_deref(),
        Some("'http://plc.example'")
    );
    assert_eq!(
        data_block.tags[1].description.as_deref(),
        Some("not a comment inside the quotes")
    );

    let data_type = &project.controller.data_types[0];
    assert_eq!(data_type.name, "UT_Limits");
    assert_eq!(data_type.members.len(), 2);
    assert_eq!(data_type.members[0].usage, TagUsage::Member);
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
}

#[test]
fn a_declaration_that_is_not_taken_apart_stays_text_and_says_so() {
    let project = read_file(&own_fixtures().join("source_minimal/OldStyle.awl"));
    let program = &project.controller.programs[0];
    assert_eq!(program.routines[0].language, Language::InstructionList);
    assert!(program.tags.is_empty());
    assert!(program
        .declaration
        .as_deref()
        .unwrap()
        .contains("table : Array[0..3] of Int := [1, 2,"));
    assert_eq!(codes(&project), vec!["declaration-as-text"]);
    assert_eq!(project.diagnostics[0].severity, Severity::Info);
    // The body is one network with its title and two statements.
    let RoutineBody::Rungs(rungs) = &program.routines[0].body else {
        panic!("networks expected")
    };
    assert_eq!(rungs.len(), 1);
    assert_eq!(rungs[0].title.as_deref(), Some("Copy"));
    assert_eq!(
        rungs[0].content,
        RungContent::Text {
            language: Language::InstructionList,
            lines: vec!["A #a".into(), "= \"Out\"".into()]
        }
    );
}

#[test]
fn a_block_named_by_its_number_and_split_into_networks() {
    let text = b"FUNCTION FC 12 : VOID\nTITLE = Old\nBEGIN\nNETWORK\nTITLE = One\n      A     M 0.0;\n      =     Q 4.0;\nNETWORK\nTITLE =\n      BE;\nEND_FUNCTION\n";
    let project = read_bytes("old.awl", text).unwrap();
    let program = &project.controller.programs[0];
    assert_eq!(program.name, "FC12");
    assert_eq!(
        program.config.get("ReturnType").map(String::as_str),
        Some("VOID")
    );
    let RoutineBody::Rungs(rungs) = &program.routines[0].body else {
        panic!("networks expected")
    };
    assert_eq!(rungs.len(), 2);
    assert_eq!(
        rungs[0].content,
        RungContent::Text {
            language: Language::InstructionList,
            lines: vec!["A M 0.0".into(), "= Q 4.0".into()]
        }
    );
    assert_eq!(rungs[1].number, 2);
}

#[test]
fn source_text_with_no_block_or_no_end_is_handled() {
    assert!(matches!(
        read_bytes("notes.scl", b"just some words\n"),
        Err(ReadError::Malformed { .. })
    ));
    assert!(matches!(
        read_bytes("empty.scl", b""),
        Err(ReadError::Malformed { .. })
    ));
    let open = read_bytes(
        "cut.scl",
        b"// header\nstray line\nFUNCTION_BLOCK \"A\"\nBEGIN\n  #x := 1;\n",
    )
    .unwrap();
    let mut found = codes(&open);
    found.sort_unstable();
    assert_eq!(found, vec!["block-not-closed", "text-outside-blocks"]);
    assert_eq!(
        open.controller.programs[0].routines[0].lines(),
        ["  #x := 1;"]
    );
    let no_begin = read_bytes("nb.scl", b"FUNCTION \"F\" : Void\nEND_FUNCTION\n").unwrap();
    assert_eq!(codes(&no_begin), vec!["no-begin"]);
    assert_eq!(
        no_begin.controller.programs[0].routines[0].body,
        RoutineBody::Empty
    );
}

// ---------------------------------------------------------------------------
// SIMATIC SD
// ---------------------------------------------------------------------------

#[test]
fn simatic_sd_is_split_into_networks_kept_as_text() {
    let project = read_folder(&own_fixtures().join("sd_minimal"));
    assert_eq!(
        project.source.format,
        SourceFormat::Other("Siemens SIMATIC SD".to_string())
    );
    let mut found = codes(&project);
    found.sort_unstable();
    assert_eq!(found, vec!["opaque-sd-network", "sd-best-effort"]);

    let program = &project.controller.programs[0];
    assert_eq!(
        (program.name.as_str(), &program.kind),
        ("FB_Valve", &ProgramKind::FunctionBlock)
    );
    assert_eq!(program.folder.as_deref(), Some("PLC_1"));
    let declaration = program.declaration.as_deref().unwrap();
    // Text ids are ids of comments, not logic.
    assert!(!declaration.contains("MLC_"), "{declaration}");
    assert!(declaration.starts_with(
        "{ S7_Optimized := \"TRUE\"; S7_PreferredLanguage := \"LAD\"; S7_Version := \"0.1\" }"
    ));
    assert!(declaration
        .contains("        { S7_Access := \"ReadOnly := External\" }\n        travel : TON_TIME;"));

    let routine = &program.routines[0];
    assert_eq!(
        (routine.language.clone(), routine.source_language.as_deref()),
        (Language::Ladder, Some("LAD"))
    );
    let rungs = routine.rungs();
    assert_eq!(rungs.len(), 2);
    assert_eq!(rungs[0].title.as_deref(), Some("Valve with seal-in"));
    let RungContent::Opaque(ladder) = &rungs[0].content else {
        panic!("the ladder network should be opaque")
    };
    assert_eq!(ladder.kind, "SD LAD");
    assert!(
        ladder
            .text
            .starts_with("RUNG wire#powerrail\n    Contact( #open )\n    wire#w1\n"),
        "{}",
        ladder.text
    );
    assert!(ladder.text.ends_with("END_RUNG wire#w1"), "{}", ladder.text);
    assert_eq!(
        rungs[1].content,
        RungContent::Text {
            language: Language::StructuredText,
            lines: vec![
                "IF #isOpen THEN".into(),
                "    #count := #count + 1;".into(),
                "END_IF;".into()
            ],
        }
    );

    let data_type = &project.controller.data_types[0];
    assert_eq!(data_type.name, "UT_Valve");
    assert!(data_type
        .declaration
        .as_deref()
        .unwrap()
        .contains("travelTime : Time := T#5s;"));
}

#[test]
fn simatic_sd_changes_in_indentation_and_text_ids_are_not_logic_changes() {
    let path = own_fixtures().join("sd_minimal/PLC_1/FB_Valve.s7dcl");
    let text = std::fs::read_to_string(&path).unwrap();
    let first = read_bytes("FB_Valve.s7dcl", text.as_bytes()).unwrap();
    assert!(codes(&first).contains(&"sd-titles-need-folder"));
    let routine = |project: &Project| project.controller.programs[0].routines[0].clone();

    let renumbered = text.replace("MLC_n1", "MLC_zz9").replace("MLC_a1", "MLC_q");
    assert_eq!(
        first.fingerprint(),
        read_bytes("x.s7dcl", renumbered.as_bytes())
            .unwrap()
            .fingerprint()
    );

    let changed = text.replace("I_Contact( #fault )", "Contact( #fault )");
    assert_ne!(
        routine(&first).fingerprint(),
        routine(&read_bytes("x.s7dcl", changed.as_bytes()).unwrap()).fingerprint()
    );
    assert!(matches!(
        read_bytes("x.s7dcl", b"nothing here"),
        Err(ReadError::Malformed { .. })
    ));
}

// ---------------------------------------------------------------------------
// Sniffing
// ---------------------------------------------------------------------------

#[test]
fn sniffing_goes_by_content() {
    let sniff = |name: &str, bytes: &[u8]| SiemensReader.sniff(&Source::File { name, bytes });
    let xml = motor_start();
    assert_eq!(sniff("FC_MotorStart.xml", xml.as_bytes()), Sniff::Yes);
    assert_eq!(sniff("renamed.txt", xml.as_bytes()), Sniff::Yes);
    assert_eq!(
        sniff("with_mark.xml", format!("\u{feff}{xml}").as_bytes()),
        Sniff::Yes
    );
    // Other formats that share the extension are not claimed.
    assert_eq!(
        sniff(
            "plc.xml",
            b"<?xml version=\"1.0\"?><project xmlns=\"http://www.plcopen.org/xml/tc6_0201\"/>"
        ),
        Sniff::No
    );
    assert_eq!(sniff("x.L5X", b"<RSLogix5000Content/>"), Sniff::No);
    assert_eq!(sniff("empty.xml", b""), Sniff::No);
    assert_eq!(sniff("a.scl", b"FUNCTION_BLOCK \"A\"\n"), Sniff::Yes);
    assert_eq!(sniff("a.scl", b"something else"), Sniff::Maybe);
    assert_eq!(sniff("a.udt", b"TYPE \"T\"\n"), Sniff::Yes);
    assert_eq!(sniff("a.db", b"DATA_BLOCK \"D\"\n"), Sniff::Yes);
    assert_eq!(sniff("app.db", b"SQLite format 3\0\x10\0"), Sniff::No);
    assert_eq!(
        sniff(
            "a.s7dcl",
            b"{ S7_Optimized := \"TRUE\" }\nFUNCTION_BLOCK \"A\"\n"
        ),
        Sniff::Yes
    );
    assert_eq!(sniff("a.s7res", b"MultiLingualTexts:\n"), Sniff::No);
    assert_eq!(sniff("notes.txt", b"hello"), Sniff::No);
    assert_eq!(sniff("bin", &[0u8, 159, 146, 150, 255]), Sniff::No);

    assert!(matches!(
        read_bytes("notes.txt", b"hello"),
        Err(ReadError::Unrecognised { .. })
    ));
    assert!(matches!(
        read_bytes("app.db", b"SQLite format 3\0"),
        Err(ReadError::Unrecognised { .. })
    ));
    let reader = SiemensReader;
    assert!(reader.implemented());
    assert_eq!(reader.id(), "siemens");
    assert_eq!(rung_siemens::readers().len(), 1);
}

// ---------------------------------------------------------------------------
// A real VCI workspace (MIT, see tests/fixtures/third_party/siemens/README.md)
// ---------------------------------------------------------------------------

fn workspace() -> PathBuf {
    shared_fixtures().join("third_party/siemens/practicalseries")
}

#[test]
fn a_real_v16_workspace_reads_without_a_diagnostic() {
    let plc = workspace().join("CON100");
    assert_eq!(
        SiemensReader.sniff(&Source::Folder { path: &plc }),
        Sniff::Yes
    );
    let project = read_folder(&plc);
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
    assert_eq!(project.controller.name, "CON100");
    assert_eq!(project.source.export, ExportKind::Full);
    assert_eq!(project.source.software_version.as_deref(), Some("V16"));
    assert_eq!(
        project.source.schema_version.as_deref(),
        Some("FlgNet/v4, Interface/v4")
    );
    assert_eq!(project.source.omitted.timestamps, 9);
    // Nine files, exported between 2021 and 2024: the folder gets the newest.
    assert_eq!(project.source.dates.len(), 1);
    let exported = &project.source.dates[0];
    assert_eq!(
        (
            exported.kind,
            exported.name.as_str(),
            exported.written.as_str()
        ),
        (
            DateKind::Exported,
            "newest DocumentInfo Created",
            "2024-09-03T16:17:04.5561184Z"
        )
    );
    assert_eq!(exported.time.unwrap().offset_minutes, Some(0));

    let names: Vec<(&str, Option<&str>, &ProgramKind)> = project
        .controller
        .programs
        .iter()
        .map(|p| (p.name.as_str(), p.folder.as_deref(), &p.kind))
        .collect();
    assert_eq!(
        names,
        vec![
            (
                "DB38151_Dy_SubTimeEventRTC",
                Some("Program blocks/18 Std_Subroutines/100 Timing"),
                &ProgramKind::DataBlock
            ),
            (
                "FC18151_StdSubTimeEventRTC",
                Some("Program blocks/18 Std_Subroutines/100 Timing"),
                &ProgramKind::Function
            ),
            (
                "OB00001_IntINrmMainProgram",
                Some("Program blocks"),
                &ProgramKind::OrganizationBlock
            ),
            (
                "OB00030_IntNCyclic_100ms",
                Some("Program blocks"),
                &ProgramKind::OrganizationBlock
            ),
            (
                "Timer_ms",
                Some("Program blocks/System blocks/Program resources"),
                &ProgramKind::DataBlock
            ),
        ]
    );
    assert_eq!(project.controller.data_types.len(), 2);
    assert_eq!(project.controller.tags.len(), 28);
    assert_eq!(project.rung_count(), 16);
    // Every network of this workspace is ladder and every one became a tree.
    for routine in project.routines() {
        for rung in routine.routine.rungs() {
            assert!(
                rung.logic().is_some(),
                "{} network {}",
                routine.owner,
                rung.number
            );
        }
    }

    let cyclic = project.find_routines("OB00030_IntNCyclic_100ms")[0].routine;
    assert_eq!(
        project.controller.programs[3]
            .config
            .get("SecondaryType")
            .map(String::as_str),
        Some("CyclicInterrupt")
    );
    assert_eq!(
        cyclic.rungs()[1].canonical_line(),
        "Contact(`\"SIM001_TRIGGER\"`) Eq{SrcType=Int}(in1:=`\"SIM001_Type\"`,in2:=0) Move{Card=1,DisabledENO=true}(in:=1.0,out1=>`\"SIM001_INPUT\"`)"
    );
    // A call lists its parameters in the order the called block declares them.
    assert_eq!(
        cyclic.rungs()[4].canonical_line(),
        "FC19511_StdDebugInst1Order{call=FC}(SYS_SIGNALS:=`\"DB21001_Dy_SysGlobalData\".SysSignals`,TRIGGER:=`\"SIM001_TRIGGER\"`,INPUT:=`\"SIM001_INPUT\"`,OUTPUT=>`\"SIM001_OUTPUT\"`,DYNAMIC_DATA<=>`\"DB39511_Dy_DebugInst1Order\".SIM001`)"
    );
    let timing = project.find_routines("FC18151_StdSubTimeEventRTC")[0].routine;
    assert_eq!(
        timing.rungs()[2].canonical_line(),
        "Contact(#TRIGGER) Contact(!#DYNAMIC_DATA.status_Running) RD_LOC_T{date_type=DTL,version=1.0}(OUT=>#DYNAMIC_DATA.actual_StartTime,RET_VAL=>#wrkInt) SCoil(#DYNAMIC_DATA.status_Running)"
    );
    assert_eq!(timing.rungs()[0].canonical_line(), "");
    assert!(timing.rungs()[1].title.is_some());

    let tag = project
        .controller
        .tags
        .iter()
        .find(|t| t.name == "_False")
        .unwrap();
    assert_eq!(
        (tag.data_type.as_str(), tag.address.as_deref()),
        ("Bool", Some("%M0.0"))
    );
    assert!(tag
        .description
        .as_deref()
        .is_some_and(|text| text.contains("Always FALSE")));
}

#[test]
fn the_folder_above_the_plc_reads_the_same_logic() {
    let from_plc = read_folder(&workspace().join("CON100"));
    let from_above = read_folder(&workspace());
    assert_eq!(from_above.controller.name, "CON100");
    assert_eq!(from_plc.fingerprint(), from_above.fingerprint());
    assert_eq!(
        from_above.controller.programs[2].folder.as_deref(),
        Some("Program blocks")
    );
    // The licence file beside the PLC folder is counted, not read.
    assert_eq!(codes(&from_above), vec!["files-not-read"]);
    // Reading twice gives the same result.
    assert_eq!(from_plc, read_folder(&workspace().join("CON100")));
}

#[test]
fn a_single_file_from_the_workspace_reads_alone() {
    let path = workspace().join("CON100/Program blocks/OB00030_IntNCyclic_100ms.xml");
    let project = read_file(&path);
    assert_eq!(
        project.source.export,
        ExportKind::Partial("SW.Blocks.OB".to_string())
    );
    assert_eq!(project.rung_count(), 6);
    assert!(project.diagnostics.is_empty());
    let data_block = read_file(
        &workspace().join("CON100/Program blocks/System blocks/Program resources/Timer_ms.xml"),
    );
    let program = &data_block.controller.programs[0];
    assert_eq!(program.kind, ProgramKind::DataBlock);
    assert!(
        program.config.contains_key("InstanceOfName"),
        "{:?}",
        program.config
    );
}
