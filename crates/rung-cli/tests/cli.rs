//! End-to-end tests of the `rung` binary.
//!
//! These use Rung JSON files built in code, so they do not depend on any
//! vendor reader being finished.

mod support;

use support::{fixture, rung, rung_with_env, sample_project, temp_dir, write_project};

#[test]
fn bare_rung_says_what_it_is_and_lists_commands() {
    let run = rung(&[]);
    assert_eq!(run.code, 0);
    for word in [
        "open", "show", "diff", "xref", "export", "doctor", "--json", "--ascii",
    ] {
        assert!(run.stdout.contains(word), "help should mention {word}");
    }
    assert!(run.stdout.contains("Next: rung help <command>"));
    assert_eq!(rung(&["--help"]).stdout, run.stdout);
}

#[test]
fn help_for_one_command() {
    let run = rung(&["help", "diff"]);
    assert_eq!(run.code, 0);
    assert!(run.stdout.contains("rung diff <old> <new> [--report out.pdf] [--html out.html] [--in-place] [--anyway] [--paper a4|letter]"));
    assert!(run.stdout.contains("Exits with 1"));
}

#[test]
fn version() {
    let run = rung(&["--version"]);
    assert_eq!(run.code, 0);
    assert!(run.stdout.starts_with("rung 0."));
}

#[test]
fn usage_errors_exit_2_and_name_the_next_command() {
    let run = rung(&["diff", "one.L5X"]);
    assert_eq!(run.code, 2);
    assert!(run.stdout.is_empty());
    assert!(run.stderr.contains("usage: rung diff <old> <new>"));
    assert!(run.stderr.contains("Next: rung help diff"));

    let run = rung(&["shwo", "x"]);
    assert_eq!(run.code, 2);
    assert!(run.stderr.contains("Next: rung show"));
}

#[test]
fn missing_file_is_a_friendly_error() {
    let run = rung(&["open", "/no/such/file.L5X"]);
    assert_eq!(run.code, 2);
    assert!(run.stderr.contains("cannot read /no/such/file.L5X"));
    assert!(run.stderr.contains("Next: "));
    assert!(!run.stderr.contains("panicked"));
}

#[test]
fn unknown_format_points_at_doctor() {
    let dir = temp_dir("unknown");
    let path = dir.join("notes.txt");
    std::fs::write(&path, "just some notes").unwrap();
    let run = rung(&["open", path.to_str().unwrap()]);
    assert_eq!(run.code, 2);
    assert!(run
        .stderr
        .contains("is not a file format this build of Rung reads"));
    assert!(run.stderr.contains("Next: rung doctor"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn errors_under_json_are_json() {
    let run = rung(&["open", "/no/such/file.L5X", "--json"]);
    assert_eq!(run.code, 2);
    let value = run.json();
    assert_eq!(value["version"], 1);
    assert_eq!(value["error"]["kind"], "io");
    assert!(value["error"]["next"].is_string());

    let run = rung(&["--json", "diff"]);
    assert_eq!(run.code, 2);
    assert_eq!(run.json()["error"]["kind"], "usage");
}

#[test]
fn open_prints_a_summary() {
    let dir = temp_dir("open");
    let file = write_project(&dir, "demo.json", &sample_project("Out"));
    let run = rung(&["open", &file]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.starts_with("Demo\n"));
    assert!(run.stdout.contains("1 program"));
    assert!(run.stdout.contains("2 routines"));
    assert!(run.stdout.contains("2 rungs"));
    assert!(run.stdout.contains("Logic fingerprint "));
    assert!(run.stdout.contains("Motor"));
    assert!(run.stdout.contains("Structured text"));
    assert!(run
        .stdout
        .contains(&format!("Next: rung show {file} Motor")));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn open_json_carries_the_model_and_the_fingerprint() {
    let dir = temp_dir("open-json");
    let project = sample_project("Out");
    let file = write_project(&dir, "demo.json", &project);
    let run = rung(&["open", &file, "--json"]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let value = run.json();
    assert_eq!(value["version"], 1);
    assert_eq!(value["command"], "open");
    assert_eq!(value["fingerprint"], project.fingerprint().as_str());
    assert_eq!(value["counts"]["rungs"], 2);
    assert_eq!(value["project"]["controller"]["name"], "Demo");
    assert_eq!(run.stdout.lines().count(), 1, "JSON output is one line");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn show_lists_routines_then_shows_one() {
    let dir = temp_dir("show");
    let file = write_project(&dir, "demo.json", &sample_project("Out"));

    let list = rung(&["show", &file]);
    assert_eq!(list.code, 0, "{}", list.stderr);
    assert!(list.stdout.contains("Motor") && list.stdout.contains("Stats"));

    let one = rung(&["show", &file, "Motor"]);
    assert_eq!(one.code, 0, "{}", one.stderr);
    assert!(one.stdout.contains("Main / Motor"));
    assert!(one.stdout.contains("Seal-in"));
    assert!(one.stdout.contains("Out"));

    let qualified = rung(&["show", &file, "Main/Stats"]);
    assert_eq!(qualified.code, 0);
    assert!(qualified.stdout.contains("Count := Count + 1;"));

    let json = rung(&["show", &file, "Motor", "--json"]);
    let value = json.json();
    assert_eq!(
        value["routines"][0]["rungs"][1]["canonical"],
        "XIC(Run) OTE(Out)"
    );

    let missing = rung(&["show", &file, "Nope"]);
    assert_eq!(missing.code, 2);
    assert!(missing.stderr.contains("there is no routine named Nope"));
    assert!(missing.stderr.contains(&format!("Next: rung show {file}")));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diff_exit_code_says_whether_the_logic_differs() {
    let dir = temp_dir("diff");
    let a = write_project(&dir, "a.json", &sample_project("Out"));
    let same = write_project(&dir, "same.json", &sample_project("Out"));
    let b = write_project(&dir, "b.json", &sample_project("Other"));

    let equal = rung(&["diff", &a, &same]);
    assert_eq!(equal.code, 0, "{}", equal.stderr);
    assert!(equal.stdout.contains("No changes"));

    let different = rung(&["diff", &a, &b]);
    assert_eq!(different.code, 1, "{}", different.stderr);
    assert!(different.stdout.contains("1 change"));
    assert!(different.stdout.contains("--report changes.pdf"));

    let json = rung(&["diff", &a, &b, "--json"]);
    assert_eq!(json.code, 1);
    let value = json.json();
    assert_eq!(value["diff"]["identical"], false);
    assert_ne!(
        value["diff"]["old"]["fingerprint"],
        value["diff"]["new"]["fingerprint"]
    );

    let missing = rung(&["diff", &a, "/no/such/file.json"]);
    assert_eq!(missing.code, 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diff_html_is_one_self_contained_page() {
    let dir = temp_dir("diff-html");
    let a = write_project(&dir, "a.json", &sample_project("Out"));
    let b = write_project(&dir, "b.json", &sample_project("Other"));
    let page = dir.join("changes.html");
    let run = rung(&[
        "diff",
        &a,
        &b,
        "--html",
        page.to_str().unwrap(),
        "--in-place",
    ]);
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.contains("Saved "));
    let html = std::fs::read_to_string(&page).unwrap();
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("Content-Security-Policy"));
    assert!(!html.contains("http://") && !html.contains("https://"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn export_writes_the_page() {
    let dir = temp_dir("export");
    let file = write_project(&dir, "demo.json", &sample_project("Out"));
    let page = dir.join("demo.html");
    let run = rung(&["export", &file, "--html", page.to_str().unwrap()]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let html = std::fs::read_to_string(&page).unwrap();
    assert!(html.contains("Content-Security-Policy"));
    assert!(html.contains("Demo"));

    let no_target = rung(&["export", &file]);
    assert_eq!(no_target.code, 2);
    assert!(no_target.stderr.contains("--html out.html"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn xref_of_a_tag_that_is_not_there_exits_1() {
    let dir = temp_dir("xref");
    let file = write_project(&dir, "demo.json", &sample_project("Out"));
    let run = rung(&["xref", &file, "No_Such_Tag"]);
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.contains("No tag named No_Such_Tag"));
    let json = rung(&["xref", &file, "No_Such_Tag", "--json"]);
    assert_eq!(json.code, 1);
    assert_eq!(json.json()["found"], false);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn doctor_lists_formats_and_says_no_network() {
    let run = rung(&["doctor"]);
    assert_eq!(run.code, 0);
    for name in [
        "Rockwell L5X",
        "Rockwell ACD",
        "PLCopen XML",
        "TIA Portal project",
        "CODESYS project",
        "TwinCAT 3",
        "Siemens TIA Portal",
        "Rung JSON",
    ] {
        assert!(run.stdout.contains(name), "doctor should list {name}");
    }
    assert!(run.stdout.contains("does not use the network"));
    assert!(run.stdout.contains("colour off (not a terminal)"));

    let json = rung(&["doctor", "--json"]).json();
    assert_eq!(json["canonical_version"], 1);
    assert_eq!(json["network"], false);
    assert_eq!(json["formats"].as_array().unwrap().len(), 8);
}

#[test]
fn piped_output_has_no_colour_and_ascii_means_ascii() {
    let dir = temp_dir("plain");
    let file = write_project(&dir, "demo.json", &sample_project("Out"));
    for args in [
        vec!["open", &file],
        vec!["show", &file, "Motor"],
        vec!["doctor"],
    ] {
        let run = rung(&args);
        assert!(
            !run.stdout.contains('\u{1b}'),
            "{args:?} wrote an escape to a pipe"
        );
        let mut ascii_args = args.clone();
        ascii_args.push("--ascii");
        let ascii = rung(&ascii_args);
        assert_eq!(ascii.code, 0);
        assert!(
            ascii.stdout.is_ascii(),
            "{ascii_args:?} wrote non-ASCII:\n{}",
            ascii.stdout
        );
    }
    let no_color = rung_with_env(&["open", &file], &[("NO_COLOR", "1")]);
    assert!(!no_color.stdout.contains('\u{1b}'));
    let dumb = rung_with_env(&["open", &file], &[("TERM", "dumb")]);
    assert!(dumb.stdout.is_ascii());
    // Windows has no locale variables: Unicode is always written there.
    if !cfg!(windows) {
        let latin = rung_with_env(&["open", &file], &[("LANG", "en_US.ISO8859-1")]);
        assert!(latin.stdout.is_ascii());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn escape_sequences_from_a_file_are_printed_inert() {
    let file = fixture("malformed/control_characters.json");
    let file = file.to_str().unwrap();
    for args in [
        vec!["open", file],
        vec!["show", file],
        vec!["show", file, "Evil/R\u{1b}[2J"],
    ] {
        let run = rung(&args);
        assert!(
            !run.stdout.contains('\u{1b}'),
            "{args:?}: ESC reached stdout"
        );
        assert!(!run.stdout.contains('\u{7}'));
        assert!(!run.stdout.contains('\u{202e}'));
        assert!(
            !run.stderr.contains('\u{1b}'),
            "{args:?}: ESC reached stderr"
        );
    }
    let open = rung(&["open", file]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(open.stdout.starts_with("Evil]52;c;QUJD\n"));

    let dir = temp_dir("inert");
    let page = dir.join("p.html");
    let export = rung(&["export", file, "--html", page.to_str().unwrap()]);
    assert_eq!(export.code, 0, "{}", export.stderr);
    let html = std::fs::read_to_string(&page).unwrap();
    assert!(!html.contains("<script"));
    assert!(html.contains("&lt;script&gt;"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[path = "../../rung-codesys/tests/support/mod.rs"]
mod codesys_support;

/// A CODESYS project file built here, through every command.
#[test]
fn a_codesys_project_file_opens_shows_cross_references_and_compares() {
    use codesys_support::{code, sample, NO_PARENT, POU};
    let dir = temp_dir("codesys");
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    };
    let first = write("line.project", &sample().zip());
    let same = write("copy.project", &sample().zip());
    let mut changed = sample();
    changed.add(
        NO_PARENT,
        "Extra",
        POU,
        code("PROGRAM Extra", "count := 0;"),
    );
    let second = write("line2.project", &changed.zip());
    let archive = write(
        "line.projectarchive",
        &codesys_support::pack(&[("line.project".to_string(), sample().zip())]),
    );

    let open = rung(&["open", &first]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(
        open.stdout.contains("CODESYS project") && open.stdout.contains("PLC_PRG"),
        "{}",
        open.stdout
    );
    assert_eq!(rung(&["open", &archive]).code, 0);

    let show = rung(&["show", &first, "PLC_PRG"]);
    assert_eq!(show.code, 0, "{}", show.stderr);
    assert!(
        show.stdout.contains("count := count + 1;"),
        "{}",
        show.stdout
    );

    let xref = rung(&["xref", &first, "count"]);
    assert_eq!(xref.code, 0, "{}", xref.stderr);
    assert!(xref.stdout.contains("PLC_PRG"), "{}", xref.stdout);

    assert_eq!(rung(&["diff", &first, &same]).code, 0);
    let different = rung(&["diff", &first, &second]);
    assert_eq!(different.code, 1, "{}", different.stderr);
    assert!(different.stdout.contains("Extra"), "{}", different.stdout);

    // The integrity-check container is an error that says what the file is.
    let mut sealed = vec![
        0x23, 0x89, 0xed, 0x33, 0x14, 0xbd, 0x93, 0x4b, 0x8d, 0xa9, 0x5d, 0x91, 0x08, 0xc5, 0x32,
        0x35,
    ];
    sealed.extend([9u8; 512]);
    let refused = rung(&["open", &write("sealed.project", &sealed)]);
    assert_ne!(refused.code, 0);
    assert!(
        refused.stderr.contains("integrity check"),
        "{}",
        refused.stderr
    );

    // The folder they are in: each file that opens with its command, the
    // one that does not with the reason.
    let folder = rung(&["open", dir.to_str().unwrap()]);
    assert_eq!(folder.code, 0, "{}", folder.stderr);
    assert!(
        folder.stdout.contains("5 controller programs in it"),
        "{}",
        folder.stdout
    );
    for name in [
        "line.project",
        "copy.project",
        "line2.project",
        "line.projectarchive",
    ] {
        let line = folder
            .stdout
            .lines()
            .find(|line| line.trim_end().ends_with(name))
            .unwrap_or_else(|| panic!("{name}: {}", folder.stdout));
        assert!(
            line.contains("CODESYS project") && line.contains("rung open "),
            "{line}"
        );
    }
    let line = folder
        .stdout
        .lines()
        .find(|line| line.contains("sealed.project"))
        .unwrap();
    assert!(
        line.contains("integrity check") && !line.contains("rung open "),
        "{line}"
    );
    let listed = rung(&["open", dir.to_str().unwrap(), "--json"]).json();
    let files = listed["files"].as_array().unwrap();
    assert_eq!(
        files.iter().filter(|file| file["readable"] == true).count(),
        4,
        "{listed}"
    );
    let closed = files
        .iter()
        .find(|file| file["relative"] == "sealed.project")
        .unwrap();
    assert!(
        closed["readable"] == false && closed["note"].as_str().unwrap().contains("integrity check"),
        "{closed}"
    );

    // The archive's path followed by the project file in it.
    let inside = dir.join("line.projectarchive").join("line.project");
    let named = rung(&["open", inside.to_str().unwrap(), "--json"]);
    assert_eq!(named.code, 0, "{}", named.stderr);
    assert_eq!(
        named.json()["fingerprint"],
        rung(&["open", &first, "--json"]).json()["fingerprint"]
    );
    assert_eq!(rung(&["show", inside.to_str().unwrap(), "PLC_PRG"]).code, 0);
}
