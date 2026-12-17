//! The commands. Each one reads with `rung-formats`, works with the library
//! crates, and prints through the [`Printer`].

use crate::args::{self, Command, Invocation, COMMANDS};
use crate::out::Sheets;
use crate::term::{Env, Printer};
use crate::{CliError, EXIT_FOUND, EXIT_OK, JSON_VERSION};
use rung_formats::{Opened, ReadError, ReadOptions};
use rung_model::{Convention, Project, Routine, RoutineBody, RoutineRef, Severity, TaskKind};
use rung_render::words::plural;
use rung_render::{DiffLayout, HtmlOptions, TextOptions};
use rung_session::paper::Paper;
use rung_session::save::Shown;
use serde_json::json;
use std::io::Write;
use std::path::Path;

/// Runs a parsed command and returns the exit code.
pub(crate) fn execute(
    invocation: &Invocation,
    env: &Env,
    printer: &mut Printer<'_>,
    err: &mut dyn Write,
) -> Result<i32, CliError> {
    match &invocation.command {
        Command::Help(topic) => help(topic.as_deref(), printer),
        Command::Version => version(printer),
        Command::Open { path, no_app } => open(path, *no_app, env, printer, err),
        Command::Show { path, routine } => show(path, routine.as_deref(), printer, err),
        Command::Diff {
            old,
            new,
            html,
            report,
            in_place,
            anyway,
            paper,
        } => {
            let report = report.as_deref().map(|path| (path, *paper));
            diff(
                (old, new),
                html.as_deref(),
                report,
                Shown {
                    in_place: *in_place,
                    anyway: *anyway,
                },
                env,
                printer,
                err,
            )
        }
        Command::Print {
            path,
            routine,
            pdf,
            xref,
            paper,
        } => crate::out::print(
            path,
            load(path)?,
            routine.as_deref(),
            pdf,
            Sheets {
                xref: *xref,
                paper: *paper,
            },
            env,
            printer,
        ),
        Command::Tags { path, tables } => crate::out::tags(path, load(path)?, tables, env, printer),
        Command::Xref { path, tag } => xref(path, tag, printer, err),
        Command::Export { path, html } => export(path, html, printer, err),
        Command::Roles { path, tables } => {
            crate::roles::run(load(path)?, path, tables, env, printer)
        }
        Command::Doctor => doctor(env, printer),
    }
}

// ---------------------------------------------------------------------------
// Shared pieces
// ---------------------------------------------------------------------------

fn load(path: &Path) -> Result<Project, CliError> {
    match rung_formats::open_any(path, &ReadOptions::default()) {
        Ok(Opened::Project(project)) => Ok(*project),
        // An archive of several projects. `rung open` lists what is in it.
        Ok(Opened::Several(contents)) => Err(CliError::new(
            "several",
            format!(
                "{} is an archive that holds {}. This command works on one.",
                path.display(),
                plural(
                    contents.items.len() + contents.more,
                    "controller program",
                    "controller programs"
                )
            ),
        )
        .maybe_next(typed("rung open", &[&path.display().to_string()], ""))),
        Err(error) => Err(read_error(path, &error)),
    }
}

fn read_error(path: &Path, error: &ReadError) -> CliError {
    let shown = path.display();
    match error {
        // A folder of exports is not one project. `rung open` lists what is in it.
        ReadError::Unrecognised { .. } if path.is_dir() => CliError::new(
            "folder",
            format!("{shown} is a folder, and it is not one project. This command works on one controller program."),
        )
        .maybe_next(typed("rung open", &[&shown.to_string()], "")),
        ReadError::Unrecognised { .. } => CliError::new(
            "unrecognised",
            format!("{shown} is not a file format this build of Rung reads."),
        )
        .next("rung doctor"),
        ReadError::NotImplemented { format } => CliError::new(
            "not-implemented",
            format!("{shown} looks like {format}, and that reader is not built yet."),
        )
        .next("rung doctor"),
        ReadError::Io { message, .. } => {
            CliError::new("io", format!("cannot read {shown}: {message}. Check the path and try again."))
                .next("rung help open")
        }
        ReadError::TooLarge { message } => CliError::new("too-large", format!("{shown}: {message}.")),
        ReadError::Refused { .. } => CliError::new("refused", format!("{shown}: {error}.")),
        ReadError::Malformed { .. } => CliError::new("malformed", format!("{shown}: {error}."))
            .next("rung doctor"),
        ReadError::Unsupported { .. } => CliError::new("unsupported", format!("{shown}: {error}."))
            .next("rung doctor"),
    }
}

fn text_options(printer: &Printer<'_>, project: &Project) -> TextOptions {
    TextOptions {
        charset: printer.style.charset,
        color: printer.style.color,
        width: printer.style.width,
        convention: project.source.convention,
        layout: DiffLayout::SideBySide,
    }
}

/// A command to type next: `start`, then each of `words` as the shell
/// takes it, then `end`. `words` come from a file or from what was typed.
/// There is no command when one of them has no form the shell takes as
/// written: a line that would run something else is not suggested.
pub(crate) fn typed(start: &str, words: &[&str], end: &str) -> Option<String> {
    typed_for(start, words, end, cfg!(windows))
}

fn typed_for(start: &str, words: &[&str], end: &str, windows: bool) -> Option<String> {
    let mut command = start.to_string();
    for word in words {
        command.push(' ');
        command.push_str(&quote_for(word, windows)?);
    }
    if !end.is_empty() {
        command.push(' ');
        command.push_str(end);
    }
    Some(command)
}

/// Prints the command to type next, when there is one.
pub(crate) fn next_line(command: Option<String>, printer: &mut Printer<'_>) {
    if let Some(command) = command {
        printer.line(&format!("Next: {command}"));
    }
}

/// `word` as it can be typed at a prompt, or `None` when it cannot be.
///
/// Elsewhere than Windows quoting is with single quotes, inside which a
/// shell acts on nothing. On Windows a backslash is an ordinary character
/// of a path and quoting is with double quotes, which the command prompt
/// and PowerShell both take. Inside them the command prompt still puts a
/// variable in place of `%NAME%` and ends the quoting at a `"`, and
/// PowerShell still acts on `$` and a backtick; PowerShell's single quotes
/// are not quotes to the command prompt. A word with one of those four has
/// no form that both take as written.
fn quote_for(word: &str, windows: bool) -> Option<String> {
    let extra = if windows { "\\" } else { "%" };
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./:=+,@".contains(c) || extra.contains(c));
    if plain {
        Some(word.to_string())
    } else if !windows {
        Some(format!("'{}'", word.replace('\'', "'\\''")))
    } else if word.contains(['%', '"', '$', '`']) {
        None
    } else {
        Some(format!("\"{word}\""))
    }
}

/// The words each vendor's editor uses for the same things.
#[derive(Clone, Copy)]
struct Words {
    /// What holds routines: a Logix program, a TIA block, an IEC object.
    program: (&'static str, &'static str),
    /// The heading over the list of them.
    programs_heading: &'static str,
    /// One step of ladder: a Logix rung, a network elsewhere.
    rung: (&'static str, &'static str),
}

impl Words {
    fn of(project: &Project) -> Self {
        match project.source.convention {
            Convention::Rockwell => Words {
                program: ("program", "programs"),
                programs_heading: "Programs",
                rung: ("rung", "rungs"),
            },
            Convention::Iec => Words {
                program: ("object", "objects"),
                programs_heading: "Objects",
                rung: ("network", "networks"),
            },
            Convention::Siemens => Words {
                program: ("block", "blocks"),
                programs_heading: "Blocks",
                rung: ("network", "networks"),
            },
        }
    }
}

/// Lines of text in a routine: a text routine's own lines, and the lines of
/// text networks inside a routine of rungs.
fn text_lines(routine: &Routine) -> usize {
    routine.lines().len()
        + routine
            .rungs()
            .iter()
            .map(|rung| match &rung.content {
                rung_model::RungContent::Text { lines, .. } => lines.len(),
                _ => 0,
            })
            .sum::<usize>()
}

fn body_size(body: &RoutineBody, words: Words) -> String {
    match body {
        RoutineBody::Empty => "no logic".to_string(),
        RoutineBody::Rungs(rungs) => plural(rungs.len(), words.rung.0, words.rung.1),
        RoutineBody::Text(lines) => plural(lines.len(), "line", "lines"),
        RoutineBody::Opaque(block) => match block.reason {
            rung_model::OpaqueReason::Protected => "protected, not opened".to_string(),
            _ => "kept as text, not drawn".to_string(),
        },
    }
}

fn counts(project: &Project) -> serde_json::Value {
    let controller = &project.controller;
    let program_tags: usize = controller.programs.iter().map(|p| p.tags.len()).sum();
    let count = |severity: Severity| {
        project
            .diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    };
    json!({
        "tasks": controller.tasks.len(),
        "programs": controller.programs.len(),
        "routines": project.routines().len(),
        "rungs": project.rung_count(),
        "text_lines": project.routines().iter().map(|item| text_lines(item.routine)).sum::<usize>(),
        "tags": controller.tags.len() + program_tags,
        "data_types": controller.data_types.len(),
        "add_ons": controller.add_ons.len(),
        "modules": controller.modules.len(),
        "diagnostics": {
            "error": count(Severity::Error),
            "warning": count(Severity::Warning),
            "info": count(Severity::Info),
        },
    })
}

/// How many diagnostics `rung open` prints before it only counts the rest.
const DIAGNOSTICS_SHOWN: usize = 40;

fn print_diagnostics(project: &Project, path: &Path, printer: &mut Printer<'_>) {
    if project.diagnostics.is_empty() {
        return;
    }
    let count = |severity: Severity| {
        project
            .diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    };
    let mut kinds = Vec::new();
    for (severity, one, many) in [
        (Severity::Error, "error", "errors"),
        (Severity::Warning, "warning", "warnings"),
        (Severity::Info, "note", "notes"),
    ] {
        if count(severity) > 0 {
            kinds.push(plural(count(severity), one, many));
        }
    }
    printer.blank();
    printer.heading(&format!(
        "Not read or read best-effort: {}",
        kinds.join(", ")
    ));
    // The most serious first; file order within one severity.
    let mut ordered: Vec<&rung_model::Diagnostic> = project.diagnostics.iter().collect();
    ordered.sort_by_key(|diagnostic| std::cmp::Reverse(diagnostic.severity));
    for diagnostic in ordered.iter().take(DIAGNOSTICS_SHOWN) {
        let severity = match diagnostic.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "note",
        };
        printer.line(&format!(
            "  {severity}: {}: {}",
            diagnostic.location, diagnostic.message
        ));
    }
    if ordered.len() > DIAGNOSTICS_SHOWN {
        let more = ordered.len() - DIAGNOSTICS_SHOWN;
        match typed("rung open", &[&path.display().to_string()], "--json") {
            Some(command) => printer.dim(&format!("  and {more} more; {command} lists them all.")),
            None => printer.dim(&format!("  and {more} more; --json lists them all.")),
        }
    }
}

/// Rows of text columns, each column padded to its widest cell (counted in
/// characters) so long names never run into the next column.
fn print_columns(rows: &[Vec<String>], indent: &str, printer: &mut Printer<'_>) {
    let clean: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| rung_safe::escape::terminal_line(cell))
                .collect()
        })
        .collect();
    let columns = clean.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            clean
                .iter()
                .filter_map(|row| row.get(column))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    for row in &clean {
        let mut line = String::from(indent);
        for (cell, width) in row.iter().zip(&widths) {
            line.push_str(cell);
            let pad = width.saturating_sub(cell.chars().count()) + 2;
            line.extend(std::iter::repeat_n(' ', pad));
        }
        printer.line(line.trim_end());
    }
}

fn routine_row(item: &RoutineRef<'_>, words: Words) -> Vec<String> {
    let routine = item.routine;
    let mut size = body_size(&routine.body, words);
    if routine.safety {
        size.push_str(", safety");
    }
    if routine.pending_edits {
        size.push_str(", has online edits");
    }
    let name = if routine.name.is_empty() {
        "(unnamed)"
    } else {
        &routine.name
    };
    vec![name.to_string(), routine.language.to_string(), size]
}

fn print_tree(project: &Project, printer: &mut Printer<'_>) {
    let controller = &project.controller;
    let words = Words::of(project);
    if !controller.programs.is_empty() {
        printer.blank();
        printer.heading(words.programs_heading);
        for program in &controller.programs {
            let name = if program.name.is_empty() {
                "(unnamed)"
            } else {
                &program.name
            };
            let mut notes = Vec::new();
            if let Some(kind) = rung_render::words::program_kind(&program.kind) {
                notes.push(kind.to_string());
            }
            if program.safety {
                notes.push("safety".to_string());
            }
            if program.disabled {
                notes.push("disabled".to_string());
            }
            if program.routines.is_empty() {
                notes.push(match program.tags.len() {
                    0 => "no routines".to_string(),
                    tags => plural(tags, "tag", "tags"),
                });
            }
            if notes.is_empty() {
                printer.line(&format!("  {name}"));
            } else {
                printer.line(&format!("  {name}  ({})", notes.join(", ")));
            }
            let rows: Vec<Vec<String>> = program
                .routines
                .iter()
                .map(|routine| {
                    routine_row(
                        &RoutineRef {
                            owner: &program.name,
                            in_add_on: false,
                            routine,
                        },
                        words,
                    )
                })
                .collect();
            print_columns(&rows, "    ", printer);
        }
    }
    if !controller.add_ons.is_empty() {
        printer.blank();
        printer.heading("Add-On Instructions");
        for add_on in &controller.add_ons {
            let protected = if add_on.protected {
                "  (protected)"
            } else {
                ""
            };
            printer.line(&format!("  {}{protected}", add_on.name));
            let rows: Vec<Vec<String>> = add_on
                .routines
                .iter()
                .map(|routine| {
                    routine_row(
                        &RoutineRef {
                            owner: &add_on.name,
                            in_add_on: true,
                            routine,
                        },
                        words,
                    )
                })
                .collect();
            print_columns(&rows, "    ", printer);
        }
    }
}

fn print_tasks(project: &Project, printer: &mut Printer<'_>) {
    let tasks = &project.controller.tasks;
    if tasks.is_empty() {
        return;
    }
    printer.blank();
    printer.heading("Tasks");
    let rows: Vec<Vec<String>> = tasks
        .iter()
        .map(|task| {
            let mut kind = match &task.kind {
                TaskKind::Continuous => "continuous".to_string(),
                TaskKind::Periodic => "periodic".to_string(),
                TaskKind::Event => "event".to_string(),
                TaskKind::Other(name) if name == "unknown" || name == "unspecified" => {
                    "type not read".to_string()
                }
                TaskKind::Other(name) => name.clone(),
            };
            if let Some(rate) = &task.rate {
                kind.push_str(&format!(", rate {rate}"));
            }
            if let Some(priority) = &task.priority {
                kind.push_str(&format!(", priority {priority}"));
            }
            if task.inhibited {
                kind.push_str(", inhibited");
            }
            let runs = if task.programs.is_empty() {
                "runs nothing".to_string()
            } else {
                format!("runs {}", task.programs.join(", "))
            };
            vec![task.name.clone(), kind, runs]
        })
        .collect();
    print_columns(&rows, "  ", printer);
}

fn note_stub(err: &mut dyn Write, built: bool, what: &str) {
    if !built {
        let _ = writeln!(err, "note: {what}");
    }
}

// ---------------------------------------------------------------------------
// help, version
// ---------------------------------------------------------------------------

fn help(topic: Option<&str>, printer: &mut Printer<'_>) -> Result<i32, CliError> {
    match topic {
        None => {
            printer.line("Rung opens industrial controller programs with no vendor software:");
            printer.line("it draws the ladder, shows routines and tags, and draws what changed");
            printer.line("between two files. Offline, no account.");
            printer.blank();
            printer.heading("Try");
            printer.line("  rung open <file>");
            printer.line("  rung diff <old> <new>");
            printer.blank();
            printer.heading("Commands");
            for spec in COMMANDS {
                printer.line(&format!("  {:<8} {}", spec.name, spec.summary));
            }
            printer.blank();
            printer.heading("Every command takes");
            printer.line("  --json       machine-readable output");
            printer.line("  --ascii      plain ASCII drawing characters");
            printer.line("  --no-color   no colour (the NO_COLOR variable does the same)");
            printer.line("  --width N    wrap drawings at N columns");
            printer.blank();
            printer.line("Next: rung help <command>");
            Ok(EXIT_OK)
        }
        Some(name) => match args::spec(name) {
            Some(spec) => {
                printer.line(&format!("{}: {}", spec.name, spec.summary));
                printer.blank();
                printer.line(&format!("  {}", spec.usage));
                if !spec.detail.is_empty() {
                    printer.blank();
                    for line in spec.detail.lines() {
                        printer.line(&format!("  {line}"));
                    }
                }
                Ok(EXIT_OK)
            }
            None => Err(
                CliError::new("usage", format!("\"{name}\" is not a rung command"))
                    .next("rung help"),
            ),
        },
    }
}

fn version(printer: &mut Printer<'_>) -> Result<i32, CliError> {
    if printer.style.json {
        printer.json(&json!({ "version": JSON_VERSION, "rung": env!("CARGO_PKG_VERSION") }));
    } else {
        printer.line(&format!("rung {}", env!("CARGO_PKG_VERSION")));
    }
    Ok(EXIT_OK)
}

// ---------------------------------------------------------------------------
// open
// ---------------------------------------------------------------------------

/// Hands the file to the desktop app when there is one and a person is at
/// the terminal. Says whether it did; if not, the summary is printed.
fn open_in_app(path: &Path, env: &Env, printer: &mut Printer<'_>, err: &mut dyn Write) -> bool {
    let Some(app) = env
        .app
        .as_deref()
        .filter(|_| env.stdout_is_terminal && !printer.style.json)
    else {
        return false;
    };
    // A path that is not there gets the usual error, from the reader.
    let Ok(file) = std::fs::canonicalize(path) else {
        return false;
    };
    match crate::app::launch(app, &file) {
        Ok(()) => {
            printer.line("Opened in the Rung app.");
            true
        }
        Err(why) => {
            let _ = writeln!(
                err,
                "rung: the Rung app did not start: {}",
                rung_safe::escape::terminal_line(&why)
            );
            false
        }
    }
}

/// A folder that is not one project: the controller programs in it, each
/// with the command that opens it. The same list the app shows.
fn open_folder(path: &Path, printer: &mut Printer<'_>) -> Result<i32, CliError> {
    let shown = path.display().to_string();
    let contents =
        rung_formats::folder::list(path, &ReadOptions::default()).map_err(|message| {
            CliError::new("io", format!("{shown}: {message}")).next("rung help open")
        })?;
    if contents.files.is_empty() {
        return Err(CliError::new(
            "unrecognised",
            format!("{shown} is a folder with no controller program in it that this build of Rung reads."),
        )
        .next("rung doctor"));
    }
    if printer.style.json {
        let files: Vec<serde_json::Value> = contents
            .files
            .iter()
            .map(|file| {
                json!({
                    "path": file.path.display().to_string(),
                    "relative": file.relative,
                    "format": file.format,
                    "readable": file.readable,
                    "note": file.note,
                })
            })
            .collect();
        printer.json(&json!({
            "version": JSON_VERSION,
            "command": "open",
            "folder": shown,
            "files": files,
            "more": contents.more,
        }));
        return Ok(EXIT_OK);
    }
    printer.heading(&format!(
        "{shown} is a folder, not one project. {} in it:",
        plural(
            contents.files.len() + contents.more,
            "controller program",
            "controller programs"
        )
    ));
    let rows: Vec<Vec<String>> = contents
        .files
        .iter()
        .map(|file| {
            let how = match (&file.note, file.readable) {
                (Some(note), false) => format!("{}: {note}", file.relative),
                _ => typed("rung open", &[&file.path.display().to_string()], "")
                    .unwrap_or_else(|| file.relative.clone()),
            };
            vec![file.format.clone(), how]
        })
        .collect();
    print_columns(&rows, "  ", printer);
    if contents.more > 0 {
        printer.dim(&format!("  and {} more", contents.more));
    }
    Ok(EXIT_OK)
}

/// An archive that holds several projects: each with the command that
/// opens it, or with why it cannot be opened.
fn open_archive(
    path: &Path,
    contents: &rung_formats::Contents,
    printer: &mut Printer<'_>,
) -> Result<i32, CliError> {
    let shown = path.display().to_string();
    let inside = |item: &rung_formats::Inside| path.join(&item.path).display().to_string();
    if printer.style.json {
        let items: Vec<serde_json::Value> = contents
            .items
            .iter()
            .map(|item| {
                json!({
                    "path": inside(item),
                    "inside": item.path,
                    "format": item.format,
                    "readable": item.readable,
                    "note": item.note,
                })
            })
            .collect();
        printer.json(&json!({
            "version": JSON_VERSION,
            "command": "open",
            "archive": shown,
            "items": items,
            "more": contents.more,
        }));
        return Ok(EXIT_OK);
    }
    printer.heading(&format!(
        "{shown} is an archive, not one project. {} in it:",
        plural(
            contents.items.len() + contents.more,
            "controller program",
            "controller programs"
        )
    ));
    let rows: Vec<Vec<String>> = contents
        .items
        .iter()
        .map(|item| {
            let how = match (&item.note, item.readable) {
                (Some(note), false) => format!("{}: {note}", item.path),
                _ => typed("rung open", &[&inside(item)], "").unwrap_or_else(|| item.path.clone()),
            };
            vec![item.format.clone(), how]
        })
        .collect();
    print_columns(&rows, "  ", printer);
    if contents.more > 0 {
        printer.dim(&format!("  and {} more", contents.more));
    }
    Ok(EXIT_OK)
}

fn open(
    path: &Path,
    no_app: bool,
    env: &Env,
    printer: &mut Printer<'_>,
    err: &mut dyn Write,
) -> Result<i32, CliError> {
    if !no_app && open_in_app(path, env, printer, err) {
        return Ok(EXIT_OK);
    }
    let project = match rung_formats::open_any(path, &ReadOptions::default()) {
        Ok(Opened::Project(project)) => *project,
        Ok(Opened::Several(contents)) => return open_archive(path, &contents, printer),
        Err(ReadError::Unrecognised { .. }) if path.is_dir() => return open_folder(path, printer),
        Err(error) => return Err(read_error(path, &error)),
    };
    let document = crate::out::document(path, project);
    let project = &document.project;
    let file_facts = document.facts(&crate::out::clock());
    if printer.style.json {
        printer.json(&json!({
            "version": JSON_VERSION,
            "command": "open",
            "fingerprint": project.fingerprint(),
            "counts": counts(project),
            "facts": file_facts.rows,
            "project": project,
        }));
        return Ok(EXIT_OK);
    }
    let controller = &project.controller;
    let source = &project.source;
    let dot = printer.style.dot();
    printer.heading(if controller.name.is_empty() {
        "(unnamed)"
    } else {
        &controller.name
    });
    let mut facts = vec![source.format.to_string()];
    facts.extend(rung_render::words::software(
        source.software.as_deref(),
        source.software_version.as_deref(),
    ));
    facts.extend(rung_render::words::processor(
        controller.processor.as_deref(),
        controller.revision.as_deref(),
    ));
    if matches!(source.export, rung_model::ExportKind::Partial(_)) {
        facts.push("part of a project".to_string());
    }
    printer.line(&format!("  {}", facts.join(&format!(" {dot} "))));
    // The dates, and whatever else the file states that the lines above do
    // not already say.
    let said =
        |value: &str| value == controller.name || facts.iter().any(|fact| fact.contains(value));
    let more: Vec<Vec<String>> = file_facts
        .rows
        .iter()
        .filter(|fact| fact.label != "File" && (fact.origin.is_some() || !said(&fact.value)))
        .map(|fact| vec![fact.labelled(), fact.value.clone()])
        .collect();
    print_columns(&more, "  ", printer);
    let words = Words::of(project);
    let program_tags: usize = controller.programs.iter().map(|p| p.tags.len()).sum();
    let lines: usize = project
        .routines()
        .iter()
        .map(|item| text_lines(item.routine))
        .sum();
    // The things every project has are always counted; the rest only when
    // the file has any.
    let mut sizes = vec![
        plural(controller.programs.len(), words.program.0, words.program.1),
        plural(project.routines().len(), "routine", "routines"),
        plural(project.rung_count(), words.rung.0, words.rung.1),
    ];
    for (count, one, many) in [
        (lines, "line of text", "lines of text"),
        (controller.tags.len() + program_tags, "tag", "tags"),
        (controller.data_types.len(), "data type", "data types"),
        (
            controller.add_ons.len(),
            "Add-On Instruction",
            "Add-On Instructions",
        ),
        (controller.tasks.len(), "task", "tasks"),
        (controller.modules.len(), "module", "modules"),
    ] {
        if count > 0 {
            sizes.push(plural(count, one, many));
        }
    }
    printer.line(&format!("  {}", sizes.join(&format!(" {dot} "))));
    printer.dim(&format!("  Logic fingerprint {}", project.fingerprint()));
    print_tasks(project, printer);
    print_tree(project, printer);
    print_diagnostics(project, path, printer);
    printer.blank();
    // Suggest a routine that has something to draw, a program's before an
    // Add-On Instruction's.
    let routines = project.routines();
    let drawable = |in_add_on: bool| {
        routines
            .iter()
            .find(|item| item.in_add_on == in_add_on && !item.routine.rungs().is_empty())
    };
    let path_text = path.display().to_string();
    let next = match drawable(false).or_else(|| drawable(true)) {
        Some(item) => typed("rung show", &[&path_text, &item.routine.name], ""),
        None => typed("rung show", &[&path_text], "<routine>"),
    };
    next_line(next, printer);
    Ok(EXIT_OK)
}

// ---------------------------------------------------------------------------
// show
// ---------------------------------------------------------------------------

fn show(
    path: &Path,
    routine: Option<&str>,
    printer: &mut Printer<'_>,
    err: &mut dyn Write,
) -> Result<i32, CliError> {
    let project = load(path)?;
    let Some(query) = routine else {
        if printer.style.json {
            let routines: Vec<serde_json::Value> = project
                .routines()
                .iter()
                .map(|item| {
                    json!({
                        "owner": item.owner,
                        "in_add_on": item.in_add_on,
                        "name": item.routine.name,
                        "language": item.routine.language.token(),
                        "safety": item.routine.safety,
                        "rungs": item.routine.rungs().len(),
                        "fingerprint": item.routine.fingerprint(),
                    })
                })
                .collect();
            printer
                .json(&json!({ "version": JSON_VERSION, "command": "show", "routines": routines }));
        } else {
            print_tree(&project, printer);
            printer.blank();
            next_line(
                typed("rung show", &[&path.display().to_string()], "<routine>"),
                printer,
            );
        }
        return Ok(EXIT_OK);
    };

    let mut found = project.find_routines(query);
    if found.is_empty() {
        // The name of a program or an Add-On Instruction: its one routine is
        // drawn, or its routines are listed.
        let owned: Vec<RoutineRef<'_>> = project
            .routines()
            .into_iter()
            .filter(|item| item.owner.eq_ignore_ascii_case(query))
            .collect();
        if owned.len() > 1 && !printer.style.json {
            let kind = if owned[0].in_add_on {
                "an Add-On Instruction"
            } else {
                "a program"
            };
            let owner = owned[0].owner;
            printer.heading(&format!(
                "{owner} is {kind} with {}",
                plural(owned.len(), "routine", "routines")
            ));
            let words = Words::of(&project);
            let rows: Vec<Vec<String>> =
                owned.iter().map(|item| routine_row(item, words)).collect();
            print_columns(&rows, "  ", printer);
            printer.blank();
            let routine = format!("{owner}/{}", owned[0].routine.name);
            next_line(
                typed("rung show", &[&path.display().to_string(), &routine], ""),
                printer,
            );
            return Ok(EXIT_OK);
        }
        found = owned;
    }
    if found.is_empty() {
        return Err(CliError::new(
            "routine-not-found",
            format!("there is no routine named {query} in {}.", path.display()),
        )
        .maybe_next(typed("rung show", &[&path.display().to_string()], "")));
    }
    if printer.style.json {
        let routines: Vec<serde_json::Value> = found
            .iter()
            .map(|item| {
                let rungs: Vec<serde_json::Value> = item
                    .routine
                    .rungs()
                    .iter()
                    .map(|rung| {
                        json!({
                            "number": rung.number,
                            "fingerprint": rung.fingerprint(),
                            "canonical": rung.canonical_line(),
                        })
                    })
                    .collect();
                json!({
                    "owner": item.owner,
                    "in_add_on": item.in_add_on,
                    "fingerprint": item.routine.fingerprint(),
                    "rungs": rungs,
                    "routine": item.routine,
                })
            })
            .collect();
        printer.json(&json!({ "version": JSON_VERSION, "command": "show", "routines": routines }));
        return Ok(EXIT_OK);
    }
    note_stub(
        err,
        rung_render::IMPLEMENTED,
        "drawing is not built yet; rungs are shown as text.",
    );
    let options = text_options(printer, &project);
    for (index, item) in found.iter().enumerate() {
        if index > 0 {
            printer.blank();
        }
        let safety = if item.routine.safety { ", safety" } else { "" };
        printer.heading(&format!(
            "{} / {}  ({}{})",
            item.owner, item.routine.name, item.routine.language, safety
        ));
        if let Some(description) = &item.routine.description {
            printer.dim(description);
        }
        printer.trusted(&rung_render::routine_text(item.routine, &options));
        // What the reader could not read of this routine is said here too,
        // not only in `rung open`.
        let about: Vec<&rung_model::Diagnostic> = project
            .diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.location.program.as_deref() == Some(item.owner)
                    && diagnostic.location.routine.as_deref() == Some(item.routine.name.as_str())
            })
            .collect();
        if !about.is_empty() {
            printer.blank();
            for diagnostic in about {
                let severity = match diagnostic.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                    Severity::Info => "note",
                };
                printer.line(&format!(
                    "  {severity}: {}: {}",
                    diagnostic.location, diagnostic.message
                ));
            }
        }
        let legend = rung_render::legend_text(item.routine, &options);
        if !legend.is_empty() {
            printer.blank();
            printer.trusted(&legend);
        }
    }
    Ok(EXIT_OK)
}

// ---------------------------------------------------------------------------
// diff
// ---------------------------------------------------------------------------

fn diff(
    (old_path, new_path): (&Path, &Path),
    html: Option<&Path>,
    report: Option<(&Path, Paper)>,
    shown: Shown,
    env: &Env,
    printer: &mut Printer<'_>,
    err: &mut dyn Write,
) -> Result<i32, CliError> {
    let compared = crate::out::Compared::of(
        (old_path, load(old_path)?),
        (new_path, load(new_path)?),
        report.is_some(),
        env,
    );
    let (old, new, result) = compared.parts();
    let Shown { in_place, anyway } = shown;
    let layout = if in_place {
        DiffLayout::InPlace
    } else {
        DiffLayout::SideBySide
    };
    let code = if result.differs() {
        EXIT_FOUND
    } else {
        EXIT_OK
    };

    if let Some(html_path) = html {
        let options = HtmlOptions {
            layout,
            anyway,
            ..HtmlOptions::default()
        };
        crate::out::write_whole(
            html_path,
            rung_render::diff_html(old, new, result, &options).as_bytes(),
            &[old_path, new_path],
        )?;
    }
    if let Some((report_path, paper)) = report {
        compared.report(report_path, shown, paper)?;
    }
    let held_back = result.held_back_line(anyway);
    if printer.style.json {
        // What is held back from the list is held back here too.
        let mut diff = json!(result);
        if held_back.is_some() {
            diff["changes"] = json!([]);
        }
        printer.json(&json!({
            "version": JSON_VERSION,
            "command": "diff",
            "html": html.map(|p| p.display().to_string()),
            "report": report.map(|(path, _)| path.display().to_string()),
            "held_back": held_back,
            "diff": diff,
        }));
        return Ok(code);
    }
    note_stub(
        err,
        rung_diff::IMPLEMENTED,
        "the detailed comparison is not built yet; only \"same\" or \"different\" is reported.",
    );

    let mut options = text_options(printer, new);
    options.layout = layout;
    // Said first: it changes how everything below is to be read.
    let mixed = result.mixed_formats_note();
    if let Some(note) = &mixed {
        printer.line(note);
        printer.blank();
    }
    // What the files are to each other, and which is the older.
    for line in result.identity_lines() {
        printer.line(&line);
    }
    printer.blank();
    let listed = result.comparable() || anyway;
    if result.refused() {
        // The verdict above is all there is to say.
    } else if let Some(line) = &held_back {
        printer.line(line);
    } else if result.changes.is_empty() {
        printer.line(result.no_changes_line());
    } else {
        printer.heading(&rung_render::words::change_counts(result));
        if result.same_logic() {
            printer
                .dim("The logic is the same in both files; only comments or descriptions changed.");
        }
        for change in &result.changes {
            printer.blank();
            printer.trusted(&rung_render::change_text(change, &options));
        }
    }
    if result.unchanged_rungs > 0 && listed {
        printer.blank();
        printer.dim(&rung_render::words::unchanged(
            result,
            new.source.convention,
        ));
    }
    // What was left out is said of a comparison that is shown.
    if let Some(line) = result
        .left_out_line()
        .filter(|_| listed && !result.refused())
    {
        printer.dim(&line);
    }
    for (label, project) in [("old", old), ("new", new)] {
        if !project.diagnostics.is_empty() {
            printer.dim(&format!(
                "The {label} file has {} not read or read best-effort; see rung open.",
                plural(project.diagnostics.len(), "item", "items")
            ));
        }
    }
    printer.blank();
    let saved: Vec<&Path> = html
        .into_iter()
        .chain(report.map(|(path, _)| path))
        .collect();
    for path in &saved {
        printer.line(&format!("Saved {}", path.display()));
    }
    if saved.is_empty() && !result.refused() {
        let end = if held_back.is_some() {
            "--anyway"
        } else {
            "--report changes.pdf"
        };
        next_line(
            typed(
                "rung diff",
                &[
                    &old_path.display().to_string(),
                    &new_path.display().to_string(),
                ],
                end,
            ),
            printer,
        );
    }
    Ok(code)
}

// ---------------------------------------------------------------------------
// xref
// ---------------------------------------------------------------------------

fn access_word(access: rung_model::Access) -> &'static str {
    match access {
        rung_model::Access::Write => "writes",
        rung_model::Access::ReadWrite => "reads and writes",
        rung_model::Access::Read => "reads",
        rung_model::Access::Unknown => "uses",
    }
}

/// The conditions in front of an instruction, as one line.
fn conditions_line(conditions: &[rung_xref::Condition], omitted: usize) -> Option<String> {
    if conditions.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = conditions.iter().map(|c| c.context.clone()).collect();
    if omitted > 0 {
        parts.push(format!("and {omitted} more"));
    }
    Some(parts.join(", "))
}

/// Where a tag is declared, in a few words.
fn scope_words(entry: &rung_xref::TagEntry) -> String {
    match &entry.declaration {
        None => "not declared".to_string(),
        Some(declaration) if declaration.scope == rung_model::Location::project() => {
            "controller scope".to_string()
        }
        Some(declaration) => declaration.scope.to_string(),
    }
}

/// `3 uses`, with how many read and write when any do.
fn member_uses(member: &rung_xref::Member) -> String {
    let mut out = plural(member.uses, "use", "uses");
    let mut parts = Vec::new();
    if member.reads > 0 {
        parts.push(plural(member.reads, "read", "reads"));
    }
    if member.writes > 0 {
        parts.push(plural(member.writes, "write", "writes"));
    }
    if !parts.is_empty() {
        out.push_str(&format!(" ({})", parts.join(", ")));
    }
    out
}

/// One tag of an answer: its declaration, its uses, what writes it and
/// what it is a condition for.
fn xref_match(found: &rung_xref::Match<'_>, asked: &str, printer: &mut Printer<'_>) {
    let entry = found.entry;
    let narrowed = !found.member.is_empty();
    let dot = printer.style.dot();
    printer.heading(if narrowed { asked } else { &entry.name });
    match &entry.declaration {
        Some(declaration) => {
            let scope = if declaration.scope == rung_model::Location::project() {
                "controller scope".to_string()
            } else {
                format!("declared in {}", declaration.scope)
            };
            let mut facts = Vec::new();
            if narrowed {
                facts.push(format!("part of {}", entry.name));
            }
            if !declaration.data_type.is_empty() {
                facts.push(declaration.data_type.clone());
            }
            facts.push(scope);
            if let Some(target) = &declaration.alias_for {
                facts.push(format!("alias for {target}"));
            }
            if declaration.constant {
                facts.push("constant".to_string());
            }
            printer.line(&format!("  {}", facts.join(&format!(" {dot} "))));
            if let Some(description) = &declaration.description {
                printer.dim(&format!("  {description}"));
            }
        }
        None => printer.line("  not declared in this file"),
    }

    printer.blank();
    printer.heading(&plural(found.references.len(), "use", "uses"));
    let rows: Vec<Vec<String>> = found
        .references
        .iter()
        .map(|reference| {
            vec![
                reference.location.to_string(),
                format!(
                    "{} {} {}",
                    reference.instruction,
                    access_word(reference.access),
                    reference.operand
                ),
            ]
        })
        .collect();
    print_columns(&rows, "  ", printer);

    if !narrowed {
        // Said outright, as the app's hover card does: a tag nothing writes
        // is often the finding. A block input is written where a caller
        // connects something to it.
        let may_write =
            |reference: &&rung_xref::Reference| reference.access != rung_model::Access::Read;
        let bound: Vec<&rung_xref::Binding> = entry
            .bindings
            .iter()
            .filter(|binding| binding.writes())
            .collect();
        let taken: Vec<&rung_xref::Binding> = entry
            .bindings
            .iter()
            .filter(|binding| !binding.writes())
            .collect();
        if found.writers.is_empty() && bound.is_empty() && !found.references.iter().any(may_write) {
            printer.blank();
            printer.heading("What writes it");
            printer.line("  Nothing in this file writes it.");
        }
        if !found.writers.is_empty() || !bound.is_empty() {
            printer.blank();
            printer.heading("What writes it");
            for writer in &found.writers {
                printer.line(&format!("  {}  {}", writer.location, writer.context));
                if let Some(line) = conditions_line(&writer.conditions, writer.conditions_omitted) {
                    let place = if writer.location.line.is_some() {
                        "before it"
                    } else {
                        "on the rung"
                    };
                    printer.dim(&format!("    conditions {place}: {line}"));
                }
            }
            for binding in &bound {
                printer.line(&format!(
                    "  {}  bound by caller: {}",
                    binding.location,
                    binding.text()
                ));
            }
        }
        if !taken.is_empty() {
            printer.blank();
            printer.heading("Where a caller takes its value");
            for binding in &taken {
                printer.line(&format!(
                    "  {}  read by caller: {}",
                    binding.location,
                    binding.text()
                ));
            }
        }
        if !found.drives.is_empty() {
            printer.blank();
            printer.heading("What it is a condition for");
            for driven in &found.drives {
                let mut outputs: Vec<String> = driven
                    .outputs
                    .iter()
                    .map(|output| output.context.clone())
                    .collect();
                if driven.outputs_omitted > 0 {
                    outputs.push(format!("and {} more", driven.outputs_omitted));
                }
                let outputs = if outputs.is_empty() {
                    "nothing after it".to_string()
                } else {
                    outputs.join(", ")
                };
                printer.line(&format!("  {}  {outputs}", driven.location));
            }
        }
    }
    if !entry.unread_mentions.is_empty() {
        printer.blank();
        printer.dim(&format!(
            "Also named in {} that Rung keeps as text and does not search.",
            plural(entry.unread_mentions.len(), "place", "places")
        ));
    }
}

/// A block or list asked about by its own name: what it is and what it
/// declares.
fn xref_container(container: &rung_xref::Container, printer: &mut Printer<'_>) {
    let dot = printer.style.dot();
    let declared = container.members.len() + container.members_omitted;
    printer.heading(&container.name);
    let mut facts = vec![
        container.kind.clone(),
        plural(declared, "variable", "variables"),
    ];
    if container.qualified_only {
        facts.push("its variables are only named with the list in front".to_string());
    }
    printer.line(&format!("  {}", facts.join(&format!(" {dot} "))));
    if container.members.is_empty() {
        return;
    }
    printer.blank();
    printer.heading("What it declares");
    let rows: Vec<Vec<String>> = container
        .members
        .iter()
        .map(|member| {
            vec![
                member.name.clone(),
                member.data_type.clone(),
                member_uses(member),
            ]
        })
        .collect();
    print_columns(&rows, "  ", printer);
    if container.members_omitted > 0 {
        printer.dim(&format!("  and {} more", container.members_omitted));
    }
}

fn xref(
    path: &Path,
    tag: &str,
    printer: &mut Printer<'_>,
    err: &mut dyn Write,
) -> Result<i32, CliError> {
    let project = load(path)?;
    let index = rung_xref::build(&project);
    // Every tag the name can mean (a bare name several blocks declare gives
    // each block's own), and the block or list it may be the name of.
    let asked = index.ask(tag);
    let first = asked.matches.first();
    let found = first.is_some() || asked.container.is_some();
    if printer.style.json {
        printer.json(&json!({
            "version": JSON_VERSION,
            "command": "xref",
            "tag": tag,
            "found": found,
            "entry": first.map(|found| found.entry),
            "references": first.map(|found| found.references.clone()).unwrap_or_default(),
            "writers": first.map(|found| found.writers.clone()).unwrap_or_default(),
            "drives": first.map(|found| found.drives.clone()).unwrap_or_default(),
            "card": index.card(tag),
            "scopes": asked.scopes,
            "matches": asked.matches,
            "more_scopes": asked.more_scopes,
            "scopes_omitted": asked.scopes_omitted,
            "container": asked.container,
        }));
        return Ok(if found { EXIT_OK } else { EXIT_FOUND });
    }
    note_stub(
        err,
        rung_xref::IMPLEMENTED,
        "the cross-reference is not built yet.",
    );
    let path_text = path.display().to_string();
    if !found {
        printer.line(&format!("No tag named {tag} in {}.", path.display()));
        const SUGGESTED: usize = 5;
        let all: Vec<String> = index
            .search(tag)
            .into_iter()
            .filter(|hit| hit.kind == rung_xref::HitKind::Tag)
            .map(|hit| hit.text)
            .collect();
        if !all.is_empty() {
            let mut close = all
                .iter()
                .take(SUGGESTED)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            if all.len() > SUGGESTED {
                close.push_str(&format!(", and {} more", all.len() - SUGGESTED));
            }
            printer.line(&format!("Tags with that in their name: {close}"));
        }
        printer.blank();
        next_line(typed("rung open", &[&path_text], ""), printer);
        return Ok(EXIT_FOUND);
    }
    if asked.scopes > 1 {
        // Said first, so nobody reads one block's answer as the whole one.
        let name = first.map(|found| found.entry.name.as_str()).unwrap_or(tag);
        let shown: Vec<String> = asked
            .matches
            .iter()
            .map(|found| scope_words(found.entry))
            .collect();
        printer.line(&format!(
            "{} tags are named {name}: {}{}.",
            asked.scopes,
            shown.join(", "),
            if asked.scopes > shown.len() {
                ", and more"
            } else {
                ""
            }
        ));
        printer.dim(&format!(
            "Each is shown below. Name a program's own as Program.{name}."
        ));
        printer.blank();
    }
    for (number, found) in asked.matches.iter().enumerate() {
        if number > 0 {
            printer.blank();
        }
        xref_match(found, tag, printer);
    }
    if !asked.more_scopes.is_empty() {
        printer.blank();
        printer.heading(&format!(
            "{} more with this name, not shown in full",
            asked.scopes - asked.matches.len()
        ));
        let rows: Vec<Vec<String>> = asked
            .more_scopes
            .iter()
            .map(|scope| {
                let place = match (&scope.scope.program, scope.declared) {
                    (Some(program), _) => program.clone(),
                    (None, true) => "controller scope".to_string(),
                    (None, false) => "not declared".to_string(),
                };
                vec![place, plural(scope.uses, "use", "uses")]
            })
            .collect();
        print_columns(&rows, "  ", printer);
        if asked.scopes_omitted > 0 {
            printer.dim(&format!("  and {} more", asked.scopes_omitted));
        }
    }
    if let Some(container) = &asked.container {
        if first.is_some() {
            printer.blank();
        }
        xref_container(container, printer);
    }
    printer.blank();
    let routine = asked
        .matches
        .iter()
        .flat_map(|found| found.references.iter())
        .find_map(|reference| reference.location.routine.clone());
    let member = asked
        .container
        .as_ref()
        .filter(|_| first.is_none())
        .and_then(|container| {
            container
                .members
                .first()
                .map(|member| format!("{}.{}", container.name, member.name))
        });
    let next = match (routine, member) {
        (Some(routine), _) => typed("rung show", &[&path_text, &routine], ""),
        (None, Some(member)) => typed("rung xref", &[&path_text, &member], ""),
        (None, None) => typed("rung show", &[&path_text], "<routine>"),
    };
    next_line(next, printer);
    Ok(EXIT_OK)
}

// ---------------------------------------------------------------------------
// export
// ---------------------------------------------------------------------------

fn export(
    path: &Path,
    html: &Path,
    printer: &mut Printer<'_>,
    err: &mut dyn Write,
) -> Result<i32, CliError> {
    let project = load(path)?;
    let page = rung_render::project_html(&project, &HtmlOptions::default());
    crate::out::write_whole(html, page.as_bytes(), &[path])?;
    if printer.style.json {
        printer.json(&json!({
            "version": JSON_VERSION,
            "command": "export",
            "html": html.display().to_string(),
            "bytes": page.len(),
        }));
    } else {
        note_stub(
            err,
            rung_render::IMPLEMENTED,
            "drawing is not built yet; the page lists rungs as text.",
        );
        printer.line(&format!("Saved {} ({} bytes)", html.display(), page.len()));
    }
    Ok(EXIT_OK)
}

// ---------------------------------------------------------------------------
// doctor
// ---------------------------------------------------------------------------

fn doctor(env: &Env, printer: &mut Printer<'_>) -> Result<i32, CliError> {
    let readers = rung_formats::readers();
    let parts = [
        ("comparison", rung_diff::IMPLEMENTED),
        ("drawing", rung_render::IMPLEMENTED),
        ("cross-reference", rung_xref::IMPLEMENTED),
    ];
    if printer.style.json {
        let formats: Vec<serde_json::Value> = readers
            .iter()
            .map(|r| {
                json!({
                    "id": r.id(),
                    "name": r.name(),
                    "extensions": r.extensions(),
                    "built": r.implemented(),
                })
            })
            .collect();
        let built: serde_json::Map<String, serde_json::Value> = parts
            .iter()
            .map(|(name, built)| (name.to_string(), json!(built)))
            .collect();
        printer.json(&json!({
            "version": JSON_VERSION,
            "command": "doctor",
            "rung": env!("CARGO_PKG_VERSION"),
            "canonical_version": rung_model::canonical::CANONICAL_VERSION,
            "model_version": rung_model::MODEL_VERSION,
            "formats": formats,
            "parts": built,
            "terminal": {
                "is_terminal": env.stdout_is_terminal,
                "color": printer.style.color,
                "unicode": printer.style.charset == rung_render::Charset::Unicode,
            },
            "app": env.app.as_ref().map(|app| app.to_string_lossy()),
            "roles": env.roles.as_ref().map(|file| file.to_string_lossy()),
            "network": false,
        }));
        return Ok(EXIT_OK);
    }
    printer.heading(&format!("rung {}", env!("CARGO_PKG_VERSION")));
    printer.line(&format!(
        "  canonical text version {}, model version {}",
        rung_model::canonical::CANONICAL_VERSION,
        rung_model::MODEL_VERSION
    ));
    printer.blank();
    printer.heading("Formats");
    for reader in &readers {
        let extensions: Vec<String> = reader
            .extensions()
            .iter()
            .map(|e| format!(".{e}"))
            .collect();
        let state = if reader.implemented() {
            "reads"
        } else {
            "not built yet"
        };
        printer.line(&format!(
            "  {:<20} {:<14} {}",
            reader.name(),
            state,
            extensions.join(" ")
        ));
    }
    printer.blank();
    printer.heading("Parts");
    for (name, built) in parts {
        printer.line(&format!(
            "  {:<20} {}",
            name,
            if built { "ready" } else { "not built yet" }
        ));
    }
    printer.blank();
    printer.heading("Terminal");
    printer.line(&format!(
        "  output goes to {}",
        if env.stdout_is_terminal {
            "a terminal"
        } else {
            "a pipe or file"
        }
    ));
    let colour_reason = if printer.style.color {
        "on"
    } else if env.no_color {
        "off (NO_COLOR is set)"
    } else if env.dumb {
        "off (TERM is dumb)"
    } else if !env.stdout_is_terminal {
        "off (not a terminal)"
    } else {
        "off (--no-color)"
    };
    printer.line(&format!("  colour {colour_reason}"));
    printer.line(&format!(
        "  drawing characters {}",
        match printer.style.charset {
            rung_render::Charset::Unicode => "Unicode",
            rung_render::Charset::Ascii => "ASCII",
        }
    ));
    printer.blank();
    printer.heading("Desktop app");
    match &env.app {
        Some(app) => printer.line(&format!("  {}", app.display())),
        None => printer.line("  not installed; rung open prints its summary here"),
    }
    printer.blank();
    printer.heading("Tag roles");
    match &env.roles {
        Some(file) => printer.line(&format!("  {}", file.display())),
        None => printer.line(
            "  no weights found; they come with the desktop app, or RUNG_ROLES names the file",
        ),
    }
    printer.blank();
    printer
        .line("Rung does not use the network, does not send telemetry and does not update itself.");
    printer.blank();
    printer.line("Next: rung open <file>");
    Ok(EXIT_OK)
}

#[cfg(test)]
mod quote_tests {
    use super::{quote_for, typed_for};

    fn quoted(word: &str, windows: bool) -> Option<String> {
        quote_for(word, windows)
    }

    #[test]
    fn a_path_is_quoted_the_way_its_system_takes_it() {
        assert_eq!(
            quoted("plant/line 1.L5X", false).as_deref(),
            Some("'plant/line 1.L5X'")
        );
        assert_eq!(quoted("it's.L5X", false).as_deref(), Some("'it'\\''s.L5X'"));
        assert_eq!(quoted("a/b.L5X", false).as_deref(), Some("a/b.L5X"));
        assert_eq!(quoted("a\\b", false).as_deref(), Some("'a\\b'"));
        assert_eq!(quoted("50%.L5X", false).as_deref(), Some("50%.L5X"));
        assert_eq!(
            quoted("$(x) `y` \"z\" %A%", false).as_deref(),
            Some("'$(x) `y` \"z\" %A%'")
        );
        assert_eq!(
            quoted("C:\\plant\\b.L5X", true).as_deref(),
            Some("C:\\plant\\b.L5X")
        );
        assert_eq!(
            quoted("C:\\my plant\\b.L5X", true).as_deref(),
            Some("\"C:\\my plant\\b.L5X\"")
        );
        assert_eq!(
            quoted("it's & more", true).as_deref(),
            Some("\"it's & more\"")
        );
        assert_eq!(quoted("", true).as_deref(), Some("\"\""));
    }

    #[test]
    fn a_word_no_windows_prompt_takes_as_written_has_no_quoted_form() {
        // The command prompt puts a variable in place of %TEMP% inside
        // quotes and ends the quoting at a quote mark; PowerShell runs
        // what follows a dollar sign or stands between backticks.
        for word in [
            "C:\\%TEMP%\\b.L5X",
            "50%.L5X",
            "a\"&calc&\"",
            "$(calc)",
            "$Main it's",
            "a`b",
        ] {
            assert_eq!(quoted(word, true), None, "{word}");
        }
    }

    #[test]
    fn a_command_with_a_word_that_cannot_be_typed_is_not_suggested() {
        assert_eq!(
            typed_for("rung show", &["a b.L5X", "Main"], "", false).as_deref(),
            Some("rung show 'a b.L5X' Main")
        );
        assert_eq!(
            typed_for("rung show", &["a.L5X"], "<routine>", true).as_deref(),
            Some("rung show a.L5X <routine>")
        );
        assert_eq!(typed_for("rung show", &["a.L5X", "%PATH%"], "", true), None);
        assert_eq!(
            typed_for("rung open", &["C:\\%USERNAME%\\a.L5X"], "--json", true),
            None
        );
    }
}
