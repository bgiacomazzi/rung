//! The `rung` command line.
//!
//! `rung open`, `show`, `diff`, `xref`, `export`, `roles` and `doctor`. Every command
//! takes `--json` and `--ascii`, honours `NO_COLOR`, prints errors that name
//! the next command to run, and exits with a meaningful code:
//!
//! | Code | Meaning |
//! |---|---|
//! | 0 | Done. For `diff`: the logic is the same. |
//! | 1 | For `diff`: the files differ. For `xref`: the tag was not found. |
//! | 2 | Could not run: bad usage, unreadable file, unknown format. |
//!
//! Argument parsing is written by hand (see `docs/dependencies.md`): seven
//! commands and six options do not justify a parsing framework and its
//! dependency tree.

mod app;
mod args;
mod commands;
mod out;
mod roles;
pub mod term;

use std::ffi::OsString;
use std::io::Write;

/// Exit code: done, nothing to report.
pub const EXIT_OK: i32 = 0;
/// Exit code: `diff` found differences, or `xref` found nothing.
pub const EXIT_FOUND: i32 = 1;
/// Exit code: the command could not run.
pub const EXIT_ERROR: i32 = 2;

/// Version of the JSON envelope every `--json` output shares.
pub const JSON_VERSION: u32 = 1;

/// An error for a person: what went wrong and what to run next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    /// Short stable identifier in kebab-case, for `--json` consumers.
    pub kind: &'static str,
    /// What went wrong, in a sentence. May contain text from a file.
    pub message: String,
    /// The next command to run, if there is an obvious one.
    pub next: Option<String>,
}

impl CliError {
    /// A new error.
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            next: None,
        }
    }

    /// Adds the command to run next.
    pub fn next(mut self, command: impl Into<String>) -> Self {
        self.next = Some(command.into());
        self
    }

    /// Adds the command to run next, when there is one that can be typed.
    pub fn maybe_next(mut self, command: Option<String>) -> Self {
        self.next = command;
        self
    }
}

/// Runs the command line. `args` excludes the program name. Returns the exit code.
pub fn run(args: &[OsString], env: &term::Env, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    term::prepare_console();
    // --json must shape even a usage error, so look for it before parsing.
    let wants_json = args
        .iter()
        .take_while(|a| a.as_os_str() != "--")
        .any(|a| a.as_os_str() == "--json");
    let result = args::parse(args).and_then(|invocation| {
        let style = term::Style::choose(&invocation.global, env);
        let mut printer = term::Printer::new(out, style);
        let code = commands::execute(&invocation, env, &mut printer, err)?;
        match printer.finish() {
            Ok(()) => Ok(code),
            // The reader of a pipe stopped reading (`rung show f | head`):
            // the command did what it was asked and has nothing to add.
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(code),
            Err(error) => Err(CliError::new(
                "io",
                format!("cannot write the output: {error}."),
            )),
        }
    });
    match result {
        Ok(code) => code,
        Err(error) => {
            report(&error, wants_json, out, err);
            EXIT_ERROR
        }
    }
}

fn report(error: &CliError, json: bool, out: &mut dyn Write, err: &mut dyn Write) {
    if json {
        let value = serde_json::json!({
            "version": JSON_VERSION,
            "error": { "kind": error.kind, "message": error.message, "next": error.next },
        });
        let _ = writeln!(out, "{}", rung_safe::escape::json_line(&value.to_string()));
    }
    let _ = writeln!(err, "rung: {}", rung_safe::escape::terminal(&error.message));
    if let Some(next) = &error.next {
        let _ = writeln!(err, "Next: {}", rung_safe::escape::terminal_line(next));
    }
}
