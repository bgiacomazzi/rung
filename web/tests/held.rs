//! A browser page cannot read a folder or a file a second time, so what a
//! listing was made of (the files of a folder, or an archive that holds
//! more than one program) is kept in memory. It is kept as long as the
//! listing is open and not a moment longer.

#[path = "support/stored_zip.rs"]
mod stored_zip;

use rung_session::held::{HeldFile, HeldFolder};
use rung_session::view::Opened;
use rung_web::Held;
use serde_json::json;
use std::path::{Path, PathBuf};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples")
}

fn file(name: &str) -> HeldFile {
    HeldFile {
        name: name.to_string(),
        bytes: std::fs::read(examples().join(name)).unwrap(),
        modified: None,
    }
}

fn folder() -> HeldFolder {
    let files = ["motor_before.L5X", "motor_after.L5X"]
        .map(|name| (name.to_string(), file(name).bytes))
        .to_vec();
    HeldFolder {
        name: "examples".to_string(),
        files,
    }
}

/// A core with the folder listed: the listing's number.
fn listed(held: &mut Held) -> u32 {
    let Ok(Opened::Listing { listing }) = held.open_folder(folder()) else {
        panic!("not a listing")
    };
    assert!(
        held.listed_bytes() > 10_000,
        "the listed folder is not held"
    );
    listing.id
}

#[test]
fn a_file_opened_from_the_listing_takes_its_place_and_the_folder_goes() {
    let mut held = Held::default();
    let listing = listed(&mut held);
    assert!(matches!(
        held.open_listed(listing, 0),
        Ok(Opened::Document { .. })
    ));
    assert_eq!(held.listed_bytes(), 0);
    assert_eq!(
        held.open_listed(listing, 1).unwrap_err(),
        "That folder listing is no longer open."
    );
}

#[test]
fn a_file_opened_beside_the_listing_takes_its_place_too() {
    let mut held = Held::default();
    listed(&mut held);
    assert!(matches!(
        held.open_files(vec![file("motor_before.L5X")]),
        Ok(Opened::Document { .. })
    ));
    assert_eq!(held.listed_bytes(), 0);
}

#[test]
fn a_comparison_is_shown_beside_the_listing_which_stays() {
    let mut held = Held::default();
    let listing = listed(&mut held);
    assert!(matches!(
        held.open_files(vec![file("motor_before.L5X"), file("motor_after.L5X")]),
        Ok(Opened::Comparison { .. })
    ));
    assert!(held.listed_bytes() > 0);
    assert!(matches!(
        held.open_listed(listing, 1),
        Ok(Opened::Document { .. })
    ));
}

#[test]
fn closing_the_listing_or_everything_lets_the_folder_go() {
    let mut held = Held::default();
    let listing = listed(&mut held);
    held.dispatch("close", &json!({ "listing": listing }))
        .unwrap()
        .unwrap();
    assert_eq!(held.listed_bytes(), 0);
    listed(&mut held);
    held.dispatch("close", &json!({})).unwrap().unwrap();
    assert_eq!(held.listed_bytes(), 0);
}

#[test]
fn a_folder_that_does_not_open_leaves_the_listing_as_it_was() {
    let mut held = Held::default();
    let listing = listed(&mut held);
    let notes = HeldFolder {
        name: "notes".to_string(),
        files: vec![("readme.txt".to_string(), b"hello".to_vec())],
    };
    assert!(held.open_folder(notes).is_err());
    assert!(matches!(
        held.open_listed(listing, 0),
        Ok(Opened::Document { .. })
    ));
}

/// Two programs in one archive, as a person would drop it.
fn archive() -> HeldFile {
    let (before, after) = (
        file("motor_before.L5X").bytes,
        file("motor_after.L5X").bytes,
    );
    let bytes = stored_zip::archive(&[
        ("backups/motor_before.L5X", &before),
        ("backups/later/motor_after.L5X", &after),
    ]);
    HeldFile {
        name: "backups.zip".to_string(),
        bytes,
        modified: None,
    }
}

#[test]
fn an_archive_of_several_programs_lists_them_and_opens_the_one_chosen() {
    let mut held = Held::default();
    let Ok(Opened::Listing { listing }) = held.open_files(vec![archive()]) else {
        panic!("not a listing")
    };
    assert_eq!(listing.folder, "backups.zip");
    let names: Vec<&str> = listing
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["backups/later/motor_after.L5X", "backups/motor_before.L5X"]
    );
    assert!(held.listed_bytes() > 10_000, "the archive is not held");
    let Ok(Opened::Document { document }) = held.open_listed(listing.id, 0) else {
        panic!("the chosen program did not open")
    };
    assert_eq!(document.file_name, "motor_after.L5X");
    assert_eq!(
        held.listed_bytes(),
        0,
        "the archive is let go once a program of it is open"
    );
    assert_eq!(
        held.open_listed(listing.id, 1).unwrap_err(),
        "That folder listing is no longer open."
    );
}

#[test]
fn an_archive_of_one_program_opens_as_that_program() {
    let mut held = Held::default();
    let before = file("motor_before.L5X").bytes;
    let one = HeldFile {
        name: "one.zip".to_string(),
        bytes: stored_zip::archive(&[("motor_before.L5X", &before)]),
        modified: Some(1),
    };
    assert!(matches!(
        held.open_files(vec![one]),
        Ok(Opened::Document { .. })
    ));
    assert_eq!(held.listed_bytes(), 0);
}

#[test]
fn two_archives_are_compared_only_when_each_holds_one_program() {
    let mut held = Held::default();
    let problem = held
        .open_files(vec![archive(), file("motor_after.L5X")])
        .unwrap_err();
    assert!(
        problem.contains("backups.zip") && problem.contains("motor_before.L5X"),
        "{problem}"
    );
}

#[test]
fn an_archive_is_listed_under_the_guards_a_single_file_has() {
    let program = file("motor_before.L5X").bytes;
    let zip = |name: &str, files: &[(String, Vec<u8>)]| {
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        HeldFile {
            name: name.to_string(),
            bytes: stored_zip::archive(&files),
            modified: None,
        }
    };
    let mut held = Held::default();

    // Hundreds of programs: the first of them are listed, the count of the rest is said, and one opens.
    let many: Vec<(String, Vec<u8>)> = (0..620)
        .map(|index| (format!("line{index:03}/motor.L5X"), program.clone()))
        .collect();
    let Ok(Opened::Listing { listing }) = held.open_files(vec![zip("many.zip", &many)]) else {
        panic!("not a listing")
    };
    assert_eq!(listing.files.len(), 500);
    assert_eq!(listing.note.as_deref(), Some("120 more are not listed."));
    assert_eq!(
        held.listed_path(listing.id, 499).unwrap(),
        std::path::Path::new("line499/motor.L5X")
    );

    // A name that climbs out, is absolute, or names a drive: the archive is refused whole, and the listing stays.
    for name in [
        "../motor.L5X",
        "line/../../motor.L5X",
        "/etc/motor.L5X",
        "C:/motor.L5X",
        "line\\..\\..\\motor.L5X",
    ] {
        let hostile = zip(
            "hostile.zip",
            &[
                (name.to_string(), program.clone()),
                ("line/motor.L5X".to_string(), program.clone()),
            ],
        );
        let problem = held.open_files(vec![hostile]).expect_err(name);
        assert!(problem.contains("hostile.zip"), "{name}: {problem}");
        assert!(
            held.listed_bytes() > 0,
            "{name}: the listing that was open went"
        );
    }
    assert!(matches!(
        held.open_listed(listing.id, 499),
        Ok(Opened::Document { .. })
    ));

    // An archive inside the archive is looked into one level down, and no further.
    let inner = stored_zip::archive(&[("a/motor.L5X", &program), ("b/motor.L5X", &program)]);
    let deeper = stored_zip::archive(&[("inner.zip", &inner)]);
    let nested = zip(
        "nested.zip",
        &[
            ("first/inner.zip".to_string(), inner.clone()),
            ("second/deeper.zip".to_string(), deeper),
            ("motor.L5X".to_string(), program.clone()),
        ],
    );
    let Ok(Opened::Listing { listing }) = held.open_files(vec![nested.clone()]) else {
        panic!("not a listing")
    };
    let names: Vec<(&str, &str)> = listing
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.format.as_str()))
        .collect();
    assert_eq!(
        names[..3],
        [
            ("first/inner.zip/a/motor.L5X", "Rockwell L5X"),
            ("first/inner.zip/b/motor.L5X", "Rockwell L5X"),
            ("motor.L5X", "Rockwell L5X")
        ],
        "{names:?}"
    );
    assert!(
        names[3..]
            .iter()
            .all(|(name, format)| name.starts_with("second/deeper.zip")
                && format.ends_with("not read")),
        "{names:?}"
    );
    // What is not read says why, and leaves the listing to choose again from.
    for index in 3..names.len() as u32 {
        assert!(held.open_listed(listing.id, index).is_err());
    }
    let Ok(Opened::Document { document }) = held.open_listed(listing.id, 0) else {
        panic!("the program in the inner archive did not open")
    };
    assert_eq!(document.file_name, "motor.L5X");
}
