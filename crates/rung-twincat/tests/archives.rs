//! TwinCAT archives (`.tnzip`, `.tszip`, `.tpzip`): the project inside is
//! read exactly as the folder it was saved from, and a hostile archive is
//! refused. The archives are built here from the fixture folders.

mod common;
#[path = "../../rung-safe/tests/support/zip_writer.rs"]
mod zip_writer;

use common::*;
use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::Project;
use rung_twincat::TwincatReader;
use zip_writer::{build, entry, stored, unix, zip_folder, Entry};

/// The TcUnit fixture: a `.tsproj` above one PLC project folder.
const TCUNIT: &str = "third_party/twincat/tcunit/TcUnit";

fn read_archive(name: &str, bytes: &[u8]) -> Result<Project, ReadError> {
    TwincatReader.read(&Source::File { name, bytes }, &ReadOptions::default())
}

#[test]
fn a_project_archive_reads_identically_to_its_folder() {
    let folder = fixtures().join(TCUNIT);
    let from_folder = read_folder(&folder).unwrap();
    assert!(
        from_folder.controller.programs.len() >= 2 && !from_folder.controller.data_types.is_empty()
    );

    let bytes = zip_folder(&folder, "", &[]);
    assert_eq!(
        TwincatReader.sniff(&Source::File {
            name: "TcUnit.tszip",
            bytes: &bytes
        }),
        Sniff::Yes
    );
    let from_archive = read_archive("TcUnit.tszip", &bytes).unwrap();
    assert_eq!(
        from_archive, from_folder,
        "the same model, diagnostics and file locations included"
    );
    assert_eq!(from_archive.fingerprint(), from_folder.fingerprint());
    assert_eq!(
        from_archive.source.software_version,
        from_folder.source.software_version
    );
}

#[test]
fn a_plc_project_archive_and_a_solution_archive_read_like_their_folders() {
    // .tpzip: the PLC project folder alone.
    let plc_folder = fixtures().join(TCUNIT).join("TcUnit");
    let from_folder = read_folder(&plc_folder).unwrap();
    let from_archive = read_archive("TcUnit.tpzip", &zip_folder(&plc_folder, "", &[])).unwrap();
    assert_eq!(from_archive, from_folder);

    // .tnzip: the solution folder, one level above the TwinCAT project.
    let whole = read_folder(&fixtures().join(TCUNIT)).unwrap();
    let solution = read_archive(
        "TcUnit.tnzip",
        &zip_folder(&fixtures().join(TCUNIT), "TcUnit/", &[]),
    )
    .unwrap();
    // Only the file locations differ: they carry the extra folder level.
    assert_eq!(solution.fingerprint(), whole.fingerprint());
    assert_eq!(solution.controller, whole.controller);
}

#[test]
fn an_archive_is_known_by_its_first_bytes_and_its_name_together() {
    let bytes = build(&[stored(
        "POUs/MAIN.TcPOU",
        &bytes_of("handwritten/twincat_minimal/MAIN.TcPOU"),
    )]);
    for name in ["Line4.tnzip", "Line4.tszip", "Line4.TPZIP"] {
        assert_eq!(
            TwincatReader.sniff(&Source::File {
                name,
                bytes: &bytes
            }),
            Sniff::Yes,
            "{name}"
        );
    }
    // Any other zip is for the registry to look into, not for this reader to claim.
    assert_eq!(
        TwincatReader.sniff(&Source::File {
            name: "Line4.zip",
            bytes: &bytes
        }),
        Sniff::No
    );
    // The name alone, on something that is not a zip, is not enough.
    assert_eq!(
        TwincatReader.sniff(&Source::File {
            name: "Line4.tszip",
            bytes: b"hello"
        }),
        Sniff::No
    );
    let project = read_archive("Line4.tpzip", &bytes).unwrap();
    assert_eq!(project.controller.name, "Line4");
    assert_eq!(project.controller.programs.len(), 1);
}

#[test]
fn an_archive_with_several_plc_projects_says_so() {
    let main = bytes_of("handwritten/twincat_minimal/MAIN.TcPOU");
    let plc = b"<Project xmlns=\"http://schemas.microsoft.com/developer/msbuild/2003\"><PropertyGroup><Name>P</Name></PropertyGroup>\
                <ItemGroup><Compile Include=\"MAIN.TcPOU\"/></ItemGroup></Project>";
    let bytes = build(&[
        entry("A/A.plcproj", plc),
        entry("A/MAIN.TcPOU", &main),
        entry("B/B.plcproj", plc),
        entry("B/MAIN.TcPOU", &main),
    ]);
    let error = read_archive("Plant.tnzip", &bytes).unwrap_err();
    assert!(
        matches!(&error, ReadError::Unsupported { message, .. } if message.contains("2 PLC projects")),
        "{error:?}"
    );
}

#[test]
fn hostile_archives_are_refused_with_the_reason() {
    let main = bytes_of("handwritten/twincat_minimal/MAIN.TcPOU");
    let cases: Vec<(&str, Vec<Entry>, &str)> = vec![
        (
            "climbing name",
            vec![stored("../../MAIN.TcPOU", &main)],
            "climbs out",
        ),
        (
            "absolute name",
            vec![stored("C:\\TwinCAT\\MAIN.TcPOU", &main)],
            "colon",
        ),
        (
            "symbolic link",
            vec![unix("MAIN.TcPOU", b"/etc/passwd", 0o120777)],
            "symbolic link",
        ),
        (
            "encrypted",
            vec![Entry {
                flags: 1,
                ..stored("MAIN.TcPOU", &main)
            }],
            "encrypted",
        ),
        (
            "bomb",
            vec![entry("MAIN.TcPOU", &vec![b' '; 8 << 20])],
            "times its compressed size",
        ),
        (
            "same name twice",
            vec![stored("MAIN.TcPOU", &main), stored("main.tcpou", &main)],
            "two entries",
        ),
    ];
    for (what, entries, word) in cases {
        let error = read_archive("Line4.tszip", &build(&entries)).unwrap_err();
        assert!(
            matches!(error, ReadError::Refused { .. }),
            "{what}: {error:?}"
        );
        assert!(error.to_string().contains(word), "{what}: {error}");
    }
    // The caller's limits are the archive's caps.
    let bytes = build(&[
        entry("POUs/MAIN.TcPOU", &main),
        entry("POUs/B.TcPOU", &main),
    ]);
    let small = ReadOptions {
        max_expanded_bytes: main.len() as u64 + 10,
        ..ReadOptions::default()
    };
    let error = TwincatReader
        .read(
            &Source::File {
                name: "Line4.tszip",
                bytes: &bytes,
            },
            &small,
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("expands to more than"),
        "{error}"
    );
    let few = ReadOptions {
        max_files: 1,
        ..ReadOptions::default()
    };
    let error = TwincatReader
        .read(
            &Source::File {
                name: "Line4.tszip",
                bytes: &bytes,
            },
            &few,
        )
        .unwrap_err();
    assert!(error.to_string().contains("more than 1 entries"), "{error}");
    // Cut short anywhere, it is an error and not a panic.
    for cut in (0..bytes.len()).step_by(17) {
        assert!(
            read_archive("Line4.tszip", &bytes[..cut]).is_err(),
            "cut at {cut}"
        );
    }
}
