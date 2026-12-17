//! Broken and hostile files: the reader answers with an error or a project
//! with diagnostics, and never panics.

mod common;

use common::fixture;
use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};

const REAL: &str = "third_party/acd/studio5000emulator/AOILab.ACD";

fn read(bytes: &[u8], options: &ReadOptions) -> Result<rung_model::Project, ReadError> {
    rung_acd::AcdReader.read(
        &Source::File {
            name: "x.ACD",
            bytes,
        },
        options,
    )
}

#[test]
fn the_malformed_files_give_errors() {
    let options = ReadOptions::default();
    for name in ["garbage.ACD", "acd_header_only.ACD", "bad_gzip_member.ACD"] {
        let bytes = fixture(&format!("malformed/{name}"));
        let error = read(&bytes, &options).expect_err(name);
        assert!(!error.to_string().is_empty(), "{name}");
    }
}

#[test]
fn a_real_file_cut_short_is_an_error() {
    let bytes = fixture(REAL);
    let options = ReadOptions::default();
    for cut in [
        0,
        1,
        60,
        4096,
        bytes.len() / 3,
        bytes.len() / 2,
        bytes.len() - 529,
        bytes.len() - 8,
        bytes.len() - 1,
    ] {
        assert!(read(&bytes[..cut], &options).is_err(), "cut at {cut}");
    }
}

#[test]
fn a_real_file_with_damaged_members_is_answered() {
    let bytes = fixture(REAL);
    let options = ReadOptions::default();
    let mut copy = bytes.clone();
    // Damage inside the compressed members: the checksum or the inflater
    // catches it and the member is reported, or the whole file is refused.
    for step in 1..16 {
        let at = bytes.len() * step / 17;
        copy[at] ^= 0x5A;
        if let Ok(project) = read(&copy, &options) {
            assert!(!project.diagnostics.is_empty());
        }
        copy[at] = bytes[at];
    }
    // Damage in the directory at the end of the file.
    for back in (1..2000).step_by(131) {
        let at = bytes.len() - back;
        copy[at] ^= 0xFF;
        let _ = read(&copy, &options);
        copy[at] = bytes[at];
    }
}

#[test]
fn size_limits_refuse_instead_of_reading() {
    let bytes = fixture(REAL);
    let small_file = ReadOptions {
        max_file_bytes: 1024,
        ..ReadOptions::default()
    };
    assert!(matches!(
        read(&bytes, &small_file),
        Err(ReadError::Refused { .. })
    ));
    // The members of this file unpack to far more than a megabyte.
    let small_budget = ReadOptions {
        max_expanded_bytes: 1 << 20,
        ..ReadOptions::default()
    };
    assert!(matches!(
        read(&bytes, &small_budget),
        Err(ReadError::Refused { .. })
    ));
}

#[test]
fn the_reader_is_registered_and_knows_its_files() {
    let readers = rung_acd::readers();
    assert_eq!(readers.len(), 1);
    let reader = &readers[0];
    assert!(reader.implemented());
    assert_eq!(reader.extensions(), ["acd"]);
    let bytes = fixture(REAL);
    assert_eq!(
        reader.sniff(&Source::File {
            name: "renamed.bin",
            bytes: &bytes
        }),
        Sniff::Yes
    );
    let l5x = fixture("third_party/acd/studio5000emulator/AOILab.L5X");
    assert_eq!(
        reader.sniff(&Source::File {
            name: "x.L5X",
            bytes: &l5x
        }),
        Sniff::No
    );
}
