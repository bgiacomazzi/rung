//! Project folders: the `.plcproj` decides what is read, and nothing in it
//! can reach outside the folder.

mod common;
use common::*;
use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{ExportKind, Severity};
use rung_twincat::TwincatReader;
use std::path::{Path, PathBuf};

/// A fresh folder under the system temporary folder, removed on drop.
struct TempFolder(PathBuf);

impl TempFolder {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rung-twincat-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, relative: &str, content: &str) {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn plcproj(name: &str, includes: &[&str]) -> String {
    let compiles: String = includes
        .iter()
        .map(|i| format!("<Compile Include=\"{i}\"><SubType>Code</SubType></Compile>"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><Project DefaultTargets=\"Build\" xmlns=\"http://schemas.microsoft.com/developer/msbuild/2003\">\
         <PropertyGroup><ProjectGuid>{{bc994085-3b01-480d-ab11-95935fc773ee}}</ProjectGuid><Name>{name}</Name>\
         <ProgramVersion>3.1.4024.0</ProgramVersion><Title>Line 4</Title></PropertyGroup>\
         <ItemGroup>{compiles}<Folder Include=\"POUs\" /></ItemGroup>\
         <ItemGroup><PlaceholderReference Include=\"Tc2_Standard\"><DefaultResolution>Tc2_Standard, * (Beckhoff Automation GmbH)</DefaultResolution>\
         <Namespace>Tc2_Standard</Namespace></PlaceholderReference></ItemGroup></Project>"
    )
}

fn st_pou(name: &str, statement: &str) -> String {
    pou(name, &format!("<ST><![CDATA[{statement}]]></ST>"))
}

const TASK: &str = "<TcPlcObject Version=\"1.1.0.1\"><Task Name=\"PlcTask\" Id=\"{1}\"><!--CycleTime in micro seconds.-->\
    <CycleTime>10000</CycleTime><Priority>20</Priority><PouCall><Name>MAIN</Name></PouCall>\
    <TaskFBGuid>{f400f08e-5a68-4fff-a0e9-3ac94652314f}</TaskFBGuid></Task></TcPlcObject>";

#[test]
fn a_project_folder_is_read_through_its_project_file() {
    let folder = TempFolder::new("project");
    folder.write(
        "Line4.tsproj",
        "<TcSmProject TcSmVersion=\"1.0\" TcVersion=\"3.1.4024.53\"><Project/></TcSmProject>",
    );
    folder.write(
        "PLC/PLC.plcproj",
        &plcproj(
            "Line4_PLC",
            &[
                "POUs\\MAIN.TcPOU",
                "POUs\\Sub\\FB_B.TcPOU",
                "pous\\lower.TcPOU",
                "PlcTask.TcTTO",
                "Visu\\Main.TcVis",
            ],
        ),
    );
    folder.write("PLC/POUs/MAIN.TcPOU", &st_pou("MAIN", "a := 1;"));
    folder.write("PLC/POUs/Sub/FB_B.TcPOU", &st_pou("FB_B", "b := 2;"));
    folder.write("PLC/POUs/Lower.TcPOU", &st_pou("Lower", "c := 3;"));
    folder.write("PLC/POUs/NotListed.TcPOU", &st_pou("NotListed", "d := 4;"));
    folder.write("PLC/PlcTask.TcTTO", TASK);
    folder.write(
        "PLC/Visu/Main.TcVis",
        "<TcPlcObject><Visu Name=\"Main\"/></TcPlcObject>",
    );
    folder.write("PLC/_CompileInfo/x.compileinfo", "binary");

    assert_eq!(
        TwincatReader.sniff(&Source::Folder {
            path: folder.path()
        }),
        Sniff::Yes
    );
    let project = read_folder(folder.path()).unwrap();
    assert_eq!(project.controller.name, "Line4_PLC");
    assert_eq!(project.source.export, ExportKind::Full);
    assert_eq!(
        project.source.software_version.as_deref(),
        Some("3.1.4024.53")
    );
    // No file of a TwinCAT project states when it was made, changed or saved.
    assert!(project.source.dates.is_empty());
    assert_eq!(project.source.schema_version.as_deref(), Some("1.1.0.1"));
    assert_eq!(
        project.source.properties.get("Title").map(String::as_str),
        Some("Line 4")
    );
    assert_eq!(
        project
            .source
            .properties
            .get("ProgramVersion")
            .map(String::as_str),
        Some("3.1.4024.0")
    );
    assert_eq!(
        project
            .controller
            .config
            .get("library.Tc2_Standard")
            .map(String::as_str),
        Some("Tc2_Standard, * (Beckhoff Automation GmbH)")
    );
    // Nothing from the project file's GUIDs is compared.
    assert!(!project.canonical_text().contains("bc994085"));

    let programs: Vec<(&str, Option<&str>)> = project
        .controller
        .programs
        .iter()
        .map(|p| (p.name.as_str(), p.folder.as_deref()))
        .collect();
    // Listed order; the wrong-case entry is found; the unlisted file is not read.
    assert_eq!(
        programs,
        vec![
            ("MAIN", Some("POUs")),
            ("FB_B", Some("POUs/Sub")),
            ("Lower", Some("pous"))
        ]
    );
    let task = &project.controller.tasks[0];
    assert_eq!(
        (
            task.name.as_str(),
            task.rate.as_deref(),
            task.priority.as_deref()
        ),
        ("PlcTask", Some("10000"), Some("20"))
    );
    assert_eq!(task.programs, vec!["MAIN"]);
    assert!(task.config.is_empty());
    assert_eq!(
        codes(&project),
        vec![
            "objects-not-read",
            "unlisted-files",
            "system-configuration-not-read"
        ]
    );
    assert!(project
        .diagnostics
        .iter()
        .all(|d| d.severity == Severity::Info));

    // Opening the PLC project's own folder gives the same logic.
    let inner = read_folder(&folder.path().join("PLC")).unwrap();
    assert_eq!(inner.fingerprint(), project.fingerprint());
    assert_eq!(inner.source.software_version, None);
}

#[test]
fn listed_paths_cannot_leave_the_folder() {
    let outside = TempFolder::new("outside");
    outside.write("secret.TcPOU", &st_pou("Secret", "leak := 1;"));
    let folder = TempFolder::new("escape");
    let absolute = outside.path().join("secret.TcPOU").display().to_string();
    let outside_name = outside
        .path()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let climbing = format!("..\\{outside_name}\\secret.TcPOU");
    folder.write(
        "P.plcproj",
        &plcproj(
            "P",
            &[
                &climbing,
                &absolute,
                "POUs\\..\\..\\x.TcPOU",
                "C:\\x.TcPOU",
                "POUs\\Link.TcPOU",
                "POUs\\MAIN.TcPOU",
                "POUs\\Gone.TcPOU",
            ],
        ),
    );
    folder.write("POUs/MAIN.TcPOU", &st_pou("MAIN", "a := 1;"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        outside.path().join("secret.TcPOU"),
        folder.path().join("POUs/Link.TcPOU"),
    )
    .unwrap();

    let project = read_folder(folder.path()).unwrap();
    let names: Vec<&str> = project
        .controller
        .programs
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, vec!["MAIN"]);
    assert!(!project.canonical_text().contains("leak"));
    assert_eq!(codes(&project), vec!["unsafe-path", "missing-file"]);
    assert!(project
        .diagnostics
        .iter()
        .all(|d| d.severity == Severity::Error));
    assert!(
        project.diagnostics[0]
            .message
            .starts_with("4 listed file(s)"),
        "{}",
        project.diagnostics[0].message
    );
    // The symbolic link is not followed, so it counts as missing with Gone.
    assert!(
        project.diagnostics[1].message.starts_with("2 file(s)"),
        "{}",
        project.diagnostics[1].message
    );
}

#[test]
fn unreadable_members_are_diagnostics_not_errors() {
    let folder = TempFolder::new("members");
    folder.write(
        "P.plcproj",
        &plcproj(
            "P",
            &["A.TcPOU", "B.TcPOU", "C.TcPOU", "D.TcPOU", "A.TcPOU"],
        ),
    );
    folder.write("A.TcPOU", &st_pou("A", "a := 1;"));
    folder.write("B.TcPOU", "<TcPlcObject><POU Name=\"B\">");
    folder.write(
        "C.TcPOU",
        "<!DOCTYPE x [<!ENTITY e SYSTEM \"file:///etc/passwd\">]><TcPlcObject/>",
    );
    folder.write("D.TcPOU", "<Other/>");
    let project = read_folder(folder.path()).unwrap();
    // A is listed twice and read once.
    assert_eq!(project.controller.programs.len(), 1);
    assert_eq!(
        codes(&project),
        vec!["unreadable-file", "unreadable-file", "unreadable-file"]
    );
    let files: Vec<Option<&str>> = project
        .diagnostics
        .iter()
        .map(|d| d.location.file.as_deref())
        .collect();
    assert_eq!(
        files,
        vec![Some("B.TcPOU"), Some("C.TcPOU"), Some("D.TcPOU")]
    );
}

#[test]
fn folders_without_one_project_file() {
    let loose = TempFolder::new("loose");
    loose.write("POUs/MAIN.TcPOU", &st_pou("MAIN", "a := 1;"));
    loose.write("DUTs/E_A.TcDUT", "<TcPlcObject><DUT Name=\"E_A\"><Declaration>TYPE E_A : (A, B); END_TYPE</Declaration></DUT></TcPlcObject>");
    loose.write("readme.txt", "hello");
    assert_eq!(
        TwincatReader.sniff(&Source::Folder { path: loose.path() }),
        Sniff::Maybe
    );
    let project = read_folder(loose.path()).unwrap();
    assert_eq!(project.controller.programs.len(), 1);
    assert_eq!(project.controller.data_types.len(), 1);
    assert!(matches!(project.source.export, ExportKind::Partial(_)));
    assert_eq!(codes(&project), vec!["no-project-file"]);

    let two = TempFolder::new("two");
    two.write("PLC1/PLC1.plcproj", &plcproj("PLC1", &[]));
    two.write("PLC2/PLC2.plcproj", &plcproj("PLC2", &[]));
    match read_folder(two.path()) {
        Err(ReadError::Unsupported { message, .. }) => {
            assert!(message.contains("PLC1, PLC2"), "{message}")
        }
        other => panic!("{other:?}"),
    }

    let nothing = TempFolder::new("nothing");
    nothing.write("notes.txt", "x");
    assert_eq!(
        TwincatReader.sniff(&Source::Folder {
            path: nothing.path()
        }),
        Sniff::No
    );
    assert!(matches!(
        read_folder(nothing.path()),
        Err(ReadError::Unsupported { .. })
    ));
    assert!(matches!(
        read_folder(&nothing.path().join("absent")),
        Err(ReadError::Io { .. })
    ));
    assert_eq!(
        TwincatReader.sniff(&Source::Folder {
            path: &nothing.path().join("absent")
        }),
        Sniff::No
    );

    let broken = TempFolder::new("broken");
    broken.write("P.plcproj", "<Project><ItemGroup>");
    assert!(matches!(
        read_folder(broken.path()),
        Err(ReadError::Malformed { .. })
    ));
}

#[test]
fn folder_limits_are_respected() {
    let folder = TempFolder::new("limits");
    folder.write("P.plcproj", &plcproj("P", &["A.TcPOU"]));
    folder.write("A.TcPOU", &st_pou("A", "a := 1;"));
    folder.write("deep/er/x.txt", "x");
    let few = ReadOptions {
        max_files: 2,
        ..ReadOptions::default()
    };
    assert!(matches!(
        TwincatReader.read(
            &Source::Folder {
                path: folder.path()
            },
            &few
        ),
        Err(ReadError::Refused { .. })
    ));
    let shallow = ReadOptions {
        max_folder_depth: 1,
        ..ReadOptions::default()
    };
    assert!(matches!(
        TwincatReader.read(
            &Source::Folder {
                path: folder.path()
            },
            &shallow
        ),
        Err(ReadError::Refused { .. })
    ));
    // A member over the size cap is one diagnostic; the project file itself over it is an error.
    let big = format!("{}{}", st_pou("A", "a := 1;"), " ".repeat(4000));
    folder.write("A.TcPOU", &big);
    let capped = ReadOptions {
        max_file_bytes: 2000,
        ..ReadOptions::default()
    };
    let project = TwincatReader
        .read(
            &Source::Folder {
                path: folder.path(),
            },
            &capped,
        )
        .unwrap();
    assert_eq!(codes(&project), vec!["unreadable-file"]);
    let tiny = ReadOptions {
        max_file_bytes: 100,
        ..ReadOptions::default()
    };
    assert!(matches!(
        TwincatReader.read(
            &Source::Folder {
                path: folder.path()
            },
            &tiny
        ),
        Err(ReadError::TooLarge { .. })
    ));
}

#[test]
fn project_files_opened_alone_say_what_is_missing() {
    let text = plcproj("Line4_PLC", &["POUs\\MAIN.TcPOU", "POUs\\FB_B.TcPOU"]);
    assert_eq!(
        TwincatReader.sniff(&Source::File {
            name: "PLC.plcproj",
            bytes: text.as_bytes()
        }),
        Sniff::Yes
    );
    let project = read_bytes("PLC.plcproj", text.as_bytes()).unwrap();
    assert_eq!(project.controller.name, "Line4_PLC");
    assert!(project.controller.programs.is_empty());
    assert_eq!(codes(&project), vec!["sources-not-read"]);
    assert_eq!(project.diagnostics[0].severity, Severity::Error);
    assert!(project.diagnostics[0].message.contains("2 source file(s)"));
    assert!(matches!(project.source.export, ExportKind::Partial(_)));

    let system = "<TcSmProject TcSmVersion=\"1.0\" TcVersion=\"3.1.4022.14\"><Project><Plc><Project File=\"X.xti\"/></Plc></Project></TcSmProject>";
    assert_eq!(
        TwincatReader.sniff(&Source::File {
            name: "X.tsproj",
            bytes: system.as_bytes()
        }),
        Sniff::Yes
    );
    let project = read_bytes("X.tsproj", system.as_bytes()).unwrap();
    assert_eq!(project.controller.name, "X");
    assert_eq!(
        project.source.software_version.as_deref(),
        Some("3.1.4022.14")
    );
    assert_eq!(
        codes(&project),
        vec!["system-configuration-not-read", "sources-not-read"]
    );
}
