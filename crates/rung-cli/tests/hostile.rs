//! Hostile inputs through the real binary: each is refused or read inert,
//! with a sentence and exit code 2 where it is refused, and never a crash.

mod support;

use std::io::Write;
use std::path::Path;
use support::html::assert_safe_page;
use support::{fixture, rung, sample_project, temp_dir, write_project, Run};

fn text(path: &Path) -> &str {
    path.to_str().expect("UTF-8 path")
}

/// A refusal: exit code 2, one sentence on stderr, nothing on stdout, and no
/// sign of a crash (a Rust panic exits with 101 and prints "panicked").
fn assert_refused(run: &Run, what: &str, expected_words: &[&str]) {
    assert_eq!(
        run.code, 2,
        "{what}: exit code {} \n{}",
        run.code, run.stderr
    );
    assert!(
        run.stdout.is_empty(),
        "{what}: wrote to stdout: {}",
        run.stdout
    );
    assert!(run.stderr.starts_with("rung: "), "{what}: {}", run.stderr);
    assert!(!run.stderr.contains("panicked"), "{what}: {}", run.stderr);
    for word in expected_words {
        assert!(
            run.stderr.contains(word),
            "{what}: the message does not say {word:?}: {}",
            run.stderr
        );
    }
}

/// Not a crash, whatever else: the process ended by itself with 0, 1 or 2.
fn assert_no_crash(run: &Run, what: &str) {
    assert!(
        matches!(run.code, 0..=2),
        "{what}: exit code {}\n{}",
        run.code,
        run.stderr
    );
    assert!(!run.stderr.contains("panicked"), "{what}: {}", run.stderr);
}

fn assert_inert(output: &str, what: &str) {
    for (control, name) in [
        ('\u{1b}', "ESC"),
        ('\u{9b}', "CSI"),
        ('\u{7}', "BEL"),
        ('\u{202e}', "a bidirectional override"),
    ] {
        assert!(
            !output.contains(control),
            "{what}: {name} reached the terminal"
        );
    }
}

#[test]
fn doctype_and_entity_declarations_are_refused() {
    let external = fixture("malformed/doctype_external_entity.L5X");
    assert_refused(
        &rung(&["open", text(&external)]),
        "external entity",
        &["DOCTYPE", "refused"],
    );
    assert_refused(
        &rung(&["show", text(&external)]),
        "external entity, show",
        &["DOCTYPE"],
    );
    let good = fixture("handwritten/rockwell_minimal.L5X");
    assert_refused(
        &rung(&["diff", text(&good), text(&external)]),
        "external entity, diff",
        &["DOCTYPE"],
    );

    let bomb = fixture("malformed/billion_laughs.xml");
    assert_refused(
        &rung(&["open", text(&bomb)]),
        "entity bomb",
        &["DOCTYPE or entity declaration"],
    );

    // The same under --json: one JSON error object on stdout, still exit 2.
    let json = rung(&["open", text(&external), "--json"]);
    assert_eq!(json.code, 2);
    assert_eq!(json.json()["error"]["kind"], "refused");
}

#[test]
fn an_oversized_file_is_refused_before_it_is_read() {
    // A sparse file one byte over the 512 MB limit: it takes no room on disk
    // where the file system supports holes, and Rung must not read it.
    let dir = temp_dir("oversized");
    let path = dir.join("huge.L5X");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(512 * 1024 * 1024 + 1).unwrap();
    drop(file);
    let started = std::time::Instant::now();
    let run = rung(&["open", text(&path)]);
    assert_refused(&run, "oversized", &["larger than 536870912 bytes"]);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "the file was read before being refused"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn deep_nesting_is_refused_or_kept_as_text() {
    let deep = fixture("malformed/deep_nesting.xml");
    assert_refused(
        &rung(&["open", text(&deep)]),
        "5,000 nested elements",
        &["nested more than"],
    );

    // Well-formed L5X whose rung text opens 4,000 branches: the file opens,
    // the rung is not drawn, and the summary says so.
    let branches = fixture("malformed/deep_branches.L5X");
    let open = rung(&["open", text(&branches)]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(
        open.stdout.contains("Not read or read best-effort"),
        "{}",
        open.stdout
    );
    let json = rung(&["open", text(&branches), "--json"]).json();
    assert!(
        json["counts"]["diagnostics"]["warning"].as_u64().unwrap()
            + json["counts"]["diagnostics"]["error"].as_u64().unwrap()
            >= 1
    );
    for item in json["project"]["controller"]["programs"]
        .as_array()
        .unwrap()
    {
        for routine in item["routines"].as_array().unwrap() {
            let name = routine["name"].as_str().unwrap();
            assert_no_crash(
                &rung(&["show", text(&branches), name]),
                "show of deep branches",
            );
        }
    }
    let dir = temp_dir("deep");
    let page = dir.join("p.html");
    assert_no_crash(
        &rung(&["export", text(&branches), "--html", text(&page)]),
        "export of deep branches",
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_truncated_acd_is_refused() {
    let real = std::fs::read(fixture("third_party/acd/studio5000emulator/AOILab.ACD")).unwrap();
    let dir = temp_dir("truncated-acd");
    for (name, length) in [
        ("half", real.len() / 2),
        ("no-footer", real.len() - 9),
        ("header-only", 200),
        ("one-byte-short", real.len() - 1),
    ] {
        let path = dir.join(format!("{name}.ACD"));
        std::fs::write(&path, &real[..length]).unwrap();
        assert_refused(&rung(&["open", text(&path)]), name, &["Rockwell ACD"]);
    }
    for fixture_name in [
        "garbage.ACD",
        "acd_header_only.ACD",
        "bad_gzip_member.ACD",
        "truncated.L5X",
        "empty.L5X",
        "empty.TcPOU",
        "not_utf8.L5X",
    ] {
        let path = fixture(&format!("malformed/{fixture_name}"));
        assert_refused(&rung(&["open", text(&path)]), fixture_name, &[]);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An ACD container with one gzip member that expands to `expanded` zero
/// bytes. The layout is the one `rung-acd` reads: the header line, the
/// members, a 528-byte directory entry per member, an 8-byte footer.
fn acd_with_bomb(expanded: usize) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let block = vec![0u8; 1 << 20];
    let mut left = expanded;
    while left > 0 {
        let take = left.min(block.len());
        encoder.write_all(&block[..take]).unwrap();
        left -= take;
    }
    let member = encoder.finish().unwrap();

    let mut file = b"\r\nThis file was generated by the RSLogix 5000 software.\r\n".to_vec();
    let offset = file.len() as u32;
    file.extend_from_slice(&member);
    let mut entry = vec![0u8; 528];
    for (index, unit) in "Comps.Dat".encode_utf16().enumerate() {
        entry[index * 2..index * 2 + 2].copy_from_slice(&unit.to_le_bytes());
    }
    entry[520..524].copy_from_slice(&(member.len() as u32).to_le_bytes());
    entry[524..528].copy_from_slice(&offset.to_le_bytes());
    file.extend_from_slice(&entry);
    file.extend_from_slice(&1u32.to_le_bytes());
    file.extend_from_slice(&3843u32.to_le_bytes());
    file
}

#[test]
fn a_compressed_bomb_stops_at_the_cap() {
    // 64 MB of zeros in about 280 kB. Through the registry with a 4 MB cap
    // it is refused at the cap, long before it is all expanded.
    let bomb = acd_with_bomb(64 << 20);
    assert!(bomb.len() < 400 * 1024, "{} bytes", bomb.len());
    let options = rung_formats::ReadOptions {
        max_expanded_bytes: 4 << 20,
        ..Default::default()
    };
    let error = rung_formats::read_bytes("bomb.ACD", &bomb, &options).unwrap_err();
    assert!(
        matches!(error, rung_formats::ReadError::Refused { .. }),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("4194304"),
        "the message does not name the cap: {error}"
    );

    // Through the binary, whose cap is 1 GB, the same file is under the cap;
    // it is expanded in memory, found to be no project, and refused. Nothing
    // is written beside it.
    let dir = temp_dir("bomb");
    let path = dir.join("bomb.ACD");
    std::fs::write(&path, &bomb).unwrap();
    assert_refused(
        &rung(&["open", text(&path)]),
        "64 MB bomb",
        &["Rockwell ACD"],
    );
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|item| item.file_name())
        .collect();
    assert_eq!(
        left,
        vec![std::ffi::OsString::from("bomb.ACD")],
        "something was written while reading"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The full-size case: a member that expands past the binary's own 1 GB cap.
/// It needs about a gigabyte of memory and several seconds, so it is not
/// part of the normal run: `cargo test -p rung-cli --test hostile -- --ignored`.
#[test]
#[ignore = "expands 1.1 GB in memory"]
fn a_bomb_past_the_default_cap_is_refused_by_the_binary() {
    let dir = temp_dir("bomb-full");
    let path = dir.join("bomb.ACD");
    std::fs::write(&path, acd_with_bomb(1100 << 20)).unwrap();
    assert_refused(
        &rung(&["open", text(&path)]),
        "1.1 GB bomb",
        &["refused", "1073741824"],
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn path_like_names_stay_names() {
    let dir = temp_dir("paths");
    let inside = dir.join("work");
    std::fs::create_dir_all(&inside).unwrap();
    let mut project = sample_project("Out");
    project.controller.name = "..\\..\\Windows\\System32\\evil".into();
    project.controller.programs[0].name = "../../../../etc/passwd".into();
    project.controller.programs[0].routines[0].name = "/absolute/path".into();
    project.controller.programs[0].routines[1].name = "CON".into();
    let old = write_project(&inside, "old.json", &project);
    project.controller.programs[0].routines[1].name = "NUL:".into();
    let new = write_project(&inside, "new.json", &project);
    let page = inside.join("page.html");
    let changes = inside.join("changes.html");

    let open = rung(&["open", &old]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(
        open.stdout.contains("../../../../etc/passwd"),
        "the name is shown as it is\n{}",
        open.stdout
    );
    let show = rung(&["show", &old, "/absolute/path"]);
    assert_eq!(show.code, 0, "{}", show.stderr);
    assert_eq!(rung(&["export", &old, "--html", text(&page)]).code, 0);
    assert_eq!(
        rung(&["diff", &old, &new, "--html", text(&changes)]).code,
        1
    );
    assert_no_crash(
        &rung(&["xref", &old, "../../etc/passwd"]),
        "xref of a path-like tag",
    );

    // Only the files that were asked for exist, and only where asked.
    let mut made: Vec<String> = std::fs::read_dir(&inside)
        .unwrap()
        .flatten()
        .map(|item| item.file_name().to_string_lossy().into_owned())
        .collect();
    made.sort();
    assert_eq!(made, ["changes.html", "new.json", "old.json", "page.html"]);
    let above: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|item| item.file_name())
        .collect();
    assert_eq!(
        above,
        vec![std::ffi::OsString::from("work")],
        "something was written outside the folder"
    );

    // In the pages the names are text and anchors, never links out.
    for file in [&page, &changes] {
        let html = std::fs::read_to_string(file).unwrap();
        let checked = assert_safe_page(&html);
        for (_, attribute, value) in &checked.attributes {
            if attribute == "id" {
                assert!(
                    !value.contains('/') && !value.contains('\\') && !value.contains(".."),
                    "anchor {value:?}"
                );
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn escape_sequences_in_names_and_comments_are_inert_everywhere() {
    let fixture_path = fixture("malformed/control_characters.json");
    let file = text(&fixture_path);
    let dir = temp_dir("escapes");

    // Two versions of a small project whose names, operands and comments
    // carry terminal controls, so that the hostile text also goes through
    // the comparison: its sentences, terms and drawings.
    let mut before = sample_project("Out\u{1b}[2J\u{1b}]0;owned\u{7}");
    before.controller.programs[0].routines[0].description = Some("\u{9b}31mred\u{202e}".into());
    let mut after = sample_project("Out\u{1b}[2J\u{9b}31m");
    after.controller.programs[0].name = "Main".into();
    if let rung_model::RoutineBody::Rungs(rungs) =
        &mut after.controller.programs[0].routines[0].body
    {
        rungs[0].comment = Some("Seal-in \u{1b}[31m\u{7}\u{202e}txt.exe".into());
    }
    let original = write_project(&dir, "before.json", &before);
    let changed = write_project(&dir, "changed.json", &after);

    let page = dir.join("p.html");
    let changes = dir.join("d.html");
    let runs = [
        rung(&["open", file]),
        rung(&["open", &changed]),
        rung(&["show", file]),
        rung(&["show", &changed, "Motor"]),
        rung(&["show", &changed, "Motor", "--ascii"]),
        rung(&["diff", &original, &changed]),
        rung(&["diff", &original, &changed, "--in-place"]),
        rung(&["diff", &original, &changed, "--html", text(&changes)]),
        rung(&["diff", file, &changed]),
        rung(&["export", &changed, "--html", text(&page)]),
        rung(&["xref", &changed, "Run"]),
        rung(&["xref", &changed, "Out\u{1b}[2J"]),
        rung(&["show", &changed, "No\u{1b}[2JSuch"]),
        rung(&["open", "no\u{1b}[2Jsuch\u{7}.L5X"]),
    ];
    for (index, run) in runs.iter().enumerate() {
        assert_no_crash(run, &format!("run {index}"));
        assert_inert(&run.stdout, &format!("stdout of run {index}"));
        assert_inert(&run.stderr, &format!("stderr of run {index}"));
    }
    // The diff really did go through the hostile text.
    assert_eq!(runs[5].code, 1);
    assert!(runs[5].stdout.contains("Out[2J"), "{}", runs[5].stdout);

    for file in [&page, &changes] {
        let html = std::fs::read_to_string(file).unwrap();
        assert_safe_page(&html);
        assert_inert(&html, "the page");
        assert!(!html.contains("<script"));
    }
    // JSON output escapes control characters as JSON does; it stays one line
    // of valid JSON and writes no raw control character.
    let json = rung(&["open", &changed, "--json"]);
    assert_eq!(json.code, 0);
    assert_inert(&json.stdout, "JSON output");
    assert_eq!(json.stdout.trim_end().lines().count(), 1);
    json.json();
    std::fs::remove_dir_all(&dir).unwrap();
}
