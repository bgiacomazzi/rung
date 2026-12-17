//! A project built in test code, read end to end.

mod support;

use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{
    DataTypeKind, Language, ProgramKind, RoutineBody, RoutineKind, RungContent, TaskKind,
};
use support::*;

fn read(name: &str, bytes: &[u8]) -> Result<rung_model::Project, ReadError> {
    rung_codesys::read_bytes(name, bytes, &ReadOptions::default())
}

#[test]
fn the_sample_project_reads() {
    let project = read("line.project", &sample().zip()).unwrap();
    assert_eq!(project.controller.name, "Controller");
    assert_eq!(project.source.file_name.as_deref(), Some("line.project"));
    let names: Vec<(&str, &ProgramKind)> = project
        .controller
        .programs
        .iter()
        .map(|p| (p.name.as_str(), &p.kind))
        .collect();
    assert_eq!(
        names,
        vec![
            ("FB_Motor", &ProgramKind::FunctionBlock),
            ("GVL", &ProgramKind::DataBlock),
            ("PLC_PRG", &ProgramKind::Program)
        ]
    );
    let main = &project.controller.programs[2];
    assert_eq!(main.folder.as_deref(), Some("Controller/Application"));
    assert_eq!(
        main.declaration.as_deref(),
        Some("PROGRAM PLC_PRG\nVAR\n\tcount : INT;\nEND_VAR")
    );
    assert_eq!(main.tags[0].name, "count");
    assert_eq!(
        main.routines[0].body,
        RoutineBody::Text(vec![
            "count := count + 1;".to_string(),
            "fbMotor();".to_string()
        ])
    );
    assert_eq!(main.routines[0].language, Language::StructuredText);

    let motor = &project.controller.programs[0];
    let routines: Vec<(&str, &RoutineKind)> = motor
        .routines
        .iter()
        .map(|r| (r.name.as_str(), &r.kind))
        .collect();
    assert_eq!(
        routines,
        vec![
            ("FB_Motor", &RoutineKind::Routine),
            ("Start", &RoutineKind::Method)
        ]
    );
    assert_eq!(
        motor.routines[1].declaration.as_deref(),
        Some("METHOD Start : BOOL")
    );

    assert_eq!(project.controller.programs[1].tags[0].name, "limit");
    let mode = &project.controller.data_types[0];
    assert_eq!(mode.kind, DataTypeKind::Enum);
    assert_eq!(
        mode.members
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["Idle", "Run"]
    );
    assert_eq!(mode.members[0].initial_value.as_deref(), Some("0"));

    let task = &project.controller.tasks[0];
    assert_eq!(
        (task.name.as_str(), &task.kind, task.rate.as_deref()),
        ("MainTask", &TaskKind::Periodic, Some("t#20ms"))
    );
    assert_eq!(task.programs, ["PLC_PRG"]);
    assert_eq!(project.controller.modules[0].name, "Controller");
    assert_eq!(
        project
            .controller
            .config
            .get("library.Controller/Application.Standard")
            .map(String::as_str),
        Some("Standard, * (System)")
    );
    assert_eq!(
        project
            .diagnostics
            .iter()
            .map(|d| d.code.as_str())
            .collect::<Vec<_>>(),
        ["codesys-project-best-effort"]
    );

    // Every object of the sample was last changed at one moment; the
    // project gets that one date, as a clock time with no zone.
    assert_eq!(project.source.dates.len(), 1);
    let changed = &project.source.dates[0];
    assert_eq!(
        (
            changed.kind,
            changed.name.as_str(),
            changed.written.as_str(),
            changed.time.unwrap().offset_minutes
        ),
        (
            rung_model::DateKind::Modified,
            "newest object Timestamp",
            "2022-09-28T22:13:20",
            None
        )
    );
    assert_eq!(
        project.source.omitted.timestamps,
        sample()
            .all_members()
            .iter()
            .filter(|(name, _)| name.ends_with(".meta"))
            .count() as u64
    );
}

#[test]
fn reading_twice_gives_the_same_project() {
    let bytes = sample().zip();
    assert_eq!(
        read("a.project", &bytes).unwrap(),
        read("a.project", &bytes).unwrap()
    );
    // The file name is not part of the logic.
    assert_eq!(
        read("a.project", &bytes).unwrap().controller,
        read("b.project", &bytes).unwrap().controller
    );
}

#[test]
fn a_ladder_body_becomes_rungs_and_a_chart_is_named_as_not_drawn() {
    let mut b = sample();
    let operand = |name: &str| {
        obj(
            "c9b2f165-48a2-4a45-8326-3952d8a3d708",
            vec![
                ("Operand", text(name)),
                ("Type", text("BOOL")),
                ("Boolean", V::Bool(true)),
            ],
        )
    };
    let network = obj(
        "d9a99d73-b633-47db-b876-a752acb25871",
        vec![
            ("Comment", text("start the line")),
            (
                "NetworkItems",
                V::List(vec![obj(
                    "9873c309-1f09-4ebf-9078-42d8057ef11b",
                    vec![
                        (
                            "RValue",
                            obj(
                                "9de7f100-1b87-424c-a62e-45b0cfc85ed2",
                                vec![("Operand", operand("start"))],
                            ),
                        ),
                        (
                            "OutputItems",
                            obj(
                                "f40d3e09-c02c-4522-a88c-dac23558cfc4",
                                vec![("OutputItems", V::List(vec![operand("run")]))],
                            ),
                        ),
                    ],
                )]),
            ),
        ],
    );
    let ladder = obj(
        POU,
        vec![
            ("Interface", interface("PROGRAM Ladder")),
            (
                "Implementation",
                obj(
                    NETWORK_EDITOR,
                    vec![
                        ("DefaultViewMode", named("Ld")),
                        ("NetworkList", V::List(vec![network])),
                    ],
                ),
            ),
        ],
    );
    b.add(NO_PARENT, "Ladder", POU, ladder);
    let chart = obj(
        POU,
        vec![
            ("Interface", interface("PROGRAM Chart")),
            (
                "Implementation",
                obj(CHART_EDITOR, vec![("Items", V::List(vec![]))]),
            ),
        ],
    );
    b.add(NO_PARENT, "Chart", POU, chart);
    let project = read("line.project", &b.zip()).unwrap();

    let ladder = project
        .controller
        .programs
        .iter()
        .find(|p| p.name == "Ladder")
        .unwrap();
    let RoutineBody::Rungs(rungs) = &ladder.routines[0].body else {
        panic!("expected rungs")
    };
    assert_eq!(rungs[0].canonical_line(), "contact(start) coil(run)");
    assert_eq!(rungs[0].comment.as_deref(), Some("start the line"));
    assert!(matches!(rungs[0].content, RungContent::Ladder(_)));

    let chart = project
        .controller
        .programs
        .iter()
        .find(|p| p.name == "Chart")
        .unwrap();
    assert_eq!(
        chart.routines[0].language,
        Language::Other("CFC".to_string())
    );
    assert!(matches!(chart.routines[0].body, RoutineBody::Opaque(_)));
    let message = &project
        .diagnostics
        .iter()
        .find(|d| d.code == "opaque-body")
        .unwrap()
        .message;
    assert!(message.contains("present but not drawn"), "{message}");
}

#[test]
fn a_project_archive_gives_the_project_inside() {
    let inner = sample().zip();
    let archive = pack(&[
        ("line.project".to_string(), inner),
        ("readme.txt".to_string(), b"notes".to_vec()),
    ]);
    let project = read("line.projectarchive", &archive).unwrap();
    assert_eq!(project.source.file_name.as_deref(), Some("line.project"));
    assert_eq!(project.controller.programs.len(), 3);
    assert_eq!(
        project.source.properties.get("archive").map(String::as_str),
        Some("project archive")
    );
}

#[test]
fn the_integrity_check_container_is_named_and_not_read() {
    let mut sealed = rung_codesys::container::SEALED_SIGNATURE.to_vec();
    sealed.extend([0x5a; 4096]);
    let error = read("line.project", &sealed).unwrap_err();
    assert!(matches!(error, ReadError::Unsupported { .. }), "{error:?}");
    let message = error.to_string();
    assert!(message.contains("integrity check"), "{message}");
    assert!(!message.contains("crack") && !message.contains("decrypt"));

    // The same, inside a project archive.
    let archive = pack(&[("line.project".to_string(), sealed.clone())]);
    let error = read("line.projectarchive", &archive).unwrap_err();
    assert!(error.to_string().contains("integrity check"));

    let reader = rung_codesys::CodesysReader;
    assert_eq!(
        reader.sniff(&Source::File {
            name: "anything.bin",
            bytes: &sealed
        }),
        Sniff::Yes
    );
    assert_eq!(
        reader.sniff(&Source::File {
            name: "line.project",
            bytes: &sample().zip()
        }),
        Sniff::Maybe
    );
    assert_eq!(
        reader.sniff(&Source::File {
            name: "line.zip",
            bytes: &sample().zip()
        }),
        Sniff::No
    );
}

#[test]
fn an_object_that_cannot_be_read_is_named_and_the_rest_is_kept() {
    let mut b = sample();
    let at = b
        .members
        .iter()
        .position(|(name, _)| name.ends_with(".object"))
        .map(|at| at + 2)
        .unwrap();
    // The PLC_PRG object: cut its data short.
    let (_, bytes) = &mut b.members[at + 1];
    bytes.truncate(bytes.len() - 3);
    let project = read("line.project", &b.zip()).unwrap();
    assert!(
        project
            .diagnostics
            .iter()
            .any(|d| d.code == "objects-unreadable"),
        "{:?}",
        project.diagnostics
    );
    assert!(project
        .controller
        .programs
        .iter()
        .any(|p| p.name == "FB_Motor"));
}

#[test]
fn files_that_are_something_else_are_not_projects() {
    assert!(matches!(
        read("x.project", b"<?xml version=\"1.0\"?><Project/>"),
        Err(ReadError::Unrecognised { .. })
    ));
    let other = pack(&[("word/document.xml".to_string(), b"<w/>".to_vec())]);
    assert!(read("x.project", &other).is_err());
}
