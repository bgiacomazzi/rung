//! The hand-written sample, read end to end.

mod support;

use rung_model::{
    Access, ExportKind, Language, Node, OperandKind, Role, RoutineBody, SourceFormat, Symbol,
    TagUsage, TaskKind,
};
use support::*;

const SAMPLE: &str = "handwritten/rockwell_minimal.L5X";

#[test]
fn structure_matches_what_the_editor_would_show() {
    let project = read(&fixture_text(SAMPLE));
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);

    assert_eq!(project.source.format, SourceFormat::RockwellL5x);
    assert_eq!(project.source.software_version.as_deref(), Some("33.00"));
    assert_eq!(project.source.schema_version.as_deref(), Some("1.0"));
    assert_eq!(project.source.export, ExportKind::Full);

    let controller = &project.controller;
    assert_eq!(controller.name, "Motor_Demo");
    assert_eq!(
        controller.description.as_deref(),
        Some("Motor start/stop demo for parser tests")
    );
    assert_eq!(controller.processor.as_deref(), Some("1756-L83E"));
    assert_eq!(controller.revision.as_deref(), Some("33.11"));
    assert_eq!(
        controller
            .config
            .get("Security.ChangesToDetect")
            .map(String::as_str),
        Some("16#ffff_ffff_ffff_ffff")
    );

    // Four routines and nine rungs: the Add-On Instruction's Logic (2),
    // MainRoutine (2), Motor_Control (5) and the structured text routine.
    assert_eq!(project.routines().len(), 4);
    assert_eq!(project.rung_count(), 9);

    let program = &controller.programs[0];
    assert_eq!(program.name, "MainProgram");
    assert_eq!(program.main_routine.as_deref(), Some("MainRoutine"));
    let names: Vec<&str> = program.routines.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        ["MainRoutine", "Motor_Control", "Motor_Stats"],
        "file order is kept"
    );
    assert_eq!(program.tags.len(), 1);

    assert_eq!(controller.tasks.len(), 1);
    let task = &controller.tasks[0];
    assert_eq!(task.kind, TaskKind::Continuous);
    assert_eq!(task.priority.as_deref(), Some("10"));
    assert_eq!(task.watchdog.as_deref(), Some("500"));
    assert_eq!(task.programs, ["MainProgram"]);

    assert_eq!(controller.modules.len(), 1);
    assert_eq!(
        controller.modules[0].catalog_number.as_deref(),
        Some("1756-L83E")
    );
    assert_eq!(controller.modules[0].revision.as_deref(), Some("33.11"));
}

#[test]
fn rungs_have_the_expected_canonical_text() {
    let project = read(&fixture_text(SAMPLE));
    assert_eq!(
        rung_lines(&project, "MainRoutine"),
        ["JSR(Motor_Control,0)", "JSR(Motor_Stats,0)"]
    );
    assert_eq!(
        rung_lines(&project, "Motor_Control"),
        [
            "[XIC(Start_PB),XIC(Motor1_Run_Cmd)] XIC(Stop_PB_OK) [XIC(Guard_Closed),XIC(Guard_Bypass_Key)] XIO(Motor1_Faulted) OTE(Motor1_Run_Cmd)",
            "XIC(Motor1_Run_Cmd) TON(Motor1_StartDelay,?,?)",
            "XIC(Motor1_StartDelay.DN) OTE(Motor1_Run)",
            "FaultLatch(Motor1_Fault,Motor1_OL_Trip,Fault_Reset_PB,Motor1_Faulted)",
            "XIC(Motor1_Run) [MOV(Speed_SP,Speed_Ref),GRT(Speed_SP,Speed_Max) OTE(Speed_High_Alarm)]",
        ]
    );
    assert_eq!(
        rung_lines(&project, "FaultLatch/Logic"),
        [
            "XIC(Trip) OTL(Latched)",
            "XIC(Reset) XIO(Trip) OTU(Latched)"
        ]
    );
}

#[test]
fn the_seal_in_rung_has_two_branches_of_two_legs() {
    let project = read(&fixture_text(SAMPLE));
    let rung = &routine(&project, "Motor_Control").rungs()[0];
    assert_eq!(rung.number, 0);
    assert_eq!(
        rung.comment.as_deref(),
        Some("Start/stop seal-in. The guard must be closed, or the bypass key turned, and no fault latched.")
    );
    assert_eq!(rung.edit_state, None);
    let logic = rung.logic().expect("a ladder rung");
    let branches: Vec<&Node> = logic
        .children()
        .iter()
        .filter(|n| matches!(n, Node::Parallel(_)))
        .collect();
    assert_eq!(branches.len(), 2);
    assert!(branches.iter().all(|b| b.children().len() == 2));
    assert_eq!(logic.children().len(), 5);
}

#[test]
fn instructions_carry_roles_symbols_and_access() {
    let project = read(&fixture_text(SAMPLE));
    let rungs = routine(&project, "Motor_Control").rungs();

    let ton = rungs[1].logic().unwrap().instructions()[1].clone();
    assert_eq!(ton.mnemonic, "TON");
    assert_eq!(ton.role, Role::Action);
    assert_eq!(ton.symbol, Symbol::Box);
    assert_eq!(ton.operands[0].access, Access::ReadWrite);
    assert_eq!(ton.operands[1].kind, OperandKind::Placeholder);

    // The Add-On Instruction call takes its read/write hints from the
    // definition in the same file: Trip and Reset are inputs, Latched an output.
    let call = rungs[3].logic().unwrap().instructions()[0].clone();
    assert_eq!(call.mnemonic, "FaultLatch");
    assert_eq!(call.role, Role::Block);
    let access: Vec<Access> = call.operands.iter().map(|o| o.access).collect();
    assert_eq!(
        access,
        [Access::ReadWrite, Access::Read, Access::Read, Access::Write]
    );

    let last = rungs[4].logic().unwrap().instructions();
    let mov = last.iter().find(|i| i.mnemonic == "MOV").unwrap();
    assert_eq!(mov.operands[1].access, Access::Write);
    let grt = last.iter().find(|i| i.mnemonic == "GRT").unwrap();
    assert_eq!(grt.role, Role::Condition);
    assert_eq!(grt.canonical, None);

    let jsr = routine(&project, "MainRoutine").rungs()[0]
        .logic()
        .unwrap()
        .instructions()[0]
        .clone();
    assert_eq!(jsr.operands[0].kind, OperandKind::Name);
}

#[test]
fn structured_text_keeps_its_lines_and_indentation() {
    let project = read(&fixture_text(SAMPLE));
    let stats = routine(&project, "Motor_Stats");
    assert_eq!(stats.language, Language::StructuredText);
    assert_eq!(stats.source_language.as_deref(), Some("ST"));
    assert_eq!(
        stats.lines(),
        [
            "(* Count motor starts on the rising edge of the run output *)",
            "IF Motor1_Run AND NOT Motor1_Run_Last THEN",
            "    Motor1_Starts := Motor1_Starts + 1;",
            "END_IF;",
            "Motor1_Run_Last := Motor1_Run;",
        ]
    );
    let control = routine(&project, "Motor_Control");
    assert_eq!(
        control.description.as_deref(),
        Some("Motor 1 start/stop with guard interlock")
    );
    assert!(matches!(control.body, RoutineBody::Rungs(_)));
}

#[test]
fn tags_have_declarations_and_descriptions_but_no_runtime_values() {
    let project = read(&fixture_text(SAMPLE));
    let tags = &project.controller.tags;
    assert_eq!(tags.len(), 16);
    assert_eq!(tags[0].name, "Start_PB", "file order is kept");
    assert_eq!(tags[0].data_type, "BOOL");
    assert_eq!(
        tags[0].description.as_deref(),
        Some("Start pushbutton, momentary")
    );
    assert_eq!(tags[0].external_access.as_deref(), Some("Read/Write"));

    let timer = tags.iter().find(|t| t.name == "Motor1_StartDelay").unwrap();
    assert_eq!(timer.data_type, "TIMER");
    assert_eq!(
        timer.initial_value, None,
        "a timer's preset and accumulator are runtime data"
    );
    let counter = tags.iter().find(|t| t.name == "Motor1_Starts").unwrap();
    assert_eq!(counter.initial_value, None);

    // A constant cannot change while the controller runs: its value is program.
    let constant = tags.iter().find(|t| t.name == "Speed_Max").unwrap();
    assert!(constant.constant);
    assert_eq!(constant.initial_value.as_deref(), Some("6.00000000e+001"));

    // 17 tags have data; the constant's is kept.
    assert_eq!(project.source.omitted.tag_values, 16);
    // ExportDate, two controller dates, and the Add-On Instruction's two.
    assert_eq!(project.source.omitted.timestamps, 5);
}

#[test]
fn the_add_on_instruction_definition_is_read_with_its_own_logic() {
    let project = read(&fixture_text(SAMPLE));
    let add_on = &project.controller.add_ons[0];
    assert_eq!(add_on.name, "FaultLatch");
    assert_eq!(add_on.revision.as_deref(), Some("1.0"));
    assert_eq!(add_on.vendor.as_deref(), Some("Rung"));
    assert_eq!(
        add_on.description.as_deref(),
        Some("Latches a fault on Trip, clears on Reset when Trip is gone")
    );
    assert!(!add_on.protected);
    let parameters: Vec<(&str, &TagUsage)> = add_on
        .parameters
        .iter()
        .map(|p| (p.name.as_str(), &p.usage))
        .collect();
    assert_eq!(
        parameters,
        [
            ("EnableIn", &TagUsage::Input),
            ("EnableOut", &TagUsage::Output),
            ("Trip", &TagUsage::Input),
            ("Reset", &TagUsage::Input),
            ("Latched", &TagUsage::Output),
        ]
    );
    // A parameter default is a declared value, not a runtime one.
    assert_eq!(add_on.parameters[2].initial_value.as_deref(), Some("0"));
    assert_eq!(
        add_on.parameters[2]
            .config
            .get("Required")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(add_on.routines.len(), 1);
    assert_eq!(add_on.routines[0].rungs().len(), 2);
}

#[test]
fn volatile_things_are_shown_but_never_fingerprinted() {
    let project = read(&fixture_text(SAMPLE));
    let properties = &project.source.properties;
    assert_eq!(
        properties.get("ExportDate").map(String::as_str),
        Some("Mon Nov 30 15:20:00 2026")
    );
    assert_eq!(
        properties.get("Owner").map(String::as_str),
        Some("Rung Fixture")
    );
    let canonical = project.canonical_text();
    for volatile in ["2026", "Rung Fixture", "FIXTURE", "1287", "ProjectSN"] {
        assert!(
            !canonical.contains(volatile),
            "{volatile} is in the canonical text"
        );
    }
}

/// `TON(Motor1_StartDelay,?,?)`: the preset is in the tag's value. It is
/// what the editor draws in the box, so it is read as part of the tag and
/// shown in place of the `?`. The accumulated value stays left out.
#[test]
fn a_timer_preset_is_read_from_the_tag_and_shown_on_the_rung() {
    let text = fixture_text(SAMPLE);
    let project = read(&text);
    let timer = project
        .controller
        .tags
        .iter()
        .find(|t| t.name == "Motor1_StartDelay")
        .expect("the timer tag");
    assert_eq!(timer.config.get("PRE").map(String::as_str), Some("3000"));
    assert_eq!(timer.initial_value, None);
    let shown = |project: &rung_model::Project| -> Vec<Option<String>> {
        project
            .routines()
            .iter()
            .filter(|r| !r.in_add_on)
            .flat_map(|r| r.routine.rungs().iter())
            .filter_map(|rung| match &rung.content {
                rung_model::RungContent::Ladder(node) => Some(node.instructions()),
                _ => None,
            })
            .flatten()
            .filter(|i| i.mnemonic == "TON")
            .map(|i| i.operands[1].shown.clone())
            .collect()
    };
    assert_eq!(shown(&project), [Some("3000".to_string())]);

    // Another preset is another fingerprint; another accumulated value is not.
    let preset = text.replace(
        r#"Name="PRE" DataType="DINT" Radix="Decimal" Value="3000""#,
        r#"Name="PRE" DataType="DINT" Radix="Decimal" Value="8000""#,
    );
    assert_ne!(preset, text);
    let changed = read(&preset);
    assert_ne!(changed.fingerprint(), project.fingerprint());
    assert_eq!(shown(&changed), [Some("8000".to_string())]);
    let accum = text.replace(
        r#"Name="ACC" DataType="DINT" Radix="Decimal" Value="3000""#,
        r#"Name="ACC" DataType="DINT" Radix="Decimal" Value="17""#,
    );
    assert_ne!(accum, text);
    assert_eq!(read(&accum).fingerprint(), project.fingerprint());
    // The rung itself is the same rung: the hint is not part of its text.
    let line = |project: &rung_model::Project| {
        project.controller.programs[0].routines[0].rungs()[1].canonical_line()
    };
    assert_eq!(line(&changed), line(&project));
}

/// Rung numbers that repeat are shown as written and reported.
#[test]
fn repeated_rung_numbers_are_reported() {
    let text = fixture_text(SAMPLE);
    assert!(!read(&text)
        .diagnostics
        .iter()
        .any(|d| d.code == "rung-numbers"));
    let broken = text.replacen(r#"<Rung Number="2""#, r#"<Rung Number="1""#, 1);
    assert_ne!(broken, text);
    let project = read(&broken);
    let found: Vec<&str> = project
        .diagnostics
        .iter()
        .filter(|d| d.code == "rung-numbers")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("rung number 1 after rung number 1"),
        "{}",
        found[0]
    );
}

/// A second copy "saved later from the running controller": other values,
/// other dates, another user. The logic is the same, so is the fingerprint.
#[test]
fn runtime_values_and_timestamps_do_not_change_the_fingerprint() {
    let original = fixture_text(SAMPLE);
    let later = original
        .replace("Mon Nov 30 15:20:00 2026", "Tue Dec 01 07:02:11 2026")
        .replace("Mon Nov 30 15:19:40 2026", "Tue Dec 01 07:01:00 2026")
        .replace("Owner=\"Rung Fixture\"", "Owner=\"Night Shift, Plant 2\"")
        .replace("2026-11-30T19:12:30.000Z", "2026-12-01T03:00:00.000Z")
        .replace("[-1610612736,3000,3000]", "[0,3000,0]")
        .replace(
            "Name=\"ACC\" DataType=\"DINT\" Radix=\"Decimal\" Value=\"3000\"",
            "Name=\"ACC\" DataType=\"DINT\" Radix=\"Decimal\" Value=\"0\"",
        )
        .replace("1287", "1302")
        .replace("ProjectSN=\"16#0000_0000\"", "ProjectSN=\"16#00c0_ffee\"")
        .replace("TestEdits=\"false\"", "TestEdits=\"false\" ")
        .replace(
            "<![CDATA[Start/stop seal-in.",
            "<![CDATA[Reworded comment. Start/stop seal-in.",
        );
    assert_ne!(original, later);
    let a = read(&original);
    let b = read(&later);
    assert_eq!(a.fingerprint(), b.fingerprint());
    assert_eq!(a.canonical_text(), b.canonical_text());
    assert_ne!(a.source.properties, b.source.properties);
}

#[test]
fn a_changed_constant_or_rung_does_change_the_fingerprint() {
    let original = fixture_text(SAMPLE);
    let base = read(&original).fingerprint();

    let constant = original.replace("6.00000000e+001", "9.00000000e+001");
    assert_ne!(
        read(&constant).fingerprint(),
        base,
        "Speed_Max is constant: its value is logic"
    );

    let rung = original.replace(
        "XIO(Motor1_Faulted)OTE(Motor1_Run_Cmd)",
        "OTE(Motor1_Run_Cmd)",
    );
    assert_ne!(read(&rung).fingerprint(), base);

    let schedule = original.replace("Watchdog=\"500\"", "Watchdog=\"5000\"");
    assert_ne!(read(&schedule).fingerprint(), base);

    let mask = original.replace("16#ffff_ffff_ffff_ffff", "16#0000_0000_0000_0000");
    assert_ne!(
        read(&mask).fingerprint(),
        base,
        "narrowing change detection is itself a finding"
    );
}

#[test]
fn a_byte_order_mark_makes_no_difference() {
    let plain = fixture(SAMPLE);
    let mut marked = vec![0xef, 0xbb, 0xbf];
    marked.extend_from_slice(&plain);
    let a = try_read(&plain).unwrap();
    let b = try_read(&marked).unwrap();
    assert_eq!(a, b);

    // UTF-16 with a mark, as some editors save XML.
    let text = fixture_text(SAMPLE).replace("encoding=\"UTF-8\"", "encoding=\"UTF-16\"");
    let mut wide = vec![0xff, 0xfe];
    wide.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    let c = try_read(&wide).unwrap();
    assert_eq!(a.fingerprint(), c.fingerprint());
}

#[test]
fn windows_line_ends_make_no_difference() {
    let unix = fixture_text(SAMPLE);
    let windows = unix.replace('\n', "\r\n");
    assert_eq!(read(&unix), read(&windows));
}
