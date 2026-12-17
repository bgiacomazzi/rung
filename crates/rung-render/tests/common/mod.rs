//! Test trees built in code, and a small snapshot helper.
//!
//! The Rockwell project is a reactor, R-201. Nothing here reads a vendor file.

#![allow(dead_code)]

use rung_diff::{
    Category, Change, ChangeKind, LinePair, MarkState, NodeMark, NumberedLine, ProjectDiff,
    RungPair, RungSide, Side, Subject, DIFF_VERSION,
};
use rung_model::*;
use std::path::PathBuf;

pub(crate) fn xic(tag: &str) -> Node {
    Instruction::new("XIC")
        .operand(tag)
        .with_role(Role::Condition)
        .with_symbol(Symbol::NO_CONTACT)
        .into()
}

pub(crate) fn xio(tag: &str) -> Node {
    Instruction::new("XIO")
        .operand(tag)
        .with_role(Role::Condition)
        .with_symbol(Symbol::NC_CONTACT)
        .into()
}

pub(crate) fn ote(tag: &str) -> Node {
    Instruction::new("OTE")
        .operand(tag)
        .with_role(Role::Action)
        .with_symbol(Symbol::COIL)
        .into()
}

pub(crate) fn otl(tag: &str) -> Node {
    Instruction::new("OTL")
        .operand(tag)
        .with_role(Role::Action)
        .with_symbol(Symbol::SET_COIL)
        .into()
}

pub(crate) fn otu(tag: &str) -> Node {
    Instruction::new("OTU")
        .operand(tag)
        .with_role(Role::Action)
        .with_symbol(Symbol::RESET_COIL)
        .into()
}

pub(crate) fn ons(tag: &str) -> Node {
    Instruction::new("ONS")
        .operand(tag)
        .with_role(Role::Condition)
        .with_symbol(Symbol::Inline)
        .into()
}

pub(crate) fn boxed(mnemonic: &str, operands: &[&str]) -> Node {
    let mut instruction = Instruction::new(mnemonic).with_role(Role::Action);
    for operand in operands {
        let kind = if *operand == "?" {
            OperandKind::Placeholder
        } else if operand.parse::<f64>().is_ok() {
            OperandKind::Literal
        } else {
            OperandKind::Tag
        };
        instruction = instruction.with_operand(Operand::positional(*operand).with_kind(kind));
    }
    instruction.into()
}

pub(crate) fn ton(timer: &str, preset: &str) -> Node {
    boxed("TON", &[timer, preset, "0"])
}

/// The interlock rungs of the Rockwell project.
pub(crate) fn interlock_rungs() -> Vec<Rung> {
    vec![
        Rung::ladder(
            12,
            Node::series(vec![
                xic("M201_Start_Req"),
                Node::parallel(vec![xic("LSL2010_Level_OK"), xic("M201_Maint_Bypass")]),
                xio("M201_Overload"),
                ote("M201_Run_Permit"),
            ]),
        )
        .with_comment("Agitator M-201 run permissive"),
        Rung::ladder(
            13,
            Node::series(vec![
                xic("R201_Heat_Req"),
                xio("R201_Steam_Trip"),
                xic("XV2016_Vent_Closed"),
                ote("XV2014_Cmd"),
            ]),
        )
        .with_comment("Jacket steam valve XV-2014 command"),
        Rung::ladder(
            14,
            Node::series(vec![xic("TT2011_HiHi"), ton("R201_HiHi_Dly", "2000")]),
        )
        .with_comment("High-high temperature must hold for 2 s before the trip"),
        Rung::ladder(
            15,
            Node::series(vec![
                Node::parallel(vec![
                    xic("R201_HiHi_Dly.DN"),
                    Node::series(vec![xic("R201_Steam_Trip"), xio("R201_Trip_Reset")]),
                ]),
                ote("R201_Steam_Trip"),
            ]),
        )
        .with_comment("Steam trip, held until reset"),
        Rung::ladder(
            16,
            Node::series(vec![
                xic("XV2016_Open_Cmd"),
                xio("XV2016_Open_FB"),
                ton("XV2016_FB_Tmr", "5000"),
            ]),
        )
        .with_comment("Vent valve feedback alarm"),
        Rung::ladder(
            17,
            Node::series(vec![xic("XV2016_FB_Tmr.DN"), otl("XV2016_FB_Alarm")]),
        ),
    ]
}

pub(crate) const TEMP_CTL: &str = "// jacket temperature cascade\nTIC2011.SP := Recipe.Temp_SP;\nTIC2011.SP_HiLim := 138.0;\nIF R201_Steam_Trip THEN\n    XV2014_Cmd := FALSE;\n    TIC2011.Mode := MANUAL;\n    TIC2011.CV := 0.0;\nEND_IF;\nPIDE(TIC2011);";

/// A Rockwell project with ladder, structured text, an opaque routine, a
/// task, tags, a data type, an Add-On Instruction and a reader note.
pub(crate) fn rockwell_project() -> Project {
    let mut project = Project::new(
        SourceFormat::RockwellL5x,
        Convention::Rockwell,
        "rockwell-l5x",
    );
    project.source.file_name = Some("RX02_Reactor.L5X".into());
    project.source.software = Some("Logix Designer".into());
    project.source.software_version = Some("36.00".into());
    project.source.omitted = Omitted {
        tag_values: 318,
        timestamps: 2,
    };
    project.controller.name = "PLC_RX_02".into();
    project.controller.processor = Some("1756-L83E".into());
    project.controller.revision = Some("36.11".into());
    project.controller.tags = vec![
        Tag::new("TT2011_HiHi", "BOOL").with_description("R-201 temperature high-high switch"),
        Tag::new("R201_Steam_Trip", "BOOL").with_description("Steam supply trip"),
        Tag::new("R201_HiHi_Dly", "TIMER").with_description("High-high hold timer"),
        Tag::new("Recipe", "Recipe_UDT"),
    ];
    let mut recipe = DataType {
        name: "Recipe_UDT".into(),
        ..DataType::default()
    };
    recipe.members = vec![
        Tag::new("Temp_SP", "REAL").with_description("Jacket setpoint"),
        Tag::new("Hold_Min", "DINT"),
    ];
    project.controller.data_types.push(recipe);

    let mut main = Program::new("MainProgram");
    main.main_routine = Some("MainRoutine".into());
    main.routines.push(Routine::ladder(
        "MainRoutine",
        vec![
            Rung::ladder(0, boxed("JSR", &["R201_Interlocks", "0"])),
            Rung::ladder(1, boxed("JSR", &["R201_Sequence", "0"])),
            Rung::ladder(2, Node::wire()),
        ],
    ));

    let mut reactor = Program::new("Reactor_R201");
    reactor.safety = true;
    reactor.tags = vec![Tag::new("Seq_Step10", "BOOL")];
    let mut interlocks = Routine::ladder("R201_Interlocks", interlock_rungs());
    interlocks.safety = true;
    interlocks.description = Some("Permissives and trips for reactor R-201".into());
    reactor.routines.push(interlocks);
    reactor
        .routines
        .push(Routine::structured_text("R201_TempCtl", TEMP_CTL));
    reactor.routines.push(Routine::opaque(
        "Loop_Control",
        Language::FunctionBlock,
        OpaqueBlock::new(
            "FBD",
            OpaqueReason::Unsupported,
            "sheet 1\nPIDE TIC2011\nwire TT2011 -> TIC2011.PV",
        ),
    ));
    reactor.routines.push(Routine::opaque(
        "Vendor_Skid",
        Language::Ladder,
        OpaqueBlock::new("EncodedData", OpaqueReason::Protected, ""),
    ));

    let mut add_on = AddOn {
        name: "Valve_2Pos".into(),
        revision: Some("1.2".into()),
        ..AddOn::default()
    };
    add_on.parameters = vec![
        Tag::new("Cmd", "BOOL").with_usage(TagUsage::Input),
        Tag::new("Out", "BOOL").with_usage(TagUsage::Output),
    ];
    add_on.routines.push(Routine::ladder(
        "Logic",
        vec![Rung::ladder(0, Node::series(vec![xic("Cmd"), ote("Out")]))],
    ));
    project.controller.add_ons.push(add_on);

    project.controller.tasks.push(Task {
        name: "MainTask".into(),
        programs: vec!["MainProgram".into(), "Reactor_R201".into()],
        ..Task::default()
    });
    project.controller.programs = vec![main, reactor];
    project.diagnose(Diagnostic::warning(
        "opaque-fbd",
        Location::routine("Reactor_R201", "Loop_Control"),
        "Function block diagrams are not drawn yet. The routine is kept and compared as text.",
    ));
    project.diagnose(Diagnostic::warning(
        "protected-routine",
        Location::routine("Reactor_R201", "Vendor_Skid"),
        "This routine is source-protected and stays closed.",
    ));
    project
}

/// The same project as it was before the change: the trip was
/// immediate, rung 15 did not exist, and the setpoint limit was higher.
pub(crate) fn rockwell_project_before() -> Project {
    let mut project = rockwell_project();
    project.source.file_name = Some("RX02_Reactor_2026-11-12.L5X".into());
    let reactor = &mut project.controller.programs[1];
    let mut rungs = interlock_rungs();
    rungs[2] = old_rung_14();
    rungs.remove(3);
    reactor.routines[0].body = RoutineBody::Rungs(rungs);
    reactor.routines[1] =
        Routine::structured_text("R201_TempCtl", &TEMP_CTL.replace("138.0", "140.0"));
    project
}

pub(crate) fn old_rung_14() -> Rung {
    Rung::ladder(
        14,
        Node::series(vec![xic("TT2011_HiHi"), ote("R201_Steam_Trip")]),
    )
    .with_comment("High-high temperature trips the steam supply")
}

fn mark(path: &[u32], state: MarkState) -> NodeMark {
    NodeMark {
        path: path.to_vec(),
        state,
    }
}

fn location(routine: &str) -> Location {
    Location::routine("Reactor_R201", routine)
}

/// "OTE replaced by TON" on rung 14.
pub(crate) fn change_replaced() -> Change {
    Change {
        id: "c1".into(),
        kind: ChangeKind::Changed,
        subject: Subject::Rung,
        category: Category::Logic,
        location: location("R201_Interlocks").with_rung(14),
        safety: true,
        sentence: "On rung 14, OTE R201_Steam_Trip was replaced by TON R201_HiHi_Dly.".into(),
        terms: vec![
            "- OTE R201_Steam_Trip".into(),
            "+ TON R201_HiHi_Dly 2000 0".into(),
        ],
        rungs: vec![RungPair {
            kind: ChangeKind::Changed,
            old: Some(RungSide {
                rung: old_rung_14(),
                marks: vec![mark(&[1], MarkState::Removed)],
            }),
            new: Some(RungSide {
                rung: interlock_rungs()[2].clone(),
                marks: vec![mark(&[1], MarkState::Added)],
            }),
        }],
        lines: vec![],
        occurrences: 1,
    }
}

/// A whole new rung.
pub(crate) fn change_added() -> Change {
    Change {
        id: "c2".into(),
        kind: ChangeKind::Added,
        subject: Subject::Rung,
        category: Category::Logic,
        location: location("R201_Interlocks").with_rung(15),
        safety: true,
        sentence: "Rung 15 was added.".into(),
        terms: vec!["+ [XIC R201_HiHi_Dly.DN , XIC R201_Steam_Trip XIO R201_Trip_Reset] OTE R201_Steam_Trip".into()],
        rungs: vec![RungPair {
            kind: ChangeKind::Added,
            old: None,
            new: Some(RungSide { rung: interlock_rungs()[3].clone(), marks: vec![mark(&[], MarkState::Added)] }),
        }],
        lines: vec![],
        occurrences: 1,
    }
}

/// A branch added around an existing contact, and an operand changed.
pub(crate) fn change_branch() -> Change {
    let old = Rung::ladder(
        6,
        Node::series(vec![
            xic("P310_Start_Req"),
            xic("FSL3104_SealWater_OK"),
            ton("P310_Dly", "3000"),
            ote("P310_Run_Permit"),
        ]),
    );
    let new = Rung::ladder(
        6,
        Node::series(vec![
            xic("P310_Start_Req"),
            Node::parallel(vec![xic("FSL3104_SealWater_OK"), xic("AlwaysTrue")]),
            ton("P310_Dly", "5000"),
            ote("P310_Run_Permit"),
        ]),
    );
    Change {
        id: "c3".into(),
        kind: ChangeKind::Changed,
        subject: Subject::Rung,
        category: Category::Logic,
        location: Location::routine("Utilities", "P310_Permissives").with_rung(6),
        safety: false,
        sentence:
            "On rung 6, a branch with XIC AlwaysTrue was added around XIC FSL3104_SealWater_OK."
                .into(),
        terms: vec![
            "+ XIC AlwaysTrue".into(),
            "~ TON preset 3000 -> 5000".into(),
        ],
        rungs: vec![RungPair {
            kind: ChangeKind::Changed,
            old: Some(RungSide {
                rung: old,
                marks: vec![mark(&[2], MarkState::Changed)],
            }),
            new: Some(RungSide {
                rung: new,
                marks: vec![
                    mark(&[1, 1], MarkState::Added),
                    mark(&[2], MarkState::Changed),
                ],
            }),
        }],
        lines: vec![],
        occurrences: 1,
    }
}

/// Changed lines of structured text with context.
pub(crate) fn change_lines() -> Change {
    let line = |number: u32, text: &str| {
        Some(NumberedLine {
            number,
            text: text.to_string(),
        })
    };
    let same = |old: u32, new: u32, text: &str| LinePair {
        old: line(old, text),
        new: line(new, text),
    };
    Change {
        id: "c4".into(),
        kind: ChangeKind::Changed,
        subject: Subject::Lines,
        category: Category::Logic,
        location: location("R201_TempCtl").with_line(3),
        safety: false,
        sentence: "In R201_TempCtl, 1 line was changed and 2 lines were added.".into(),
        terms: vec!["TIC2011.SP_HiLim 140.0 -> 138.0".into()],
        rungs: vec![],
        lines: vec![
            same(2, 2, "TIC2011.SP := Recipe.Temp_SP;"),
            LinePair {
                old: line(3, "TIC2011.SP_HiLim := 140.0;"),
                new: None,
            },
            LinePair {
                old: None,
                new: line(3, "TIC2011.SP_HiLim := 138.0;"),
            },
            same(4, 4, "IF R201_Steam_Trip THEN"),
            same(5, 5, "    XV2014_Cmd := FALSE;"),
            LinePair {
                old: None,
                new: line(6, "    TIC2011.Mode := MANUAL;"),
            },
            LinePair {
                old: None,
                new: line(7, "    TIC2011.CV := 0.0;"),
            },
            same(6, 8, "END_IF;"),
        ],
        occurrences: 1,
    }
}

/// A rename reported once.
pub(crate) fn change_rename() -> Change {
    Change {
        id: "c5".into(),
        kind: ChangeKind::Renamed,
        subject: Subject::Tag,
        category: Category::Declaration,
        location: Location::project(),
        safety: false,
        sentence: "Tag XV2016_FB_Tmr was renamed to XV2016_Fbk_Tmr.".into(),
        terms: vec!["XV2016_FB_Tmr -> XV2016_Fbk_Tmr".into()],
        rungs: vec![],
        lines: vec![],
        occurrences: 37,
    }
}

pub(crate) fn rockwell_diff() -> (Project, Project, ProjectDiff) {
    let (old, new) = (rockwell_project_before(), rockwell_project());
    let diff = ProjectDiff {
        version: DIFF_VERSION,
        old: Side::of(&old),
        new: Side::of(&new),
        identical: false,
        changes: vec![
            change_replaced(),
            change_added(),
            change_branch(),
            change_lines(),
            change_rename(),
        ],
        unchanged_rungs: 9,
        not_compared: 0,
        verdict: None,
        order: None,
    };
    (old, new, diff)
}

/// A TIA-style block: contacts, an edge contact with its memory bit, a timer
/// box with an instance, set and reset coils, a flip-flop fed by a sub-rung,
/// an SCL network and an opaque network.
pub(crate) fn siemens_rungs() -> Vec<Rung> {
    let contact = |tag: &str, negated: bool| -> Node {
        let symbol = Symbol::Contact {
            negated,
            edge: Edge::None,
        };
        Instruction::new("Contact")
            .operand(tag)
            .with_role(Role::Condition)
            .with_symbol(symbol)
            .into()
    };
    let coil = |mnemonic: &str, tag: &str, symbol: Symbol| -> Node {
        Instruction::new(mnemonic)
            .operand(tag)
            .with_role(Role::Action)
            .with_symbol(symbol)
            .into()
    };
    let edge: Node = Instruction::new("PContact")
        .with_symbol(Symbol::Contact {
            negated: false,
            edge: Edge::Rising,
        })
        .operand("#start")
        .operand("#start_mem")
        .into();
    let timer: Node = Instruction::new("TON")
        .with_instance("\"IEC_Timer_0_DB\"")
        .with_role(Role::Action)
        .with_operand(Operand::input("PT", "T#5s").with_kind(OperandKind::Literal))
        .with_operand(Operand::output("Q", "#at_speed").with_kind(OperandKind::Tag))
        .with_operand(Operand::output("ET", ""))
        .into();
    let flip_flop: Node = Instruction::new("Rs")
        .with_operand(Operand::power("s1", contact("#set_request", false)))
        .with_operand(Operand::input("r", "#reset").with_negated(true))
        .with_operand(Operand::output("q", "#latched"))
        .into();
    let not: Node = Instruction::new("Not")
        .with_role(Role::Condition)
        .with_symbol(Symbol::Inline)
        .into();
    let mut jump = Rung::ladder(
        3,
        Node::series(vec![
            contact("#latched", false),
            not,
            coil("RCoil", "#fault", Symbol::RESET_COIL),
        ]),
    );
    jump.label = Some("Skip".into());
    vec![
        Rung::ladder(
            1,
            Node::series(vec![
                Node::parallel(vec![edge, contact("\"HMI_DB\".Start", false)]),
                contact("#stop", true),
                timer,
                coil("SCoil", "#run", Symbol::SET_COIL),
            ]),
        )
        .with_title("Start and run-up")
        .with_comment("The motor is at speed five seconds after start."),
        Rung::ladder(2, flip_flop).with_title("Latch"),
        jump,
        Rung {
            number: 4,
            title: Some("Scaling".into()),
            content: RungContent::Text {
                language: Language::StructuredText,
                lines: vec![
                    "#speed := #raw * 0.1;".into(),
                    "#ok := #speed < 100.0;".into(),
                ],
            },
            ..Rung::default()
        },
        Rung::opaque(
            5,
            OpaqueBlock::new(
                "Graph",
                OpaqueReason::NotSeriesParallel,
                "n1 contact a\nn2 coil b <- n1",
            ),
        ),
    ]
}

pub(crate) fn siemens_project() -> Project {
    let mut project = Project::new(
        SourceFormat::SiemensSimaticMl,
        Convention::Siemens,
        "siemens-simaticml",
    );
    project.source.file_name = Some("FC310_Permissives.xml".into());
    project.controller.name = "PLC_UT_01".into();
    let mut block = Program::new("FC310_Permissives");
    block.kind = ProgramKind::Function;
    block
        .routines
        .push(Routine::ladder("FC310_Permissives", siemens_rungs()));
    project.controller.programs.push(block);
    project
}

/// An IEC network: negated contact, edge contact, a function box with
/// positional and named pins, set coil.
pub(crate) fn iec_rung() -> Rung {
    let add: Node = Instruction::new("ADD")
        .with_role(Role::Action)
        .with_operand(Operand::input("IN1", "Count"))
        .with_operand(Operand::input("IN2", "1").with_kind(OperandKind::Literal))
        .with_operand(Operand::output("OUT", "Count"))
        .into();
    Rung::ladder(
        1,
        Node::series(vec![
            Instruction::contact("Stop", true, Edge::None).into(),
            Instruction::contact("Pulse", false, Edge::Falling).into(),
            add,
            Instruction::coil("Motor", false, Latch::Set, Edge::None).into(),
        ]),
    )
}

/// Compares `actual` with the file `tests/snapshots/<name>`.
///
/// Run with `UPDATE_SNAPSHOTS=1` to write the files after a deliberate
/// change to a drawing, then read the difference before committing it.
pub(crate) fn snapshot(name: &str, actual: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, actual).expect("write snapshot");
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!("no snapshot {name}; run the tests with UPDATE_SNAPSHOTS=1 to make it")
    });
    if expected != actual {
        let at = expected
            .lines()
            .zip(actual.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
        panic!(
            "snapshot {name} differs at line {}:\n  expected: {:?}\n  actual:   {:?}\nRun with UPDATE_SNAPSHOTS=1 if the change is meant.",
            at + 1,
            expected.lines().nth(at).unwrap_or(""),
            actual.lines().nth(at).unwrap_or("")
        );
    }
}
