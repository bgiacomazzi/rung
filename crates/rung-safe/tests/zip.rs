//! Every cap and every refusal of `rung_safe::zip`, on archives built here
//! byte by byte.

#[path = "support/zip_writer.rs"]
mod zip_writer;

use rung_safe::zip::{is_zip, Archive, NameRefusal, ZipError, ZipLimits};
use zip_writer::{build, build_with, entry, local_record, stored, unix, Entry, Tail};

fn open(bytes: &[u8]) -> Result<Archive<'_>, ZipError> {
    Archive::open(bytes, &ZipLimits::default())
}

/// Opens and expands everything: the first refusal, wherever it comes.
fn refusal(bytes: &[u8], limits: &ZipLimits) -> ZipError {
    match Archive::open(bytes, limits).and_then(|mut archive| archive.read_all()) {
        Ok(files) => panic!(
            "read {} files from an archive that should be refused",
            files.len()
        ),
        Err(error) => error,
    }
}

fn refused(entries: &[Entry]) -> ZipError {
    refusal(&build(entries), &ZipLimits::default())
}

fn honest_tail() -> Tail {
    Tail {
        zip64_disks: 1,
        ..Tail::default()
    }
}

#[test]
fn an_honest_archive_reads_back() {
    let text = b"XIC(Start)OTE(Motor);\n".repeat(200);
    let bytes = build_with(
        &[
            stored("POUs/", b""),
            entry("POUs/MAIN.TcPOU", &text),
            stored("Line4.tsproj", b"<TcSmProject/>"),
            Entry {
                descriptor: true,
                ..entry("late sizes.txt", b"sizes after the data")
            },
            entry("empty.txt", b""),
        ],
        &Tail {
            comment: b"saved by a test".to_vec(),
            ..honest_tail()
        },
    );
    assert!(is_zip(&bytes));
    let mut archive = open(&bytes).unwrap();
    assert_eq!(archive.len(), 4, "the folder entry is not a file");
    assert_eq!(archive.name(0), Some("POUs/MAIN.TcPOU"));
    assert_eq!(archive.size(0), Some(text.len() as u64));
    let files = archive.read_all().unwrap();
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Line4.tsproj",
            "POUs/MAIN.TcPOU",
            "empty.txt",
            "late sizes.txt"
        ]
    );
    assert_eq!(files[1].1, text);
    assert_eq!(files[3].1, b"sizes after the data");
    let used = text.len() as u64 + 14 + 20;
    assert_eq!(
        archive.remaining_bytes(),
        ZipLimits::default().max_total_bytes - used
    );

    let empty = build(&[]);
    assert!(is_zip(&empty));
    assert!(open(&empty).unwrap().is_empty());
}

#[test]
fn what_is_not_a_zip_or_does_not_fit_together_is_refused() {
    assert_eq!(open(b"").unwrap_err(), ZipError::NotZip);
    assert_eq!(
        open(b"<?xml version=\"1.0\"?>").unwrap_err(),
        ZipError::NotZip
    );
    assert!(matches!(
        open(b"PK\x03\x04").unwrap_err(),
        ZipError::Damaged { .. }
    ));
    let entries = [entry("a.txt", b"aaaa"), entry("b.txt", b"bbbb")];
    let good = build(&entries);
    for cut in [good.len() - 1, good.len() - 22, good.len() / 2, 5] {
        assert!(
            matches!(open(&good[..cut]).unwrap_err(), ZipError::Damaged { .. }),
            "cut at {cut}"
        );
    }
    for tail in [
        Tail {
            trailing: b"more".to_vec(),
            ..honest_tail()
        },
        Tail {
            directory_offset: Some(3),
            ..honest_tail()
        },
        Tail {
            entries: Some(1),
            entries_here: Some(1),
            ..honest_tail()
        },
        Tail {
            entries: Some(3),
            entries_here: Some(3),
            ..honest_tail()
        },
    ] {
        let error = open(&build_with(&entries, &tail)).unwrap_err();
        assert!(
            matches!(error, ZipError::Damaged { .. }),
            "{tail:?}: {error:?}"
        );
    }
}

#[test]
fn the_entry_count_is_capped() {
    let entries: Vec<Entry> = (0..9).map(|n| stored(&format!("f{n}.txt"), b"x")).collect();
    let bytes = build(&entries);
    let limits = |max_entries| ZipLimits {
        max_entries,
        ..ZipLimits::default()
    };
    assert_eq!(Archive::open(&bytes, &limits(9)).unwrap().len(), 9);
    assert_eq!(
        Archive::open(&bytes, &limits(8)).unwrap_err(),
        ZipError::TooManyEntries { limit: 8 }
    );
    // Folder entries count too.
    let folders: Vec<Entry> = (0..9).map(|n| stored(&format!("d{n}/"), b"")).collect();
    assert_eq!(
        Archive::open(&build(&folders), &limits(8)).unwrap_err(),
        ZipError::TooManyEntries { limit: 8 }
    );
    // A count the directory is too short to hold is refused before anything is set aside for it.
    let lying = build_with(
        &entries,
        &Tail {
            entries: Some(60_000),
            entries_here: Some(60_000),
            ..honest_tail()
        },
    );
    assert!(matches!(
        Archive::open(&lying, &limits(100_000)).unwrap_err(),
        ZipError::Damaged { .. }
    ));
}

#[test]
fn the_size_of_one_entry_is_capped() {
    let bytes = build(&[entry("big.txt", &[b'a'; 5000])]);
    let limits = |max_entry_bytes| ZipLimits {
        max_entry_bytes,
        ..ZipLimits::default()
    };
    assert_eq!(
        Archive::open(&bytes, &limits(5000))
            .unwrap()
            .read_all()
            .unwrap()[0]
            .1
            .len(),
        5000
    );
    assert_eq!(
        Archive::open(&bytes, &limits(4999)).unwrap_err(),
        ZipError::EntryTooLarge {
            name: "big.txt".into(),
            limit: 4999
        }
    );
}

#[test]
fn the_total_size_is_capped() {
    let entries: Vec<Entry> = (0..4)
        .map(|n| entry(&format!("f{n}.txt"), &[b'a'; 1000]))
        .collect();
    let bytes = build(&entries);
    let limits = |max_total_bytes| ZipLimits {
        max_total_bytes,
        ..ZipLimits::default()
    };
    assert_eq!(
        Archive::open(&bytes, &limits(4000))
            .unwrap()
            .read_all()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        Archive::open(&bytes, &limits(3999)).unwrap_err(),
        ZipError::TotalTooLarge { limit: 3999 }
    );
    // Reading the same entry again counts again.
    let mut archive = Archive::open(&bytes, &limits(4000)).unwrap();
    for _ in 0..4 {
        archive.read(0).unwrap();
    }
    assert_eq!(
        archive.read(0).unwrap_err(),
        ZipError::TotalTooLarge { limit: 4000 }
    );
}

#[test]
fn the_compression_ratio_is_capped() {
    // 4 MB of zeros packs to about 4 kB: a thousand to one.
    let bomb = build(&[entry("zeros.bin", &vec![0u8; 4 * 1024 * 1024])]);
    assert!(bomb.len() < 16 * 1024);
    assert_eq!(
        open(&bomb).unwrap_err(),
        ZipError::Ratio {
            name: "zeros.bin".into(),
            limit: 200
        }
    );
    let lenient = ZipLimits {
        max_ratio: 2000,
        ..ZipLimits::default()
    };
    assert_eq!(
        Archive::open(&bomb, &lenient)
            .unwrap()
            .read(0)
            .unwrap()
            .len(),
        4 * 1024 * 1024
    );
    // Small entries may pack well: a kilobyte of blanks is no bomb.
    let small = build(&[entry("blank.txt", &[b' '; 100_000])]);
    assert_eq!(open(&small).unwrap().read(0).unwrap().len(), 100_000);
    let strict = ZipLimits {
        ratio_floor_bytes: 0,
        ..ZipLimits::default()
    };
    assert!(matches!(
        Archive::open(&small, &strict).unwrap_err(),
        ZipError::Ratio { .. }
    ));
}

#[test]
fn sizes_written_in_the_archive_are_not_trusted() {
    // The data expands to 4 MB; both headers say 10 bytes. The claim passes
    // every cap, so the entry is opened, and reading stops at byte 11.
    let data = vec![0u8; 4 * 1024 * 1024];
    let liar = Entry {
        central_size: Some(10),
        local_size: Some(10),
        ..entry("small.txt", &data)
    };
    let error = refused(&[liar]);
    assert!(
        matches!(error, ZipError::Mismatch { what, .. } if what.contains("longer")),
        "{error:?}"
    );
    // And the other way: the headers promise more than is there.
    let short = Entry {
        central_size: Some(500),
        local_size: Some(500),
        ..entry("short.txt", b"only this")
    };
    assert!(
        matches!(refused(&[short]), ZipError::Mismatch { what, .. } if what.contains("shorter"))
    );
    // A stored entry cannot have two sizes at all.
    let stored_liar = Entry {
        central_size: Some(3),
        local_size: Some(3),
        ..stored("s.txt", b"four")
    };
    assert!(matches!(refused(&[stored_liar]), ZipError::Mismatch { .. }));
    // Compressed data with bytes left over after the stream ends.
    let mut padded = zip_writer::deflate(b"hello");
    padded.extend(b"hidden");
    let trailing = Entry {
        packed: Some(padded),
        ..entry("t.txt", b"hello")
    };
    assert!(matches!(refused(&[trailing]), ZipError::Mismatch { .. }));
    // Data that is not a deflate stream.
    let garbage = Entry {
        packed: Some(vec![0xff; 40]),
        ..entry("g.txt", b"hello")
    };
    assert!(matches!(refused(&[garbage]), ZipError::Mismatch { .. }));
}

#[test]
fn names_that_are_not_plain_relative_paths_are_refused() {
    let long = "a".repeat(1025);
    let deep = vec!["d"; 40].join("/");
    let cases: Vec<(&[u8], NameRefusal)> = vec![
        (b"", NameRefusal::Empty),
        (b"/etc/passwd", NameRefusal::Absolute),
        (b"\\Windows\\win.ini", NameRefusal::Absolute),
        (b"\\\\server\\share\\x.TcPOU", NameRefusal::Absolute),
        (b"//server/share/x.TcPOU", NameRefusal::Absolute),
        (b"C:\\Windows\\win.ini", NameRefusal::DriveLetter),
        (b"C:/Windows/win.ini", NameRefusal::DriveLetter),
        (b"c:relative.txt", NameRefusal::DriveLetter),
        (b"POUs/MAIN.TcPOU:hidden", NameRefusal::DriveLetter),
        (b"../outside.txt", NameRefusal::Parent),
        (b"POUs/../../outside.txt", NameRefusal::Parent),
        (b"POUs/..", NameRefusal::Parent),
        (b"..\\outside.txt", NameRefusal::Parent),
        (b"POUs\\..\\..\\outside.txt", NameRefusal::Parent),
        (b"POUs/..\\outside.txt", NameRefusal::Parent),
        (b"POUs//MAIN.TcPOU", NameRefusal::EmptyPart),
        (b"POUs\\\\MAIN.TcPOU", NameRefusal::EmptyPart),
        (b"./MAIN.TcPOU", NameRefusal::EmptyPart),
        (b"POUs/./MAIN.TcPOU", NameRefusal::EmptyPart),
        (b"MAIN\0.TcPOU", NameRefusal::ControlCharacter),
        (b"MAIN.TcPOU\0.exe", NameRefusal::ControlCharacter),
        (b"\x1b[2JMAIN.TcPOU", NameRefusal::ControlCharacter),
        (b"MAIN\n.TcPOU", NameRefusal::ControlCharacter),
        (b"MAIN\x7f.TcPOU", NameRefusal::ControlCharacter),
        ("MAIN\u{85}.TcPOU".as_bytes(), NameRefusal::ControlCharacter),
        (long.as_bytes(), NameRefusal::TooLong),
        (deep.as_bytes(), NameRefusal::TooDeep),
    ];
    for (name, why) in cases {
        let error = refused(&[Entry {
            name: name.to_vec(),
            ..stored("x", b"data")
        }]);
        match error {
            ZipError::Name { why: found, .. } => {
                assert_eq!(found, why, "{:?}", String::from_utf8_lossy(name))
            }
            other => panic!("{:?}: {other:?}", String::from_utf8_lossy(name)),
        }
    }
}

#[test]
fn backslashes_are_separators_and_odd_bytes_stay_visible() {
    let bytes = build(&[
        stored("POUs\\Sub\\FB_B.TcPOU", b"b"),
        Entry {
            name: b"F\xf6rderband.TcPOU".to_vec(),
            ..stored("x", b"f")
        },
    ]);
    let files = open(&bytes).unwrap().read_all().unwrap();
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        vec!["F\u{fffd}rderband.TcPOU", "POUs/Sub/FB_B.TcPOU"]
    );
}

#[test]
fn two_entries_with_one_name_are_refused() {
    for (first, second) in [
        ("POUs/MAIN.TcPOU", "POUs/MAIN.TcPOU"),
        ("POUs/MAIN.TcPOU", "pous/main.tcpou"),
        ("POUs/MAIN.TcPOU", "POUs\\MAIN.TcPOU"),
        ("POUs/MAIN.TcPOU", "POUs/MAIN.TcPOU."),
        ("POUs/MAIN.TcPOU", "POUs /MAIN.TcPOU "),
        ("STRASSE.txt", "strasse.TXT"),
        // A name cannot be a file and a folder.
        ("POUs", "POUs/"),
        ("POUs", "POUs/MAIN.TcPOU"),
        ("pous/main.tcpou", "POUs/MAIN.TcPOU/inner.txt"),
    ] {
        let error = refused(&[stored(first, b"1"), stored(second, b"")]);
        assert!(
            matches!(error, ZipError::Duplicate { .. }),
            "{first} and {second}: {error:?}"
        );
        let error = refused(&[stored(second, b""), stored(first, b"1")]);
        assert!(
            matches!(error, ZipError::Duplicate { .. }),
            "{second} and {first}: {error:?}"
        );
    }
    // Names that only look alike are two files.
    assert_eq!(
        open(&build(&[
            stored("a.b", b"1"),
            stored("a/b", b"2"),
            stored("a-b", b"3")
        ]))
        .unwrap()
        .len(),
        3
    );
}

#[test]
fn links_and_devices_are_refused() {
    for (what, mode) in [
        ("symbolic link", 0o120777),
        ("character device", 0o020666),
        ("block device", 0o060660),
        ("named pipe", 0o010644),
        ("socket", 0o140755),
    ] {
        let error = refused(&[unix("link", b"/etc/passwd", mode)]);
        assert_eq!(
            error,
            ZipError::Special {
                name: "link".into()
            },
            "{what}"
        );
    }
    // Plain files and folders written on Unix pass.
    let bytes = build(&[
        unix("run.sh", b"echo", 0o100755),
        unix("bin/", b"", 0o040755),
    ]);
    assert_eq!(open(&bytes).unwrap().len(), 1);
}

#[test]
fn encrypted_entries_are_reported_as_closed() {
    for flags in [1u16, 1 << 6 | 1, 1 << 13] {
        let error = refused(&[Entry {
            flags,
            ..stored("secret.L5X", b"\x01\x02\x03")
        }]);
        assert_eq!(
            error,
            ZipError::Encrypted {
                name: "secret.L5X".into()
            },
            "flags {flags:#x}"
        );
        assert!(
            error
                .to_string()
                .contains("encrypted; Rung leaves it closed"),
            "{error}"
        );
    }
    // Only the entry's own header admits to it.
    let error = refused(&[Entry {
        local_flags: Some(1),
        ..stored("secret.L5X", b"\x01\x02\x03")
    }]);
    assert_eq!(
        error,
        ZipError::Encrypted {
            name: "secret.L5X".into()
        }
    );
    // The AES method always comes with the flag; without it, it is an unknown method.
    let error = refused(&[Entry {
        method: 99,
        local_method: Some(99),
        ..stored("aes.bin", b"abc")
    }]);
    assert_eq!(
        error,
        ZipError::Method {
            name: "aes.bin".into(),
            method: 99
        }
    );
}

#[test]
fn other_compression_methods_are_refused() {
    for method in [1u16, 9, 12, 14, 93, 95] {
        let error = refused(&[Entry {
            method,
            local_method: Some(method),
            ..stored("x.bin", b"abc")
        }]);
        assert_eq!(
            error,
            ZipError::Method {
                name: "x.bin".into(),
                method
            }
        );
    }
}

#[test]
fn archives_split_over_disks_are_refused() {
    let entries = [stored("a.txt", b"a")];
    for tail in [
        Tail {
            disk: 1,
            ..honest_tail()
        },
        Tail {
            directory_disk: 1,
            ..honest_tail()
        },
        Tail {
            entries_here: Some(0),
            ..honest_tail()
        },
        Tail {
            zip64_entries: Some(1),
            zip64_disks: 2,
            ..honest_tail()
        },
    ] {
        assert_eq!(
            open(&build_with(&entries, &tail)).unwrap_err(),
            ZipError::MultiDisk,
            "{tail:?}"
        );
    }
    assert_eq!(
        refused(&[Entry {
            disk: 1,
            ..stored("a.txt", b"a")
        }]),
        ZipError::MultiDisk
    );
    assert_eq!(
        refused(&[Entry {
            disk: 0xffff,
            ..stored("a.txt", b"a")
        }]),
        ZipError::MultiDisk
    );
}

#[test]
fn zip64_is_read_within_the_caps_and_refused_beyond_them() {
    // An honest archive with 64-bit sizes and a 64-bit end record.
    let text = b"sixty-four".repeat(50);
    let entries = [
        Entry {
            zip64: true,
            ..entry("wide.txt", &text)
        },
        stored("narrow.txt", b"n"),
    ];
    let bytes = build_with(
        &entries,
        &Tail {
            zip64_entries: Some(2),
            ..honest_tail()
        },
    );
    let files = open(&bytes).unwrap().read_all().unwrap();
    assert_eq!(files[1].1, text);

    // More entries than any cap, stated in 64 bits.
    let many = build_with(
        &entries,
        &Tail {
            zip64_entries: Some(1 << 40),
            ..honest_tail()
        },
    );
    assert_eq!(
        open(&many).unwrap_err(),
        ZipError::TooManyEntries { limit: 20_000 }
    );
    // An entry of a terabyte, stated in 64 bits.
    let huge = Entry {
        zip64: true,
        central_size: Some(1 << 40),
        local_size: Some(1 << 40),
        ..entry("huge.bin", b"x")
    };
    assert_eq!(
        refused(&[huge]),
        ZipError::EntryTooLarge {
            name: "huge.bin".into(),
            limit: ZipLimits::default().max_entry_bytes
        }
    );
    // Sizes that point at a 64-bit field that is not there.
    let hollow = Entry {
        zip64: true,
        zip64_without_extra: true,
        ..entry("hollow.bin", b"x")
    };
    assert!(matches!(refused(&[hollow]), ZipError::Damaged { .. }));
}

#[test]
fn an_entry_whose_own_header_disagrees_with_the_directory_is_refused() {
    let base = || entry("POUs/MAIN.TcPOU", b"a := 1;");
    let cases = [
        (
            "name",
            Entry {
                local_name: Some(b"POUs/EVIL.TcPOU".to_vec()),
                ..base()
            },
        ),
        (
            "name length",
            Entry {
                local_name: Some(b"POUs/MAIN.TcPOU.exe".to_vec()),
                ..base()
            },
        ),
        (
            "method",
            Entry {
                local_method: Some(0),
                ..base()
            },
        ),
        (
            "size",
            Entry {
                local_size: Some(9999),
                ..base()
            },
        ),
        (
            "checksum",
            Entry {
                central_crc: Some(0xdead_beef),
                ..base()
            },
        ),
        (
            "nowhere",
            Entry {
                at: Some(0x00ff_ffff),
                ..base()
            },
        ),
    ];
    for (what, bad) in cases {
        let error = refused(&[stored("first.txt", b"1"), bad]);
        assert!(
            matches!(&error, ZipError::Mismatch { name, .. } if name == "POUs/MAIN.TcPOU"),
            "{what}: {error:?}"
        );
    }
    // Both headers agree on a checksum the data does not have.
    let mut bytes = build(&[stored("a.txt", b"abcdefgh")]);
    let at = bytes
        .windows(8)
        .position(|window| window == b"abcdefgh")
        .unwrap();
    bytes[at] = b'X';
    assert!(
        matches!(refusal(&bytes, &ZipLimits::default()), ZipError::Mismatch { what, .. } if what.contains("checksum"))
    );
}

#[test]
fn entries_that_share_bytes_are_refused() {
    // The data of "outer" is itself a whole entry called "inner", and the
    // directory lists both: the same bytes would be expanded twice.
    let inner = entry("inner.txt", &[b'a'; 2000]);
    let outer = stored("outer.bin", &local_record(&inner));
    let inner_at = 30 + "outer.bin".len() as u32;
    let bytes = build(&[
        outer,
        Entry {
            at: Some(inner_at),
            ..inner
        },
    ]);
    assert!(matches!(
        open(&bytes).unwrap_err(),
        ZipError::Overlap { .. }
    ));
    // Two directory entries for one stretch of data.
    let twice = build(&[
        stored("a.txt", b"aaaa"),
        Entry {
            at: Some(0),
            ..stored("a.txt", b"aaaa")
        },
    ]);
    assert!(matches!(
        open(&twice).unwrap_err(),
        ZipError::Duplicate { .. } | ZipError::Overlap { .. }
    ));
}

#[test]
fn an_archive_in_an_archive_shares_the_caps_and_goes_one_level_down() {
    let innermost = build(&[entry("deep.txt", &[b'd'; 300])]);
    let inner = build(&[
        entry("a.txt", &[b'a'; 300]),
        stored("innermost.zip", &innermost),
    ]);
    let outer = build(&[
        entry("readme.txt", &[b'r'; 300]),
        stored("inner.zip", &inner),
    ]);

    let mut archive = open(&outer).unwrap();
    let files = archive.read_all().unwrap();
    let before = archive.remaining_bytes();
    let nested = archive.read_nested(&files[0].1).unwrap();
    let names: Vec<&str> = nested.iter().map(|(name, _)| name.as_str()).collect();
    // The archive inside the inner one comes back as bytes; nothing opens it.
    assert_eq!(names, vec!["a.txt", "innermost.zip"]);
    assert_eq!(nested[1].1, innermost);
    assert_eq!(
        archive.remaining_bytes(),
        before - 300 - innermost.len() as u64
    );

    // The inner archive may use only what the outer one has left.
    let outer_size = 300 + inner.len() as u64;
    let tight = ZipLimits {
        max_total_bytes: outer_size + 299 + innermost.len() as u64,
        ..ZipLimits::default()
    };
    let mut archive = Archive::open(&outer, &tight).unwrap();
    let files = archive.read_all().unwrap();
    assert_eq!(
        archive.read_nested(&files[0].1).unwrap_err(),
        ZipError::TotalTooLarge {
            limit: tight.max_total_bytes
        }
    );
    // The same for the entry count: two outside, two inside.
    let few = ZipLimits {
        max_entries: 3,
        ..ZipLimits::default()
    };
    let mut archive = Archive::open(&outer, &few).unwrap();
    let files = archive.read_all().unwrap();
    assert_eq!(
        archive.read_nested(&files[0].1).unwrap_err(),
        ZipError::TooManyEntries { limit: 3 }
    );
    // Every refusal applies inside as well.
    let hostile = build(&[stored("../escape.txt", b"x")]);
    let outer = build(&[stored("inner.zip", &hostile)]);
    let mut archive = open(&outer).unwrap();
    let files = archive.read_all().unwrap();
    assert!(matches!(
        archive.read_nested(&files[0].1).unwrap_err(),
        ZipError::Name {
            why: NameRefusal::Parent,
            ..
        }
    ));
}

#[test]
fn errors_never_carry_a_name_as_the_archive_wrote_it() {
    let hostile = "\u{1b}]52;c;ZXZpbA==\u{7}\u{202e}gnp.exe\"\\".to_string() + &"A".repeat(500);
    let errors = [
        refused(&[Entry {
            name: hostile.clone().into_bytes(),
            ..stored("x", b"1")
        }]),
        refused(&[Entry {
            name: format!("ok{}", &hostile[14..]).into_bytes(),
            flags: 1,
            ..stored("x", b"1")
        }]),
        refused(&[Entry {
            name: b"\xff\xfe\x00bad".to_vec(),
            ..stored("x", b"1")
        }]),
    ];
    for error in errors {
        let text = error.to_string();
        assert!(!text.chars().any(|c| c.is_control()), "{text:?}");
        assert!(!text.contains('\u{202e}'), "{text:?}");
        assert!(text.len() < 700, "{} bytes", text.len());
    }
}

#[test]
fn a_declared_size_of_the_largest_number_is_refused_not_added_to() {
    // With every cap lifted, as a caller that only wants the names does,
    // the directory may state any size. Expanding must still stop cleanly.
    let unlimited = ZipLimits {
        max_entry_bytes: u64::MAX,
        max_total_bytes: u64::MAX,
        max_ratio: u64::MAX,
        ..ZipLimits::default()
    };
    let huge = Entry {
        zip64: true,
        central_size: Some(u64::MAX),
        local_size: Some(u64::MAX),
        ..entry("huge.bin", b"x")
    };
    let bytes = build_with(&[huge], &honest_tail());
    let mut archive = Archive::open(&bytes, &unlimited).unwrap();
    assert_eq!(archive.size(0), Some(u64::MAX));
    assert!(matches!(
        archive.read(0).unwrap_err(),
        ZipError::Mismatch { .. }
    ));
    // A name depth with no cap is not added to either.
    let deep = ZipLimits {
        max_name_depth: usize::MAX,
        ..ZipLimits::default()
    };
    assert_eq!(
        Archive::open(&build(&[stored("a/b/c.txt", b"x")]), &deep)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn one_entry_can_be_held_to_a_ratio_the_archive_was_not_opened_with() {
    let zeros = vec![0u8; 4 * 1024 * 1024];
    let bytes = build(&[
        entry("zeros.bin", &zeros),
        entry("text.txt", b"XIC(Start)OTE(Motor);"),
    ]);
    let names_only = ZipLimits {
        max_ratio: u64::MAX,
        ..ZipLimits::default()
    };
    let archive = Archive::open(&bytes, &names_only).unwrap();
    let place = |wanted| {
        (0..archive.len())
            .find(|index| archive.name(*index) == Some(wanted))
            .unwrap()
    };
    let limits = ZipLimits::default();
    assert_eq!(
        archive
            .check_ratio(place("zeros.bin"), &limits)
            .unwrap_err(),
        ZipError::Ratio {
            name: "zeros.bin".into(),
            limit: 200
        }
    );
    assert_eq!(archive.check_ratio(place("text.txt"), &limits), Ok(()));
    assert_eq!(archive.check_ratio(place("zeros.bin"), &names_only), Ok(()));
    assert!(matches!(
        archive.check_ratio(9, &limits),
        Err(ZipError::Damaged { .. })
    ));
}
