//! Golden tests for canonical text version 1.
//!
//! These pin the exact bytes and SHA-256 values. If one fails, the canonical
//! format changed: either undo the change, or raise `CANONICAL_VERSION`, say
//! so in the module's doc comment, and only then update the expected values.

use rung_model::*;

fn xic(tag: &str) -> Node {
    Instruction::new("XIC")
        .operand(tag)
        .with_role(Role::Condition)
        .with_symbol(Symbol::NO_CONTACT)
        .into()
}

fn xio(tag: &str) -> Node {
    Instruction::new("XIO")
        .operand(tag)
        .with_role(Role::Condition)
        .with_symbol(Symbol::NC_CONTACT)
        .into()
}

fn ote(tag: &str) -> Node {
    Instruction::new("OTE")
        .operand(tag)
        .with_role(Role::Action)
        .with_symbol(Symbol::COIL)
        .into()
}

/// A small project shaped like tests/fixtures/handwritten/rockwell_minimal.L5X.
pub fn sample_project() -> Project {
    let mut project = Project::new(
        SourceFormat::RockwellL5x,
        Convention::Rockwell,
        "rockwell-l5x",
    );
    project.source.file_name = Some("Motor_Demo.L5X".into());
    project.source.software_version = Some("33.00".into());
    project
        .source
        .properties
        .insert("ExportDate".into(), "Mon Nov 30 15:20:00 2026".into());

    let controller = &mut project.controller;
    controller.name = "Motor_Demo".into();
    controller.description = Some("Motor start/stop demo".into());
    controller.processor = Some("1756-L83E".into());
    controller.revision = Some("33.11".into());
    controller
        .config
        .insert("ChangesToDetect".into(), "16#ffff_ffff_ffff_ffff".into());

    controller.tags = vec![
        Tag::new("Start_PB", "BOOL")
            .with_usage(TagUsage::Global)
            .with_description("Start pushbutton"),
        Tag::new("Motor1_StartDelay", "TIMER").with_usage(TagUsage::Global),
        Tag {
            constant: true,
            initial_value: Some("60.0".into()),
            ..Tag::new("Speed_Max", "REAL").with_usage(TagUsage::Global)
        },
    ];

    controller.data_types = vec![DataType {
        name: "MotorData".into(),
        members: vec![
            Tag::new("Speed", "REAL").with_usage(TagUsage::Member),
            Tag {
                dimensions: Some("4".into()),
                ..Tag::new("Faults", "DINT").with_usage(TagUsage::Member)
            },
        ],
        ..DataType::default()
    }];

    controller.add_ons = vec![AddOn {
        name: "FaultLatch".into(),
        revision: Some("1.0".into()),
        parameters: vec![
            Tag::new("Trip", "BOOL").with_usage(TagUsage::Input),
            Tag::new("Latched", "BOOL").with_usage(TagUsage::Output),
        ],
        routines: vec![Routine::ladder(
            "Logic",
            vec![Rung::ladder(
                0,
                Node::series(vec![
                    xic("Trip"),
                    Instruction::new("OTL")
                        .operand("Latched")
                        .with_symbol(Symbol::SET_COIL)
                        .into(),
                ]),
            )],
        )],
        ..AddOn::default()
    }];

    let seal_in = Rung::ladder(
        0,
        Node::series(vec![
            Node::parallel(vec![xic("Start_PB"), xic("Motor1_Run_Cmd")]),
            xic("Stop_PB_OK"),
            Node::parallel(vec![xic("Guard_Closed"), xic("Guard_Bypass_Key")]),
            xio("Motor1_Faulted"),
            ote("Motor1_Run_Cmd"),
        ]),
    )
    .with_comment("Start/stop seal-in.");
    let timer = Rung::ladder(
        1,
        Node::series(vec![
            xic("Motor1_Run_Cmd"),
            Instruction::new("TON")
                .operand("Motor1_StartDelay")
                .operand("?")
                .operand("?")
                .into(),
        ]),
    );
    let speed = Rung::ladder(
        2,
        Node::series(vec![
            xic("Motor1_Run"),
            Node::parallel(vec![
                Instruction::new("MOV")
                    .operand("Speed_SP")
                    .operand("Speed_Ref")
                    .into(),
                Node::series(vec![
                    Instruction::new("GRT")
                        .operand("Speed_SP")
                        .operand("Speed_Max")
                        .into(),
                    ote("Speed_High_Alarm"),
                ]),
            ]),
        ]),
    );

    let mut program = Program::new("MainProgram");
    program.main_routine = Some("MainRoutine".into());
    program.tags = vec![Tag::new("Motor1_Run_Last", "BOOL").with_usage(TagUsage::Local)];
    program.routines = vec![
        Routine::ladder(
            "MainRoutine",
            vec![Rung::ladder(0, Instruction::new("JSR").operand("Motor_Control").operand("0").into())],
        ),
        Routine::ladder("Motor_Control", vec![seal_in, timer, speed]),
        Routine::structured_text(
            "Motor_Stats",
            "IF Motor1_Run AND NOT Motor1_Run_Last THEN\r\n    Motor1_Starts := Motor1_Starts + 1;\r\nEND_IF;\r\n",
        ),
    ];
    controller.programs = vec![program];

    controller.tasks = vec![Task {
        name: "MainTask".into(),
        kind: TaskKind::Continuous,
        priority: Some("10".into()),
        watchdog: Some("500".into()),
        programs: vec!["MainProgram".into()],
        ..Task::default()
    }];

    project.diagnose(Diagnostic::info(
        "sample",
        Location::project(),
        "Built in a test.",
    ));
    project
}

const EXPECTED_TEXT: &str = "\
rung-canonical/1 project
controller Motor_Demo processor=1756-L83E revision=33.11
  config ChangesToDetect=16#ffff_ffff_ffff_ffff
datatype MotorData kind=struct
  member Speed type=REAL usage=member
  member Faults type=DINT dims=4 usage=member
aoi FaultLatch revision=1.0
  param Trip type=BOOL usage=input
  param Latched type=BOOL usage=output
  routine Logic
    logic ladder
    rung XIC(Trip) OTL(Latched)
tag Motor1_StartDelay type=TIMER usage=global
tag Speed_Max type=REAL usage=global constant init=60.0
tag Start_PB type=BOOL usage=global
program MainProgram kind=program main=MainRoutine
  tag Motor1_Run_Last type=BOOL usage=local
  routine MainRoutine
    logic ladder
    rung JSR(Motor_Control,0)
  routine Motor_Control
    logic ladder
    rung [XIC(Start_PB),XIC(Motor1_Run_Cmd)] XIC(Stop_PB_OK) [XIC(Guard_Closed),XIC(Guard_Bypass_Key)] XIO(Motor1_Faulted) OTE(Motor1_Run_Cmd)
    rung XIC(Motor1_Run_Cmd) TON(Motor1_StartDelay,?,?)
    rung XIC(Motor1_Run) [MOV(Speed_SP,Speed_Ref),GRT(Speed_SP,Speed_Max) OTE(Speed_High_Alarm)]
  routine Motor_Stats
    logic st
    text
    | IF Motor1_Run AND NOT Motor1_Run_Last THEN
    |     Motor1_Starts := Motor1_Starts + 1;
    | END_IF;
task MainTask kind=continuous priority=10 watchdog=500
  run MainProgram
";

#[test]
fn project_text_is_pinned() {
    assert_eq!(sample_project().canonical_text(), EXPECTED_TEXT);
}

#[test]
fn fingerprints_are_pinned() {
    let project = sample_project();
    assert_eq!(
        project.fingerprint().as_str(),
        "58880ae64fb5983320157cc2c88b6f7d0d6a1fb46109d9b6a7c3405f7f11ff01"
    );
    assert_eq!(
        project.fingerprint().as_str(),
        sha256_hex(EXPECTED_TEXT.as_bytes())
    );

    let routine = project.controller.programs[0]
        .routine("Motor_Control")
        .unwrap();
    assert_eq!(
        routine.fingerprint().as_str(),
        "a7cfd25376af18a8b5cc7e50cb41e5d7005363f382a1eef7d0eb65021c499208"
    );

    let rung = &routine.rungs()[1];
    assert_eq!(
        rung.canonical_line(),
        "XIC(Motor1_Run_Cmd) TON(Motor1_StartDelay,?,?)"
    );
    assert_eq!(
        rung.fingerprint().as_str(),
        "3e157914155a9f55a997758a292e33034c5ee556e9093b4a63d40ccf1daaad9b"
    );
    assert_eq!(
        rung.fingerprint().as_str(),
        sha256_hex(b"rung-canonical/1 rung\nXIC(Motor1_Run_Cmd) TON(Motor1_StartDelay,?,?)\n")
    );
}

#[test]
fn text_is_deterministic_and_order_insensitive_where_it_should_be() {
    let a = sample_project();
    let mut b = sample_project();
    b.controller.tags.reverse();
    b.controller.programs[0].routines.reverse();
    b.source
        .properties
        .insert("ExportDate".into(), "Tue Dec 01 08:00:00 2026".into());
    b.source.file_name = Some("renamed.L5X".into());
    b.diagnostics.clear();
    b.controller.description = None;
    assert_eq!(a.canonical_text(), b.canonical_text());
    assert_eq!(a.fingerprint(), b.fingerprint());
}

#[test]
fn logic_changes_change_the_fingerprint() {
    let a = sample_project();

    let mut rung_order = sample_project();
    if let RoutineBody::Rungs(rungs) = &mut rung_order.controller.programs[0].routines[1].body {
        rungs.swap(0, 1);
    }
    assert_ne!(a.fingerprint(), rung_order.fingerprint());

    let mut schedule = sample_project();
    schedule.controller.tasks[0].programs.push("Other".into());
    assert_ne!(a.fingerprint(), schedule.fingerprint());

    let mut tag_type = sample_project();
    tag_type.controller.tags[0].data_type = "DINT".into();
    assert_ne!(a.fingerprint(), tag_type.fingerprint());

    let mut constant = sample_project();
    constant.controller.tags[2].initial_value = Some("61.0".into());
    assert_ne!(a.fingerprint(), constant.fingerprint());
}

#[test]
fn inserting_a_rung_leaves_the_others_alone() {
    let project = sample_project();
    let routine = project.controller.programs[0]
        .routine("Motor_Control")
        .unwrap();
    let before: Vec<Fingerprint> = routine.rungs().iter().map(Rung::fingerprint).collect();
    let mut rungs = routine.rungs().to_vec();
    rungs.insert(0, Rung::ladder(0, Instruction::new("NOP").into()));
    for (number, rung) in rungs.iter_mut().enumerate() {
        rung.number = number as u32;
    }
    let after: Vec<Fingerprint> = rungs.iter().map(Rung::fingerprint).collect();
    assert_eq!(&after[1..], &before[..]);
}

#[test]
fn unicode_is_normalised() {
    let composed = Rung::ladder(0, xic("Caf\u{e9}"));
    let decomposed = Rung::ladder(0, xic("Cafe\u{301}"));
    assert_eq!(composed.canonical_line(), "XIC(Caf\u{e9})");
    assert_eq!(composed.fingerprint(), decomposed.fingerprint());
}

#[test]
fn json_round_trip() {
    let project = sample_project();
    let json = serde_json::to_string_pretty(&project).unwrap();
    let back: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(back, project);
    assert_eq!(back.fingerprint(), project.fingerprint());
    assert!(json.contains("\"model_version\": 1"));
    assert!(json.contains("\"convention\": \"rockwell\""));
    assert!(json.contains("\"series\""));
}

#[test]
fn json_tolerates_missing_fields() {
    let project: Project = serde_json::from_str(r#"{"controller":{"name":"X"}}"#).unwrap();
    assert_eq!(project.controller.name, "X");
    assert_eq!(project.model_version, MODEL_VERSION);
}

#[test]
fn find_routines_by_name() {
    let project = sample_project();
    assert_eq!(project.routines().len(), 4);
    assert_eq!(project.rung_count(), 5);
    assert_eq!(project.find_routines("Motor_Control").len(), 1);
    assert_eq!(project.find_routines("motor_control").len(), 1);
    assert_eq!(project.find_routines("MainProgram/Motor_Stats").len(), 1);
    assert!(project.find_routines("FaultLatch.Logic")[0].in_add_on);
    assert!(project.find_routines("Nope").is_empty());
}
