//! Security item 8: readers never panic on hostile input.
//!
//! Every file under tests/fixtures/{handwritten,malformed,third_party} goes
//! through the registry. A reader may return a project or an error; it may
//! not panic. New fixtures and new readers are covered without touching this
//! file.

use rung_formats::{open, read_bytes, ReadOptions};
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn files_under(folder: &str) -> Vec<PathBuf> {
    let root = fixtures().join(folder);
    let limits = rung_safe::fs::WalkLimits::default();
    rung_safe::fs::walk(&root, &limits)
        .unwrap_or_else(|error| panic!("cannot list {}: {error}", root.display()))
        .into_iter()
        .map(|entry| entry.path)
        .filter(|path| path.extension().is_none_or(|e| e != "md"))
        .collect()
}

fn folders_under(folder: &str) -> Vec<PathBuf> {
    let root = fixtures().join(folder);
    let mut out = vec![root.clone()];
    if let Ok(listing) = std::fs::read_dir(&root) {
        for item in listing.flatten() {
            if item.path().is_dir() {
                out.push(item.path());
            }
        }
    }
    out
}

#[test]
fn every_fixture_file_is_answered_without_a_panic() {
    let options = ReadOptions::default();
    let mut seen = 0;
    for folder in ["handwritten", "malformed", "third_party"] {
        for path in files_under(folder) {
            seen += 1;
            match open(&path, &options) {
                Ok(project) => {
                    // Whatever was read must also survive the canonical writer.
                    let _ = project.fingerprint();
                }
                Err(error) => assert!(!error.to_string().is_empty(), "{}", path.display()),
            }
        }
    }
    assert!(seen >= 20, "expected the fixture files, found {seen} files");
}

#[test]
fn every_fixture_folder_is_answered_without_a_panic() {
    let options = ReadOptions::default();
    for folder in ["handwritten", "malformed", "third_party"] {
        for path in folders_under(folder) {
            if let Ok(project) = open(&path, &options) {
                let _ = project.fingerprint();
            }
        }
    }
}

#[test]
fn cut_and_flipped_copies_of_every_fixture_are_answered_without_a_panic() {
    let options = ReadOptions::default();
    for folder in ["handwritten", "malformed"] {
        for path in files_under(folder) {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("x")
                .to_string();
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if bytes.len() > 64 * 1024 {
                continue;
            }
            // Cut at a spread of lengths.
            for fraction in [1usize, 2, 3, 5, 8, 13] {
                let cut = bytes.len() * fraction / 14;
                let _ = read_bytes(&name, &bytes[..cut], &options);
            }
            // Flip one byte at a spread of positions.
            for step in 1..=24usize {
                let mut damaged = bytes.clone();
                if damaged.is_empty() {
                    break;
                }
                let position = (step * 7919) % damaged.len();
                damaged[position] ^= 0xa5;
                let _ = read_bytes(&name, &damaged, &options);
            }
        }
    }
}

/// The same for archives: a zip of fixtures, cut and flipped, through the
/// registry. Stored entries, so that damage reaches the files inside too.
#[test]
fn cut_and_flipped_archives_are_answered_without_a_panic() {
    #[path = "../../rung-safe/tests/support/zip_writer.rs"]
    mod zip_writer;
    use zip_writer::{build, entry, stored};

    let read = |relative: &str| std::fs::read(fixtures().join(relative)).unwrap();
    let inner = build(&[entry(
        "Motor.L5X",
        &read("handwritten/rockwell_minimal.L5X"),
    )]);
    let bytes = build(&[
        stored(
            "PLC/MAIN.TcPOU",
            &read("handwritten/twincat_minimal/MAIN.TcPOU"),
        ),
        entry(
            "PLC/MotorLadder.TcPOU",
            &read("handwritten/twincat_minimal/MotorLadder.TcPOU"),
        ),
        stored(
            "siemens/FC_MotorStart.xml",
            &read("handwritten/siemens_minimal/FC_MotorStart.xml"),
        ),
        stored("plcopen.xml", &read("handwritten/plcopen_minimal.xml")),
        stored("inner.zip", &inner),
    ]);
    let options = ReadOptions::default();
    assert!(matches!(
        rung_formats::read_bytes_any("x.zip", &bytes, None, &options),
        Ok(rung_formats::Opened::Several(contents)) if contents.items.len() == 4
    ));
    for cut in (0..bytes.len()).step_by(bytes.len() / 150) {
        let _ = read_bytes("x.zip", &bytes[..cut], &options);
    }
    for step in 0..600usize {
        let mut damaged = bytes.clone();
        let position = (step * 7919) % damaged.len();
        damaged[position] ^= [0xa5, 0x01, 0x80][step % 3];
        for inside in [
            None,
            Some("PLC"),
            Some("inner.zip/Motor.L5X"),
            Some("plcopen.xml"),
        ] {
            let _ = rung_formats::read_bytes_any("x.zip", &damaged, inside, &options);
        }
    }
}
