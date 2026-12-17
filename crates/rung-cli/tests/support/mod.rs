//! Helpers for tests that run the real `rung` binary.
//!
//! Use from any test file in `crates/rung-cli/tests/`:
//!
//! ```ignore
//! mod support;
//! use support::{fixture, rung};
//!
//! #[test]
//! fn opens_the_sample() {
//!     let run = rung(&["open", fixture("handwritten/rockwell_minimal.L5X").to_str().unwrap()]);
//!     assert_eq!(run.code, 0, "{}", run.stderr);
//!     assert!(run.stdout.contains("Motor_Demo"));
//! }
//! ```

#![allow(dead_code)]

use rung_model::{
    Convention, Instruction, Node, Program, Project, Routine, Rung, SourceFormat, Tag,
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// What one run of the binary produced.
#[derive(Debug)]
pub(crate) struct Run {
    /// Exit code; -1 if the process was killed by a signal.
    pub code: i32,
    /// Standard output as text.
    pub stdout: String,
    /// Standard error as text.
    pub stderr: String,
}

impl Run {
    /// Standard output parsed as JSON; panics with the output if it is not JSON.
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|error| panic!("stdout is not JSON ({error}):\n{}", self.stdout))
    }
}

/// Runs `rung` with these arguments in a clean, fixed environment: output is
/// a pipe, `NO_COLOR` and `TERM` are unset, the locale is UTF-8.
pub(crate) fn rung(args: &[&str]) -> Run {
    rung_with_env(args, &[])
}

/// Like [`rung`], with extra environment variables set.
pub(crate) fn rung_with_env(args: &[&str], env: &[(&str, &str)]) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rung"));
    command
        .args(args)
        .env_remove("NO_COLOR")
        .env_remove("TERM")
        .env_remove("LC_ALL")
        .env_remove("LC_CTYPE")
        .env("LANG", "en_US.UTF-8");
    for (key, value) in env {
        command.env(key, value);
    }
    let output = command.output().expect("the rung binary should start");
    Run {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// A path under `tests/fixtures/` at the workspace root.
pub(crate) fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(relative)
}

/// A fresh, empty folder under the system temporary directory. The caller
/// removes it; a leftover from a failed test is replaced on the next run.
pub(crate) fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rung-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temporary folder");
    dir
}

/// A small project built in code: one program `Main` with a ladder routine
/// `Motor` (two rungs; the second energises `coil_tag`) and a text routine `Stats`.
pub(crate) fn sample_project(coil_tag: &str) -> Project {
    let mut project = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "test");
    project.controller.name = "Demo".into();
    project.controller.tags.push(Tag::new("Start", "BOOL"));
    let mut program = Program::new("Main");
    program.routines.push(Routine::ladder(
        "Motor",
        vec![
            Rung::ladder(
                0,
                Node::series(vec![
                    Node::parallel(vec![
                        Instruction::new("XIC").operand("Start").into(),
                        Instruction::new("XIC").operand("Run").into(),
                    ]),
                    Instruction::new("OTE").operand("Run").into(),
                ]),
            )
            .with_comment("Seal-in"),
            Rung::ladder(
                1,
                Node::series(vec![
                    Instruction::new("XIC").operand("Run").into(),
                    Instruction::new("OTE").operand(coil_tag).into(),
                ]),
            ),
        ],
    ));
    program
        .routines
        .push(Routine::structured_text("Stats", "Count := Count + 1;\n"));
    project.controller.programs.push(program);
    project
}

/// Writes a project as Rung JSON and returns the path as a string.
pub(crate) fn write_project(dir: &Path, name: &str, project: &Project) -> String {
    let path = dir.join(name);
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(project).expect("serialise"),
    )
    .expect("write");
    path.to_str().expect("UTF-8 path").to_string()
}
pub(crate) mod html;
