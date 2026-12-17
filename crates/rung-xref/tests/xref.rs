//! The cross-reference on projects built in code.

mod common;

use common::*;
use rung_model::*;
use rung_xref::*;

fn here(reference: &Reference) -> String {
    reference.location.to_string()
}

fn rows(entry: &TagEntry) -> Vec<(String, String, Access, String)> {
    entry
        .references
        .iter()
        .map(|r| (here(r), r.instruction.clone(), r.access, r.operand.clone()))
        .collect()
}

fn row(
    place: &str,
    instruction: &str,
    access: Access,
    operand: &str,
) -> (String, String, Access, String) {
    (
        place.to_string(),
        instruction.to_string(),
        access,
        operand.to_string(),
    )
}

fn names(list: &[TagSummary]) -> Vec<&str> {
    list.iter().map(|t| t.name.as_str()).collect()
}

// The command line prints a "not built yet" note while this is false.
const _: () = assert!(IMPLEMENTED);

#[test]
fn an_empty_project_gives_an_empty_index() {
    let index = build(&Project::default());
    assert!(index.is_empty());
    assert_eq!(index.len(), 0);
    assert!(index.tags().is_empty());
    assert!(index.lookup("Anything").is_none());
    assert!(index.search("x").is_empty());
    assert_eq!(index.usage(), UsageReport::default());
    assert_eq!(index.call_graph(), &CallGraph::default());
}

#[test]
fn every_use_of_a_tag_in_project_order() {
    let index = build(&logix_project());
    let entry = index.lookup("Motor1_Run_Cmd").unwrap();
    assert_eq!(entry.name, "Motor1_Run_Cmd");
    let declaration = entry.declaration.as_ref().unwrap();
    assert_eq!(declaration.data_type, "BOOL");
    assert_eq!(
        declaration.description.as_deref(),
        Some("Motor 1 run command")
    );
    assert_eq!(declaration.scope, Location::project());
    assert_eq!(
        rows(entry),
        vec![
            row(
                "MainProgram / Motor_Control / rung 0",
                "XIC",
                Access::Read,
                "Motor1_Run_Cmd"
            ),
            row(
                "MainProgram / Motor_Control / rung 0",
                "OTE",
                Access::Write,
                "Motor1_Run_Cmd"
            ),
            row(
                "MainProgram / Motor_Control / rung 1",
                "XIC",
                Access::Read,
                "Motor1_Run_Cmd"
            ),
        ]
    );
    assert_eq!(entry.references[0].context, "XIC(Motor1_Run_Cmd)");
    assert_eq!(entry.references[0].role, Role::Condition);
    assert_eq!(entry.references[0].path, vec![0, 1]);
    assert_eq!(entry.references[1].role, Role::Action);
    assert_eq!(entry.references[1].path, vec![2]);
    assert_eq!(entry.writers().len(), 1);
    assert_eq!(entry.readers().len(), 2);
}

#[test]
fn lookup_ignores_case_and_says_none_for_strangers() {
    let index = build(&logix_project());
    assert_eq!(
        index.lookup("motor1_run_cmd").unwrap().name,
        "Motor1_Run_Cmd"
    );
    assert_eq!(
        index.lookup("  MOTOR1_RUN_CMD ").unwrap().name,
        "Motor1_Run_Cmd"
    );
    assert!(index.lookup("Motor1_Run").is_none());
    assert!(index.lookup("Motor1").is_none());
    assert!(index.lookup("").is_none());
    assert!(index.lookup("5").is_none());
    assert!(index.lookup("a b c").is_none());
}

#[test]
fn members_bits_and_indexes_are_filed_under_the_base_tag() {
    let index = build(&logix_project());
    let timer = index.lookup("Motor1_StartDelay.DN").unwrap();
    assert_eq!(timer.name, "Motor1_StartDelay");
    assert_eq!(
        rows(timer),
        vec![
            row(
                "MainProgram / Motor_Control / rung 1",
                "TON",
                Access::ReadWrite,
                "Motor1_StartDelay"
            ),
            row(
                "MainProgram / Motor_Control / rung 2",
                "XIC",
                Access::Read,
                "Motor1_StartDelay.DN"
            ),
        ]
    );
    assert_eq!(timer.references_to("Motor1_StartDelay.DN").len(), 1);
    assert_eq!(timer.references_to("motor1_startdelay.dn").len(), 1);
    assert_eq!(timer.references_to("Motor1_StartDelay.TT").len(), 0);
    assert_eq!(timer.references_to("Motor1_StartDelay.D").len(), 0);
    assert_eq!(timer.references_to("Motor1_StartDelay").len(), 2);

    // MOV(Speed_SP,Recipe[Step].Speed) writes Recipe and reads Step.
    let recipe = index.lookup("Recipe[3].Speed").unwrap();
    assert_eq!(recipe.name, "Recipe");
    assert_eq!(
        rows(recipe),
        vec![row(
            "MainProgram / Motor_Control / rung 2",
            "MOV",
            Access::Write,
            "Recipe[Step].Speed"
        )]
    );
    let step = index.lookup("Step").unwrap();
    assert!(rows(step).contains(&row(
        "MainProgram / Motor_Control / rung 2",
        "MOV",
        Access::Read,
        "Step"
    )));
}

#[test]
fn expressions_name_several_tags() {
    let index = build(&logix_project());
    let reference = index.lookup("Speed_Ref").unwrap();
    assert_eq!(
        rows(reference),
        vec![row(
            "MainProgram / Motor_Control / rung 3",
            "CMP",
            Access::Read,
            "Speed_Ref"
        )]
    );
    assert_eq!(
        reference.references[0].context,
        "CMP(`Speed_Ref > Speed_SP + 100`)"
    );
    let setpoint = index.lookup("Speed_SP").unwrap();
    assert!(rows(setpoint).contains(&row(
        "MainProgram / Motor_Control / rung 3",
        "CMP",
        Access::Read,
        "Speed_SP"
    )));
}

#[test]
fn what_turns_this_on() {
    let index = build(&logix_project());
    let writers = index.turns_on("Motor1_Run_Cmd");
    assert_eq!(writers.len(), 1);
    let writer = &writers[0];
    assert_eq!(
        writer.location.to_string(),
        "MainProgram / Motor_Control / rung 0"
    );
    assert_eq!(
        (writer.instruction.as_str(), writer.access),
        ("OTE", Access::Write)
    );
    let conditions: Vec<(&str, bool, Vec<String>)> = writer
        .conditions
        .iter()
        .map(|c| (c.instruction.as_str(), c.negated, c.tags.clone()))
        .collect();
    assert_eq!(
        conditions,
        vec![
            ("XIC", false, vec!["Start_PB".to_string()]),
            ("XIC", false, vec!["Motor1_Run_Cmd".to_string()]),
            ("XIO", true, vec!["Motor1_Faulted".to_string()]),
        ]
    );

    // A timer's done bit is turned on by the timer instruction.
    let timer = index.turns_on("Motor1_StartDelay.DN");
    assert_eq!(timer.len(), 1);
    assert_eq!(timer[0].instruction, "TON");
    assert_eq!(timer[0].conditions.len(), 1);
    assert_eq!(timer[0].conditions[0].operands, vec!["Motor1_Run_Cmd"]);

    // One known writer: the latch on rung 3. The Add-On Instruction calls
    // on rung 4 and in structured text also take the tag, but whether they
    // write it is not known, so they are uses and not writers.
    let fault = index.turns_on("Motor1_Faulted");
    let places: Vec<String> = fault
        .iter()
        .map(|w| format!("{} {}", w.location, w.instruction))
        .collect();
    assert_eq!(places, vec!["MainProgram / Motor_Control / rung 3 OTL"]);
    assert_eq!(fault[0].conditions[0].tags, vec!["Speed_Ref", "Speed_SP"]);
    let unknown: Vec<String> = index
        .lookup("Motor1_Faulted")
        .unwrap()
        .references
        .iter()
        .filter(|r| r.access == Access::Unknown)
        .map(|r| r.location.to_string())
        .collect();
    assert_eq!(
        unknown,
        vec![
            "MainProgram / Motor_Control / rung 4",
            "MainProgram / Calc / line 11"
        ]
    );

    // A write in structured text is a writer with no conditions listed.
    let setpoint = index.turns_on("Speed_SP");
    assert_eq!(setpoint.len(), 1);
    assert_eq!(
        setpoint[0].location,
        Location::routine("MainProgram", "Calc").with_line(7)
    );
    assert_eq!(
        setpoint[0].context,
        "Speed_SP := Max_Speed; (* Speed_Ref := 0; *)"
    );
    assert!(setpoint[0].conditions.is_empty());
    assert!(index.turns_on("Nobody").is_empty());
    assert!(index.turns_on("Start_PB").is_empty());
}

#[test]
fn conditions_on_a_leg_beside_the_output_do_not_count() {
    let index = build(&logix_project());
    // 2  XIC(Motor1_StartDelay.DN) [OTE(At_Speed),XIC(Local_Flag) MOV(Speed_SP,Recipe[Step].Speed)]
    let at_speed = index.turns_on("At_Speed");
    assert_eq!(at_speed.len(), 1);
    let tags: Vec<&str> = at_speed[0]
        .conditions
        .iter()
        .flat_map(|c| c.tags.iter().map(String::as_str))
        .collect();
    assert_eq!(tags, vec!["Motor1_StartDelay"]);
    let recipe = index.turns_on("Recipe");
    let tags: Vec<&str> = recipe[0]
        .conditions
        .iter()
        .flat_map(|c| c.tags.iter().map(String::as_str))
        .collect();
    assert_eq!(tags, vec!["Motor1_StartDelay", "Local_Flag"]);
}

#[test]
fn what_does_it_drive() {
    let index = build(&logix_project());
    let driven = index.drives("Motor1_StartDelay");
    assert_eq!(driven.len(), 1);
    assert_eq!(
        driven[0].location.to_string(),
        "MainProgram / Motor_Control / rung 2"
    );
    assert_eq!(driven[0].conditions.len(), 1);
    assert_eq!(
        driven[0].conditions[0].operands,
        vec!["Motor1_StartDelay.DN"]
    );
    let outputs: Vec<(&str, Vec<&str>)> = driven[0]
        .outputs
        .iter()
        .map(|o| {
            (
                o.instruction.as_str(),
                o.writes.iter().map(|w| w.tag.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(
        outputs,
        vec![("OTE", vec!["At_Speed"]), ("MOV", vec!["Recipe"])]
    );
    assert_eq!(driven[0].outputs[1].writes[0].operand, "Recipe[Step].Speed");

    // The run command seals itself in on rung 0 and starts the timer on rung 1.
    let run = index.drives("Motor1_Run_Cmd");
    let summary: Vec<(u32, Vec<&str>)> = run
        .iter()
        .map(|d| {
            (
                d.location.rung.unwrap(),
                d.outputs.iter().map(|o| o.instruction.as_str()).collect(),
            )
        })
        .collect();
    assert_eq!(summary, vec![(0, vec!["OTE"]), (1, vec!["TON"])]);
    assert_eq!(run[1].outputs[0].writes[0].access, Access::ReadWrite);

    // An instruction with nothing to write is still an output: the
    // Add-On Instruction call downstream of the alias contact.
    let alias = index.drives("Start_Alias");
    assert_eq!(alias.len(), 1);
    assert_eq!(alias[0].outputs[0].instruction, "FaultLatch");
    assert_eq!(alias[0].outputs[0].role, Role::Block);

    // Written only, never a condition.
    assert!(index.drives("At_Speed").is_empty());
    assert!(index.drives("Nobody").is_empty());
}

#[test]
fn program_scope_and_controller_scope_are_kept_apart() {
    let index = build(&logix_project());
    let all = index.lookup_all("Local_Flag");
    assert_eq!(all.len(), 2);
    let scopes: Vec<String> = all
        .iter()
        .map(|e| e.declaration.as_ref().unwrap().scope.to_string())
        .collect();
    assert_eq!(scopes, vec!["MainProgram", "Second"]);

    let first = index.lookup_in("MainProgram", "Local_Flag").unwrap();
    assert_eq!(
        rows(first),
        vec![
            row(
                "MainProgram / Motor_Control / rung 2",
                "XIC",
                Access::Read,
                "Local_Flag"
            ),
            row(
                "MainProgram / Orphan / rung 0",
                "XIC",
                Access::Read,
                "Local_Flag"
            ),
            row(
                "MainProgram / Orphan / rung 0",
                "OTE",
                Access::Write,
                "Local_Flag"
            ),
            // Written from the other program through its scoped name.
            row(
                "Second / Main / rung 0",
                "OTE",
                Access::Write,
                "\\MainProgram.Local_Flag"
            ),
        ]
    );
    let second = index.lookup_in("second", "local_flag").unwrap();
    assert_eq!(
        rows(second),
        vec![row(
            "Second / Main / rung 0",
            "XIC",
            Access::Read,
            "Local_Flag"
        )]
    );

    assert_eq!(
        index
            .lookup("\\Second.Local_Flag")
            .unwrap()
            .references
            .len(),
        1
    );
    assert_eq!(
        index
            .lookup("\\MainProgram.Local_Flag")
            .unwrap()
            .references
            .len(),
        4
    );
    assert_eq!(
        index
            .lookup("MainProgram.Local_Flag")
            .unwrap()
            .references
            .len(),
        4
    );
    assert!(index.lookup("\\Nowhere.Local_Flag").is_none());
    // From a program, a name it does not declare is the controller's.
    assert_eq!(
        index
            .lookup_in("Second", "Start_PB")
            .unwrap()
            .declaration
            .as_ref()
            .unwrap()
            .scope,
        Location::project()
    );
    assert!(index.lookup_in("Nowhere", "Local_Flag").is_none());
}

#[test]
fn add_on_parameters_are_scoped_to_the_instruction() {
    let index = build(&logix_project());
    let held = index.lookup_in("FaultLatch", "Held").unwrap();
    assert_eq!(
        held.declaration.as_ref().unwrap().scope,
        Location::program("FaultLatch")
    );
    assert_eq!(
        rows(held),
        vec![
            row("FaultLatch / Logic / rung 0", "XIC", Access::Read, "Held"),
            row("FaultLatch / Logic / rung 0", "OTE", Access::Write, "Held"),
        ]
    );
    // The call site: the reader did not know which operands are written.
    let latch = index.lookup("Latch1").unwrap();
    assert_eq!(latch.references[0].access, Access::Unknown);
    assert_eq!(latch.references[0].instruction, "FaultLatch");
}

#[test]
fn structured_text_is_read_by_token() {
    let index = build(&logix_project());
    let total = index.lookup("Total").unwrap();
    assert_eq!(
        rows(total),
        vec![
            row("MainProgram / Calc / line 2", "", Access::Write, "Total"),
            row("MainProgram / Calc / line 4", "", Access::Write, "Total"),
            row("MainProgram / Calc / line 4", "", Access::Read, "Total"),
            row("MainProgram / Calc / line 6", "", Access::Read, "Total"),
        ]
    );
    assert_eq!(
        total.references[1].context,
        "Total := Total + Values[Step];"
    );

    // FOR writes its variable; an array index reads it.
    let step: Vec<_> = rows(index.lookup("Step").unwrap())
        .into_iter()
        .filter(|r| r.0.contains("Calc"))
        .collect();
    assert_eq!(
        step,
        vec![
            row("MainProgram / Calc / line 3", "", Access::Write, "Step"),
            row("MainProgram / Calc / line 4", "", Access::Read, "Step"),
        ]
    );

    // Named in a comment on line 1 and in a string on line 8: not uses.
    assert!(index
        .lookup("Motor1_Run_Cmd")
        .unwrap()
        .references
        .iter()
        .all(|r| r.location.line.is_none()));
    assert!(index
        .lookup("Speed_Ref")
        .unwrap()
        .references
        .iter()
        .all(|r| r.location.line.is_none()));
    // Speed_SP is written on line 7; the commented-out assignment beside it is not.
    let setpoint: Vec<_> = rows(index.lookup("Speed_SP").unwrap())
        .into_iter()
        .filter(|r| r.0.contains("Calc"))
        .collect();
    assert_eq!(
        setpoint,
        vec![row(
            "MainProgram / Calc / line 7",
            "",
            Access::Write,
            "Speed_SP"
        )]
    );

    // Keywords, literals and the JSR target are not tags.
    for word in [
        "FOR",
        "TO",
        "DO",
        "END_FOR",
        "IF",
        "THEN",
        "END_IF",
        "JSR",
        "Orphan_Not_Here",
        "FaultLatch",
    ] {
        assert!(index.lookup(word).is_none(), "{word} is not a tag");
    }
    // Declared nowhere, assigned once.
    let message = index.lookup("Message").unwrap();
    assert!(message.declaration.is_none());
    assert_eq!(message.writers().len(), 1);
}

#[test]
fn a_tag_named_like_part_of_another_is_not_confused() {
    let mut project = logix_project();
    project.controller.tags.push(tag("Motor1", "BOOL"));
    project.controller.tags.push(tag("Run", "BOOL"));
    program(&mut project, "MainProgram")
        .routines
        .push(Routine::structured_text(
            "More",
            "Motor1_Run_Cmd := Start_PB; (* Motor1 Run *)\nx := 'Motor1' ;\n",
        ));
    let index = build(&project);
    assert!(index.lookup("Motor1").unwrap().references.is_empty());
    assert!(index.lookup("Run").unwrap().references.is_empty());
    assert_eq!(
        names(&index.unused())
            .iter()
            .filter(|n| **n == "Motor1" || **n == "Run")
            .count(),
        2
    );
}

#[test]
fn usage_report() {
    let index = build(&logix_project());
    let report = index.usage();
    assert_eq!(names(&report.unused), vec!["Spare_Run"]);
    assert_eq!(
        report.unused[0].description.as_deref(),
        Some("Spare, not wired")
    );

    // Read and never written. Horn is not here: the Add-On Instruction call
    // that takes it has unknown access and may be what writes it. The
    // Local_Flag is the second program's; the first program's is written.
    assert_eq!(
        names(&report.never_written),
        vec![
            "Count",
            "Local_Flag",
            "Max_Speed",
            "Speed_Ref",
            "Start_Alias",
            "Start_PB",
            "Trip",
            "Values"
        ]
    );
    assert_eq!(report.never_written[1].scope, Location::program("Second"));
    assert_eq!(
        report.never_written[6].note.as_deref(),
        Some("input parameter")
    );
    let note = |name: &str| {
        report
            .never_written
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .note
            .clone()
    };
    assert_eq!(note("Max_Speed").as_deref(), Some("constant"));
    assert_eq!(note("Start_Alias").as_deref(), Some("alias of Start_PB"));
    assert_eq!(note("Count"), None);

    assert_eq!(names(&report.undeclared), vec!["At_Speed", "Message"]);
    assert!(report.mentioned_only_in_unread.is_empty());
    assert_eq!(report.unread, Unread::default());
    assert!(!report.partial);
    assert_eq!(index.unused(), report.unused);
    assert_eq!(index.never_written(), report.never_written);
}

#[test]
fn a_tag_and_its_aliases_are_one_thing_for_usage() {
    let index = build(&logix_project());
    // Horn is used directly on rung 4; Horn_Alias only in structured text.
    assert_eq!(index.lookup("Horn").unwrap().aliases, vec!["Horn_Alias"]);
    assert_eq!(
        index.lookup("Start_PB").unwrap().aliases,
        vec!["Start_Alias"]
    );
    // The alias keeps its own uses.
    assert_eq!(index.lookup("Start_Alias").unwrap().references.len(), 1);

    // A tag used only through its alias is not unused, and a write through
    // the alias is a write of the tag.
    let mut project = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "test");
    project.controller.tags = vec![
        tag("Valve", "BOOL"),
        Tag {
            kind: TagKind::Alias,
            alias_for: Some("Valve".into()),
            ..tag("Valve_Cmd", "BOOL")
        },
        Tag {
            kind: TagKind::Alias,
            alias_for: Some("Valve_Cmd".into()),
            ..tag("Valve_Cmd2", "BOOL")
        },
        Tag {
            kind: TagKind::Alias,
            alias_for: Some("IO.Data.3".into()),
            ..tag("Sensor", "BOOL")
        },
        tag("IO", "DINT"),
        Tag {
            kind: TagKind::Alias,
            alias_for: Some("Loop_B".into()),
            ..tag("Loop_A", "BOOL")
        },
        Tag {
            kind: TagKind::Alias,
            alias_for: Some("Loop_A".into()),
            ..tag("Loop_B", "BOOL")
        },
    ];
    project.controller.programs = vec![Program {
        routines: vec![Routine::ladder(
            "R",
            vec![Rung::ladder(
                0,
                series(vec![
                    ins("XIC", &["Sensor"]),
                    ins("XIC", &["Valve"]),
                    ins("OTE", &["Valve_Cmd2"]),
                ]),
            )],
        )],
        ..Program::new("P")
    }];
    let report = build(&project).usage();
    // The alias loop is never used, and following it terminates.
    assert_eq!(names(&report.unused), vec!["Loop_A", "Loop_B"]);
    // IO is read through Sensor and nothing writes it.
    assert_eq!(names(&report.never_written), vec!["IO", "Sensor"]);
    assert_eq!(
        report.never_written[1].note.as_deref(),
        Some("alias of IO.Data.3")
    );
}

#[test]
fn an_alias_of_one_bit_is_not_used_or_written_with_the_other_bits() {
    let alias = |name: &str, of: &str| Tag {
        kind: TagKind::Alias,
        alias_for: Some(of.into()),
        ..tag(name, "BOOL")
    };
    let mut project = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "test");
    project.controller.tags = vec![
        tag("Word", "DINT"),
        alias("Bit0", "Word.0"),
        alias("Bit0_Again", "Word.0"),
        alias("Bit1", "Word.1"),
        alias("Bit2", "Word.2"),
        alias("Bit3", "Word.3"),
        alias("Bit4", "word.4"),
    ];
    project.controller.programs = vec![Program {
        routines: vec![Routine::ladder(
            "R",
            vec![Rung::ladder(
                0,
                series(vec![
                    ins("XIC", &["Bit0"]),
                    ins("XIC", &["Bit3"]),
                    ins("XIC", &["Bit4"]),
                    ins("OTE", &["Bit1"]),
                    ins("OTE", &["Bit0_Again"]),
                    ins("OTL", &["Word.4"]),
                ]),
            )],
        )],
        ..Program::new("P")
    }];
    let report = build(&project).usage();
    // Nothing reads or writes bit 2, whatever happens to the other bits.
    assert_eq!(names(&report.unused), vec!["Bit2"]);
    // Bit 3 is read and no logic writes it. Bit 0 is written through its
    // other alias, bit 4 by name, and the word through its bits.
    assert_eq!(names(&report.never_written), vec!["Bit3"]);
}

#[test]
fn declaration_facts_become_notes() {
    let mut project = Project::new(SourceFormat::PlcopenXml, Convention::Iec, "test");
    project.controller.tags = vec![
        Tag {
            address: Some("%IX0.0".into()),
            ..tag("Limit_Switch", "BOOL")
        },
        Tag {
            kind: TagKind::Consumed,
            ..tag("From_Line2", "DINT")
        },
        tag("Plain", "BOOL"),
    ];
    let mut pou = Program::new("Conveyor");
    pou.kind = ProgramKind::FunctionBlock;
    pou.tags = vec![
        Tag::new("Enable", "BOOL").with_usage(TagUsage::Input),
        Tag::new("Shared", "INT").with_usage(TagUsage::InOut),
        Tag::new("Running", "BOOL").with_usage(TagUsage::Output),
    ];
    pou.routines = vec![Routine::structured_text(
        "Conveyor",
        "Running := Enable AND Limit_Switch AND Plain AND (From_Line2 > Shared);",
    )];
    project.controller.programs = vec![pou];
    let report = build(&project).usage();
    let notes: Vec<(&str, Option<&str>)> = report
        .never_written
        .iter()
        .map(|t| (t.name.as_str(), t.note.as_deref()))
        .collect();
    assert_eq!(
        notes,
        vec![
            ("Enable", Some("input parameter")),
            ("From_Line2", Some("consumed from another controller")),
            ("Limit_Switch", Some("has the hardware address %IX0.0")),
            ("Plain", None),
            ("Shared", Some("in-out parameter")),
        ]
    );
    assert_eq!(report.never_written[0].scope, Location::program("Conveyor"));
}

#[test]
fn content_that_could_not_be_read_is_counted_and_never_makes_a_tag_unused() {
    let mut project = logix_project();
    let main = program(&mut project, "MainProgram");
    main.routines.push(Routine::opaque(
        "Loop_Control",
        Language::FunctionBlock,
        OpaqueBlock::new("FBD", OpaqueReason::Unsupported, "<IRef Operand=\"Spare_Run\"/>\n<ORef Operand=\"Not_Declared.X\"/>\n<IRef Operand=\"spare_run\"/> Spare_Running"),
    ));
    main.routines.push(Routine::opaque(
        "Secret",
        Language::Ladder,
        OpaqueBlock::new("EncodedData", OpaqueReason::Protected, "Spare_Run"),
    ));
    main.routines.push(Routine::ladder(
        "Mixed",
        vec![Rung::opaque(
            0,
            OpaqueBlock::new(
                "NWL",
                OpaqueReason::NotSeriesParallel,
                "n1 contact Count\nn2 coil Horn",
            ),
        )],
    ));
    let index = build(&project);
    assert_eq!(
        index.unread(),
        Unread {
            routines: 2,
            rungs: 1,
            protected: 1
        }
    );

    let spare = index.lookup("Spare_Run").unwrap();
    assert!(spare.references.is_empty());
    assert_eq!(
        spare.unread_mentions,
        vec![Location::routine("MainProgram", "Loop_Control")]
    );
    assert_eq!(
        index.lookup("Count").unwrap().unread_mentions,
        vec![Location::routine("MainProgram", "Mixed").with_rung(0)]
    );
    // Names the project does not declare are not invented from unread text.
    assert!(index.lookup("Not_Declared").is_none());
    assert!(index.lookup("IRef").is_none());

    let report = index.usage();
    assert!(report.unused.is_empty());
    assert_eq!(names(&report.mentioned_only_in_unread), vec!["Spare_Run"]);
    assert_eq!(report.unread.protected, 1);
}

#[test]
fn call_graph_from_jsr() {
    let index = build(&logix_project());
    let graph = index.call_graph();
    let node = |program: &str, routine: &str| {
        graph
            .routines
            .iter()
            .find(|n| n.program == program && n.routine == routine)
            .unwrap()
    };
    assert_eq!(node("MainProgram", "Main").entry, Some(EntryKind::Main));
    assert_eq!(node("MainProgram", "Main").calls, 2);
    assert_eq!(node("MainProgram", "Motor_Control").callers, 1);
    assert_eq!(node("MainProgram", "Motor_Control").entry, None);
    assert_eq!(node("FaultLatch", "Logic").entry, Some(EntryKind::AddOn));
    assert!(node("FaultLatch", "Logic").in_add_on);
    assert_eq!(node("FaultLatch", "Logic").callers, 2);

    let callers = graph.callers_of("MainProgram", "Motor_Control");
    assert_eq!(callers.len(), 1);
    assert_eq!(callers[0].from.to_string(), "MainProgram / Main / rung 0");
    assert_eq!(
        (callers[0].instruction.as_str(), callers[0].kind),
        ("JSR", CallKind::Routine)
    );
    assert_eq!(graph.callers_of("mainprogram", "motor_control").len(), 1);

    let from_main: Vec<(&str, CallKind)> = graph
        .calls_from("MainProgram", "Main")
        .iter()
        .map(|c| (c.name.as_str(), c.kind))
        .collect();
    assert_eq!(
        from_main,
        vec![
            ("Motor_Control", CallKind::Routine),
            ("Missing", CallKind::Unresolved)
        ]
    );

    // Unresolved: one from ladder, one from structured text.
    let unresolved: Vec<String> = graph
        .unresolved()
        .iter()
        .map(|c| format!("{} -> {}", c.from, c.name))
        .collect();
    assert_eq!(
        unresolved,
        vec![
            "MainProgram / Main / rung 1 -> Missing",
            "MainProgram / Calc / line 10 -> Orphan_Not_Here"
        ]
    );

    // Calc and Orphan are called by nothing and are not main routines.
    let uncalled: Vec<&str> = graph
        .uncalled()
        .iter()
        .map(|n| n.routine.as_str())
        .collect();
    assert_eq!(uncalled, vec!["Calc", "Orphan"]);

    // The Add-On Instruction is called from a rung and from structured text.
    let add_on: Vec<String> = graph
        .calls
        .iter()
        .filter(|c| c.kind == CallKind::AddOn)
        .map(|c| {
            format!(
                "{} -> {}/{}",
                c.from,
                c.program.as_deref().unwrap(),
                c.routine.as_deref().unwrap()
            )
        })
        .collect();
    assert_eq!(
        add_on,
        vec![
            "MainProgram / Motor_Control / rung 4 -> FaultLatch/Logic",
            "MainProgram / Calc / line 11 -> FaultLatch/Logic",
        ]
    );
    // Routine names are not tags.
    for name in ["Motor_Control", "Missing", "Main", "Orphan"] {
        assert!(index.lookup(name).is_none(), "{name}");
    }
}

#[test]
fn a_jsr_the_reader_did_not_classify_is_still_a_call() {
    // What a reader with no instruction table gives: bare operands.
    let mut project = Project::new(SourceFormat::RockwellAcd, Convention::Rockwell, "test");
    let bare = |mnemonic: &str, operands: &[&str]| -> Node {
        let mut instruction = Instruction::new(mnemonic);
        for operand in operands {
            instruction = instruction.operand(*operand);
        }
        instruction.into()
    };
    project.controller.programs = vec![Program {
        main_routine: Some("Main".into()),
        routines: vec![
            Routine::ladder(
                "Main",
                vec![
                    Rung::ladder(0, bare("jsr", &["Sub", "1", "In_Value", "Out_Value"])),
                    Rung::ladder(1, bare("JSR", &["Gone", "0"])),
                    Rung::ladder(
                        2,
                        series(vec![
                            bare("LBL", &["Skip"]),
                            bare("GSV", &["WallClockTime", "", "LocalDateTime", "Now[0]"]),
                        ]),
                    ),
                    Rung::ladder(3, bare("FOR", &["Sub", "Index", "0", "9", "1"])),
                    Rung::ladder(4, bare("MOV", &["16#FF", "'text'", "-1.5e3", "?", "TRUE"])),
                ],
            ),
            Routine::ladder("Sub", vec![]),
            Routine::ladder("Skip", vec![]),
        ],
        ..Program::new("P")
    }];
    let index = build(&project);
    let graph = index.call_graph();
    let calls: Vec<(&str, &str, CallKind)> = graph
        .calls
        .iter()
        .map(|c| (c.instruction.as_str(), c.name.as_str(), c.kind))
        .collect();
    assert_eq!(
        calls,
        vec![
            ("jsr", "Sub", CallKind::Routine),
            ("JSR", "Gone", CallKind::Unresolved),
            ("FOR", "Sub", CallKind::Routine)
        ]
    );
    // A label named like a routine is not a call of it.
    assert!(graph.callers_of("P", "Skip").is_empty());
    let tags: Vec<&str> = index.tags().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tags, vec!["In_Value", "Index", "Now", "Out_Value"]);
    assert!(index
        .tags()
        .iter()
        .all(|t| t.references.iter().all(|r| r.access == Access::Unknown)));
}

#[test]
fn the_role_settles_access_where_the_reader_did_not() {
    let mut project = Project::new(SourceFormat::RungJson, Convention::Rockwell, "test");
    let bare = |mnemonic: &str, role: Role, symbol: Symbol, operands: &[&str]| -> Node {
        let mut instruction = Instruction::new(mnemonic)
            .with_role(role)
            .with_symbol(symbol);
        for operand in operands {
            instruction = instruction.operand(*operand);
        }
        instruction.into()
    };
    project.controller.programs = vec![Program {
        routines: vec![Routine::ladder(
            "R",
            vec![Rung::ladder(
                0,
                series(vec![
                    bare("XIC", Role::Condition, Symbol::NO_CONTACT, &["A"]),
                    bare("LIM", Role::Condition, Symbol::Box, &["Low", "B", "High"]),
                    bare("OTE", Role::Action, Symbol::COIL, &["C"]),
                    bare("XYZ", Role::Action, Symbol::Box, &["D", "E"]),
                    bare("Thing", Role::Block, Symbol::Box, &["F"]),
                ]),
            )],
        )],
        ..Program::new("P")
    }];
    let index = build(&project);
    let access = |tag: &str| index.lookup(tag).unwrap().references[0].access;
    // A condition reads what it looks at; a coil writes its bit.
    assert_eq!(
        [access("A"), access("Low"), access("B"), access("High")],
        [Access::Read; 4]
    );
    assert_eq!(access("C"), Access::Write);
    // Which operand of an unknown box is written cannot be told.
    assert_eq!(
        [access("D"), access("E"), access("F")],
        [Access::Unknown; 3]
    );
    // What the reader did say is never overridden.
    let mut said = Instruction::new("ONS").with_role(Role::Condition);
    said.operands
        .push(Operand::positional("Storage").with_access(Access::ReadWrite));
    project.controller.programs[0].routines[0] =
        Routine::ladder("R", vec![Rung::ladder(0, said.into())]);
    assert_eq!(
        build(&project).lookup("Storage").unwrap().references[0].access,
        Access::ReadWrite
    );
}

#[test]
fn iec_blocks_and_instances_are_calls() {
    let mut project = Project::new(SourceFormat::PlcopenXml, Convention::Iec, "test");
    project.controller.tags = vec![
        tag("Start", "BOOL"),
        tag("Stop", "BOOL"),
        tag("Motor", "BOOL"),
        tag("Done", "BOOL"),
    ];

    let mut gvl = Program::new("GVL");
    gvl.kind = ProgramKind::DataBlock;
    gvl.tags = vec![tag("Line_Speed", "INT").with_description("Line speed in m/min")];

    let mut conveyor = Program::new("Conveyor");
    conveyor.kind = ProgramKind::FunctionBlock;
    conveyor.tags = vec![Tag::new("Enable", "BOOL").with_usage(TagUsage::Input)];
    conveyor.routines = vec![
        Routine::structured_text("Conveyor", "IF Enable THEN Reset(); END_IF;"),
        Routine {
            kind: RoutineKind::Method,
            ..Routine::structured_text("Reset", "Enable := FALSE;")
        },
        Routine {
            kind: RoutineKind::Method,
            ..Routine::structured_text("Unused_Method", ";")
        },
    ];

    let mut main = Program::new("PLC_PRG");
    main.tags = vec![
        Tag::new("RunTimer", "TON").with_usage(TagUsage::Local),
        Tag::new("Belt", "Conveyor").with_usage(TagUsage::Local),
        Tag::new("Belt2", "Conveyor").with_usage(TagUsage::Local),
    ];
    let timer = Instruction::new("TON")
        .with_instance("RunTimer")
        .with_role(Role::Action)
        .with_operand(Operand::input("PT", "T#5s").with_kind(OperandKind::Literal))
        .with_operand(Operand::output("Q", "Done").with_kind(OperandKind::Tag))
        .with_operand(Operand::output("ET", ""));
    let belt = Instruction::new("Conveyor")
        .with_instance("Belt")
        .with_operand(
            Operand::input("Enable", "GVL.Line_Speed > 0").with_kind(OperandKind::Expression),
        );
    main.routines = vec![
        Routine::ladder(
            "PLC_PRG",
            vec![
                Rung::ladder(
                    1,
                    series(vec![
                        Instruction::contact("Start", false, Edge::None).into(),
                        Instruction::contact("Stop", true, Edge::None).into(),
                        timer.into(),
                        Instruction::coil("Motor", false, Latch::Set, Edge::None).into(),
                    ]),
                ),
                Rung::ladder(2, belt.into()),
            ],
        ),
        Routine {
            kind: RoutineKind::Action,
            ..Routine::structured_text("Act", "Belt2(Enable := Start);\nBelt2.Reset();\nPLC_PRG.Act();\nGVL.Line_Speed := 10;\nTHIS^.Belt.Enable := Stop;\nRegister(THIS^, SUPER);")
        },
    ];
    project.controller.programs = vec![gvl, conveyor, main];
    project.controller.tasks = vec![Task {
        name: "Cyclic".into(),
        programs: vec!["PLC_PRG".into()],
        ..Task::default()
    }];

    let index = build(&project);

    // The instance of a box is read and written; its output pin writes.
    let timer = index.lookup("RunTimer").unwrap();
    assert_eq!(
        rows(timer),
        vec![row(
            "PLC_PRG / PLC_PRG / rung 1",
            "TON",
            Access::ReadWrite,
            "RunTimer"
        )]
    );
    assert_eq!(
        timer.declaration.as_ref().unwrap().scope,
        Location::program("PLC_PRG")
    );
    let done = index.turns_on("Done");
    assert_eq!(done[0].instruction, "TON");
    let conditions: Vec<(bool, &str)> = done[0]
        .conditions
        .iter()
        .map(|c| (c.negated, c.tags[0].as_str()))
        .collect();
    assert_eq!(conditions, vec![(false, "Start"), (true, "Stop")]);
    assert_eq!(index.turns_on("Motor")[0].conditions.len(), 2);

    // GVL.Line_Speed is the variable Line_Speed of the list GVL.
    let speed = index.lookup("GVL.Line_Speed").unwrap();
    assert_eq!(speed.name, "Line_Speed");
    assert_eq!(
        speed.declaration.as_ref().unwrap().scope,
        Location::program("GVL")
    );
    assert_eq!(
        rows(speed),
        vec![
            row(
                "PLC_PRG / PLC_PRG / rung 2",
                "Conveyor",
                Access::Read,
                "GVL.Line_Speed"
            ),
            row(
                "PLC_PRG / Act / line 4",
                "",
                Access::Write,
                "GVL.Line_Speed"
            ),
        ]
    );
    assert!(index.lookup("GVL").is_none());

    // THIS^.Belt is Belt.
    assert!(
        rows(index.lookup_in("PLC_PRG", "Belt").unwrap()).contains(&row(
            "PLC_PRG / Act / line 5",
            "",
            Access::Write,
            "THIS^.Belt.Enable"
        ))
    );
    assert!(index.lookup("THIS").is_none());
    assert!(index.lookup("SUPER").is_none());
    // Formal parameter names in a call are not uses of anything.
    let enable = index.lookup_in("Conveyor", "Enable").unwrap();
    assert!(enable
        .references
        .iter()
        .all(|r| r.location.program.as_deref() == Some("Conveyor")));

    let graph = index.call_graph();
    let calls: Vec<String> = graph
        .calls
        .iter()
        .map(|c| {
            format!(
                "{} -> {:?} {}/{}",
                c.from,
                c.kind,
                c.program.as_deref().unwrap_or("?"),
                c.routine.as_deref().unwrap_or("?")
            )
        })
        .collect();
    assert_eq!(
        calls,
        vec![
            "Conveyor / Conveyor / line 1 -> Routine Conveyor/Reset",
            "PLC_PRG / PLC_PRG / rung 2 -> Program Conveyor/Conveyor",
            "PLC_PRG / Act / line 1 -> Program Conveyor/Conveyor",
            "PLC_PRG / Act / line 2 -> Program Conveyor/Reset",
            "PLC_PRG / Act / line 3 -> Program PLC_PRG/Act",
        ]
    );
    let entries: Vec<(&str, Option<EntryKind>)> = graph
        .routines
        .iter()
        .map(|n| (n.routine.as_str(), n.entry))
        .collect();
    assert_eq!(
        entries,
        vec![
            ("Conveyor", None),
            ("Reset", None),
            ("Unused_Method", None),
            ("PLC_PRG", Some(EntryKind::Task)),
            ("Act", None)
        ]
    );
    let uncalled: Vec<&str> = graph
        .uncalled()
        .iter()
        .map(|n| n.routine.as_str())
        .collect();
    assert_eq!(uncalled, vec!["Unused_Method"]);
    // TON is a standard block, not something in the project.
    assert!(graph.calls.iter().all(|c| c.instruction != "TON"));
}

#[test]
fn a_function_result_is_not_a_tag() {
    let mut project = Project::new(SourceFormat::Twincat, Convention::Iec, "test");
    let mut function = Program::new("Scale");
    function.kind = ProgramKind::Function;
    function.tags = vec![Tag::new("x", "INT").with_usage(TagUsage::Input)];
    function.routines = vec![Routine::structured_text("Scale", "Scale := x * 2;")];
    let mut block = Program::new("Motor");
    block.kind = ProgramKind::FunctionBlock;
    block.tags = vec![Tag::new("nStarts", "UDINT").with_usage(TagUsage::Local)];
    block.routines = vec![
        Routine::structured_text("Motor", "nStarts := Scale(x := nStarts) + CountStart();"),
        Routine {
            kind: RoutineKind::Method,
            ..Routine::structured_text("CountStart", "CountStart := nStarts;\nOther := CountStart;")
        },
        Routine {
            kind: RoutineKind::PropertyGet,
            ..Routine::structured_text("Running.Get", "Running := nStarts > 0;")
        },
    ];
    project.controller.programs = vec![function, block];
    let index = build(&project);
    for name in ["Scale", "CountStart", "Running", "Motor"] {
        assert!(
            index.lookup(name).is_none(),
            "{name} is a result, not a tag"
        );
    }
    // Everything else on those lines is still indexed.
    assert_eq!(index.lookup("Other").unwrap().writers().len(), 1);
    assert_eq!(
        index
            .lookup_in("Motor", "nStarts")
            .unwrap()
            .references
            .len(),
        4
    );
    let calls: Vec<(&str, CallKind)> = index
        .call_graph()
        .calls
        .iter()
        .map(|c| (c.name.as_str(), c.kind))
        .collect();
    assert_eq!(
        calls,
        vec![
            ("Scale", CallKind::Program),
            ("CountStart", CallKind::Routine)
        ]
    );
}

#[test]
fn siemens_names() {
    let mut project = Project::new(SourceFormat::SiemensSimaticMl, Convention::Siemens, "test");
    project.controller.tags =
        vec![tag("Start_Button", "Bool").with_description("Start button at the panel")];

    let mut db = Program::new("HMI_DB");
    db.kind = ProgramKind::DataBlock;
    db.tags = vec![
        Tag::new("Start", "Bool").with_usage(TagUsage::Static),
        Tag::new("Speed SP", "Int").with_usage(TagUsage::Static),
    ];

    let mut fc = Program::new("Scale");
    fc.kind = ProgramKind::Function;
    fc.routines = vec![Routine::structured_text("Scale", "#Scale := #in * 2;")];

    let contact = |operand: &str| -> Node {
        Instruction::new("Contact")
            .with_role(Role::Condition)
            .with_symbol(Symbol::NO_CONTACT)
            .with_operand(
                Operand::positional(operand)
                    .with_kind(OperandKind::Tag)
                    .with_access(Access::Read),
            )
            .into()
    };
    let coil = |operand: &str| -> Node {
        Instruction::new("Coil")
            .with_role(Role::Action)
            .with_symbol(Symbol::COIL)
            .with_operand(
                Operand::positional(operand)
                    .with_kind(OperandKind::Tag)
                    .with_access(Access::Write),
            )
            .into()
    };
    let flip_flop: Node = Instruction::new("Rs")
        .with_role(Role::Action)
        .with_operand(Operand::power("s1", contact("\"HMI_DB\".Start")))
        .with_operand(Operand::power("r", contact("\"Stop_Button\"")))
        .with_operand(
            Operand::positional("#latched")
                .with_kind(OperandKind::Tag)
                .with_access(Access::ReadWrite),
        )
        .into();
    let mut ob = Program::new("Main");
    ob.kind = ProgramKind::OrganizationBlock;
    ob.tags = vec![
        Tag::new("run", "Bool").with_usage(TagUsage::Temp),
        Tag::new("latched", "Bool").with_usage(TagUsage::Static),
        Tag::new("Start", "Bool").with_usage(TagUsage::Temp),
    ];
    ob.routines = vec![Routine {
        source_language: Some("LAD".into()),
        ..Routine::ladder(
            "Main",
            vec![
                Rung::ladder(
                    1,
                    series(vec![
                        contact("\"Start_Button\""),
                        contact("\"HMI_DB\".Start"),
                        coil("#run"),
                    ]),
                )
                .with_title("Start"),
                Rung::ladder(
                    2,
                    series(vec![
                        contact("#Start"),
                        flip_flop,
                        coil("\"HMI_DB\".\"Speed SP\""),
                    ]),
                ),
                Rung {
                    number: 3,
                    content: RungContent::Text {
                        language: Language::StructuredText,
                        lines: vec![
                            "REGION Scale the speed for \"HMI_DB\".Start".into(),
                            "\"HMI_DB\".\"Speed SP\" := \"Scale\"(in := #run);".into(),
                            "\"Elsewhere\"(x := 1);".into(),
                            "END_REGION".into(),
                        ],
                    },
                    ..Rung::default()
                },
                Rung {
                    number: 4,
                    content: RungContent::Text {
                        language: Language::InstructionList,
                        lines: vec![
                            "A #run".into(),
                            "AN \"HMI_DB\".Start".into(),
                            "= #undeclared_temp".into(),
                            "L latched".into(),
                        ],
                    },
                    ..Rung::default()
                },
            ],
        )
    }];
    project.controller.programs = vec![db, fc, ob];
    let index = build(&project);

    // "HMI_DB".Start is the member Start of the data block, not the
    // block-local #Start.
    let start = index.lookup("\"HMI_DB\".Start").unwrap();
    assert_eq!(
        start.declaration.as_ref().unwrap().scope,
        Location::program("HMI_DB")
    );
    assert_eq!(
        rows(start),
        vec![
            row(
                "Main / Main / rung 1",
                "Contact",
                Access::Read,
                "\"HMI_DB\".Start"
            ),
            row(
                "Main / Main / rung 2",
                "Contact",
                Access::Read,
                "\"HMI_DB\".Start"
            ),
            row(
                "Main / Main / rung 4 / line 2",
                "AN",
                Access::Read,
                "\"HMI_DB\".Start"
            ),
        ]
    );
    assert_eq!(index.lookup("HMI_DB.Start").unwrap(), start);
    let local = index.lookup_in("Main", "#Start").unwrap();
    assert_eq!(
        rows(local),
        vec![row(
            "Main / Main / rung 2",
            "Contact",
            Access::Read,
            "#Start"
        )]
    );

    // A name with a space in it.
    let speed = index.lookup("\"HMI_DB\".\"Speed SP\"").unwrap();
    assert_eq!(speed.name, "Speed SP");
    assert_eq!(speed.writers().len(), 2);
    assert_eq!(
        speed.references[1].location,
        Location::routine("Main", "Main").with_rung(3).with_line(2)
    );

    // #run: written by the coil, read in the SCL network and in the STL one.
    let run = index.lookup_in("Main", "run").unwrap();
    assert_eq!(
        rows(run),
        vec![
            row("Main / Main / rung 1", "Coil", Access::Write, "#run"),
            row("Main / Main / rung 3 / line 2", "", Access::Read, "#run"),
            row("Main / Main / rung 4 / line 1", "A", Access::Read, "#run"),
        ]
    );
    // STL: the operation says whether its operand is read or written. A
    // marked name is kept, a bare word is kept only when it is declared, and
    // mnemonics are not tags.
    assert_eq!(
        index.lookup("#undeclared_temp").unwrap().references[0].access,
        Access::Write
    );
    assert_eq!(
        index.lookup_in("Main", "latched").unwrap().references.len(),
        2
    );
    for word in ["A", "AN", "L"] {
        assert!(index.lookup(word).is_none(), "{word}");
    }

    // The contacts wired into the flip-flop's pins are its conditions, and
    // so is the contact in front of it.
    let latched = index.turns_on("#latched");
    assert_eq!(latched.len(), 1);
    let tags: Vec<&str> = latched[0]
        .conditions
        .iter()
        .map(|c| c.tags[0].as_str())
        .collect();
    assert_eq!(tags, vec!["Start", "Start", "Stop_Button"]);
    let driven = index.drives("\"Stop_Button\"");
    let outputs: Vec<&str> = driven[0]
        .outputs
        .iter()
        .map(|o| o.instruction.as_str())
        .collect();
    assert_eq!(outputs, vec!["Rs", "Coil"]);

    // Calls from the SCL network; the REGION title is not code.
    let calls: Vec<(&str, CallKind)> = index
        .call_graph()
        .calls
        .iter()
        .map(|c| (c.name.as_str(), c.kind))
        .collect();
    assert_eq!(
        calls,
        vec![
            ("\"Scale\"", CallKind::Program),
            ("\"Elsewhere\"", CallKind::Unresolved)
        ]
    );
    assert_eq!(
        index
            .call_graph()
            .routines
            .iter()
            .find(|n| n.routine == "Main")
            .unwrap()
            .entry,
        Some(EntryKind::OrganizationBlock)
    );
    assert!(index.lookup("Elsewhere").is_none());
    assert!(index
        .lookup("Scale")
        .is_none_or(|e| e.declaration.is_none()));
}

#[test]
fn search_ranks_names_first() {
    let index = build(&logix_project());
    let hits = index.search("motor1");
    let top: Vec<(HitKind, &str)> = hits
        .iter()
        .take(3)
        .map(|h| (h.kind, h.text.as_str()))
        .collect();
    // Tags that start with the word, shortest first; equal ones in project order.
    assert_eq!(
        top,
        vec![
            (HitKind::Tag, "Motor1_Run_Cmd"),
            (HitKind::Tag, "Motor1_Faulted"),
            (HitKind::Tag, "Motor1_StartDelay"),
        ]
    );
    assert!(hits.windows(2).all(|pair| pair[0].score >= pair[1].score));
    // Logic hits come too, after the names.
    assert!(hits.iter().any(|h| h.kind == HitKind::Logic));
    let first_logic = hits.iter().position(|h| h.kind == HitKind::Logic).unwrap();
    assert!(hits
        .iter()
        .take(first_logic)
        .all(|h| h.kind != HitKind::Logic));

    // An exact name beats a longer one that contains it.
    let exact = index.search("step");
    assert_eq!(
        (exact[0].kind, exact[0].text.as_str()),
        (HitKind::Tag, "Step")
    );
    assert_eq!(exact[0].location, Location::project().with_detail("Step"));

    // A word inside a name, at a word start.
    let inside = index.search("faulted");
    assert_eq!(inside[0].text, "Motor1_Faulted");
    assert_eq!(inside[0].detail.as_deref(), Some("Motor 1 fault latch"));
}

#[test]
fn search_finds_descriptions_comments_routines_and_text() {
    let index = build(&logix_project());

    let by_description = index.search("push button");
    assert_eq!(by_description[0].text, "Start_PB");
    assert_eq!(by_description[0].matched, HitField::Detail);

    let comment = index.search("seal-in");
    assert_eq!(comment[0].kind, HitKind::Comment);
    assert_eq!(
        comment[0].location,
        Location::routine("MainProgram", "Motor_Control").with_rung(0)
    );
    assert_eq!(comment[0].text, "Start/stop seal-in for motor 1.");

    let title = index.search("overspeed");
    assert_eq!(
        (title[0].kind, title[0].location.rung),
        (HitKind::Comment, Some(3))
    );

    let routine = index.search("motor_control");
    assert_eq!(
        (routine[0].kind, routine[0].text.as_str()),
        (HitKind::Name, "Motor_Control")
    );
    assert_eq!(
        routine[0].location,
        Location::routine("MainProgram", "Motor_Control")
    );
    let by_routine_description = index.search("commissioning");
    assert_eq!(by_routine_description[0].text, "Orphan");

    let only_names = index.search_with(
        "latch",
        &SearchOptions {
            kinds: Some(vec![HitKind::Name]),
            ..SearchOptions::default()
        },
    );
    let names: Vec<(&str, Option<&str>)> = only_names
        .iter()
        .map(|h| (h.text.as_str(), h.location.detail.as_deref()))
        .collect();
    assert_eq!(names, vec![("FaultLatch", None)]);
    assert_eq!(
        index.search("recipestep")[0].location.detail.as_deref(),
        Some("data type")
    );
    assert_eq!(
        index.search("maintask")[0].location.detail.as_deref(),
        Some("task")
    );

    let text = index.search("too high");
    assert_eq!(text[0].kind, HitKind::Text);
    assert_eq!(
        text[0].location,
        Location::routine("MainProgram", "Calc").with_line(8)
    );

    let logic = index.search_with(
        "OTL(",
        &SearchOptions {
            kinds: Some(vec![HitKind::Logic]),
            ..SearchOptions::default()
        },
    );
    assert_eq!(logic.len(), 1);
    assert_eq!(logic[0].location.rung, Some(3));
}

#[test]
fn search_words_must_all_match_and_limits_hold() {
    let index = build(&logix_project());
    // Both words, in any order, in name or description.
    let both = index.search("command motor");
    assert_eq!(both[0].text, "Motor1_Run_Cmd");
    assert!(index.search("motor zebra").is_empty());
    assert!(index.search("").is_empty());
    assert!(index.search("   ").is_empty());
    assert!(index.search("no_such_thing_anywhere").is_empty());

    // A member finds its base tag.
    let member = index.search("Motor1_StartDelay.DN");
    assert!(member
        .iter()
        .any(|h| h.kind == HitKind::Tag && h.text == "Motor1_StartDelay"));
    assert!(member.iter().any(|h| h.kind == HitKind::Logic));

    let limited = index.search_with(
        "o",
        &SearchOptions {
            limit: 3,
            kinds: None,
        },
    );
    assert_eq!(limited.len(), 3);
    let all = index.search_with(
        "o",
        &SearchOptions {
            limit: usize::MAX,
            kinds: None,
        },
    );
    assert!(all.len() > 3);
    assert_eq!(&all[..3], &limited[..]);
    assert!(index
        .search_with(
            "o",
            &SearchOptions {
                limit: 0,
                kinds: None
            }
        )
        .is_empty());
    // A long query is cut to its first words, not refused.
    assert!(!index.search(&"motor ".repeat(500)).is_empty());
}

#[test]
fn hover_card() {
    let index = build(&logix_project());
    let card = index.card("motor1_faulted").unwrap();
    assert_eq!(card.name, "Motor1_Faulted");
    assert_eq!(
        card.declaration.as_ref().unwrap().description.as_deref(),
        Some("Motor 1 fault latch")
    );
    assert_eq!(
        (card.uses, card.reads, card.writes, card.unknown),
        (4, 1, 1, 2)
    );
    assert_eq!(card.writer_count, 1);
    assert_eq!(card.turned_on_by.len(), 1);
    assert_eq!(card.turned_on_by[0].instruction, "OTL");
    assert_eq!(card.drives, 1);
    assert!(index.card("Nobody").is_none());
}

#[test]
fn names_declared_twice_are_reported() {
    let mut project = logix_project();
    project.controller.tags.push(tag("START_PB", "DINT"));
    program(&mut project, "Second")
        .tags
        .push(Tag::new("local_flag", "BOOL"));
    let index = build(&project);
    let codes: Vec<(&str, String)> = index
        .diagnostics()
        .iter()
        .map(|d| (d.code.as_str(), d.location.to_string()))
        .collect();
    assert_eq!(
        codes,
        vec![
            ("duplicate-tag-name", "START_PB".to_string()),
            ("duplicate-tag-name", "Second / local_flag".to_string())
        ]
    );
    // The first declaration stands.
    assert_eq!(
        index
            .lookup("start_pb")
            .unwrap()
            .declaration
            .as_ref()
            .unwrap()
            .data_type,
        "BOOL"
    );
    assert_eq!(index.lookup_all("Start_PB").len(), 1);
}

#[test]
fn tags_are_listed_by_name() {
    let index = build(&logix_project());
    let listed: Vec<&str> = index.tags().iter().map(|t| t.name.as_str()).collect();
    let mut sorted = listed.clone();
    sorted.sort_by_key(|name| name.to_lowercase());
    assert_eq!(listed, sorted);
    assert_eq!(index.len(), listed.len());
    assert!(!index.is_empty());
    assert_eq!(listed.iter().filter(|n| **n == "Local_Flag").count(), 2);
}

#[test]
fn a_partial_export_says_so() {
    let mut project = logix_project();
    project.source.export = ExportKind::Partial("Routine".into());
    assert!(build(&project).usage().partial);
}

#[test]
fn results_are_json() {
    let index = build(&logix_project());

    let whole = serde_json::to_value(&index).unwrap();
    assert_eq!(whole["version"], XREF_VERSION);
    assert_eq!(whole["tags"].as_array().unwrap().len(), index.len());
    assert!(whole["call_graph"]["calls"].as_array().unwrap().len() >= 3);
    assert!(whole["diagnostics"].as_array().unwrap().is_empty());

    let entry = index.lookup("Motor1_Run_Cmd").unwrap();
    let json = serde_json::to_value(entry).unwrap();
    assert_eq!(json["name"], "Motor1_Run_Cmd");
    assert_eq!(json["declaration"]["data_type"], "BOOL");
    assert_eq!(json["references"][1]["access"], "write");
    assert_eq!(json["references"][1]["instruction"], "OTE");
    assert_eq!(json["references"][1]["location"]["rung"], 0);
    assert_eq!(json["references"][1]["role"], "action");
    let back: TagEntry = serde_json::from_value(json).unwrap();
    assert_eq!(&back, entry);

    // An entry written by an older shape, with fields missing, still loads.
    let old: TagEntry = serde_json::from_str(
        r#"{"name":"X","declaration":{"name":"X","data_type":"BOOL","description":null,"scope":{}},
            "references":[{"operand":"X","location":{},"instruction":"XIC","access":"read","context":"XIC(X)"}]}"#,
    )
    .unwrap();
    assert_eq!(old.references[0].role, Role::Block);

    fn round_trip<
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    >(
        value: &T,
    ) {
        let text = serde_json::to_string(value).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), value);
    }
    round_trip(&index.search("motor"));
    round_trip(&index.usage());
    round_trip(index.call_graph());
    round_trip(&index.turns_on("Motor1_Faulted"));
    round_trip(&index.drives("Motor1_Run_Cmd"));
    round_trip(&index.card("Motor1_Run_Cmd"));

    let hit = serde_json::to_value(&index.search("seal-in")[0]).unwrap();
    assert_eq!(hit["kind"], "comment");
    assert_eq!(hit["matched"], "text");
    let call = serde_json::to_value(&index.call_graph().calls[1]).unwrap();
    assert_eq!(call["kind"], "unresolved");
}

#[test]
fn building_is_repeatable() {
    let project = logix_project();
    assert_eq!(build(&project), build(&project));
    assert_eq!(
        serde_json::to_string(&build(&project)).unwrap(),
        serde_json::to_string(&build(&project.clone())).unwrap()
    );
}
