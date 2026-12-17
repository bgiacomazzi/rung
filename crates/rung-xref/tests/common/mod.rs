//! Test projects, built in code.
#![allow(dead_code)]

use rung_model::*;

/// A small Logix instruction table, enough for the test rungs. Operands get
/// their access from it and are otherwise left unclassified, as a reader
/// with no better knowledge would leave them.
pub(crate) fn logix() -> InstructionSet {
    let mut set = InstructionSet::case_insensitive();
    set.register(InstructionInfo::new(
        "XIC",
        Role::Condition,
        Symbol::NO_CONTACT,
    ));
    set.register(InstructionInfo::new(
        "XIO",
        Role::Condition,
        Symbol::NC_CONTACT,
    ));
    set.register(InstructionInfo::new("OTE", Role::Action, Symbol::COIL).writes(&[0]));
    set.register(InstructionInfo::new("OTL", Role::Action, Symbol::SET_COIL).writes(&[0]));
    set.register(InstructionInfo::new("OTU", Role::Action, Symbol::RESET_COIL).writes(&[0]));
    set.register(InstructionInfo::new("MOV", Role::Action, Symbol::Box).writes(&[1]));
    set.alias("MOVE", "MOV");
    set.register(InstructionInfo::new("GRT", Role::Condition, Symbol::Box));
    set.register(InstructionInfo::new("JMP", Role::Action, Symbol::Jump));
    set.register(InstructionInfo::new("LBL", Role::Condition, Symbol::Label));
    set
}

pub(crate) fn ins(mnemonic: &str, operands: &[&str]) -> Node {
    logix().instruction(mnemonic, operands).into()
}

/// A timer: the structure is read and written, preset and accumulator are
/// placeholders.
pub(crate) fn ton(timer: &str) -> Node {
    Instruction::new("TON")
        .with_role(Role::Action)
        .with_operand(
            Operand::positional(timer)
                .with_kind(OperandKind::Tag)
                .with_access(Access::ReadWrite),
        )
        .with_operand(Operand::positional("?").with_kind(OperandKind::Placeholder))
        .with_operand(Operand::positional("?").with_kind(OperandKind::Placeholder))
        .into()
}

pub(crate) fn jsr(routine: &str) -> Node {
    Instruction::new("JSR")
        .with_role(Role::Action)
        .with_operand(
            Operand::positional(routine)
                .with_kind(OperandKind::Name)
                .with_access(Access::Read),
        )
        .with_operand(
            Operand::positional("0")
                .with_kind(OperandKind::Literal)
                .with_access(Access::Read),
        )
        .into()
}

pub(crate) fn cmp(expression: &str) -> Node {
    Instruction::new("CMP")
        .with_role(Role::Condition)
        .with_operand(
            Operand::positional(expression)
                .with_kind(OperandKind::Expression)
                .with_access(Access::Read),
        )
        .into()
}

pub(crate) fn series(nodes: Vec<Node>) -> Node {
    Node::series(nodes)
}

pub(crate) fn parallel(legs: Vec<Node>) -> Node {
    Node::parallel(legs)
}

pub(crate) fn tag(name: &str, data_type: &str) -> Tag {
    Tag::new(name, data_type).with_usage(TagUsage::Global)
}

/// The Logix test project.
///
/// ```text
/// MainProgram (main routine Main)
///   Main            0  JSR(Motor_Control,0)
///                   1  JSR(Missing,0)
///   Motor_Control   0  [XIC(Start_PB),XIC(Motor1_Run_Cmd)] XIO(Motor1_Faulted) OTE(Motor1_Run_Cmd)
///                   1  XIC(Motor1_Run_Cmd) TON(Motor1_StartDelay,?,?)
///                   2  XIC(Motor1_StartDelay.DN) [OTE(At_Speed),XIC(Local_Flag) MOV(Speed_SP,Recipe[Step].Speed)]
///                   3  CMP(Speed_Ref > Speed_SP + 100) OTL(Motor1_Faulted)
///                   4  XIC(Start_Alias) FaultLatch(Latch1,Motor1_Faulted,Horn)
///   Calc (ST)       see `CALC`
///   Orphan          0  XIC(Local_Flag) OTE(Local_Flag)
/// Second
///   Main            0  XIC(Local_Flag) OTE(\MainProgram.Local_Flag)
/// ```
pub(crate) fn logix_project() -> Project {
    let mut project = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "test");
    let c = &mut project.controller;
    c.name = "Line1".into();
    c.tags = vec![
        tag("Start_PB", "BOOL").with_description("Start push button"),
        tag("Motor1_Run_Cmd", "BOOL").with_description("Motor 1 run command"),
        tag("Motor1_Faulted", "BOOL").with_description("Motor 1 fault latch"),
        tag("Motor1_StartDelay", "TIMER")
            .with_description("Delay before the motor counts as running"),
        tag("Speed_SP", "DINT").with_description("Speed setpoint"),
        tag("Speed_Ref", "DINT"),
        tag("Recipe", "RecipeStep"),
        tag("Step", "DINT"),
        tag("Total", "DINT"),
        tag("Values", "DINT"),
        tag("Count", "DINT"),
        tag("Latch1", "FaultLatch"),
        tag("Horn", "BOOL"),
        tag("Spare_Run", "BOOL").with_description("Spare, not wired"),
        Tag {
            kind: TagKind::Alias,
            alias_for: Some("Start_PB".into()),
            ..tag("Start_Alias", "BOOL")
        },
        Tag {
            kind: TagKind::Alias,
            alias_for: Some("Horn".into()),
            ..tag("Horn_Alias", "BOOL")
        },
        Tag {
            constant: true,
            ..tag("Max_Speed", "DINT")
        },
    ];
    c.data_types = vec![DataType {
        name: "RecipeStep".into(),
        description: Some("One step of a recipe".into()),
        members: vec![Tag::new("Speed", "DINT")],
        ..DataType::default()
    }];
    c.add_ons = vec![AddOn {
        name: "FaultLatch".into(),
        description: Some("Latches a fault until reset".into()),
        parameters: vec![
            Tag::new("Trip", "BOOL").with_usage(TagUsage::Input),
            Tag::new("Out", "BOOL").with_usage(TagUsage::Output),
        ],
        local_tags: vec![Tag::new("Held", "BOOL").with_usage(TagUsage::Local)],
        routines: vec![Routine::ladder(
            "Logic",
            vec![Rung::ladder(
                0,
                series(vec![
                    parallel(vec![ins("XIC", &["Trip"]), ins("XIC", &["Held"])]),
                    ins("OTE", &["Held"]),
                    ins("OTE", &["Out"]),
                ]),
            )],
        )],
        ..AddOn::default()
    }];

    let motor_control = Routine::ladder(
        "Motor_Control",
        vec![
            Rung::ladder(
                0,
                series(vec![
                    parallel(vec![
                        ins("XIC", &["Start_PB"]),
                        ins("XIC", &["Motor1_Run_Cmd"]),
                    ]),
                    ins("XIO", &["Motor1_Faulted"]),
                    ins("OTE", &["Motor1_Run_Cmd"]),
                ]),
            )
            .with_comment("Start/stop seal-in for motor 1."),
            Rung::ladder(
                1,
                series(vec![
                    ins("XIC", &["Motor1_Run_Cmd"]),
                    ton("Motor1_StartDelay"),
                ]),
            ),
            Rung::ladder(
                2,
                series(vec![
                    ins("XIC", &["Motor1_StartDelay.DN"]),
                    parallel(vec![
                        ins("OTE", &["At_Speed"]),
                        series(vec![
                            ins("XIC", &["Local_Flag"]),
                            ins("MOV", &["Speed_SP", "Recipe[Step].Speed"]),
                        ]),
                    ]),
                ]),
            )
            .with_comment("Up to speed: load the recipe speed."),
            Rung::ladder(
                3,
                series(vec![
                    cmp("Speed_Ref > Speed_SP + 100"),
                    ins("OTL", &["Motor1_Faulted"]),
                ]),
            )
            .with_title("Overspeed"),
            Rung::ladder(
                4,
                series(vec![
                    ins("XIC", &["Start_Alias"]),
                    ins("FaultLatch", &["Latch1", "Motor1_Faulted", "Horn"]),
                ]),
            ),
        ],
    );
    let main = Routine::ladder(
        "Main",
        vec![
            Rung::ladder(0, jsr("Motor_Control")),
            Rung::ladder(1, jsr("Missing")),
        ],
    );
    let calc = Routine::structured_text("Calc", CALC);
    let orphan = Routine {
        description: Some("Left over from commissioning".into()),
        ..Routine::ladder(
            "Orphan",
            vec![Rung::ladder(
                0,
                series(vec![
                    ins("XIC", &["Local_Flag"]),
                    ins("OTE", &["Local_Flag"]),
                ]),
            )],
        )
    };
    c.programs = vec![
        Program {
            main_routine: Some("Main".into()),
            tags: vec![Tag::new("Local_Flag", "BOOL")
                .with_usage(TagUsage::Local)
                .with_description("First program's flag")],
            routines: vec![main, motor_control, calc, orphan],
            ..Program::new("MainProgram")
        },
        Program {
            main_routine: Some("Main".into()),
            tags: vec![Tag::new("Local_Flag", "BOOL").with_usage(TagUsage::Local)],
            routines: vec![Routine::ladder(
                "Main",
                vec![Rung::ladder(
                    0,
                    series(vec![
                        ins("XIC", &["Local_Flag"]),
                        ins("OTE", &["\\MainProgram.Local_Flag"]),
                    ]),
                )],
            )],
            ..Program::new("Second")
        },
    ];
    c.tasks = vec![Task {
        name: "MainTask".into(),
        programs: vec!["MainProgram".into(), "Second".into()],
        ..Task::default()
    }];
    project
}

/// Structured text of the `Calc` routine. Line numbers matter to the tests.
pub(crate) const CALC: &str = "\
// Totals. Motor1_Run_Cmd is named here only in a comment.
Total := 0;
FOR Step := 0 TO Count - 1 DO
    Total := Total + Values[Step];
END_FOR;
IF Total > Max_Speed THEN
    Speed_SP := Max_Speed; (* Speed_Ref := 0; *)
    Message := 'Speed_Ref too high';
END_IF;
JSR(Orphan_Not_Here);
FaultLatch(Latch1, Motor1_Faulted, Horn_Alias);
";

pub(crate) fn program<'a>(project: &'a mut Project, name: &str) -> &'a mut Program {
    project
        .controller
        .programs
        .iter_mut()
        .find(|p| p.name == name)
        .unwrap()
}
