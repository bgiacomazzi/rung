//! A name typed by a person: every tag it can mean, the qualified form,
//! global variable lists, blocks named by themselves, values bound at a
//! call, and Siemens statement list. Projects are built in code; the same
//! questions are asked of hand-made files in `crates/rung-cli/tests/xref_cases.rs`.

mod common;

use common::*;
use rung_model::*;
use rung_xref::*;

fn uses(found: &Match<'_>) -> Vec<(String, Access, String)> {
    found
        .references
        .iter()
        .map(|r| (r.location.to_string(), r.access, r.operand.clone()))
        .collect()
}

fn scope(entry: &TagEntry) -> String {
    match &entry.declaration {
        Some(declaration) => declaration.scope.to_string(),
        None => "not declared".to_string(),
    }
}

fn bindings(entry: &TagEntry) -> Vec<(String, BindingDirection, String)> {
    entry
        .bindings
        .iter()
        .map(|b| (b.location.to_string(), b.direction, b.text()))
        .collect()
}

// ----- Rockwell: program scope and controller scope ---------------------------

#[test]
fn a_bare_name_gives_every_scope_that_declares_it() {
    let index = build(&logix_project());
    let asked = index.ask("Local_Flag");
    assert_eq!(asked.scopes, 2);
    let scopes: Vec<String> = asked.matches.iter().map(|m| scope(m.entry)).collect();
    assert_eq!(scopes, vec!["MainProgram", "Second"]);
    // Each scope's tag has its own uses; none is left out.
    assert_eq!(asked.matches[0].references.len(), 4);
    assert_eq!(
        uses(&asked.matches[1]),
        vec![(
            "Second / Main / rung 0".to_string(),
            Access::Read,
            "Local_Flag".to_string()
        )]
    );
    assert!(asked.more_scopes.is_empty() && asked.scopes_omitted == 0);
    // The writers and conditions are each tag's own too.
    assert_eq!(asked.matches[0].writers.len(), 2);
    assert!(asked.matches[1].writers.is_empty());
}

#[test]
fn the_qualified_form_finds_the_tag_of_that_scope_with_its_uses() {
    let index = build(&logix_project());
    for form in [
        "Second.Local_Flag",
        "\\Second.Local_Flag",
        "second.local_flag",
    ] {
        let asked = index.ask(form);
        assert_eq!(asked.scopes, 1, "{form}");
        let found = &asked.matches[0];
        assert_eq!(scope(found.entry), "Second", "{form}");
        // The whole tag was asked for: nothing is narrowed away.
        assert_eq!(found.member, "", "{form}");
        assert_eq!(found.references.len(), 1, "{form}");
    }
    let main = index.ask("MainProgram.Local_Flag");
    assert_eq!(main.matches[0].references.len(), 4);
    assert_eq!(main.matches[0].writers.len(), 2);

    // A controller tag of the same name as a program tag comes first, and
    // the program's own is still reached by its qualified name.
    let mut project = logix_project();
    project.controller.tags.push(tag("Local_Flag", "BOOL"));
    let index = build(&project);
    let asked = index.ask("Local_Flag");
    let scopes: Vec<String> = asked.matches.iter().map(|m| scope(m.entry)).collect();
    assert_eq!(scopes, vec!["project", "MainProgram", "Second"]);
    assert_eq!(
        scope(index.ask("Second.Local_Flag").matches[0].entry),
        "Second"
    );
    // Asked from inside a program, the name means that program's tag.
    let inside = index.ask_in("Second", "Local_Flag");
    assert_eq!(inside.scopes, 1);
    assert_eq!(scope(inside.matches[0].entry), "Second");
}

#[test]
fn a_member_narrows_the_uses_through_any_way_of_naming_the_tag() {
    let mut project = Project::new(SourceFormat::PlcopenXml, Convention::Iec, "test");
    let mut main = Program::new("MAIN");
    main.tags = vec![Tag::new("fbTimer", "TON"), Tag::new("bDone", "BOOL")];
    main.routines = vec![Routine::structured_text(
        "MAIN",
        "fbTimer(IN := TRUE, PT := T#5S);\nbDone := fbTimer.Q;\nfbTimer.PT := T#1S;",
    )];
    project.controller.programs = vec![main];
    let index = build(&project);

    let whole = index.ask("MAIN.fbTimer");
    assert_eq!(whole.matches[0].member, "");
    assert_eq!(whole.matches[0].references.len(), 3);
    for form in ["fbTimer.Q", "MAIN.fbTimer.Q", "main.FBTIMER.q"] {
        let asked = index.ask(form);
        let found = &asked.matches[0];
        assert_eq!(found.entry.name, "fbTimer", "{form}");
        assert_eq!(
            uses(found),
            vec![(
                "MAIN / MAIN / line 2".to_string(),
                Access::Read,
                "fbTimer.Q".to_string()
            )],
            "{form}"
        );
    }
    // What each use says after the tag's own name is kept with it.
    let members: Vec<&str> = whole.matches[0]
        .references
        .iter()
        .map(|r| r.member.as_str())
        .collect();
    assert_eq!(members, vec!["", ".Q", ".PT"]);
    assert!(index.ask("MAIN.fbTimer.ET").matches[0]
        .references
        .is_empty());
}

// ----- IEC: global variable lists ---------------------------------------------

/// A CODESYS or TwinCAT project: an open list, a `qualified_only` list, a
/// program that uses both, and a block with a local of the same name as a
/// global.
fn lists_project(list_kind: ProgramKind) -> Project {
    let mut project = Project::new(SourceFormat::PlcopenXml, Convention::Iec, "test");
    let mut plant = Program::new("GVL_Plant");
    plant.kind = list_kind.clone();
    plant.tags = vec![tag("bEstopOk", "BOOL"), tag("bAirOk", "BOOL")];
    let mut limits = Program::new("GVL_Limits");
    limits.kind = list_kind;
    limits.qualified_only = true;
    limits.tags = vec![tag("rMax", "REAL")];

    let mut main = Program::new("MAIN");
    main.tags = vec![tag("bMotor", "BOOL"), tag("rSpeed", "REAL")];
    main.routines = vec![Routine::structured_text(
        "MAIN",
        "bMotor := bEstopOk AND GVL_Plant.bAirOk;\nrSpeed := rMax;\nrSpeed := GVL_Limits.rMax;",
    )];
    let mut shadow = Program::new("FB_Shadow");
    shadow.kind = ProgramKind::FunctionBlock;
    shadow.tags = vec![tag("bEstopOk", "BOOL")];
    shadow.routines = vec![Routine::structured_text("FB_Shadow", "bEstopOk := TRUE;")];
    project.controller.programs = vec![plant, limits, main, shadow];
    project
}

#[test]
fn a_global_variable_used_without_its_list_is_the_lists_variable() {
    // TwinCAT calls the kind GVL; the PLCopen and CODESYS readers a data block.
    for kind in [ProgramKind::Other("GVL".into()), ProgramKind::DataBlock] {
        let index = build(&lists_project(kind));
        let asked = index.ask("bEstopOk");
        // The list's variable, then the block's own of the same name.
        let scopes: Vec<String> = asked.matches.iter().map(|m| scope(m.entry)).collect();
        assert_eq!(scopes, vec!["GVL_Plant", "FB_Shadow"]);
        assert_eq!(
            uses(&asked.matches[0]),
            vec![(
                "MAIN / MAIN / line 1".to_string(),
                Access::Read,
                "bEstopOk".to_string()
            )]
        );
        // A local of the same name shadows the global: the write in
        // FB_Shadow is the local's, not the list's.
        assert_eq!(
            uses(&asked.matches[1]),
            vec![(
                "FB_Shadow / FB_Shadow / line 1".to_string(),
                Access::Write,
                "bEstopOk".to_string()
            )]
        );
        assert!(asked.matches[0].writers.is_empty());
        // The qualified form is the same variable.
        let qualified = index.ask("GVL_Plant.bEstopOk");
        assert_eq!(qualified.scopes, 1);
        assert_eq!(qualified.matches[0].entry, asked.matches[0].entry);
        assert_eq!(index.ask("bAirOk").matches[0].references.len(), 1);
        // Nothing is left undeclared.
        assert!(index
            .usage()
            .undeclared
            .iter()
            .all(|t| t.name != "bEstopOk"));
    }
}

#[test]
fn a_qualified_only_list_is_not_joined_to_unqualified_uses() {
    for kind in [ProgramKind::Other("GVL".into()), ProgramKind::DataBlock] {
        let index = build(&lists_project(kind));
        let asked = index.ask("rMax");
        // The bare use stays a name nothing declares; the list's variable
        // has only the qualified use. Both are shown.
        let scopes: Vec<String> = asked.matches.iter().map(|m| scope(m.entry)).collect();
        assert_eq!(scopes, vec!["not declared", "GVL_Limits"]);
        assert_eq!(asked.matches[0].references[0].operand, "rMax");
        assert_eq!(
            uses(&asked.matches[1]),
            vec![(
                "MAIN / MAIN / line 3".to_string(),
                Access::Read,
                "GVL_Limits.rMax".to_string()
            )]
        );
        assert!(index.container("GVL_Limits").unwrap().qualified_only);
    }
}

#[test]
fn a_name_two_open_lists_declare_is_not_guessed() {
    let mut project = lists_project(ProgramKind::DataBlock);
    let mut other = Program::new("GVL_Other");
    other.kind = ProgramKind::DataBlock;
    other.tags = vec![tag("bEstopOk", "BOOL")];
    project.controller.programs.push(other);
    let index = build(&project);
    let asked = index.ask("bEstopOk");
    let scopes: Vec<String> = asked.matches.iter().map(|m| scope(m.entry)).collect();
    // The bare use in MAIN could mean either list: it is filed under
    // neither, and every candidate is shown.
    assert_eq!(
        scopes,
        vec!["not declared", "GVL_Plant", "FB_Shadow", "GVL_Other"]
    );
    assert_eq!(asked.matches[0].references.len(), 1);
    assert!(asked.matches[1].references.is_empty());
}

#[test]
fn a_siemens_data_block_member_is_never_reached_by_its_bare_name() {
    let mut project = Project::new(SourceFormat::SiemensSimaticMl, Convention::Siemens, "test");
    let mut db = Program::new("DB_Motor");
    db.kind = ProgramKind::DataBlock;
    db.tags = vec![tag("Run", "Bool")];
    let mut fc = Program::new("FC_A");
    fc.kind = ProgramKind::Function;
    fc.routines = vec![Routine::structured_text(
        "FC_A",
        "\"DB_Motor\".Run := TRUE;\n\"Run\" := FALSE;",
    )];
    project.controller.programs = vec![db, fc];
    let index = build(&project);
    let member = index.ask("DB_Motor.Run");
    assert_eq!(member.matches[0].references.len(), 1);
    // "Run" in quotes is a PLC tag of that name, not the block's member.
    let scopes: Vec<String> = index
        .ask("Run")
        .matches
        .iter()
        .map(|m| scope(m.entry))
        .collect();
    assert_eq!(scopes, vec!["not declared", "DB_Motor"]);
}

// ----- a block or list named by itself ------------------------------------------

#[test]
fn a_block_or_list_named_by_itself_lists_what_it_declares() {
    let index = build(&lists_project(ProgramKind::Other("GVL".into())));
    let asked = index.ask("GVL_Plant");
    assert!(asked.matches.is_empty());
    let list = asked.container.unwrap();
    assert_eq!(
        (list.name.as_str(), list.kind.as_str()),
        ("GVL_Plant", "global variable list")
    );
    assert!(!list.qualified_only);
    let members: Vec<(&str, &str, usize, usize, usize)> = list
        .members
        .iter()
        .map(|m| {
            (
                m.name.as_str(),
                m.data_type.as_str(),
                m.uses,
                m.reads,
                m.writes,
            )
        })
        .collect();
    assert_eq!(
        members,
        vec![("bEstopOk", "BOOL", 1, 1, 0), ("bAirOk", "BOOL", 1, 1, 0)]
    );
    assert_eq!(index.container("main").unwrap().kind, "program");
    assert_eq!(index.container("FB_Shadow").unwrap().kind, "function block");
    assert!(index.container("Nowhere").is_none());
    assert!(index.ask("bMotor").container.is_none());

    let logix = build(&logix_project());
    assert_eq!(
        logix.container("FaultLatch").unwrap().kind,
        "Add-On Instruction"
    );
    assert_eq!(logix.container("MainProgram").unwrap().kind, "program");

    let mut project = Project::new(SourceFormat::SiemensSimaticMl, Convention::Siemens, "test");
    let mut db = Program::new("DB_Motor");
    db.kind = ProgramKind::DataBlock;
    db.tags = (0..MAX_MEMBERS + 5)
        .map(|n| tag(&format!("m{n}"), "Bool"))
        .collect();
    project.controller.programs = vec![db];
    let block = build(&project).container("\"DB_Motor\"").unwrap();
    assert_eq!(block.kind, "data block");
    assert_eq!(
        (block.members.len(), block.members_omitted),
        (MAX_MEMBERS, 5)
    );
    assert_eq!(block.members[0].name, "m0");
}

// ----- values bound at a call ------------------------------------------------------

fn valve() -> Program {
    let mut valve = Program::new("FB_Valve");
    valve.kind = ProgramKind::FunctionBlock;
    valve.tags = vec![
        Tag::new("bEnable", "BOOL").with_usage(TagUsage::Input),
        Tag::new("bOpened", "BOOL").with_usage(TagUsage::Output),
        Tag::new("stState", "ST_State").with_usage(TagUsage::InOut),
        Tag::new("bInner", "BOOL").with_usage(TagUsage::Local),
    ];
    valve.routines = vec![Routine::structured_text("FB_Valve", "bOpened := bEnable;")];
    valve
}

#[test]
fn a_structured_text_call_binds_the_blocks_parameters() {
    let mut project = Project::new(SourceFormat::PlcopenXml, Convention::Iec, "test");
    let mut main = Program::new("MAIN");
    main.tags = vec![
        Tag::new("fbValve", "FB_Valve"),
        Tag::new("bOk", "BOOL"),
        Tag::new("bOpen", "BOOL"),
        Tag::new("stShared", "ST_State"),
        Tag::new("fbTimer", "TON"),
    ];
    main.routines = vec![Routine::structured_text(
        "MAIN",
        "fbValve(bEnable := bOk AND NOT fbTimer.Q,\n  bOpened => bOpen,\n  stState := stShared);\nfbTimer(IN := bOk);\nfbValve(bInner := TRUE, bOpened := bOk, bEnable => bOpen, bNoSuch := 1);",
    )];
    project.controller.programs = vec![valve(), main];
    let index = build(&project);

    let enable = index.lookup("FB_Valve.bEnable").unwrap();
    assert_eq!(
        bindings(enable),
        vec![(
            "MAIN / MAIN / line 1".to_string(),
            BindingDirection::In,
            "bEnable := bOk AND NOT fbTimer.Q".to_string()
        )]
    );
    assert_eq!(enable.bindings[0].callee, "fbValve");
    // The block's own uses are untouched: one read.
    assert_eq!(enable.references.len(), 1);
    assert_eq!(
        bindings(index.lookup("bOpened").unwrap()),
        vec![(
            "MAIN / MAIN / line 2".to_string(),
            BindingDirection::Out,
            "bOpened => bOpen".to_string()
        )]
    );
    assert_eq!(
        bindings(index.lookup("stState").unwrap()),
        vec![(
            "MAIN / MAIN / line 3".to_string(),
            BindingDirection::InOut,
            "stState := stShared".to_string()
        )]
    );
    // A local is not a parameter, and a connection that goes against the
    // declared direction (line 5) is left out: nothing is guessed.
    assert!(index.lookup("bInner").unwrap().bindings.is_empty());
    // A caller that binds an input is what writes it.
    assert_eq!(index.card("FB_Valve.bEnable").unwrap().bound_by_callers, 1);
    let unwritten: Vec<String> = index
        .usage()
        .never_written
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert!(!unwritten.contains(&"bEnable".to_string()), "{unwritten:?}");
    // The caller's own tags are read and written as before.
    assert_eq!(index.lookup("bOpen").unwrap().writers().len(), 2);
}

#[test]
fn a_ladder_or_fbd_box_binds_the_pins_the_model_has() {
    let mut project = Project::new(SourceFormat::PlcopenXml, Convention::Iec, "test");
    let mut main = Program::new("MAIN");
    main.tags = vec![
        Tag::new("fbValve", "FB_Valve"),
        Tag::new("bOk", "BOOL"),
        Tag::new("bOpen", "BOOL"),
        Tag::new("fbOther", "FB_Valve"),
    ];
    let wired = Instruction::new("FB_Valve")
        .with_instance("fbValve")
        .with_operand(Operand::input("bEnable", "bOk").with_kind(OperandKind::Tag))
        .with_operand(Operand::output("bOpened", "bOpen").with_kind(OperandKind::Tag))
        .with_operand(Operand::output("bNoSuch", "bOpen").with_kind(OperandKind::Tag))
        .with_operand(Operand::input("bInner", ""));
    // A box the rung's own power passes through, and a pin fed by a sub-rung.
    let in_line = Instruction::new("FB_Valve")
        .with_instance("fbOther")
        .with_attr("power_in", "bEnable")
        .with_attr("power_out", "bOpened");
    let fed = Instruction::new("FB_Valve")
        .with_instance("fbOther")
        .with_operand(Operand::power(
            "bEnable",
            Instruction::contact("bOk", false, Edge::None).into(),
        ));
    main.routines = vec![Routine::ladder(
        "MAIN",
        vec![
            Rung::ladder(1, wired.into()),
            Rung::ladder(2, in_line.into()),
            Rung::ladder(3, fed.into()),
        ],
    )];
    project.controller.programs = vec![valve(), main];
    let index = build(&project);
    let texts: Vec<(String, String)> = index
        .lookup("bEnable")
        .unwrap()
        .bindings
        .iter()
        .map(|b| (b.location.to_string(), b.text()))
        .collect();
    assert_eq!(
        texts,
        vec![
            (
                "MAIN / MAIN / rung 1".to_string(),
                "bEnable := bOk".to_string()
            ),
            (
                "MAIN / MAIN / rung 2".to_string(),
                "bEnable := (power on the rung)".to_string()
            ),
            (
                "MAIN / MAIN / rung 3".to_string(),
                "bEnable := contact(bOk)".to_string()
            ),
        ]
    );
    assert_eq!(
        bindings(index.lookup("bOpened").unwrap()),
        vec![
            (
                "MAIN / MAIN / rung 1".to_string(),
                BindingDirection::Out,
                "bOpened => bOpen".to_string()
            ),
            (
                "MAIN / MAIN / rung 2".to_string(),
                BindingDirection::Out,
                "bOpened => (power on the rung)".to_string()
            ),
        ]
    );
}

#[test]
fn an_add_on_instruction_call_binds_its_parameters() {
    let mut project = logix_project();
    let call = Instruction::new("FaultLatch")
        .with_operand(Operand::positional("Latch1").with_access(Access::ReadWrite))
        .with_operand(Operand {
            label: Some("Trip".into()),
            access: Access::Read,
            ..Operand::positional("Start_PB")
        })
        .with_operand(Operand {
            label: Some("Held".into()),
            access: Access::Write,
            ..Operand::positional("Motor1_Run")
        });
    let add_on = project
        .controller
        .add_ons
        .iter_mut()
        .find(|a| a.name == "FaultLatch")
        .unwrap();
    add_on.parameters = vec![
        Tag::new("Trip", "BOOL").with_usage(TagUsage::Input),
        Tag::new("Held", "BOOL").with_usage(TagUsage::Output),
    ];
    program(&mut project, "Second")
        .routines
        .push(Routine::ladder("Calls", vec![Rung::ladder(0, call.into())]));
    let index = build(&project);
    assert_eq!(
        bindings(index.lookup_in("FaultLatch", "Trip").unwrap()),
        vec![(
            "Second / Calls / rung 0".to_string(),
            BindingDirection::In,
            "Trip := Start_PB".to_string()
        )]
    );
    assert_eq!(
        bindings(index.lookup_in("FaultLatch", "Held").unwrap()),
        vec![(
            "Second / Calls / rung 0".to_string(),
            BindingDirection::Out,
            "Held => Motor1_Run".to_string()
        )]
    );
}

// ----- Siemens statement list ---------------------------------------------------------

fn stl_project(lines: &[&str]) -> Project {
    let mut project = Project::new(SourceFormat::SiemensSimaticMl, Convention::Siemens, "test");
    let mut callee = Program::new("FC_Scale");
    callee.kind = ProgramKind::Function;
    callee.tags = vec![
        Tag::new("In", "Int").with_usage(TagUsage::Input),
        Tag::new("Out", "Int").with_usage(TagUsage::Output),
    ];
    let mut fc = Program::new("FC_Stl");
    fc.kind = ProgramKind::Function;
    fc.tags = [
        "Start", "Stop", "Motor", "Lamp", "Edge", "Raw", "Scaled", "Timer1", "Count",
    ]
    .iter()
    .map(|name| tag(name, "Bool"))
    .collect();
    fc.routines = vec![Routine::ladder(
        "FC_Stl",
        vec![Rung {
            number: 1,
            content: RungContent::Text {
                language: Language::InstructionList,
                lines: lines.iter().map(|line| line.to_string()).collect(),
            },
            ..Rung::default()
        }],
    )];
    project.controller.programs = vec![callee, fc];
    project
}

fn stl_uses(index: &Index, tag: &str) -> Vec<(u32, String, Access)> {
    index
        .lookup_in("FC_Stl", tag)
        .map(|entry| {
            entry
                .references
                .iter()
                .map(|r| {
                    (
                        r.location.line.unwrap_or(0),
                        r.instruction.clone(),
                        r.access,
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_statement_reads_or_writes_by_its_operation() {
    let index = build(&stl_project(&[
        "A #Start",
        "AN #Stop",
        "= #Motor",
        "S #Lamp",
        "O \"Remote\"",
        "R #Lamp",
        "L #Raw",
        "T #Scaled",
        "A #Start",
        "FP #Edge",
        "= #Lamp",
        "A #Start",
        "L S5T#2S",
        "SD #Timer1",
        "A #Start",
        "CU #Count",
        "OPN #Raw",
        "JU end",
        "end: NOP 0",
        "L STW",
    ]));
    assert_eq!(
        stl_uses(&index, "Start"),
        vec![
            (1, "A".to_string(), Access::Read),
            (9, "A".to_string(), Access::Read),
            (12, "A".to_string(), Access::Read),
            (15, "A".to_string(), Access::Read),
        ]
    );
    assert_eq!(
        stl_uses(&index, "Stop"),
        vec![(2, "AN".to_string(), Access::Read)]
    );
    assert_eq!(
        stl_uses(&index, "Motor"),
        vec![(3, "=".to_string(), Access::Write)]
    );
    assert_eq!(
        stl_uses(&index, "Lamp"),
        vec![
            (4, "S".to_string(), Access::Write),
            (6, "R".to_string(), Access::Write),
            (11, "=".to_string(), Access::Write),
        ]
    );
    assert_eq!(
        stl_uses(&index, "Raw"),
        vec![
            (7, "L".to_string(), Access::Read),
            // An operation outside the table: a use, with nothing claimed.
            (17, "OPN".to_string(), Access::Unknown),
        ]
    );
    assert_eq!(
        stl_uses(&index, "Scaled"),
        vec![(8, "T".to_string(), Access::Write)]
    );
    assert_eq!(
        stl_uses(&index, "Edge"),
        vec![(10, "FP".to_string(), Access::ReadWrite)]
    );
    assert_eq!(
        stl_uses(&index, "Timer1"),
        vec![(14, "SD".to_string(), Access::ReadWrite)]
    );
    assert_eq!(
        stl_uses(&index, "Count"),
        vec![(16, "CU".to_string(), Access::ReadWrite)]
    );
    // A jump label, an operation word and a register are not tags.
    for word in ["end", "A", "L", "STW", "NOP"] {
        assert!(index.lookup(word).is_none(), "{word}");
    }
    assert_eq!(
        index.lookup("\"Remote\"").unwrap().references[0].access,
        Access::Read
    );
}

#[test]
fn a_write_that_ends_a_plain_logic_string_carries_its_conditions() {
    let index = build(&stl_project(&[
        "A #Start",
        "AN #Stop",
        "= #Motor",
        "S #Lamp",
        "A #Start",
        "FP #Edge",
        "= #Scaled",
    ]));
    let writers = index.ask("FC_Stl.Motor").matches[0].writers.clone();
    assert_eq!(writers.len(), 1);
    assert_eq!(writers[0].instruction, "=");
    assert_eq!(writers[0].context, "= #Motor");
    let conditions: Vec<(&str, bool, &str)> = writers[0]
        .conditions
        .iter()
        .map(|c| (c.context.as_str(), c.negated, c.tags[0].as_str()))
        .collect();
    assert_eq!(
        conditions,
        vec![("A #Start", false, "Start"), ("AN #Stop", true, "Stop")]
    );
    // The set after the assign shares the same result.
    assert_eq!(
        index.ask("FC_Stl.Lamp").matches[0].writers[0]
            .conditions
            .len(),
        2
    );
    // An edge stands between the check and the write: no conditions are given.
    let scaled = &index.ask("FC_Stl.Scaled").matches[0].writers[0];
    assert_eq!(scaled.access, Access::Write);
    assert!(scaled.conditions.is_empty());
    // The condition side: what the check feeds.
    let drives = index.ask("FC_Stl.Stop").matches[0].drives.clone();
    assert_eq!(drives.len(), 1);
    let outputs: Vec<&str> = drives[0]
        .outputs
        .iter()
        .map(|o| o.context.as_str())
        .collect();
    assert_eq!(outputs, vec!["= #Motor", "S #Lamp"]);
}

#[test]
fn a_statement_list_call_binds_by_the_called_blocks_declaration() {
    let index = build(&stl_project(&[
        "CALL \"FC_Scale\"",
        "    In := #Raw",
        "    Out := #Scaled",
        "    Gain := #Count",
        "CALL \"FC_Elsewhere\"",
        "    In := #Start",
    ]));
    // The called block says which parameter is an input and which an output.
    assert_eq!(
        stl_uses(&index, "Raw"),
        vec![(2, "CALL".to_string(), Access::Read)]
    );
    assert_eq!(
        stl_uses(&index, "Scaled"),
        vec![(3, "CALL".to_string(), Access::Write)]
    );
    // A parameter the block does not declare, and a block that is not in
    // the file: a use, with nothing claimed.
    assert_eq!(
        stl_uses(&index, "Count"),
        vec![(4, "CALL".to_string(), Access::Unknown)]
    );
    assert_eq!(
        stl_uses(&index, "Start"),
        vec![(6, "CALL".to_string(), Access::Unknown)]
    );
    assert_eq!(
        bindings(index.lookup("FC_Scale.In").unwrap()),
        vec![(
            "FC_Stl / FC_Stl / rung 1 / line 2".to_string(),
            BindingDirection::In,
            "In := #Raw".to_string()
        )]
    );
    assert_eq!(
        index.lookup("FC_Scale.Out").unwrap().bindings[0].direction,
        BindingDirection::Out
    );
    // The call is in the call graph, and the block is not listed as a tag.
    assert!(index
        .call_graph()
        .calls
        .iter()
        .any(|call| call.program.as_deref() == Some("FC_Scale") && call.instruction == "CALL"));
    assert!(index.ask("FC_Scale").matches.is_empty());
}

#[test]
fn instruction_list_outside_siemens_is_left_as_it_was() {
    // IEC instruction list has other operations (LD, ST); nothing is
    // claimed about it.
    let mut project = stl_project(&["LD Start", "ST Motor"]);
    project.source.convention = Convention::Iec;
    let index = build(&project);
    assert_eq!(
        stl_uses(&index, "Motor"),
        vec![(2, String::new(), Access::Unknown)]
    );
}

// ----- bounds -----------------------------------------------------------------------------

#[test]
fn a_name_declared_in_very_many_scopes_gives_a_bounded_answer() {
    const SCOPES: usize = 100_000;
    let mut project = Project::new(SourceFormat::PlcopenXml, Convention::Iec, "test");
    project.controller.programs = (0..SCOPES)
        .map(|n| {
            let mut block = Program::new(format!("FB_{n}"));
            block.kind = ProgramKind::FunctionBlock;
            block.tags = vec![tag("Start", "BOOL")];
            block.routines = vec![Routine::structured_text(
                format!("FB_{n}"),
                "Start := TRUE;",
            )];
            block
        })
        .collect();
    let index = build(&project);
    let asked = index.ask("Start");
    assert_eq!(asked.scopes, SCOPES);
    assert_eq!(asked.matches.len(), MAX_SCOPES);
    assert_eq!(asked.more_scopes.len(), MAX_LISTED);
    assert_eq!(asked.scopes_omitted, SCOPES - MAX_SCOPES - MAX_LISTED);
    assert_eq!(
        asked.more_scopes[0].scope,
        Location::program(format!("FB_{MAX_SCOPES}"))
    );
    assert!(asked
        .more_scopes
        .iter()
        .all(|scope| scope.declared && scope.uses == 1));
    // The last one is still reached by its own name.
    let last = index.ask(&format!("FB_{}.Start", SCOPES - 1));
    assert_eq!(last.scopes, 1);
    assert_eq!(last.matches[0].references.len(), 1);
}

#[test]
fn blocks_that_call_each_other_in_a_loop_are_indexed_once() {
    // A calls B, B calls A, and A holds an instance of itself.
    let mut project = Project::new(SourceFormat::PlcopenXml, Convention::Iec, "test");
    let block = |name: &str, other: &str| {
        let mut block = Program::new(name);
        block.kind = ProgramKind::FunctionBlock;
        block.tags = vec![
            Tag::new("x", "BOOL").with_usage(TagUsage::Input),
            Tag::new("y", "BOOL").with_usage(TagUsage::Output),
            Tag::new("next", other),
            Tag::new("me", name),
        ];
        block.routines = vec![Routine::structured_text(
            name,
            "next(x := y, y => x);\nme(x := x, y => y);",
        )];
        block
    };
    project.controller.programs = vec![block("FB_A", "FB_B"), block("FB_B", "FB_A")];
    let index = build(&project);
    for name in ["FB_A", "FB_B"] {
        let x = index.lookup_in(name, "x").unwrap();
        // Bound once by the other block and once by itself.
        assert_eq!(x.bindings.len(), 2, "{name}");
        assert!(x
            .bindings
            .iter()
            .all(|b| b.direction == BindingDirection::In));
    }
    assert_eq!(index.ask("x").scopes, 2);
}
