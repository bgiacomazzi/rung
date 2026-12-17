//! `rung open` and the desktop app: when the file goes to the app and when
//! the summary is printed. A small script stands in for the app and writes
//! down what it was given; the real app is never started here.
#![cfg(unix)]

use rung_cli::term::Env;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/motor_before.L5X")
}

struct StandIn {
    dir: PathBuf,
    app: PathBuf,
    record: PathBuf,
}

impl StandIn {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rung-cli-app-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = dir.join("rung-app");
        let record = dir.join("given");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}.part'\nmv '{0}.part' '{0}'\n",
            record.display()
        );
        std::fs::write(&app, script).unwrap();
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir, app, record }
    }

    /// What the stand-in was started with, one argument a line.
    fn given(&self) -> Option<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(text) = std::fs::read_to_string(&self.record) {
                return Some(text);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }

    fn was_started(&self) -> bool {
        // Long enough for a script that was started to have written.
        std::thread::sleep(Duration::from_millis(300));
        self.record.exists()
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn at_a_terminal(app: &Path) -> Env {
    Env {
        stdout_is_terminal: true,
        no_color: true,
        app: Some(app.to_path_buf()),
        ..Env::plain()
    }
}

fn run(args: &[&str], env: &Env) -> (i32, String, String) {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = rung_cli::run(&args, env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn at_a_terminal_the_file_goes_to_the_app_by_its_full_path() {
    let stand_in = StandIn::new("launch");
    let file = fixture();
    let (code, out, err) = run(
        &["open", file.to_str().unwrap()],
        &at_a_terminal(&stand_in.app),
    );
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out, "Opened in the Rung app.\n");
    let given = stand_in.given().expect("the app was started");
    let full = file.canonicalize().unwrap();
    assert_eq!(given, format!("--\n{}\n", full.display()));
}

#[test]
fn the_summary_is_printed_when_asked_for_or_when_nobody_is_looking() {
    let stand_in = StandIn::new("summary");
    let file = fixture();
    let file = file.to_str().unwrap();
    let terminal = at_a_terminal(&stand_in.app);
    let pipe = Env {
        stdout_is_terminal: false,
        ..terminal.clone()
    };
    let no_app_installed = Env {
        app: None,
        ..terminal.clone()
    };
    for (args, env) in [
        (vec!["open", "--no-app", file], &terminal),
        (vec!["open", "--json", file], &terminal),
        (vec!["open", file], &pipe),
        (vec!["open", file], &no_app_installed),
    ] {
        let (code, out, _) = run(&args, env);
        assert_eq!(code, 0, "{args:?}");
        assert!(
            out.contains("Motor_Demo") || out.contains("\"fingerprint\""),
            "{args:?}: {out}"
        );
        assert!(!out.contains("Opened in the Rung app"), "{args:?}");
    }
    assert!(!stand_in.was_started());
}

#[test]
fn a_file_that_is_not_there_is_an_error_here_not_in_the_app() {
    let stand_in = StandIn::new("missing");
    let (code, out, err) = run(
        &["open", "/no/such/file.L5X"],
        &at_a_terminal(&stand_in.app),
    );
    assert_eq!(code, 2);
    assert_eq!(out, "");
    assert!(err.contains("/no/such/file.L5X"), "{err}");
    assert!(!stand_in.was_started());
}

#[test]
fn an_app_that_does_not_start_leaves_the_summary() {
    let stand_in = StandIn::new("broken");
    std::fs::set_permissions(&stand_in.app, std::fs::Permissions::from_mode(0o644)).unwrap();
    let file = fixture();
    let (code, out, err) = run(
        &["open", file.to_str().unwrap()],
        &at_a_terminal(&stand_in.app),
    );
    assert_eq!(code, 0);
    assert!(
        err.starts_with("rung: the Rung app did not start: "),
        "{err}"
    );
    assert!(out.contains("Motor_Demo"), "{out}");
}

#[test]
fn doctor_says_whether_the_app_is_installed() {
    let stand_in = StandIn::new("doctor");
    let (_, with, _) = run(&["doctor"], &at_a_terminal(&stand_in.app));
    assert!(
        with.contains(&format!("Desktop app\n  {}", stand_in.app.display())),
        "{with}"
    );
    let (_, without, _) = run(&["doctor"], &Env::plain());
    assert!(
        without.contains("Desktop app\n  not installed"),
        "{without}"
    );
    let (_, json, _) = run(&["doctor", "--json"], &Env::plain());
    assert!(json.contains("\"app\":null"), "{json}");
}
