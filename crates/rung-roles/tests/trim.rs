//! The settings file that ships is cut down by `app/weights/trim.py`. What
//! it prints is what `Settings::parse` reads, from the file as it is made
//! and from a file that was cut down before, under either name the
//! stricter cut has had. Needs `python3`, as fetching the weights does;
//! without it the test says so and checks nothing.

use rung_roles::{Settings, CLASSES};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const SHA256: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn trim_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/weights/trim.py")
}

fn has_python() -> bool {
    Command::new("python3")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Runs trim.py on `settings`; what it printed, or `None` when it refused.
fn trim(settings: &Value, name: &str) -> Option<String> {
    let dir = std::env::temp_dir().join(format!(
        "rung-roles-trim-{}-{:p}",
        std::process::id(),
        settings
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("made.json");
    std::fs::write(&file, settings.to_string()).unwrap();
    let output = Command::new("python3")
        .arg("-I")
        .arg(trim_script())
        .arg(&file)
        .args([name, SHA256])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).unwrap())
}

fn rule() -> Value {
    json!({ "computed_as": "1 - probability of `other`", "show_when": "protective >= display_cut" })
}

/// The file as it is made: more than the app reads, the stricter cut under
/// the measure it was chosen by.
fn as_made() -> Value {
    json!({
        "name": "m", "sha256": SHA256, "what": "words", "run": "somewhere",
        "outputs": { "classes": CLASSES, "meaning": { "trip": "words" } },
        "protective": rule(),
        "display_cut": 0.9,
        "cuts": { "precision_90": { "protective_at_least": 0.9, "held_in_shown": 5 }, "precision_95": { "protective_at_least": 0.97, "held_in_shown": 3 } },
    })
}

#[test]
fn what_trim_prints_is_what_the_reader_reads() {
    if !has_python() {
        eprintln!("python3 was not found: trim.py was not run");
        return;
    }
    let cut_down_before = json!({
        "name": "m", "sha256": SHA256, "outputs": { "classes": CLASSES }, "protective": rule(),
        "display_cut": 0.9, "cuts": { "precision_95": { "protective_at_least": 0.97 } },
    });
    let cut_down_now = json!({
        "name": "m", "sha256": SHA256, "outputs": { "classes": CLASSES }, "protective": rule(),
        "display_cut": 0.9, "strict_cut": 0.97,
    });
    let mut printed = Vec::new();
    for (what, settings) in [
        ("as made", as_made()),
        ("cut down before", cut_down_before),
        ("cut down now", cut_down_now.clone()),
    ] {
        let trimmed =
            trim(&settings, "m").unwrap_or_else(|| panic!("trim.py refused the file {what}"));
        let read = Settings::parse(&trimmed, "m").unwrap_or_else(|error| panic!("{what}: {error}"));
        assert_eq!(
            read,
            Settings {
                show_from: 0.9,
                show_from_strict: 0.97
            },
            "{what}"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&trimmed).unwrap(),
            cut_down_now,
            "{what}"
        );
        printed.push(trimmed);
    }
    // No name of a measure is carried along.
    assert!(
        printed.iter().all(|trimmed| !trimmed.contains("precision")),
        "{printed:?}"
    );
}

#[test]
fn trim_refuses_a_file_that_is_not_what_it_should_be() {
    if !has_python() {
        eprintln!("python3 was not found: trim.py was not run");
        return;
    }
    let with = |change: &dyn Fn(&mut Value)| {
        let mut changed = as_made();
        change(&mut changed);
        changed
    };
    assert!(
        trim(&as_made(), "another").is_none(),
        "another model's settings"
    );
    let cases: Vec<(&str, Value)> = vec![
        ("other weights", with(&|f| f["sha256"] = json!("1111"))),
        (
            "other classes",
            with(&|f| f["outputs"]["classes"] = json!(["trip", "other"])),
        ),
        ("no outputs", with(&|f| f["outputs"] = json!(7))),
        ("no rule", with(&|f| f["protective"] = json!([]))),
        ("no cut", with(&|f| f["display_cut"] = json!(null))),
        (
            "a cut that is no probability",
            with(&|f| f["display_cut"] = json!(1.5)),
        ),
        ("no stricter cut", with(&|f| f["cuts"] = json!({}))),
        (
            "cuts that are not cuts",
            with(&|f| f["cuts"] = json!([1, 2])),
        ),
        (
            "a stricter cut that is no probability",
            with(&|f| f["cuts"]["precision_95"]["protective_at_least"] = json!(true)),
        ),
        ("a list", json!([1, 2])),
    ];
    for (what, settings) in cases {
        assert!(trim(&settings, "m").is_none(), "accepted: {what}");
    }
}
