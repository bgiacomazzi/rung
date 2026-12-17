//! Zip archives through the registry: known by their first bytes, opened
//! by what they hold, listed when they hold several projects, and held to
//! every cap. The archives are built here from the fixture files.

// The CODESYS project builder brings the zip writer with it.
#[path = "../../rung-codesys/tests/support/mod.rs"]
mod codesys_support;

use codesys_support::zip_writer::{build, entry, stored, zip_folder, Entry};
use rung_formats::archive::open_inside;
use rung_formats::{open, open_any, read_bytes, read_bytes_any, Opened, ReadError, ReadOptions};
use rung_model::{Project, SourceFormat};
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn fixture(relative: &str) -> Vec<u8> {
    std::fs::read(fixtures().join(relative)).unwrap_or_else(|error| panic!("{relative}: {error}"))
}

fn options() -> ReadOptions {
    ReadOptions::default()
}

fn project(name: &str, bytes: &[u8]) -> Project {
    read_bytes(name, bytes, &options()).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Paths and formats of what an archive lists.
fn listed(name: &str, bytes: &[u8]) -> Vec<(String, String)> {
    match read_bytes_any(name, bytes, None, &options()).unwrap() {
        Opened::Several(contents) => contents
            .items
            .into_iter()
            .map(|item| (item.path, item.format))
            .collect(),
        Opened::Project(project) => {
            panic!("{name} opened as one project: {}", project.controller.name)
        }
    }
}

const TCUNIT: &str = "third_party/twincat/tcunit/TcUnit";
const WORKSPACE: &str = "third_party/siemens/practicalseries/CON100";
const L5X: &str = "handwritten/rockwell_minimal.L5X";
const L5X_OTHER: &str = "third_party/rockwell/sample_no_dependencies.L5X";
const ACD: &str = "third_party/acd/logixdb/Test.ACD";
const PLCOPEN: &str = "handwritten/plcopen_minimal.xml";

#[test]
fn a_zip_is_known_by_its_first_bytes_whatever_it_is_called() {
    let from_folder = open(&fixtures().join(TCUNIT), &options()).unwrap();
    let bytes = zip_folder(&fixtures().join(TCUNIT), "", &[]);
    for name in [
        "TcUnit.tszip",
        "TcUnit.zip",
        "backup.bin",
        "TcUnit",
        "TcUnit.L5X",
    ] {
        let from_archive = project(name, &bytes);
        assert_eq!(from_archive.source.format, SourceFormat::Twincat, "{name}");
        assert_eq!(
            from_archive.fingerprint(),
            from_folder.fingerprint(),
            "{name}"
        );
        assert_eq!(from_archive.controller, from_folder.controller, "{name}");
        assert_eq!(from_archive.diagnostics, from_folder.diagnostics, "{name}");
        assert_eq!(from_archive.source.file_name.as_deref(), Some(name));
    }
}

#[test]
fn a_twincat_project_below_other_folders_is_found() {
    let from_folder = open(&fixtures().join(TCUNIT), &options()).unwrap();
    let bytes = zip_folder(&fixtures().join(TCUNIT), "backups/2026/TcUnit/", &[]);
    assert_eq!(
        project("plant.zip", &bytes).fingerprint(),
        from_folder.fingerprint()
    );
}

#[test]
fn a_siemens_workspace_in_a_zip_opens_like_the_folder() {
    let from_folder = open(&fixtures().join(WORKSPACE), &options()).unwrap();
    assert!(from_folder.rung_count() > 0);
    let bytes = zip_folder(&fixtures().join(WORKSPACE), "export/CON100/", &[]);
    let from_archive = project("workspace.zip", &bytes);
    assert_eq!(from_archive.fingerprint(), from_folder.fingerprint());
    assert_eq!(from_archive.controller, from_folder.controller);

    // A folder of exports without the workspace marker is one project too.
    let loose = zip_folder(&fixtures().join(WORKSPACE), "", &[".config"]);
    let from_loose = project("exports.zip", &loose);
    assert_eq!(
        from_loose.controller.programs.len(),
        from_folder.controller.programs.len()
    );
    // One export alone is that file.
    let block = "handwritten/siemens_minimal/FC_MotorStart.xml";
    let alone = build(&[entry("FC_MotorStart.xml", &fixture(block))]);
    assert_eq!(
        project("one.zip", &alone).fingerprint(),
        project("FC_MotorStart.xml", &fixture(block)).fingerprint()
    );
}

#[test]
fn one_rockwell_or_plcopen_file_in_a_zip_opens_as_that_file() {
    for (relative, format) in [
        (L5X, SourceFormat::RockwellL5x),
        (ACD, SourceFormat::RockwellAcd),
        (PLCOPEN, SourceFormat::PlcopenXml),
    ] {
        let content = fixture(relative);
        let direct = project(relative.rsplit('/').next().unwrap(), &content);
        assert_eq!(direct.source.format, format);
        // The name inside says nothing: the content decides.
        let bytes = build(&[
            stored("notes.txt", b"see attached"),
            entry("sent/attachment.dat", &content),
        ]);
        let from_archive = project("mail.zip", &bytes);
        assert_eq!(from_archive.source.format, format, "{relative}");
        assert_eq!(
            from_archive.fingerprint(),
            direct.fingerprint(),
            "{relative}"
        );
    }
}

#[test]
fn several_projects_are_listed_and_each_can_be_opened() {
    let bytes = build(&[
        entry("line1/Motor.L5X", &fixture(L5X)),
        entry("line2/Sample.L5X", &fixture(L5X_OTHER)),
        entry("plcopen/project.xml", &fixture(PLCOPEN)),
        stored("readme.txt", b"three programs"),
    ]);
    assert_eq!(
        listed("plant.zip", &bytes),
        vec![
            ("line1/Motor.L5X".to_string(), "Rockwell L5X".to_string()),
            ("line2/Sample.L5X".to_string(), "Rockwell L5X".to_string()),
            ("plcopen/project.xml".to_string(), "PLCopen XML".to_string()),
        ]
    );
    // A caller that needs one project is told what there is.
    let error = read_bytes("plant.zip", &bytes, &options()).unwrap_err();
    assert!(
        matches!(&error, ReadError::Unsupported { message, .. } if message.contains("3 controller programs") && message.contains("line2/Sample.L5X")),
        "{error:?}"
    );

    // The chooser's call.
    let picked = open_inside("plant.zip", &bytes, "line2/Sample.L5X", &options()).unwrap();
    assert_eq!(
        picked.fingerprint(),
        project("Sample.L5X", &fixture(L5X_OTHER)).fingerprint()
    );
    assert!(matches!(
        open_inside("plant.zip", &bytes, "line9/None.L5X", &options()),
        Err(ReadError::Unsupported { .. })
    ));
    assert!(open_inside("plant.zip", &bytes, "../plant.zip", &options()).is_err());

    // The same from disk: the archive's path, then the path inside it.
    let folder = std::env::temp_dir().join(format!("rung-formats-archives-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("plant.zip");
    std::fs::write(&path, &bytes).unwrap();
    assert!(
        matches!(open_any(&path, &options()).unwrap(), Opened::Several(contents) if contents.items.len() == 3)
    );
    let by_path = open(&path.join("line1").join("Motor.L5X"), &options()).unwrap();
    assert_eq!(
        by_path.fingerprint(),
        project("Motor.L5X", &fixture(L5X)).fingerprint()
    );
    assert!(matches!(
        open(&path.join("nothing/here"), &options()),
        Err(ReadError::Unsupported { .. })
    ));
    assert!(matches!(
        open(&folder.join("missing.zip/line1"), &options()),
        Err(ReadError::Io { .. })
    ));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn projects_of_different_kinds_and_several_plc_projects_are_each_listed() {
    let main = fixture("handwritten/twincat_minimal/MAIN.TcPOU");
    let plc = b"<Project xmlns=\"http://schemas.microsoft.com/developer/msbuild/2003\"><PropertyGroup><Name>P</Name></PropertyGroup>\
                <ItemGroup><Compile Include=\"MAIN.TcPOU\"/></ItemGroup></Project>";
    let mut entries = vec![
        entry("Cell/A/A.plcproj", plc),
        entry("Cell/A/MAIN.TcPOU", &main),
        entry("Cell/B/B.plcproj", plc),
        entry("Cell/B/MAIN.TcPOU", &main),
        entry(
            "Cell/Cell.tsproj",
            b"<TcSmProject TcVersion=\"3.1.4024.53\"><Project/></TcSmProject>",
        ),
        entry("drive/Motor.L5X", &fixture(L5X)),
    ];
    let workspace = fixtures().join(WORKSPACE);
    for file in rung_safe::fs::walk(&workspace, &rung_safe::fs::WalkLimits::default()).unwrap() {
        entries.push(entry(
            &format!("siemens/CON100/{}", file.relative),
            &std::fs::read(&file.path).unwrap(),
        ));
    }
    let bytes = build(&entries);
    let found = listed("Cell.tnzip", &bytes);
    let expected = [
        ("Cell/A", "TwinCAT 3"),
        ("Cell/B", "TwinCAT 3"),
        ("drive/Motor.L5X", "Rockwell L5X"),
        ("siemens/CON100", "Siemens TIA Portal"),
    ];
    assert_eq!(
        found
            .iter()
            .map(|(path, format)| (path.as_str(), format.as_str()))
            .collect::<Vec<_>>(),
        expected
    );
    let plc_a = open_inside("Cell.tnzip", &bytes, "Cell/A", &options()).unwrap();
    assert_eq!(plc_a.controller.name, "P");
    assert_eq!(plc_a.controller.programs.len(), 1);
    let siemens = open_inside("Cell.tnzip", &bytes, "siemens/CON100", &options()).unwrap();
    assert_eq!(
        siemens.fingerprint(),
        open(&workspace, &options()).unwrap().fingerprint()
    );
}

#[test]
fn an_archive_inside_an_archive_is_looked_into_one_level_and_no_further() {
    let from_folder = open(&fixtures().join(TCUNIT), &options()).unwrap();
    let inner = zip_folder(&fixtures().join(TCUNIT), "", &[]);
    let outer = build(&[
        stored("handover/TcUnit.tszip", &inner),
        stored("handover/readme.txt", b"as built"),
    ]);
    assert_eq!(
        project("handover.zip", &outer).fingerprint(),
        from_folder.fingerprint()
    );

    // Two inner archives: listed under their own names, opened by them.
    let l5x = build(&[entry("Motor.L5X", &fixture(L5X))]);
    let two = build(&[
        stored("a/TcUnit.tszip", &inner),
        stored("b/drive.zip", &l5x),
    ]);
    let found = listed("two.zip", &two);
    assert_eq!(
        found[0],
        ("a/TcUnit.tszip".to_string(), "TwinCAT 3".to_string())
    );
    assert_eq!(
        found[1],
        (
            "b/drive.zip/Motor.L5X".to_string(),
            "Rockwell L5X".to_string()
        )
    );
    let picked = open_inside("two.zip", &two, "a/TcUnit.tszip", &options()).unwrap();
    assert_eq!(picked.fingerprint(), from_folder.fingerprint());

    // Two levels down is not looked into.
    let deep = build(&[stored("outer.zip", &build(&[stored("inner.zip", &l5x)]))]);
    let error = read_bytes("deep.zip", &deep, &options()).unwrap_err();
    assert!(
        matches!(&error, ReadError::Unsupported { message, .. } if message.contains("no controller program")),
        "{error:?}"
    );
}

#[test]
fn every_cap_holds_on_this_path_and_inside_inner_archives() {
    let l5x = fixture(L5X);
    let refused = |name: &str, bytes: &[u8], options: &ReadOptions, word: &str| {
        let error = read_bytes(name, bytes, options).unwrap_err();
        assert!(
            matches!(error, ReadError::Refused { .. }),
            "{name}: {error:?}"
        );
        assert!(error.to_string().contains(word), "{name}: {error}");
    };
    let bomb = entry("big.L5X", &vec![b' '; 8 << 20]);
    refused(
        "bomb.zip",
        &build(std::slice::from_ref(&bomb)),
        &options(),
        "times its compressed size",
    );
    refused(
        "climb.zip",
        &build(&[stored("../Motor.L5X", &l5x)]),
        &options(),
        "climbs out",
    );
    refused(
        "locked.zip",
        &build(&[Entry {
            flags: 1,
            ..stored("Motor.L5X", &l5x)
        }]),
        &options(),
        "encrypted",
    );
    let two = build(&[entry("a.L5X", &l5x), entry("b.L5X", &l5x)]);
    let small = ReadOptions {
        max_expanded_bytes: l5x.len() as u64 + 1,
        ..options()
    };
    refused("total.zip", &two, &small, "expands to more than");
    let one_file = ReadOptions {
        max_file_bytes: l5x.len() as u64 - 1,
        ..options()
    };
    assert!(read_bytes("entry.zip", &two, &one_file).is_err());
    let few = ReadOptions {
        max_files: 1,
        ..options()
    };
    refused("count.zip", &two, &few, "more than 1 entries");

    // The same inside an inner archive: it shares the outer one's allowance.
    let inner = build(&[entry("a.L5X", &l5x)]);
    let outer = build(&[stored("inner.zip", &inner)]);
    assert_eq!(
        project("outer.zip", &outer).fingerprint(),
        project("a.L5X", &l5x).fingerprint()
    );
    let tight = ReadOptions {
        max_expanded_bytes: inner.len() as u64 + l5x.len() as u64 - 1,
        ..options()
    };
    refused("outer.zip", &outer, &tight, "expands to more than");
    refused("outer.zip", &outer, &few, "more than 1 entries");
    refused(
        "outer.zip",
        &build(&[stored("inner.zip", &build(&[bomb]))]),
        &options(),
        "times its compressed size",
    );
    refused(
        "outer.zip",
        &build(&[stored("inner.zip", &build(&[stored("C:\\x.L5X", &l5x)]))]),
        &options(),
        "colon",
    );
}

#[test]
fn an_archive_with_nothing_rung_reads_says_so() {
    let bytes = build(&[
        stored("readme.txt", b"hello"),
        entry("photo.jpg", &[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]),
    ]);
    let error = read_bytes("holiday.zip", &bytes, &options()).unwrap_err();
    assert!(
        matches!(&error, ReadError::Unsupported { format, message } if format == "Zip archive" && message.contains("no controller program")),
        "{error:?}"
    );
    assert!(read_bytes("empty.zip", &build(&[]), &options()).is_err());
}

#[test]
fn a_tia_portal_project_in_an_archive_is_read_from_its_data_file() {
    // A project archive: the project folder with its project file and data
    // file. The data file is built in test code by the reader's own helper.
    let data = rung_tia::object::testobjects::file();
    let bytes = build(&[
        entry("Line4/Line4.ap17", b"<?xml version=\"1.0\"?><Project/>"),
        stored("Line4/System/PEData.plf", &data),
        stored("Line4/System/PEData.idx", &[1, 2, 3]),
    ]);
    for name in ["Line4.zap17", "Line4.zip"] {
        let project = read_bytes(name, &bytes, &options()).unwrap();
        assert_eq!(project.source.reader, "tia");
        assert_eq!(project.source.software_version.as_deref(), Some("V17"));
        assert_eq!(project.source.file_name.as_deref(), Some(name));
    }
    // The data file alone opens too.
    assert_eq!(
        read_bytes("PEData.plf", &data, &options())
            .unwrap()
            .source
            .reader,
        "tia"
    );

    // A damaged data file is an error that names the format, never a panic.
    let damaged = build(&[
        entry("Line4/Line4.ap19", b"<?xml version=\"1.0\"?><Project/>"),
        stored(
            "Line4/System/PEData.plf",
            &[0x40, 0, 0, 0, 1, 0, 0, 0, 9, 9, 9, 9],
        ),
    ]);
    let error = read_bytes("Line4.zap19", &damaged, &options()).unwrap_err();
    assert!(
        matches!(&error, ReadError::Malformed { format, .. } if format == "TIA Portal project"),
        "{error:?}"
    );
    let mut cut = data.clone();
    cut.truncate(data.len() - 9);
    assert!(read_bytes("PEData.plf", &cut, &options()).is_err());

    // A project larger than the allowance is not expanded whole: its data
    // file is still read when that fits, and when it does not the error
    // names the project and says it is too large, not that it is missing.
    let tight = ReadOptions {
        max_expanded_bytes: 40,
        ..options()
    };
    let error = read_bytes("Line4.zap19", &damaged, &tight).unwrap_err();
    assert!(
        matches!(&error, ReadError::Malformed { format, .. } if format == "TIA Portal project"),
        "{error:?}"
    );
    let tighter = ReadOptions {
        max_expanded_bytes: 10,
        ..options()
    };
    let error = read_bytes("Line4.zap19", &damaged, &tighter).unwrap_err();
    assert!(
        matches!(&error, ReadError::TooLarge { .. })
            && error.to_string().contains("TIA Portal V19"),
        "{error}"
    );
    let whole = build(&[
        entry("Line4/Line4.ap19", &[b' '; 64]),
        stored("Line4/System/PEData.plf", &data),
    ]);
    let tight = ReadOptions {
        max_expanded_bytes: data.len() as u64 + 8,
        ..options()
    };
    assert_eq!(
        read_bytes("Line4.zap19", &whole, &tight)
            .unwrap()
            .source
            .reader,
        "tia"
    );

    // A name alone does not hide what lies beside it.
    let stray = build(&[
        entry("notes.ap1", b"shopping"),
        entry("Motor.L5X", &fixture(L5X)),
    ]);
    assert!(open_inside("handover.zip", &stray, "Motor.L5X", &options()).is_ok());

    // The project file without the data file is named, and the error says where the data is.
    let alone = build(&[
        entry("Line4/Line4.ap15_1", b"<Project/>"),
        entry("exports/Motor.L5X", &fixture(L5X)),
    ]);
    match read_bytes_any("handover.zip", &alone, None, &options()).unwrap() {
        Opened::Several(contents) => {
            assert_eq!(contents.items.len(), 2);
            assert_eq!(contents.items[0].path, "Line4");
            assert_eq!(
                contents.items[0].format,
                "Siemens TIA Portal V15.1 project (its data file is not here)"
            );
            assert!(!contents.items[0].readable && contents.items[0].note.is_some());
            assert!(contents.items[1].readable);
        }
        Opened::Project(_) => panic!("opened as one project"),
    }
    let error = open_inside("handover.zip", &alone, "Line4", &options())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("V15.1") && error.contains("System/PEData.plf"),
        "{error}"
    );
    assert!(open_inside("handover.zip", &alone, "exports/Motor.L5X", &options()).is_ok());

    // Beside something else Rung reads, both are listed and each opens.
    let mixed = build(&[
        entry("Line4/Line4.ap17", b"<Project/>"),
        stored("Line4/System/PEData.plf", &data),
        entry("exports/Motor.L5X", &fixture(L5X)),
    ]);
    match read_bytes_any("handover.zip", &mixed, None, &options()).unwrap() {
        Opened::Several(contents) => {
            assert_eq!(contents.items.len(), 2);
            assert!(contents.items.iter().all(|item| item.readable));
            assert_eq!(contents.items[0].format, "TIA Portal project");
        }
        Opened::Project(_) => panic!("opened as one project"),
    }
    assert_eq!(
        open_inside("handover.zip", &mixed, "Line4", &options())
            .unwrap()
            .source
            .reader,
        "tia"
    );
}

#[test]
fn a_codesys_project_is_read_alone_and_inside_a_project_archive() {
    let codesys = codesys_support::sample().zip();
    let project = read_bytes("Mixer.project", &codesys, &options()).unwrap();
    assert_eq!(project.source.reader, "codesys-project");
    assert_eq!(project.source.file_name.as_deref(), Some("Mixer.project"));
    assert_eq!(project.controller.programs.len(), 3);
    // The name does not matter: the members say what it is.
    assert!(read_bytes("Mixer.zip", &codesys, &options()).is_ok());

    let archive = build(&[
        stored("Mixer.project", &codesys),
        stored("repositories/readme.txt", b"libraries"),
    ]);
    let project = read_bytes("Mixer.projectarchive", &archive, &options()).unwrap();
    assert_eq!(project.controller.programs.len(), 3);

    // The integrity-check container is named for what it is, not as unknown.
    let mut sealed = vec![
        0x23, 0x89, 0xed, 0x33, 0x14, 0xbd, 0x93, 0x4b, 0x8d, 0xa9, 0x5d, 0x91, 0x08, 0xc5, 0x32,
        0x35,
    ];
    sealed.extend([7u8; 256]);
    let text = read_bytes("Mixer.project", &sealed, &options())
        .unwrap_err()
        .to_string();
    assert!(
        text.contains("integrity check") && text.contains("PLCopen XML"),
        "{text}"
    );
    let text = read_bytes("Vendor.compiled-library", &sealed, &options())
        .unwrap_err()
        .to_string();
    assert!(text.contains("protected"), "{text}");

    // A project past the caps is refused for that, not sent to look for
    // an archive it is not in.
    let small = ReadOptions {
        max_expanded_bytes: 64,
        ..options()
    };
    let error = read_bytes("Mixer.project", &codesys, &small).unwrap_err();
    assert!(matches!(error, ReadError::Refused { .. }), "{error:?}");
    let text = error.to_string();
    assert!(
        text.contains("expands to more than") && !text.contains("archive and open it"),
        "{text}"
    );

    // The reader gives the same answer when it is handed the file itself.
    let source = rung_formats::Source::File {
        name: "Mixer.project",
        bytes: &codesys,
    };
    assert_eq!(
        rung_formats::read_source(&source, &options())
            .unwrap()
            .controller
            .programs
            .len(),
        3
    );
}

#[test]
fn a_codesys_project_deeper_in_an_archive_is_named_with_what_to_do() {
    let handover = build(&[
        stored(
            "plc/0e8a3f2c-0000-4000-8000-000000000001.meta",
            &[1, 2, 3, 4],
        ),
        stored(
            "plc/__shared_data_storage_string_table__.auxiliary",
            &[2, 0, 0, 0],
        ),
        entry(
            "plc/devicesmetainformation.auxiliary",
            b"<Devices><Device><DeviceVersion>3.5.21.50</DeviceVersion></Device></Devices>",
        ),
    ]);
    let text = read_bytes("handover.zip", &handover, &options())
        .unwrap_err()
        .to_string();
    assert!(
        text.contains("CODESYS V3 (device version 3.5.21.50) project"),
        "{text}"
    );
    assert!(text.contains("on its own"), "{text}");
}

const SEALED: [u8; 16] = [
    0x23, 0x89, 0xed, 0x33, 0x14, 0xbd, 0x93, 0x4b, 0x8d, 0xa9, 0x5d, 0x91, 0x08, 0xc5, 0x32, 0x35,
];

fn sealed() -> Vec<u8> {
    let mut bytes = SEALED.to_vec();
    bytes.extend([7u8; 256]);
    bytes
}

#[test]
fn a_codesys_project_file_inside_an_archive_is_listed_and_read() {
    let codesys = codesys_support::sample().zip();
    let direct = read_bytes("Mixer.project", &codesys, &options()).unwrap();

    // The only project in the archive: the archive opens as it.
    let alone = build(&[
        stored("plc/Mixer.project", &codesys),
        stored("readme.txt", b"the mixer"),
    ]);
    let project = read_bytes("handover.zip", &alone, &options()).unwrap();
    assert_eq!(project.source.reader, "codesys-project");
    assert_eq!(project.fingerprint(), direct.fingerprint());

    // Beside other things: each is listed, the ones that cannot be read with the reason.
    let project_archive = build(&[
        stored("Mixer.project", &codesys),
        stored("repositories/readme.txt", b"libraries"),
    ]);
    let mixed = build(&[
        stored("plc/Mixer.project", &codesys),
        stored("plc/Sealed.project", &sealed()),
        stored("plc/Old.projectarchive", &project_archive),
        entry("exports/Motor.L5X", &fixture(L5X)),
        entry(
            "ide/.project",
            b"<?xml version=\"1.0\"?>\n<projectDescription><name>x</name></projectDescription>",
        ),
    ]);
    let Opened::Several(contents) =
        read_bytes_any("handover.zip", &mixed, None, &options()).unwrap()
    else {
        panic!("opened as one project")
    };
    let found: Vec<(&str, &str, bool)> = contents
        .items
        .iter()
        .map(|item| (item.path.as_str(), item.format.as_str(), item.readable))
        .collect();
    assert_eq!(
        found,
        [
            ("exports/Motor.L5X", "Rockwell L5X", true),
            ("plc/Mixer.project", "CODESYS project", true),
            ("plc/Old.projectarchive", "CODESYS project", false),
            ("plc/Sealed.project", "CODESYS project", false),
        ]
    );
    let note = |path: &str| {
        contents
            .items
            .iter()
            .find(|item| item.path == path)
            .and_then(|item| item.note.clone())
            .unwrap()
    };
    assert!(
        note("plc/Sealed.project").contains("integrity check"),
        "{}",
        note("plc/Sealed.project")
    );
    assert!(
        note("plc/Old.projectarchive").contains("on its own"),
        "{}",
        note("plc/Old.projectarchive")
    );

    let inside = open_inside("handover.zip", &mixed, "plc/Mixer.project", &options()).unwrap();
    assert_eq!(inside.fingerprint(), direct.fingerprint());
    let error = open_inside("handover.zip", &mixed, "plc/Sealed.project", &options())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("integrity check") && error.contains("PLCopen XML"),
        "{error}"
    );
    let error = open_inside("handover.zip", &mixed, "plc/Old.projectarchive", &options())
        .unwrap_err()
        .to_string();
    assert!(error.contains("on its own"), "{error}");
}

#[test]
fn a_codesys_project_inside_an_archive_shares_the_callers_allowance() {
    let codesys = codesys_support::sample().zip();
    let filler = vec![b'x'; 4096];
    let archive = build(&[
        stored("plc/Mixer.project", &codesys),
        stored("notes.txt", &filler),
    ]);
    // What the archive expands to, and what reading the project takes on top of it.
    let outer = (codesys.len() + filler.len()) as u64;
    let enough = (1..1 << 20)
        .map(|extra| outer + extra * 256)
        .find(|total| {
            read_bytes(
                "handover.zip",
                &archive,
                &ReadOptions {
                    max_expanded_bytes: *total,
                    ..options()
                },
            )
            .is_ok()
        })
        .expect("some allowance is enough");
    let alone = (1..1 << 20)
        .map(|bytes| bytes * 256)
        .find(|total| {
            read_bytes(
                "Mixer.project",
                &codesys,
                &ReadOptions {
                    max_expanded_bytes: *total,
                    ..options()
                },
            )
            .is_ok()
        })
        .expect("some allowance is enough");
    // Inside the archive the project gets what the archive left, not a fresh allowance.
    assert!(
        enough >= outer + alone - 256,
        "read with {enough} bytes; the archive is {outer} and the project alone needs {alone}"
    );
    let short = ReadOptions {
        max_expanded_bytes: outer + alone - 512,
        ..options()
    };
    // Which of the two it is depends on what ran out first: room to expand a
    // file of the project, or room for what is built from it.
    let error = read_bytes("handover.zip", &archive, &short).unwrap_err();
    assert!(
        matches!(
            error,
            ReadError::Refused { .. } | ReadError::TooLarge { .. }
        ),
        "{error:?}"
    );
}

#[test]
fn the_project_file_of_a_project_archive_can_be_named_after_it() {
    let codesys = codesys_support::sample().zip();
    let archive = build(&[
        stored("Mixer.project", &codesys),
        stored("repositories/readme.txt", b"libraries"),
    ]);
    let whole = read_bytes("Mixer.projectarchive", &archive, &options()).unwrap();
    for inside in ["Mixer.project", "/Mixer.project/"] {
        let Opened::Project(named) =
            read_bytes_any("Mixer.projectarchive", &archive, Some(inside), &options()).unwrap()
        else {
            panic!("listed")
        };
        assert_eq!(named.source.reader, "codesys-project");
        assert_eq!(named.fingerprint(), whole.fingerprint());
    }
    // The caller's limits hold on this path too.
    let small = ReadOptions {
        max_expanded_bytes: 64,
        ..options()
    };
    let error = read_bytes_any(
        "Mixer.projectarchive",
        &archive,
        Some("Mixer.project"),
        &small,
    )
    .unwrap_err();
    assert!(matches!(error, ReadError::Refused { .. }), "{error:?}");
    // Anything else named inside it is not there to open.
    assert!(read_bytes_any(
        "Mixer.projectarchive",
        &archive,
        Some("Other.project"),
        &options()
    )
    .is_err());
    // Under another name the same bytes are a zip that holds one project file.
    let Opened::Project(renamed) =
        read_bytes_any("backup.zip", &archive, Some("Mixer.project"), &options()).unwrap()
    else {
        panic!("listed")
    };
    assert_eq!(renamed.fingerprint(), whole.fingerprint());
}

#[test]
fn a_folder_lists_codesys_project_files_with_whether_they_open() {
    let dir = std::env::temp_dir().join(format!(
        "rung-formats-codesys-folder-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("plc")).unwrap();
    let codesys = codesys_support::sample().zip();
    let sealed_archive = build(&[stored("Sealed.project", &sealed())]);
    for (name, bytes) in [
        ("plc/Mixer.project", &codesys[..]),
        (
            "plc/Mixer.projectarchive",
            &build(&[stored("Mixer.project", &codesys)])[..],
        ),
        ("plc/Sealed.project", &sealed()[..]),
        ("plc/Sealed.projectarchive", &sealed_archive[..]),
        ("plc/Motor.L5X", &fixture(L5X)[..]),
        // Not CODESYS: another program's file of the name, and a zip of something else.
        (
            "plc/.project",
            &b"<?xml version=\"1.0\"?>\n<projectDescription><name>x</name></projectDescription>"[..],
        ),
        (
            "plc/notes.project",
            &build(&[stored("notes.txt", b"hello")])[..],
        ),
    ] {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    let contents = rung_formats::folder::list(&dir, &options()).unwrap();
    let found: Vec<(&str, &str, bool)> = contents
        .files
        .iter()
        .map(|file| (file.relative.as_str(), file.format.as_str(), file.readable))
        .collect();
    assert_eq!(
        found,
        [
            ("plc/Mixer.project", "CODESYS project", true),
            ("plc/Mixer.projectarchive", "CODESYS project", true),
            ("plc/Motor.L5X", "Rockwell L5X", true),
            ("plc/Sealed.project", "CODESYS project", false),
            ("plc/Sealed.projectarchive", "CODESYS project", false),
        ]
    );
    for file in &contents.files {
        assert_eq!(file.note.is_none(), file.readable, "{file:?}");
        assert_eq!(
            open(&file.path, &options()).is_ok(),
            file.readable,
            "{}",
            file.relative
        );
        if let Some(note) = &file.note {
            assert!(note.contains("integrity check"), "{note}");
            assert_eq!(
                *note,
                open(&file.path, &options()).unwrap_err().to_string(),
                "the list gives the reason opening gives"
            );
        }
    }
    // The path of an archive and of the project file in it.
    let named = open_any(
        &dir.join("plc/Mixer.projectarchive/Mixer.project"),
        &options(),
    )
    .unwrap();
    assert!(
        matches!(named, Opened::Project(project) if project.source.reader == "codesys-project")
    );

    // The caller's limits: a file past the size for one file is said to be, and
    // one past what the listing may read in all is listed by its name alone.
    let tiny = ReadOptions {
        max_file_bytes: 64,
        ..options()
    };
    let listed = rung_formats::folder::list(&dir, &tiny).unwrap();
    let mixer = listed
        .files
        .iter()
        .find(|file| file.relative == "plc/Mixer.project")
        .unwrap();
    assert!(
        !mixer.readable
            && mixer
                .note
                .as_deref()
                .is_some_and(|note| note.contains("larger than 64 bytes")),
        "{mixer:?}"
    );
    let spent = ReadOptions {
        max_expanded_bytes: 0,
        ..options()
    };
    let listed = rung_formats::folder::list(&dir, &spent).unwrap();
    assert!(
        listed
            .files
            .iter()
            .any(|file| file.relative == "plc/notes.project" && file.readable),
        "{:?}",
        listed.files
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn vendor_project_files_given_directly_are_named() {
    for (name, bytes, words) in [
        (
            "Line4.ap15_1",
            &b"<?xml version=\"1.0\"?><Project/>"[..],
            "Siemens TIA Portal V15.1 project",
        ),
        ("Line4.ap19", &b""[..], "Siemens TIA Portal V19 project"),
        ("Press.s7p", &[0u8, 1, 2][..], "Siemens STEP 7 project"),
        ("Mixer.pro", &[0x43, 0, 0, 1][..], "CODESYS V2.3 project"),
        ("Mixer.project", &[0u8, 9, 9][..], "CODESYS V3 project"),
    ] {
        let error = read_bytes(name, bytes, &options()).unwrap_err();
        assert!(
            matches!(error, ReadError::Unsupported { .. }),
            "{name}: {error:?}"
        );
        assert!(error.to_string().contains(words), "{name}: {error}");
    }
    // A TIA Portal data file is read; a damaged one is an error of that reader.
    let error = read_bytes("PEData.plf", &[0x40, 0, 1, 0, 1, 0, 0, 0], &options()).unwrap_err();
    assert!(
        matches!(&error, ReadError::Malformed { format, .. } if format == "TIA Portal project"),
        "{error:?}"
    );
    // A name is not enough to call a file a vendor project when its content is something Rung reads.
    assert!(read_bytes("Motor.pro", &fixture(L5X), &options()).is_ok());
    assert!(matches!(
        read_bytes("qt.pro", b"QT += core", &options()),
        Err(ReadError::Unrecognised { .. })
    ));
}

#[test]
fn a_data_file_made_to_fill_memory_is_refused_on_the_large_archive_path_too() {
    // A project file by name, and a "data file" that is a few kilobytes
    // packed and megabytes expanded. The archive as a whole is refused for
    // that ratio; the path that then reads only the data file of a vendor
    // project must hold the data file to the same ratio.
    let zeros = vec![0u8; 8 << 20];
    for folder in ["", "Line4/"] {
        let bomb = build(&[
            entry(&format!("{folder}x.ap19"), b"<Project/>"),
            entry(&format!("{folder}System/PEData.plf"), &zeros),
        ]);
        assert!(bomb.len() < 64 * 1024, "{} bytes", bomb.len());
        let error = read_bytes("bomb.zap19", &bomb, &options()).unwrap_err();
        assert!(matches!(error, ReadError::Refused { .. }), "{error:?}");
        assert!(
            error.to_string().contains("times its compressed size"),
            "{error}"
        );
    }
    // An honest data file beside something else that packs too well is still read.
    let data = rung_tia::object::testobjects::file();
    let padded = build(&[
        entry("Line4/Line4.ap19", b"<Project/>"),
        stored("Line4/System/PEData.plf", &data),
        entry("Line4/UserFiles/blank.bin", &zeros),
    ]);
    assert_eq!(
        read_bytes("Line4.zap19", &padded, &options())
            .unwrap()
            .source
            .reader,
        "tia"
    );
}

#[test]
fn a_data_file_that_cannot_be_expanded_is_reported_as_that() {
    // The data file is in the archive, and its packed bytes are damaged.
    // The answer must say so, not that the data file is missing.
    let broken = Entry {
        packed: Some(vec![0xff; 40]),
        ..entry("Line4/System/PEData.plf", &[7u8; 4000])
    };
    let alone = build(&[entry("Line4/Line4.ap19", b"<Project/>"), broken.clone()]);
    let error = read_bytes("Line4.zap19", &alone, &options()).unwrap_err();
    assert!(matches!(error, ReadError::Refused { .. }), "{error:?}");
    assert!(
        error.to_string().contains("PEData.plf") && !error.to_string().contains("not here"),
        "{error}"
    );

    // Beside another program it is listed with the same reason, and the other still opens.
    let mixed = build(&[
        entry("Line4/Line4.ap19", b"<Project/>"),
        broken,
        entry("exports/Motor.L5X", &fixture(L5X)),
    ]);
    match read_bytes_any("handover.zip", &mixed, None, &options()).unwrap() {
        Opened::Several(contents) => {
            let line = contents
                .items
                .iter()
                .find(|item| item.path == "Line4")
                .unwrap();
            assert!(!line.readable);
            assert_eq!(line.format, "TIA Portal project");
            assert!(
                line.note
                    .as_deref()
                    .is_some_and(|note| note.contains("PEData.plf")),
                "{:?}",
                line.note
            );
        }
        Opened::Project(_) => panic!("opened as one project"),
    }
    assert!(open_inside("handover.zip", &mixed, "exports/Motor.L5X", &options()).is_ok());
    let error = open_inside("handover.zip", &mixed, "Line4", &options()).unwrap_err();
    assert!(
        matches!(error, ReadError::Refused { .. }) && error.to_string().contains("PEData.plf"),
        "{error:?}"
    );
}
