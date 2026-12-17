//! Security item 8 for native TIA Portal projects: a damaged or hostile
//! data file is answered with a project or an error, never a panic.
//!
//! No real project is in the repository, so the file is the small one the
//! reader's own helper builds.

use rung_model::reader::{ReadOptions, Sniff, Source};
use rung_tia::object::testobjects;

#[test]
fn cut_and_flipped_copies_are_answered_without_a_panic() {
    let data = testobjects::file();
    assert!(rung_tia::read_data(&data).is_ok());
    for length in 0..data.len() {
        let _ = rung_tia::read_data(&data[..length]);
    }
    for position in 0..data.len() {
        for mask in [0x01u8, 0x80, 0xff] {
            let mut copy = data.clone();
            copy[position] ^= mask;
            let _ = rung_tia::read_data(&copy);
        }
    }
}

#[test]
fn a_tight_allowance_is_an_error_not_a_partial_project() {
    let data = testobjects::file();
    let whole = rung_tia::read_data(&data).unwrap();
    for allowance in [0, 1, 64, 4096] {
        let options = ReadOptions {
            max_expanded_bytes: allowance,
            ..ReadOptions::default()
        };
        if let Ok((project, _)) = rung_tia::read_data_with(&data, &options) {
            assert_eq!(project, whole, "allowance {allowance}");
        }
    }
}

#[test]
fn a_project_folder_is_known_by_its_data_file_only() {
    let data = testobjects::file();
    let reader = &rung_tia::readers()[0];
    let folder = |files: Vec<(String, Vec<u8>)>| {
        let source = Source::Files {
            name: "Line4",
            files: &files,
        };
        (
            reader.sniff(&source),
            reader.read(&source, &ReadOptions::default()).is_ok(),
        )
    };
    assert_eq!(
        folder(vec![("system/pedata.plf".to_string(), data)]),
        (Sniff::Yes, true)
    );
    // The name without the content, and the project file without the data.
    assert_eq!(
        folder(vec![(
            "System/PEData.plf".to_string(),
            b"not a data file".to_vec()
        )])
        .0,
        Sniff::No
    );
    assert_eq!(
        folder(vec![("Line4.ap17".to_string(), b"<Project/>".to_vec())]),
        (Sniff::No, false)
    );
}
