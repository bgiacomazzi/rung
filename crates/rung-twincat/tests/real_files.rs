//! Files saved by TwinCAT, copied from MIT and Apache-2.0 projects (see
//! `tests/fixtures/third_party/twincat/README.md`), and, when present, files
//! kept only on the developer's machine under `tests/fixtures/local/`.

mod common;
use common::*;
use rung_model::{
    DataTypeKind, ExportKind, Language, ProgramKind, RoutineKind, RungContent, Severity,
};

const TP: &str = "third_party/twincat";

#[test]
fn tcunit_project_folder() {
    let project = read_folder(&fixtures().join(TP).join("tcunit/TcUnit")).unwrap();
    assert_eq!(project.controller.name, "TcUnit");
    assert_eq!(project.source.export, ExportKind::Full);
    // From the .tsproj; the object files carry no product version.
    assert_eq!(
        project.source.software_version.as_deref(),
        Some("3.1.4022.14")
    );
    assert_eq!(project.source.schema_version.as_deref(), Some("1.1.0.1"));
    assert_eq!(
        project
            .source
            .properties
            .get("ProjectVersion")
            .map(String::as_str),
        Some("1.3.2")
    );
    assert_eq!(
        project
            .controller
            .config
            .get("library.Tc2_System.parameter.TABLE_UPPER_BOUND")
            .map(String::as_str),
        Some("15")
    );

    let names: Vec<&str> = project
        .controller
        .programs
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, vec!["GVL_TcUnit", "I_TestResults", "FB_TestSuite"]);

    let suite = &project.controller.programs[2];
    assert_eq!(suite.kind, ProgramKind::FunctionBlock);
    assert_eq!(suite.folder.as_deref(), Some("POUs"));
    assert_eq!(suite.routines.len(), 68);
    assert_eq!(
        suite
            .routines
            .iter()
            .filter(|r| r.kind == RoutineKind::Method)
            .count(),
        67
    );
    assert!(suite
        .routines
        .iter()
        .all(|r| r.language == Language::StructuredText));
    assert!(
        suite
            .routines
            .iter()
            .filter(|r| !r.lines().is_empty())
            .count()
            > 60
    );
    assert!(suite.tags.len() > 10);
    assert!(suite
        .routines
        .iter()
        .filter(|r| r.kind == RoutineKind::Method)
        .all(|r| r.declaration.is_some()));

    let interface = &project.controller.programs[1];
    assert_eq!(interface.kind, ProgramKind::Interface);
    assert_eq!(interface.routines.len(), 2);
    assert_eq!(
        interface.routines[1].declaration.as_deref(),
        Some("METHOD GetTestSuiteResults : REFERENCE TO ST_TestSuiteResults;")
    );

    let globals = &project.controller.programs[0];
    assert_eq!(globals.kind, ProgramKind::Other("GVL".into()));
    // The list carries {attribute 'qualified_only'}: a hint for the
    // cross-reference, kept out of the canonical text.
    assert!(globals.qualified_only);
    assert!(
        project
            .controller
            .programs
            .iter()
            .filter(|p| p.qualified_only)
            .count()
            == 1
    );
    assert!(globals.tags.iter().any(
        |t| t.name == "CurrentTestSuiteBeingCalled" && t.data_type == "POINTER TO FB_TestSuite"
    ));
    assert!(globals
        .tags
        .iter()
        .any(|t| t.name == "HundredNanosecondToSecond" && t.constant));

    let data_type = &project.controller.data_types[0];
    assert_eq!(
        (data_type.name.as_str(), &data_type.kind),
        ("E_AssertionType", &DataTypeKind::Enum)
    );

    // The fixture holds 4 of the 67 listed files; the rest are reported once.
    let errors: Vec<&str> = project
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.code.as_str())
        .collect();
    assert_eq!(errors, vec!["missing-file"]);
    assert!(project
        .diagnostics
        .iter()
        .any(|d| d.message.starts_with("63 file(s) listed")));
    // No GUID of any object is in the compared text.
    let text = project.canonical_text();
    for guid in ["bc994085", "7c2f41c4", "78472b76", "4b8dc1ed"] {
        assert!(!text.contains(guid));
    }
}

#[test]
fn tcunit_task_file() {
    let project = read_fixture(&format!("{TP}/tcunit/PlcTask.TcTTO"));
    let task = &project.controller.tasks[0];
    assert_eq!(task.name, "PlcTask");
    assert_eq!(task.rate.as_deref(), Some("10000"));
    assert_eq!(task.priority.as_deref(), Some("20"));
    assert_eq!(task.programs, vec!["PRG_TEST"]);
    assert!(!project.canonical_text().contains("f400f08e"));
    assert!(project.diagnostics.is_empty());
}

#[test]
fn toast_classic_ladder() {
    let project = read_fixture(&format!("{TP}/toast/FC_NOT.TcPOU"));
    assert_eq!(project.controller.programs[0].kind, ProgramKind::Function);
    assert_eq!(
        rung_lines(routine(&project, "FC_NOT", "FC_NOT")),
        vec!["contact{negated=true}(i) coil(FC_NOT)"]
    );
    assert_eq!(
        project.source.software_version.as_deref(),
        Some("3.1.4024.11")
    );

    let project = read_fixture(&format!("{TP}/toast/FB_ApplyLocks.TcPOU"));
    assert_eq!(
        rung_lines(routine(&project, "FB_ApplyLocks", "FB_ApplyLocks")),
        vec!["contact(isStationLocked) coil(stationState.IsStationLocked)"]
    );

    // Unassigned operands are kept as the editor shows them.
    let project = read_fixture(&format!("{TP}/toast/FB_Check.TcPOU"));
    assert_eq!(
        rung_lines(routine(&project, "FB_Check", "FB_Check")),
        vec!["contact(???) coil(???)"]
    );

    let project = read_fixture(&format!("{TP}/toast/POU_1.TcPOU"));
    assert_eq!(
        rung_lines(routine(&project, "POU_1", "POU_1")),
        vec!["contact(???) TOFGetModuleHandleW{en=true,eno=true}(EN:=,:=???,:=???,ENO=>,=>???,=>???) coil(???)"]
    );
    assert_eq!(codes(&project), vec!["classic-ladder-best-effort"]);
}

#[test]
fn multi_plc_agent_new_ladder() {
    let project = read_fixture(&format!("{TP}/multi-plc-agent/MAIN.TcPOU"));
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
    assert_eq!(
        rung_lines(routine(&project, "MAIN", "MAIN")),
        vec![
            "[contact(Armed),contact{negated=true}(StartPB)] contact(StopHealthy) contact(EStopHealthy) coil(Armed)",
            "[contact(RunRequest),contact(StartPB) contact(Armed)] contact(StopHealthy) contact(EStopHealthy) coil(RunRequest)",
            "contact(RunRequest) TON@StartDelay(IN:=,PT:=T#3S,Q=>)",
            "contact(RunRequest) contact{negated=true}(StartDelay.Q) coil(Horn)",
            "contact(RunRequest) contact(StartDelay.Q) coil(Motor)",
        ]
    );
}

/// Files under the 0BSD licence, which the fixture rules do not list, are
/// read from the git-ignored `local` folder when the developer has them.
#[test]
fn local_files_when_present() {
    let folder = fixtures().join("local/twincat-dl");
    let xts = folder.join("xts/MAIN_LD.TcPOU");
    if xts.is_file() {
        let project = read_bytes("MAIN_LD.TcPOU", &std::fs::read(&xts).unwrap()).unwrap();
        let program = &project.controller.programs[0];
        let count = |name: &str| {
            let rungs = program.routine(name).unwrap().rungs();
            (
                rungs.len(),
                rungs
                    .iter()
                    .filter(|r| matches!(r.content, RungContent::Ladder(_)))
                    .count(),
            )
        };
        // (networks, networks turned into a tree)
        assert_eq!(count("MAIN_LD"), (22, 22));
        assert_eq!(count("RecoverOneshot"), (5, 4));
        assert_eq!(count("Recovering"), (3, 3));
        assert_eq!(count("StationLogic"), (24, 24));
        assert_eq!(
            program.routine("Initializing").unwrap().language,
            Language::StructuredText
        );
        assert_eq!(
            program
                .routine("StationLogic")
                .unwrap()
                .source_language
                .as_deref(),
            Some("NWL")
        );
        assert_eq!(
            codes(&project),
            vec![
                "storage-not-labelled",
                "not-series-parallel",
                "classic-ladder-best-effort"
            ]
        );
    }
    let csv = folder.join("csv/LD_Example.TcPOU");
    if csv.is_file() {
        let project = read_bytes("LD_Example.TcPOU", &std::fs::read(&csv).unwrap()).unwrap();
        let rungs = routine(&project, "LD_Example", "LD_Example").rungs();
        assert!(matches!(rungs[0].content, RungContent::Ladder(_)));
        // Flag value 16 on a contact is not known, so kept as text.
        assert!(matches!(rungs[1].content, RungContent::Opaque(_)));
    }
}
