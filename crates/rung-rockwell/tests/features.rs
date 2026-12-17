//! One test per thing the reader promises, on small files written for the test.

mod support;

use rung_model::{
    DataTypeKind, DateKind, ExportKind, Language, OpaqueReason, ProgramKind, RoutineBody,
    RungContent, Severity, TagKind, TagUsage, TaskKind,
};
use rung_rockwell::V36_RENAMES;
use support::*;

// ----- ladder ----------------------------------------------------------------

#[test]
fn v36_mnemonics_fingerprint_like_the_old_ones_and_display_as_written() {
    for (new, old) in V36_RENAMES {
        let before = read(&ladder(&[&format!("XIC(go){old}(a,b);")]));
        let after = read(&ladder(&[&format!("XIC(go){new}(a,b);")]));
        let old_rung = &routine(&before, "R").rungs()[0];
        let new_rung = &routine(&after, "R").rungs()[0];
        assert_eq!(
            old_rung.fingerprint(),
            new_rung.fingerprint(),
            "{old} -> {new}"
        );
        assert_eq!(
            routine(&before, "R").fingerprint(),
            routine(&after, "R").fingerprint()
        );
        assert_eq!(new_rung.logic().unwrap().instructions()[1].mnemonic, *new);
        assert_eq!(old_rung.logic().unwrap().instructions()[1].mnemonic, *old);
    }
}

#[test]
fn upgrading_a_project_to_v36_is_not_a_logic_change() {
    let v35 = ladder(&[
        "XIC(a)EQU(x,1)MOV(x,y);",
        "GRT(x,2)[LIM(0,x,9)OTE(ok) ,NEQ(x,5)SQR(x,r) ];",
    ])
    .replace("SoftwareRevision=\"36.00\"", "SoftwareRevision=\"35.00\"");
    let v36 = ladder(&[
        "XIC(a)EQ(x,1)MOVE(x,y);",
        "GT(x,2)[LIMIT(0,x,9)OTE(ok) ,NE(x,5)SQRT(x,r) ];",
    ]);
    assert_eq!(read(&v35).fingerprint(), read(&v36).fingerprint());
}

/// In Logix the mnemonic carries the modifier (XIC or XIO, OTE or OTL or
/// OTU). Each one must give a different rung fingerprint.
#[test]
fn every_modifier_changes_the_rung_fingerprint() {
    let fingerprint = |text: &str| routine(&read(&ladder(&[text])), "R").rungs()[0].fingerprint();
    let variants = [
        "XIC(a)OTE(b);",
        "XIO(a)OTE(b);",
        "XIC(a)OTL(b);",
        "XIC(a)OTU(b);",
        "XIC(a)ONS(s)OTE(b);",
        "XIC(a)OSR(s,b);",
        "XIC(a)OSF(s,b);",
        "XIC(b)OTE(a);",
        "XIC(a)OTE(B);",
        "[XIC(a) ,]OTE(b);",
        "[,XIC(a) ]OTE(b);",
        "[XIC(a) ,XIC(c) ]OTE(b);",
        "[XIC(c) ,XIC(a) ]OTE(b);",
        "XIC(a)XIC(c)OTE(b);",
        "XIC(a)TON(b,?,?);",
        "XIC(a)TOF(b,?,?);",
        "XIC(a)GSV(X,,A,b);",
        "XIC(a)GSV(X,A,,b);",
    ];
    let prints: Vec<_> = variants.iter().map(|text| fingerprint(text)).collect();
    for (i, a) in prints.iter().enumerate() {
        for (j, b) in prints.iter().enumerate() {
            assert_eq!(a == b, i == j, "{} vs {}", variants[i], variants[j]);
        }
    }
    // White space in the file is not logic.
    assert_eq!(
        fingerprint("XIC(a)OTE(b);"),
        fingerprint(" XIC(a)  OTE(b) ;\n")
    );
    assert_eq!(
        fingerprint("[XIC(a) ,XIC(c) ]OTE(b);"),
        fingerprint("[XIC(a),XIC(c)]OTE(b);")
    );
}

#[test]
fn rung_numbers_and_comments_are_kept_and_are_not_logic() {
    let xml = program(
        r#"<Routine Name="R" Type="RLL"><RLLContent>
        <Rung Number="7" Type="N"><Comment>
<![CDATA[First line.
Second line, with <angle> & ampersand.]]>
</Comment><Text><![CDATA[XIC(a)OTE(b);]]></Text></Rung>
        <Rung Type="N"><Text><![CDATA[NOP();]]></Text></Rung>
        </RLLContent></Routine>"#,
    );
    let project = read(&xml);
    let rungs = routine(&project, "R").rungs();
    assert_eq!(rungs[0].number, 7);
    assert_eq!(
        rungs[0].comment.as_deref(),
        Some("First line.\nSecond line, with <angle> & ampersand.")
    );
    assert_eq!(
        rungs[1].number, 1,
        "a rung without a number takes its position"
    );
    assert_eq!(rungs[1].comment, None);

    let renumbered = xml
        .replace("Number=\"7\"", "Number=\"0\"")
        .replace("First line.", "Reworded.");
    assert_eq!(read(&renumbered).fingerprint(), project.fingerprint());
}

#[test]
fn an_empty_ladder_routine_has_no_rungs() {
    let project = read(&program(r#"<Routine Name="MainRoutine" Type="RLL"/>"#));
    let main = routine(&project, "MainRoutine");
    assert_eq!(main.language, Language::Ladder);
    assert_eq!(main.body, RoutineBody::Empty);
    assert!(project.diagnostics.is_empty());
}

#[test]
fn a_rung_that_cannot_be_parsed_is_kept_as_text_with_a_diagnostic() {
    let project = read(&ladder(&[
        "XIC(a)OTE(b);",
        "XIC(a[OTE(b);",
        "XIC(c)OTE(d);",
    ]));
    let rungs = routine(&project, "R").rungs();
    assert_eq!(rungs.len(), 3, "the rungs around it are still read");
    assert!(rungs[0].logic().is_some() && rungs[2].logic().is_some());
    let RungContent::Opaque(block) = &rungs[1].content else {
        panic!("kept as an opaque block")
    };
    assert_eq!(block.reason, OpaqueReason::Unrecognised);
    assert_eq!(block.text, "XIC(a[OTE(b);");
    assert_eq!(codes(&project), ["rung-not-parsed"]);
    let diagnostic = &project.diagnostics[0];
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert_eq!(diagnostic.location.program.as_deref(), Some("P"));
    assert_eq!(diagnostic.location.routine.as_deref(), Some("R"));
    assert_eq!(diagnostic.location.rung, Some(1));
}

#[test]
fn a_rung_without_text_is_reported() {
    let project = read(&program(
        r#"<Routine Name="R" Type="RLL"><RLLContent><Rung Number="0" Type="N"/></RLLContent></Routine>"#,
    ));
    assert_eq!(codes(&project), ["rung-no-text"]);
    assert!(matches!(
        routine(&project, "R").rungs()[0].content,
        RungContent::Opaque(_)
    ));
}

#[test]
fn text_elements_deeper_in_a_rung_are_not_rung_text() {
    // Only <Text> directly under <Rung> is logic.
    let project = read(&program(
        r#"<Routine Name="R" Type="RLL"><RLLContent><Rung Number="0" Type="N">
        <Note><Text><![CDATA[Test]]></Text></Note>
        <Text><![CDATA[XIC(a)OTE(b);]]></Text></Rung></RLLContent></Routine>"#,
    ));
    assert_eq!(rung_lines(&project, "R"), ["XIC(a) OTE(b)"]);
    assert!(project.diagnostics.is_empty());
}

#[test]
fn unknown_instructions_are_boxes_and_are_listed_once() {
    let project = read(&ladder(&[
        "XIC(a)MAOC(x,y,z);",
        "MAOC(p,q,r)ZZZ();",
        "XIC(a)OTE(b);",
    ]));
    assert_eq!(rung_lines(&project, "R")[0], "XIC(a) MAOC(x,y,z)");
    assert_eq!(codes(&project), ["instruction-unknown"]);
    let diagnostic = &project.diagnostics[0];
    assert_eq!(diagnostic.severity, Severity::Info);
    assert!(
        diagnostic.message.starts_with("2 instruction name(s)"),
        "{}",
        diagnostic.message
    );
    assert!(diagnostic.message.contains("MAOC, ZZZ"));
}

// ----- online edits ------------------------------------------------------------

#[test]
fn rung_types_other_than_normal_are_surfaced() {
    let xml = program(
        r#"<Routine Name="R" Type="RLL"><RLLContent>
        <Rung Number="0" Type="N"><Text><![CDATA[XIC(a)OTE(b);]]></Text></Rung>
        <Rung Number="1" Type="R"><Text><![CDATA[XIC(c)OTE(d);]]></Text></Rung>
        <Rung Number="2" Type="rR"><Text><![CDATA[XIC(c)XIC(e)OTE(d);]]></Text></Rung>
        <Rung Number="3" Type="I"><Text><![CDATA[XIC(f)OTE(g);]]></Text></Rung>
        </RLLContent></Routine>"#,
    );
    let project = read(&xml);
    let r = routine(&project, "R");
    assert!(r.pending_edits);
    let states: Vec<Option<&str>> = r
        .rungs()
        .iter()
        .map(|rung| rung.edit_state.as_deref())
        .collect();
    assert_eq!(states, [None, Some("R"), Some("rR"), Some("I")]);
    assert_eq!(r.rungs().len(), 4, "no rung is dropped");
    assert_eq!(
        r.rungs()[2].canonical_line(),
        "edit rR XIC(c) XIC(e) OTE(d)"
    );

    assert_eq!(codes(&project), ["online-edits"]);
    let message = &project.diagnostics[0].message;
    assert!(message.contains("3 rung(s)"), "{message}");
    assert!(message.contains("I, R, rR"), "{message}");
    assert_eq!(project.diagnostics[0].severity, Severity::Warning);

    // The same routine with the edits assembled is different logic.
    let assembled = xml
        .replace("Type=\"R\"", "Type=\"N\"")
        .replace("Type=\"rR\"", "Type=\"N\"")
        .replace("Type=\"I\"", "Type=\"N\"");
    let clean = read(&assembled);
    assert!(!routine(&clean, "R").pending_edits);
    assert!(clean.diagnostics.is_empty());
    assert_ne!(clean.fingerprint(), project.fingerprint());
}

#[test]
fn every_documented_rung_type_is_accepted() {
    for rung_type in [
        "I",
        "D",
        "IR",
        "R",
        "rR",
        "rI",
        "rN",
        "e",
        "er",
        "d",
        "somethingNew",
    ] {
        let xml = program(&format!(
            r#"<Routine Name="R" Type="RLL"><RLLContent><Rung Number="0" Type="{rung_type}"><Text><![CDATA[NOP();]]></Text></Rung></RLLContent></Routine>"#
        ));
        let project = read(&xml);
        assert_eq!(
            routine(&project, "R").rungs()[0].edit_state.as_deref(),
            Some(rung_type)
        );
        assert_eq!(codes(&project), ["online-edits"], "{rung_type}");
    }
}

#[test]
fn structured_text_with_several_contents_keeps_them_all() {
    let xml = program(
        r#"<Routine Name="R" Type="ST">
        <STContent OnlineEditType="Original"><Line Number="0"><![CDATA[a := 1;]]></Line></STContent>
        <STContent OnlineEditType="PendingEdits"><Line Number="0"><![CDATA[a := 2;]]></Line><Line Number="1"><![CDATA[b := 3;]]></Line></STContent>
        <STContent OnlineEditType="TestEdits"><Line Number="0"><![CDATA[a := 4;]]></Line></STContent>
        </Routine>"#,
    );
    let project = read(&xml);
    let r = routine(&project, "R");
    assert!(r.pending_edits);
    assert_eq!(r.lines(), ["a := 1;"], "the original is what is shown");
    assert_eq!(
        r.config.get("online_edit.PendingEdits").map(String::as_str),
        Some("a := 2;\nb := 3;")
    );
    assert_eq!(
        r.config.get("online_edit.TestEdits").map(String::as_str),
        Some("a := 4;")
    );
    assert_eq!(codes(&project), ["online-edits"]);
    assert!(project.diagnostics[0]
        .message
        .contains("Original, PendingEdits, TestEdits"));

    // A change in the pending text is a change.
    let other = xml.replace("b := 3;", "b := 30;");
    assert_ne!(read(&other).fingerprint(), project.fingerprint());

    // One content with no state is the ordinary case: no flag.
    let plain = program(
        r#"<Routine Name="R" Type="ST"><STContent><Line Number="0"><![CDATA[a := 1;]]></Line></STContent></Routine>"#,
    );
    let clean = read(&plain);
    assert!(!routine(&clean, "R").pending_edits);
    assert!(clean.diagnostics.is_empty());
}

#[test]
fn a_program_testing_edits_is_reported() {
    let project = read(&controller(
        r#"<Programs><Program Name="P" TestEdits="true"><Routines/></Program></Programs>"#,
    ));
    assert_eq!(codes(&project), ["online-edits"]);
}

// ----- structured text ------------------------------------------------------------

#[test]
fn structured_text_lines_are_verbatim_except_trailing_space() {
    let project = read(&program(
        "<Routine Name=\"R\" Type=\"ST\"><STContent>\n<Line Number=\"0\">\n<![CDATA[\tIF a < b THEN   ]]>\n</Line>\n<Line Number=\"1\"><![CDATA[]]></Line>\n<Line Number=\"2\"/>\n<Line Number=\"3\"><![CDATA[  // comment 'x' ]]></Line>\n</STContent></Routine>",
    ));
    assert_eq!(
        routine(&project, "R").lines(),
        ["\tIF a < b THEN", "", "", "  // comment 'x'"]
    );
}

// ----- charts ------------------------------------------------------------------

const FBD: &str = r#"<Routine Name="Loop" Type="FBD"><FBDContent SheetSize="Letter - 8.5 x 11 in" SheetOrientation="Landscape">
<Sheet Number="1">
<IRef ID="0" X="100" Y="100" Operand="Level_PV"/>
<Block Type="PIDE" ID="1" X="300" Y="80" Operand="PIDE_01" VisiblePins="PV CVEU"/>
<ORef ID="2" X="600" Y="100" Operand="Valve_CV"/>
<Wire FromID="0" ToID="1" ToParam="PV"/>
<Wire FromID="1" FromParam="CVEU" ToID="2"/>
<TextBox ID="3" X="50" Y="20" Width="0"><Text><![CDATA[Level loop]]></Text></TextBox>
</Sheet></FBDContent></Routine>"#;

#[test]
fn function_block_routines_are_opaque_with_a_diagnostic() {
    let project = read(&program(FBD));
    let r = routine(&project, "Loop");
    assert_eq!(r.language, Language::FunctionBlock);
    let RoutineBody::Opaque(block) = &r.body else {
        panic!("opaque")
    };
    assert_eq!(block.kind, "FBD");
    assert_eq!(block.reason, OpaqueReason::Unsupported);
    assert!(
        block
            .text
            .contains("Block ID=\"1\" Operand=\"PIDE_01\" Type=\"PIDE\" VisiblePins=\"PV CVEU\""),
        "{}",
        block.text
    );
    assert!(block
        .text
        .contains("Wire FromID=\"0\" ToID=\"1\" ToParam=\"PV\""));
    assert!(!block.text.contains("Level loop") && !block.text.contains("Letter"));
    assert_eq!(codes(&project), ["opaque-fbd"]);
    assert_eq!(project.diagnostics[0].severity, Severity::Warning);

    // Dragging a block is not a change; rewiring is.
    let moved = FBD.replace("X=\"300\" Y=\"80\"", "X=\"10\" Y=\"990\"");
    assert_eq!(read(&program(&moved)).fingerprint(), project.fingerprint());
    let rewired = FBD.replace("ToParam=\"PV\"", "ToParam=\"SPProg\"");
    assert_ne!(
        read(&program(&rewired)).fingerprint(),
        project.fingerprint()
    );
}

#[test]
fn sequential_function_charts_are_opaque_with_a_diagnostic() {
    let project = read(&program(
        r#"<Routine Name="Seq" Type="SFC"><SFCContent SheetSize="Letter" SheetOrientation="Landscape" StepName="Step_000" TransitionName="Tran_000">
        <Step ID="0" X="200" Y="40" Operand="Step_000" InitialStep="true"/>
        <Transition ID="1" X="200" Y="160" Operand="Tran_000"><Condition><STContent><Line Number="0"><![CDATA[Start_PB]]></Line></STContent></Condition></Transition>
        <DirectedLink FromID="0" ToID="1" Show="true"/>
        </SFCContent></Routine>"#,
    ));
    let r = routine(&project, "Seq");
    assert_eq!(r.language, Language::SequentialChart);
    let RoutineBody::Opaque(block) = &r.body else {
        panic!("opaque")
    };
    assert_eq!(block.kind, "SFC");
    assert!(block.text.contains("| Start_PB"));
    assert!(block
        .text
        .contains("DirectedLink FromID=\"0\" Show=\"true\" ToID=\"1\""));
    assert_eq!(codes(&project), ["opaque-sfc"]);
}

#[test]
fn a_routine_of_an_unknown_kind_is_kept_not_guessed() {
    let project = read(&program(
        r#"<Routine Name="New" Type="XYZ"><XYZContent><Thing A="1"/></XYZContent></Routine><Routine Name="Bare" Type="QQ"/>"#,
    ));
    let new = routine(&project, "New");
    assert_eq!(new.language, Language::Other("XYZContent".into()));
    assert!(
        matches!(&new.body, RoutineBody::Opaque(block) if block.reason == OpaqueReason::Unrecognised && block.text.contains("Thing A=\"1\""))
    );
    assert_eq!(
        routine(&project, "Bare").language,
        Language::Other("QQ".into())
    );
    assert_eq!(
        codes(&project),
        ["routine-content-unknown", "routine-type-unknown"]
    );
}

// ----- protected content ---------------------------------------------------------

#[test]
fn an_encoded_routine_is_shown_as_protected_and_never_opened() {
    let xml = program(
        r#"<Routine Name="Open" Type="RLL"><RLLContent><Rung Number="0" Type="N"><Text><![CDATA[NOP();]]></Text></Rung></RLLContent></Routine>
        <EncodedData EncodedType="Routine" Name="Secret" Type="RLL" EncryptionConfig="3">
        <Description><![CDATA[Vendor logic]]></Description>
        uQ9l3mB0Zm9vYmFyYmF6cXV4
        dGhpcyBpcyBub3QgcmVhbA==
        </EncodedData>"#,
    );
    let project = read(&xml);
    let names: Vec<&str> = project.controller.programs[0]
        .routines
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(names, ["Open", "Secret"]);
    let secret = routine(&project, "Secret");
    assert!(secret.is_protected());
    assert_eq!(secret.language, Language::Ladder);
    assert_eq!(secret.description.as_deref(), Some("Vendor logic"));
    let RoutineBody::Opaque(block) = &secret.body else {
        panic!("opaque")
    };
    assert_eq!(block.reason, OpaqueReason::Protected);
    assert!(block.text.starts_with("sha256:"));
    assert!(
        !block.text.contains("uQ9l"),
        "the encoded text itself is not carried along"
    );
    assert_eq!(codes(&project), ["protected-routine"]);
    assert!(project.diagnostics[0].message.contains("source-protected"));

    // Different encoded text is a different routine; re-wrapped text is not.
    let changed = xml.replace("uQ9l3mB0", "uQ9l3mB1");
    assert_ne!(read(&changed).fingerprint(), project.fingerprint());
    let rewrapped = xml.replace("cXV4\n        dGhp", "cXV4dGhp");
    assert_eq!(read(&rewrapped).fingerprint(), project.fingerprint());
}

#[test]
fn an_encoded_add_on_instruction_is_protected_and_its_calls_are_still_recognised() {
    let xml = controller(
        r#"<AddOnInstructionDefinitions>
        <EncodedData EncodedType="AddOnInstructionDefinition" Name="Sealed" Revision="1.2" SignatureID="16#1a2b_3c4d" SignatureTimestamp="2026-01-01T00:00:00.000Z">
        <Description><![CDATA[Sealed vendor block]]></Description>
        QUJDREVGR0g=
        </EncodedData>
        <EncodedData EncodedType="AddOnInstructionDefinition" Name="Unsigned">QUJD</EncodedData>
        </AddOnInstructionDefinitions>
        <Programs><Program Name="P"><Routines><Routine Name="R" Type="RLL"><RLLContent>
        <Rung Number="0" Type="N"><Text><![CDATA[Sealed(inst,a,b);]]></Text></Rung>
        </RLLContent></Routine></Routines></Program></Programs>"#,
    );
    let project = read(&xml);
    let add_ons = &project.controller.add_ons;
    assert_eq!(add_ons.len(), 2);
    assert!(add_ons[0].protected && add_ons[1].protected);
    assert!(add_ons[0].routines.is_empty());
    assert_eq!(
        add_ons[0].description.as_deref(),
        Some("Sealed vendor block")
    );
    assert_eq!(add_ons[0].signature.as_deref(), Some("16#1a2b_3c4d"));
    assert_eq!(
        add_ons[0]
            .config
            .get("protected_identity")
            .map(String::as_str),
        Some("SignatureID:16#1a2b_3c4d")
    );
    assert!(add_ons[1]
        .config
        .get("protected_identity")
        .is_some_and(|v| v.starts_with("sha256:")));
    assert_eq!(
        codes(&project),
        ["protected-aoi", "protected-aoi"],
        "the call is not an unknown instruction"
    );
    assert_eq!(project.source.omitted.timestamps, 1);

    let resealed = xml.replace("16#1a2b_3c4d", "16#ffff_0000");
    assert_ne!(read(&resealed).fingerprint(), project.fingerprint());
}

#[test]
fn licence_protected_content_inside_a_definition_is_protected_too() {
    let project = read(&controller(
        r#"<AddOnInstructionDefinitions><AddOnInstructionDefinition Name="Licensed" Revision="1.0">
        <EncryptionInfo EncryptionType="License"/><EncryptedContent>QUJDRA==</EncryptedContent>
        </AddOnInstructionDefinition></AddOnInstructionDefinitions>
        <Programs><Program Name="P"><Routines><Routine Name="Locked" Type="ST"><EncryptedContent>RUZH</EncryptedContent></Routine></Routines></Program></Programs>"#,
    ));
    assert!(project.controller.add_ons[0].protected);
    assert!(routine(&project, "Locked").is_protected());
    assert_eq!(
        routine(&project, "Locked").language,
        Language::StructuredText
    );
    assert_eq!(codes(&project), ["protected-aoi", "protected-routine"]);
}

// ----- safety ---------------------------------------------------------------------

#[test]
fn safety_marking_comes_from_the_program_task_tag_and_add_on() {
    let project = read(&controller(
        r#"<SafetyInfo SafetySignature="B3CC8FA3 - 65D512A2 - 36CBACCC, 02/23/2023, 02:41:57.402 PM" SafetyLocked="true" SafetyLockPassword="enc" SignatureRunModeProtect="true" ConfigureSafetyIOAlways="false">
          <SafetyTagMap> StdTag=SafeTag, StdTag2=SafeTag2 </SafetyTagMap>
          <RootSignature Signature="AAAA" Timestamp="02/23/2023, 02:41:57.402 PM"/>
        </SafetyInfo>
        <AddOnInstructionDefinitions><AddOnInstructionDefinition Name="SafeBlock" Class="Safety" Revision="1.0"/></AddOnInstructionDefinitions>
        <Tags><Tag Name="EStop_OK" TagType="Base" DataType="BOOL" Class="Safety"/><Tag Name="Lamp" TagType="Base" DataType="BOOL" Class="Standard"/></Tags>
        <Programs>
          <Program Name="SafetyProgram" Class="Safety" MainRoutineName="Main" SafetySignature="1111 - 2222" SafetySignatureTimestamp="x">
            <Routines><Routine Name="Main" Type="RLL" SafetySignature="3333 - 4444" SafetySignatureTimestamp="y"><RLLContent><Rung Number="0" Type="N"><Text><![CDATA[XIC(EStop_OK)OTE(Run_OK);]]></Text></Rung></RLLContent></Routine></Routines>
          </Program>
          <Program Name="Standard" Class="Standard"><Routines><Routine Name="Main" Type="RLL"/></Routines></Program>
        </Programs>
        <Tasks><Task Name="SafetyTask" Type="PERIODIC" Class="Safety" Rate="20" Priority="10" Watchdog="20"/><Task Name="Other" Type="EVENT"/></Tasks>"#,
    ));
    let controller = &project.controller;
    assert_eq!(
        controller.safety_signature.as_deref(),
        Some("B3CC8FA3 - 65D512A2 - 36CBACCC"),
        "the date is left off"
    );
    assert_eq!(
        controller
            .config
            .get("SafetyInfo.SignatureRunModeProtect")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        controller
            .config
            .get("SafetyInfo.SafetyTagMap")
            .map(String::as_str),
        Some("StdTag=SafeTag, StdTag2=SafeTag2")
    );
    assert!(!controller
        .config
        .keys()
        .any(|k| k.contains("Lock") || k.contains("Password")));

    assert!(controller.add_ons[0].safety);
    assert!(controller.tags[0].safety && !controller.tags[1].safety);
    let safe = &controller.programs[0];
    assert!(safe.safety);
    assert_eq!(safe.signature.as_deref(), Some("1111 - 2222"));
    assert!(
        safe.routines[0].safety,
        "a routine takes its program's class"
    );
    assert_eq!(safe.routines[0].signature.as_deref(), Some("3333 - 4444"));
    assert!(!controller.programs[1].safety && !controller.programs[1].routines[0].safety);
    assert!(controller.tasks[0].safety);
    assert_eq!(controller.tasks[0].kind, TaskKind::Periodic);
    assert_eq!(controller.tasks[0].rate.as_deref(), Some("20"));
    assert_eq!(controller.tasks[1].kind, TaskKind::Event);

    // Two signature timestamps, one root timestamp, and the date in the
    // overall signature.
    assert_eq!(project.source.omitted.timestamps, 4);
    let canonical = project.canonical_text();
    assert!(
        canonical.contains("program SafetyProgram kind=program safety"),
        "{canonical}"
    );
    assert!(!canonical.contains("2023") && !canonical.contains("enc"));
}

// ----- declarations ---------------------------------------------------------------

#[test]
fn tags_keep_their_declarations() {
    let project = read(&controller(
        r#"<Tags>
        <Tag Name="Speeds" TagType="Base" DataType="REAL" Dimensions="2 3" Radix="Float" ExternalAccess="Read Only">
          <Description><![CDATA[Line speeds]]></Description>
          <Comments><Comment Operand="[0,1]"><![CDATA[Infeed]]></Comment><Comment Operand="[1,2]"><![CDATA[Outfeed]]></Comment></Comments>
          <Data Format="L5K"><![CDATA[[1.0,2.0]]]></Data>
        </Tag>
        <Tag Name="Start" TagType="Alias" AliasFor="Local:1:I.Data.0" ExternalAccess="Read/Write"/>
        <Tag Name="Shared" TagType="Produced" DataType="DINT"><ProduceInfo ProduceCount="2" ProgrammaticallySendEventTrigger="false"/></Tag>
        <Tag Name="Remote" TagType="Consumed" DataType="DINT"><ConsumeInfo Producer="PLC2" RemoteTag="Shared" RPI="20"/></Tag>
        <Tag Name="Limit" TagType="Base" DataType="DINT" Constant="true"><Data Format="Decorated"><DataValue DataType="DINT" Radix="Decimal" Value="42"/></Data></Tag>
        <Tag Name="Name" TagType="Base" DataType="STRING" Constant="1"><Data Format="String" Length="3"><![CDATA['abc']]></Data></Tag>
        <Tag Name="Raw" TagType="Base" DataType="INT" Constant="true"><Data>05 00
          07 00</Data></Tag>
        <Tag Name="Forced" TagType="Base" DataType="BOOL"><Data Format="L5K"><![CDATA[1]]></Data><ForceData Format="L5K"><![CDATA[[0,1]]]></ForceData></Tag>
        </Tags>"#,
    ));
    let tags = &project.controller.tags;
    let speeds = &tags[0];
    assert_eq!(speeds.dimensions.as_deref(), Some("2 3"));
    assert_eq!(speeds.description.as_deref(), Some("Line speeds"));
    assert_eq!(
        speeds.comments,
        [
            ("[0,1]".to_string(), "Infeed".to_string()),
            ("[1,2]".to_string(), "Outfeed".to_string())
        ]
    );
    assert_eq!(speeds.initial_value, None);
    assert_eq!(speeds.usage, TagUsage::Unspecified);

    assert_eq!(tags[1].kind, TagKind::Alias);
    assert_eq!(tags[1].alias_for.as_deref(), Some("Local:1:I.Data.0"));
    assert_eq!(tags[2].kind, TagKind::Produced);
    assert_eq!(
        tags[2]
            .config
            .get("ProduceInfo.ProduceCount")
            .map(String::as_str),
        Some("2")
    );
    assert_eq!(tags[3].kind, TagKind::Consumed);
    assert_eq!(
        tags[3]
            .config
            .get("ConsumeInfo.Producer")
            .map(String::as_str),
        Some("PLC2")
    );

    assert_eq!(tags[4].initial_value.as_deref(), Some("42"));
    assert_eq!(tags[5].initial_value.as_deref(), Some("'abc'"));
    assert!(tags[5].constant, "Constant=\"1\" is accepted");
    assert_eq!(tags[6].initial_value.as_deref(), Some("05 00 07 00"));

    assert_eq!(project.source.omitted.tag_values, 2, "Speeds and Forced");
    assert_eq!(codes(&project), ["forces-present"]);
    assert!(project.diagnostics[0]
        .message
        .starts_with("1 tag(s) carry force data"));

    // Retargeting an alias is a change; a description is not.
    let canonical = project.canonical_text();
    assert!(
        canonical.contains("alias-for=Local:1:I.Data.0"),
        "{canonical}"
    );
    assert!(!canonical.contains("Line speeds"));
}

#[test]
fn data_types_keep_members_in_order() {
    let project = read(&controller(
        r#"<DataTypes>
        <DataType Name="Motor" Family="NoFamily" Class="User">
          <Description><![CDATA[One motor]]></Description>
          <Members>
            <Member Name="ZZZZZZZZZZMotor0" DataType="SINT" Dimension="0" Radix="Decimal" Hidden="true" ExternalAccess="Read/Write"/>
            <Member Name="Run" DataType="BIT" Dimension="0" Radix="Decimal" Hidden="false" Target="ZZZZZZZZZZMotor0" BitNumber="0" ExternalAccess="Read/Write"><Description><![CDATA[Running]]></Description></Member>
            <Member Name="Speeds" DataType="REAL" Dimension="4" Radix="Float" Hidden="false" ExternalAccess="Read/Write"/>
          </Members>
        </DataType>
        <DataType Name="Str20" Family="StringFamily" Class="User"><Members><Member Name="LEN" DataType="DINT" Dimension="0"/><Member Name="DATA" DataType="SINT" Dimension="20"/></Members></DataType>
        </DataTypes>"#,
    ));
    let types = &project.controller.data_types;
    assert_eq!(types[0].kind, DataTypeKind::Struct);
    assert_eq!(types[0].description.as_deref(), Some("One motor"));
    let names: Vec<&str> = types[0].members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["ZZZZZZZZZZMotor0", "Run", "Speeds"]);
    let run = &types[0].members[1];
    assert_eq!(run.usage, TagUsage::Member);
    assert_eq!(run.description.as_deref(), Some("Running"));
    assert_eq!(
        run.config.get("Target").map(String::as_str),
        Some("ZZZZZZZZZZMotor0")
    );
    assert_eq!(run.config.get("BitNumber").map(String::as_str), Some("0"));
    assert_eq!(run.dimensions, None);
    assert_eq!(types[0].members[2].dimensions.as_deref(), Some("4"));
    assert_eq!(types[1].kind, DataTypeKind::String);
}

#[test]
fn add_on_local_tags_and_several_routines_are_read() {
    let project = read(&controller(
        r#"<AddOnInstructionDefinitions><AddOnInstructionDefinition Name="Blink" Revision="2.1" RevisionExtension="b" Vendor="ACME" ExecutePrescan="true" EditedDate="2026-01-01T00:00:00.000Z" EditedBy="someone" SoftwareRevision="v36.00">
        <Parameters>
          <Parameter Name="EnableIn" TagType="Base" DataType="BOOL" Usage="Input" Required="false" Visible="false"/>
          <Parameter Name="Period" TagType="Base" DataType="DINT" Usage="Input" Required="true" Visible="true"><DefaultData Format="L5K"><![CDATA[500]]></DefaultData></Parameter>
          <Parameter Name="Data" TagType="Base" DataType="DINT" Dimensions="8" Usage="InOut" Required="true" Visible="true"/>
          <Parameter Name="Out" TagType="Base" DataType="BOOL" Usage="Output" Required="true" Visible="true"/>
        </Parameters>
        <LocalTags><LocalTag Name="T" DataType="TIMER"><DefaultData Format="Decorated"><Structure DataType="TIMER"><DataValueMember Name="PRE" DataType="DINT" Value="500"/><DataValueMember Name="ACC" DataType="DINT" Value="0"/></Structure></DefaultData></LocalTag></LocalTags>
        <Routines>
          <Routine Name="Logic" Type="RLL"><RLLContent><Rung Number="0" Type="N"><Text><![CDATA[XIO(T.DN)TON(T,?,?);]]></Text></Rung></RLLContent></Routine>
          <Routine Name="Prescan" Type="ST"><STContent><Line Number="0"><![CDATA[Out := 0;]]></Line></STContent></Routine>
        </Routines>
        </AddOnInstructionDefinition></AddOnInstructionDefinitions>
        <Programs><Program Name="P"><Routines><Routine Name="R" Type="RLL"><RLLContent>
        <Rung Number="0" Type="N"><Text><![CDATA[Blink(B1,250,Buffer,Lamp);]]></Text></Rung>
        </RLLContent></Routine></Routines></Program></Programs>"#,
    ));
    let add_on = &project.controller.add_ons[0];
    assert_eq!(add_on.revision.as_deref(), Some("2.1"));
    assert_eq!(add_on.vendor.as_deref(), Some("ACME"));
    assert_eq!(
        add_on.config.get("ExecutePrescan").map(String::as_str),
        Some("true")
    );
    assert!(!add_on.config.contains_key("EditedBy") && !add_on.config.contains_key("EditedDate"));
    assert_eq!(add_on.parameters[1].initial_value.as_deref(), Some("500"));
    assert_eq!(add_on.parameters[2].dimensions.as_deref(), Some("8"));
    assert_eq!(add_on.local_tags[0].usage, TagUsage::Local);
    assert_eq!(
        add_on.local_tags[0].initial_value.as_deref(),
        Some("{PRE=500,ACC=0}")
    );
    assert_eq!(add_on.routines.len(), 2);
    assert_eq!(add_on.routines[1].lines(), ["Out := 0;"]);
    assert_eq!(
        project.source.omitted.tag_values, 0,
        "defaults are not runtime values"
    );

    use rung_model::Access;
    let call = routine(&project, "P/R").rungs()[0]
        .logic()
        .unwrap()
        .instructions()[0]
        .clone();
    let access: Vec<Access> = call.operands.iter().map(|o| o.access).collect();
    assert_eq!(
        access,
        [
            Access::ReadWrite,
            Access::Read,
            Access::ReadWrite,
            Access::Write
        ]
    );
    assert!(project.diagnostics.is_empty());
}

#[test]
fn programs_tasks_and_modules_keep_structure_and_order() {
    let project = read(&controller(
        r#"<Modules>
          <Module Name="Local" CatalogNumber="1756-L83E" Vendor="1" ProductType="14" ProductCode="166" Major="33" Minor="11" ParentModule="Local" ParentModPortId="1" Inhibited="false" MajorFault="true"><EKey State="ExactMatch"/></Module>
          <Module Name="Rack1_In" CatalogNumber="1756-IB16" Major="3" Minor="1" ParentModule="Local" ParentModPortId="1" Inhibited="true">
            <Description><![CDATA[Slot 1 inputs]]></Description>
            <Communications><ConfigTag ConfigSize="12"><Data Format="L5K"><![CDATA[[0]]]></Data></ConfigTag>
            <Connections><Connection Name="Input" RPI="20000"><InputTag><Data Format="L5K"><![CDATA[[0]]]></Data></InputTag></Connection></Connections></Communications>
          </Module>
          <Module Use="Reference" Name="Elsewhere"/>
        </Modules>
        <Programs>
          <Program Name="Zone" Type="Normal" UseAsFolder="true"><ChildPrograms><ChildProgram Name="Pump_B"/><ChildProgram Name="Pump_A"/></ChildPrograms></Program>
          <Program Name="Pump_B" Disabled="true" MainRoutineName="Main" FaultRoutineName="Fault">
            <Description><![CDATA[Second pump]]></Description>
            <Tags><Tag Name="In1" TagType="Base" DataType="BOOL" Usage="Input"/><Tag Name="Shared" TagType="Base" DataType="DINT" Usage="Public"/><Tag Name="Mine" TagType="Base" DataType="DINT" Usage="Local"/></Tags>
          </Program>
          <Program Name="Pump_A"/>
          <Program Name="Phase1" Type="EquipmentPhase"/>
          <Program Name="Seq1" Type="Sequence"/>
        </Programs>
        <Tasks>
          <Task Name="Fast" Type="PERIODIC" Rate="10" Priority="5" Watchdog="100" DisableUpdateOutputs="true" InhibitTask="true">
            <Description><![CDATA[Motion]]></Description>
            <ScheduledPrograms><ScheduledProgram Name="Pump_B"/><ScheduledProgram Name="Pump_A"/></ScheduledPrograms>
          </Task>
        </Tasks>"#,
    ));
    let controller = &project.controller;
    let modules = &controller.modules;
    assert_eq!(modules.len(), 3);
    assert_eq!(
        modules[0].config.get("EKey.State").map(String::as_str),
        Some("ExactMatch")
    );
    assert_eq!(modules[1].catalog_number.as_deref(), Some("1756-IB16"));
    assert_eq!(modules[1].revision.as_deref(), Some("3.1"));
    assert_eq!(modules[1].parent.as_deref(), Some("Local"));
    assert!(modules[1].inhibited);
    assert_eq!(modules[1].description.as_deref(), Some("Slot 1 inputs"));
    assert_eq!(
        project.source.omitted.tag_values, 2,
        "module configuration and input data are passed over"
    );

    let names: Vec<&str> = controller
        .programs
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["Zone", "Pump_B", "Pump_A", "Phase1", "Seq1"]);
    assert_eq!(controller.programs[0].children, ["Pump_B", "Pump_A"]);
    assert_eq!(controller.programs[0].folder, None);
    let pump_b = &controller.programs[1];
    assert_eq!(pump_b.folder.as_deref(), Some("Zone"));
    assert!(pump_b.disabled);
    assert_eq!(pump_b.fault_routine.as_deref(), Some("Fault"));
    assert_eq!(pump_b.description.as_deref(), Some("Second pump"));
    let usages: Vec<&TagUsage> = pump_b.tags.iter().map(|t| &t.usage).collect();
    assert_eq!(
        usages,
        [
            &TagUsage::Input,
            &TagUsage::Other("Public".into()),
            &TagUsage::Local
        ]
    );
    assert_eq!(controller.programs[3].kind, ProgramKind::EquipmentPhase);
    assert_eq!(controller.programs[4].kind, ProgramKind::Sequence);

    let task = &controller.tasks[0];
    assert_eq!(
        task.programs,
        ["Pump_B", "Pump_A"],
        "scheduled order is execution order"
    );
    assert!(task.inhibited);
    assert_eq!(task.description.as_deref(), Some("Motion"));
    assert_eq!(
        task.config.get("DisableUpdateOutputs").map(String::as_str),
        Some("true")
    );
}

#[test]
fn the_schedule_order_is_logic() {
    let a = controller(
        r#"<Tasks><Task Name="T" Type="CONTINUOUS"><ScheduledPrograms><ScheduledProgram Name="A"/><ScheduledProgram Name="B"/></ScheduledPrograms></Task></Tasks>"#,
    );
    let b = a.replace(
        r#"<ScheduledProgram Name="A"/><ScheduledProgram Name="B"/>"#,
        r#"<ScheduledProgram Name="B"/><ScheduledProgram Name="A"/>"#,
    );
    assert_ne!(read(&a).fingerprint(), read(&b).fingerprint());
}

// ----- partial exports -------------------------------------------------------------

#[test]
fn a_rung_export_is_read_and_marked_partial() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<RSLogix5000Content SchemaRevision="1.0" SoftwareRevision="33.01" TargetType="Rung" TargetCount="1" ContainsContext="true" ExportDate="Wed Aug 03 08:21:57 2022" ExportOptions="References NoRawData L5KData DecoratedData Context RoutineLabels AliasExtras IOTags NoStringData ForceProtectedEncoding AllProjDocTrans">
<Controller Use="Context" Name="Skid">
<DataTypes Use="Context"><DataType Name="U" Family="NoFamily" Class="User"><Members><Member Name="A" DataType="DINT" Dimension="0"/></Members></DataType></DataTypes>
<Modules Use="Context"><Module Use="Reference" Name="FlexIO"/></Modules>
<Tags Use="Context"><Tag Name="Sw" TagType="Base" DataType="BOOL"><Data Format="L5K"><![CDATA[1]]></Data></Tag></Tags>
<Programs Use="Context"><Program Use="Context" Name="Digital_Inputs"><Routines Use="Context"><Routine Use="Context" Name="Main" Type="RLL">
<RLLContent Use="Context"><Rung Use="Target" Number="1" Type="N"><Comment><![CDATA[Input 1]]></Comment><Text><![CDATA[XIC(FlexIO:3:I.Pt01.Data)OTE(Sw);]]></Text></Rung></RLLContent>
</Routine></Routines></Program></Programs>
</Controller>
</RSLogix5000Content>"#;
    let project = read(xml);
    assert_eq!(project.source.export, ExportKind::Partial("Rung".into()));
    assert_eq!(
        project
            .source
            .properties
            .get("TargetCount")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(project.controller.name, "Skid");
    let rungs = routine(&project, "Main").rungs();
    assert_eq!(rungs.len(), 1);
    assert_eq!(
        rungs[0].number, 1,
        "the rung keeps the number it has in its routine"
    );
    assert_eq!(
        rungs[0].canonical_line(),
        "XIC(FlexIO:3:I.Pt01.Data) OTE(Sw)"
    );
    assert_eq!(project.controller.data_types.len(), 1);
    assert_eq!(project.controller.modules[0].name, "FlexIO");
    assert_eq!(codes(&project), ["partial-export"]);
    assert_eq!(project.diagnostics[0].severity, Severity::Info);
    assert!(project.diagnostics[0]
        .message
        .contains("partial export (Rung)"));
}

#[test]
fn an_add_on_instruction_export_is_partial_too() {
    let xml = wrap(
        "SoftwareRevision=\"35.00\" TargetName=\"Blink\" TargetType=\"AddOnInstructionDefinition\" ContainsContext=\"true\"",
        r#"<AddOnInstructionDefinitions Use="Context"><AddOnInstructionDefinition Use="Target" Name="Blink" Revision="1.0">
        <Routines><Routine Name="Logic" Type="RLL"><RLLContent><Rung Number="0" Type="N"><Text><![CDATA[NOP();]]></Text></Rung></RLLContent></Routine></Routines>
        </AddOnInstructionDefinition></AddOnInstructionDefinitions>"#,
    );
    let project = read(&xml);
    assert_eq!(
        project.source.export,
        ExportKind::Partial("AddOnInstructionDefinition".into())
    );
    assert_eq!(project.controller.add_ons[0].routines[0].rungs().len(), 1);
    assert!(project.diagnostics[0]
        .message
        .contains("AddOnInstructionDefinition Blink"));
    // A whole controller is not partial, with or without the attributes.
    assert_eq!(read(&controller("")).source.export, ExportKind::Full);
    assert_eq!(read(&wrap("", "")).source.export, ExportKind::Full);
    assert_eq!(
        read(&wrap(
            "TargetType=\"Controller\" ContainsContext=\"true\"",
            ""
        ))
        .source
        .export,
        ExportKind::Partial("Controller".into())
    );
}

// ----- versions and unknown content -------------------------------------------------

#[test]
fn a_version_newer_than_the_reader_knows_is_flagged() {
    let newer = controller("").replace("SoftwareRevision=\"36.00\"", "SoftwareRevision=\"41.00\"");
    let project = read(&newer);
    assert_eq!(codes(&project), ["untested-version"]);
    assert_eq!(project.diagnostics[0].severity, Severity::Warning);
    assert!(read(&controller("")).diagnostics.is_empty());
}

#[test]
fn unknown_elements_and_attributes_are_ignored_not_rejected() {
    let project = read(&controller(
        r#"<FutureThing Setting="1"><Deeper/></FutureThing>
        <Programs FutureAttr="x"><Program Name="P" Shiny="yes"><NewChild/><Routines><Mystery/>
        <Routine Name="R" Type="RLL" TrackingGroups="a"><RLLContent><Rung Number="0" Type="N" Glow="1"><Text><![CDATA[NOP();]]></Text><Extra/></Rung></RLLContent></Routine>
        </Routines></Program></Programs>
        <TimeSynchronize Priority1="128"/><OpcUaInfo EnabledPorts=""/>"#,
    ));
    assert_eq!(rung_lines(&project, "R"), ["NOP()"]);
    assert!(project.diagnostics.is_empty());
    let canonical = project.canonical_text();
    assert!(!canonical.contains("Shiny") && !canonical.contains("FutureThing"));
}

#[test]
fn xml_comments_and_entities_do_not_disturb_reading() {
    let project = read(&program(
        r#"<!-- a comment --><Routine Name="A&amp;B" Type="RLL"><!-- another --><RLLContent><Rung Number="0" Type="N"><Text>XIC(a)OTE(b);</Text></Rung>
        <Rung Number="1" Type="N"><Text> CMP(a &lt; b)OTE(c); </Text></Rung></RLLContent></Routine>"#,
    ));
    assert_eq!(project.controller.programs[0].routines[0].name, "A&B");
    let lines: Vec<String> = project.controller.programs[0].routines[0]
        .rungs()
        .iter()
        .map(|r| r.canonical_line())
        .collect();
    assert_eq!(lines, ["XIC(a) OTE(b)", "CMP(`a < b`) OTE(c)"]);
}

// ----- what the file says about itself -----------------------------------------

fn dates(project: &rung_model::Project) -> Vec<(DateKind, &str, &str, Option<String>)> {
    project
        .source
        .dates
        .iter()
        .map(|d| {
            (
                d.kind,
                d.name.as_str(),
                d.written.as_str(),
                d.time.map(|t| t.to_string()),
            )
        })
        .collect()
}

#[test]
fn the_dates_of_a_whole_controller_are_kept_as_written_and_have_no_zone() {
    let xml = r#"<RSLogix5000Content SchemaRevision="1.0" SoftwareRevision="36.03" TargetName="C" TargetType="Controller" ContainsContext="false" ExportDate="Tue Nov 17 16:52:52 2026">
<Controller Use="Target" Name="C" ProcessorType="1769-L24ER-QB1B" MajorRev="36" MinorRev="12" ProjectCreationDate="Tue Sep 29 12:10:44 2026" LastModifiedDate="Tue Nov 17 16:52:35 2026"/>
</RSLogix5000Content>"#;
    let project = read(xml);
    assert_eq!(
        dates(&project),
        [
            (
                DateKind::Created,
                "Controller ProjectCreationDate",
                "Tue Sep 29 12:10:44 2026",
                Some("2026-09-29T12:10:44".into())
            ),
            (
                DateKind::Modified,
                "Controller LastModifiedDate",
                "Tue Nov 17 16:52:35 2026",
                Some("2026-11-17T16:52:35".into())
            ),
            (
                DateKind::Exported,
                "RSLogix5000Content ExportDate",
                "Tue Nov 17 16:52:52 2026",
                Some("2026-11-17T16:52:52".into())
            ),
        ]
    );
    assert!(project
        .source
        .dates
        .iter()
        .all(|d| d.time.unwrap().offset_minutes.is_none()));
    assert_eq!(project.source.software_version.as_deref(), Some("36.03"));
    assert_eq!(
        project.controller.processor.as_deref(),
        Some("1769-L24ER-QB1B")
    );
    assert_eq!(project.controller.revision.as_deref(), Some("36.12"));
    // The properties keep their copies.
    assert_eq!(
        project
            .source
            .properties
            .get("ExportDate")
            .map(String::as_str),
        Some("Tue Nov 17 16:52:52 2026")
    );
}

#[test]
fn the_dates_are_not_part_of_any_fingerprint() {
    let with = r#"<RSLogix5000Content SchemaRevision="1.0" SoftwareRevision="36.00" TargetType="Controller" ExportDate="Tue Nov 17 16:52:52 2026">
<Controller Use="Target" Name="C" ProjectCreationDate="Tue Sep 29 12:10:44 2026" LastModifiedDate="Tue Nov 17 16:52:35 2026"/>
</RSLogix5000Content>"#;
    let without = r#"<RSLogix5000Content SchemaRevision="1.0" SoftwareRevision="36.00" TargetType="Controller">
<Controller Use="Target" Name="C"/>
</RSLogix5000Content>"#;
    assert_eq!(read(with).fingerprint(), read(without).fingerprint());
    assert!(read(without).source.dates.is_empty());
}

#[test]
fn a_partial_export_has_the_export_date_alone() {
    let xml = r#"<RSLogix5000Content SchemaRevision="1.0" SoftwareRevision="33.01" TargetType="Rung" TargetCount="1" ContainsContext="true" ExportDate="Wed Aug 03 08:21:57 2022">
<Controller Use="Context" Name="Skid"/>
</RSLogix5000Content>"#;
    assert_eq!(
        dates(&read(xml)),
        [(
            DateKind::Exported,
            "RSLogix5000Content ExportDate",
            "Wed Aug 03 08:21:57 2022",
            Some("2022-08-03T08:21:57".into())
        )]
    );
}

#[test]
fn a_date_that_cannot_be_read_is_kept_as_written_without_a_time() {
    let xml = r#"<RSLogix5000Content SchemaRevision="1.0" SoftwareRevision="33.01" TargetType="Controller" ExportDate="the day before yesterday">
<Controller Use="Target" Name="C" ProjectCreationDate="" LastModifiedDate="Xyz Foo 99 99:99:99 99999999999999999999"/>
</RSLogix5000Content>"#;
    assert_eq!(
        dates(&read(xml)),
        [
            (
                DateKind::Modified,
                "Controller LastModifiedDate",
                "Xyz Foo 99 99:99:99 99999999999999999999",
                None
            ),
            (
                DateKind::Exported,
                "RSLogix5000Content ExportDate",
                "the day before yesterday",
                None
            ),
        ]
    );
}

#[test]
fn what_a_connection_measured_and_names_not_known_stay_out_of_the_fingerprint() {
    let consumed = |extra: &str| {
        read(&controller(&format!(
            r#"<Tags><Tag Name="Remote" TagType="Consumed" DataType="DINT"><ConsumeInfo Producer="PLC2" RemoteTag="Shared" RPI="20" ReactionTimeLimit="80.1" {extra}/></Tag></Tags>"#
        )))
    };
    let quiet = consumed(r#"MaxObservedNetworkDelay="12.5""#);
    let busy = consumed(r#"MaxObservedNetworkDelay="31.0" SomethingNew="7""#);
    assert_eq!(quiet.fingerprint(), busy.fingerprint());
    let config = &quiet.controller.tags[0].config;
    assert_eq!(
        config.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "ConsumeInfo.Producer",
            "ConsumeInfo.RPI",
            "ConsumeInfo.ReactionTimeLimit",
            "ConsumeInfo.RemoteTag"
        ]
    );
    // A setting still tells two projects apart.
    let slower = read(&controller(
        r#"<Tags><Tag Name="Remote" TagType="Consumed" DataType="DINT"><ConsumeInfo Producer="PLC2" RemoteTag="Shared" RPI="40" ReactionTimeLimit="80.1"/></Tag></Tags>"#,
    ));
    assert_ne!(quiet.fingerprint(), slower.fingerprint());
}
