//! Zip archives through the binary: an archive opens, draws, cross-references
//! and compares like the project it holds; one with several projects is
//! listed with the command that opens each; a vendor project is named.
//! The archives are built here from the fixture files.

mod support;
#[path = "../../rung-safe/tests/support/zip_writer.rs"]
mod zip_writer;

use std::path::Path;
use support::{fixture, rung, temp_dir};
use zip_writer::{build, entry, stored, zip_folder, Entry};

fn text(path: &Path) -> &str {
    path.to_str().expect("UTF-8 path")
}

#[test]
fn an_archive_works_in_every_command_like_the_folder_it_holds() {
    let folder = fixture("third_party/twincat/tcunit/TcUnit");
    let dir = temp_dir("archive-one");
    let archive = dir.join("TcUnit.tszip");
    std::fs::write(&archive, zip_folder(&folder, "", &[])).unwrap();

    let by_folder = rung(&["open", text(&folder), "--json"]).json();
    let by_archive = rung(&["open", text(&archive), "--json"]).json();
    assert_eq!(by_archive["fingerprint"], by_folder["fingerprint"]);
    assert_eq!(by_archive["counts"], by_folder["counts"]);
    assert_eq!(
        by_archive["project"]["controller"],
        by_folder["project"]["controller"]
    );

    let open = rung(&["open", text(&archive)]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(
        open.stdout.contains("TwinCAT") && open.stdout.contains("Logic fingerprint "),
        "{}",
        open.stdout
    );

    let routines = by_folder["project"]["controller"]["programs"]
        .as_array()
        .unwrap();
    let program = routines[0]["name"].as_str().unwrap();
    for path in [text(&folder), text(&archive)] {
        let show = rung(&["show", path]);
        assert_eq!(show.code, 0, "{}", show.stderr);
        assert!(show.stdout.contains(program), "{}", show.stdout);
    }
    assert_eq!(
        rung(&["show", text(&archive)]).stdout,
        rung(&["show", text(&folder)])
            .stdout
            .replace(text(&folder), text(&archive))
    );

    let xref = |path: &str| rung(&["xref", path, "GVL_TcUnit", "--json"]);
    assert_eq!(xref(text(&archive)).code, xref(text(&folder)).code);
    assert_eq!(
        xref(text(&archive)).json()["uses"],
        xref(text(&folder)).json()["uses"]
    );

    // The folder against its own archive: no difference.
    let diff = rung(&["diff", text(&folder), text(&archive)]);
    assert_eq!(diff.code, 0, "{}\n{}", diff.stdout, diff.stderr);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_archive_of_several_projects_is_listed_with_how_to_open_each() {
    let before = std::fs::read(fixture("../../examples/motor_before.L5X")).unwrap();
    let after = std::fs::read(fixture("../../examples/motor_after.L5X")).unwrap();
    let dir = temp_dir("archive-several");
    let archive = dir.join("handover.zip");
    std::fs::write(
        &archive,
        build(&[
            entry("monday/motor.L5X", &before),
            entry("friday/motor.L5X", &after),
            stored("readme.txt", b"two saves"),
        ]),
    )
    .unwrap();

    let open = rung(&["open", text(&archive)]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(
        open.stdout
            .contains("is an archive, not one project. 2 controller programs in it:"),
        "{}",
        open.stdout
    );
    let monday = archive.join("monday").join("motor.L5X");
    let friday = archive.join("friday").join("motor.L5X");
    for inside in [&monday, &friday] {
        let line = open
            .stdout
            .lines()
            .find(|line| line.contains(text(inside)))
            .unwrap_or_else(|| panic!("{}", open.stdout));
        assert!(
            line.contains("Rockwell L5X") && line.contains("rung open "),
            "{line}"
        );
    }
    let json = rung(&["open", text(&archive), "--json"]).json();
    assert_eq!(json["items"].as_array().unwrap().len(), 2);
    assert_eq!(json["items"][0]["inside"], "friday/motor.L5X");
    assert_eq!(json["items"][0]["readable"], true);

    // The listed command opens that one, and so does every other command.
    let one = rung(&["open", text(&monday), "--json"]).json();
    let direct = rung(&[
        "open",
        text(&fixture("../../examples/motor_before.L5X")),
        "--json",
    ])
    .json();
    assert_eq!(one["fingerprint"], direct["fingerprint"]);
    assert_eq!(rung(&["show", text(&friday), "Motor_Control"]).code, 0);
    let diff = rung(&["diff", text(&monday), text(&friday)]);
    assert_eq!(diff.code, 1, "{}", diff.stderr);
    assert!(diff.stdout.contains("8 changes"), "{}", diff.stdout);

    // A command that needs one project says what the archive is and what to run.
    let show = rung(&["show", text(&archive)]);
    assert_eq!(show.code, 2);
    assert!(show.stdout.is_empty());
    assert!(
        show.stderr
            .contains("is an archive that holds 2 controller programs"),
        "{}",
        show.stderr
    );
    assert!(show.stderr.contains("Next: rung open "), "{}", show.stderr);
    let nothing = rung(&["open", text(&archive.join("sunday/motor.L5X"))]);
    assert_eq!(nothing.code, 2);
    assert!(
        nothing.stderr.contains("holds nothing at sunday/motor.L5X"),
        "{}",
        nothing.stderr
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn vendor_projects_and_hostile_archives_are_refused_in_words() {
    let dir = temp_dir("archive-refused");
    let l5x = std::fs::read(fixture("handwritten/rockwell_minimal.L5X")).unwrap();
    let cases: Vec<(&str, Vec<u8>, Vec<&str>)> = vec![
        (
            "Line4.zap19",
            build(&[
                entry("Line4/Line4.ap19", b"<Project/>"),
                stored("Line4/System/PEData.plf", &[0x40, 0, 0, 0]),
            ]),
            vec!["TIA Portal project", "damaged or not valid"],
        ),
        (
            "Line4.ap15_1",
            b"<?xml version=\"1.0\"?><Project/>".to_vec(),
            vec!["Siemens TIA Portal V15.1 project", "System/PEData.plf"],
        ),
        (
            "bomb.zip",
            build(&[entry("big.L5X", &vec![b' '; 8 << 20])]),
            vec!["refused", "times its compressed size"],
        ),
        (
            "climb.zip",
            build(&[stored("..\\..\\Motor.L5X", &l5x)]),
            vec!["refused", "climbs out"],
        ),
        (
            "locked.zip",
            build(&[Entry {
                flags: 1,
                ..stored("Motor.L5X", &l5x)
            }]),
            vec!["encrypted; Rung leaves it closed"],
        ),
        (
            "escape.zip",
            build(&[stored("\u{1b}]52;c;ZXZpbA==\u{7}.L5X", &l5x)]),
            vec!["refused", "control character"],
        ),
        (
            "holiday.zip",
            build(&[stored("photo.txt", b"sand")]),
            vec!["holds no controller program"],
        ),
    ];
    for (name, bytes, words) in cases {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        for command in ["open", "show"] {
            let run = rung(&[command, text(&path)]);
            assert_eq!(run.code, 2, "{name}: {}", run.stderr);
            assert!(
                run.stdout.is_empty() && run.stderr.starts_with("rung: "),
                "{name}: {}",
                run.stderr
            );
            assert!(!run.stderr.contains("panicked"), "{name}: {}", run.stderr);
            assert!(
                !run.stderr.chars().any(|c| c.is_control() && c != '\n'),
                "{name}: {:?}",
                run.stderr
            );
            for word in &words {
                assert!(
                    run.stderr.contains(word),
                    "{name}: the message does not say {word:?}: {}",
                    run.stderr
                );
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_tia_portal_project_opens_from_its_folder_its_project_file_and_its_archive() {
    // The data file is built in test code by the reader's own helper.
    let data = rung_tia::object::testobjects::file();
    let dir = temp_dir("tia-project");
    let folder = dir.join("Line4");
    std::fs::create_dir_all(folder.join("System")).unwrap();
    std::fs::write(folder.join("Line4.ap17"), b"<Project/>").unwrap();
    std::fs::write(folder.join("System").join("PEData.plf"), &data).unwrap();
    let archive = dir.join("Line4.zap17");
    std::fs::write(
        &archive,
        build(&[
            entry("Line4.ap17", b"<Project/>"),
            stored("System/PEData.plf", &data),
        ]),
    )
    .unwrap();

    let by_folder = rung(&["open", text(&folder), "--json"]);
    assert_eq!(by_folder.code, 0, "{}", by_folder.stderr);
    let by_folder = by_folder.json();
    assert_eq!(by_folder["project"]["source"]["reader"], "tia");
    assert_eq!(by_folder["project"]["source"]["software_version"], "V17");
    for path in [
        folder.join("Line4.ap17"),
        folder.join("System").join("PEData.plf"),
        archive.clone(),
    ] {
        let other = rung(&["open", text(&path), "--json"]);
        assert_eq!(other.code, 0, "{}: {}", path.display(), other.stderr);
        assert_eq!(
            other.json()["fingerprint"],
            by_folder["fingerprint"],
            "{}",
            path.display()
        );
    }
    for command in ["open", "show"] {
        let run = rung(&[command, text(&archive)]);
        assert_eq!(run.code, 0, "{command}: {}", run.stderr);
        assert!(!run.stderr.contains("panicked"), "{}", run.stderr);
    }
    let diff = rung(&["diff", text(&folder), text(&archive)]);
    assert_eq!(diff.code, 0, "{}{}", diff.stdout, diff.stderr);
    let xref = rung(&["xref", text(&archive), "Anything"]);
    assert!(!xref.stderr.contains("panicked"), "{}", xref.stderr);

    // Cut short or changed, the file is refused in words.
    let mut cut = data.clone();
    cut.truncate(data.len() / 2);
    let mut flipped = data;
    let middle = flipped.len() / 2;
    flipped[middle] ^= 0x55;
    for (name, bytes) in [("cut.plf", cut), ("flipped.plf", flipped)] {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let run = rung(&["open", text(&path)]);
        assert_eq!(run.code, 2, "{name}: {}", run.stderr);
        assert!(
            run.stderr.contains("TIA Portal project") && !run.stderr.contains("panicked"),
            "{name}: {}",
            run.stderr
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
