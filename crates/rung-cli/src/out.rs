//! The files `rung` writes for a person to keep or pass on: the change
//! report, a printed routine, and the tag tables.
//!
//! Each is made by `rung-session`, the same code the desktop app and the
//! web build use, so a file saved here is the file saved there.

use crate::args::Tables;
use crate::term::{Env, Printer};
use crate::{CliError, EXIT_OK, JSON_VERSION};
use rung_diff::ProjectDiff;
use rung_formats::Over;
use rung_model::Project;
use rung_roles::RoleModel;
use rung_session::compare::Comparison;
use rung_session::document::Document;
use rung_session::facts::{Clock, Teller, Written};
use rung_session::paper::Paper;
use rung_session::print::Which;
use rung_session::save::{self, Saved, Shown, TableFormat, TableKind};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn since_1970(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| u64::try_from(since.as_millis()).ok())
}

/// The time now. A command line does not know its reader's zone, so times
/// are written in UTC.
pub(crate) fn clock() -> Clock {
    Clock {
        now_ms: since_1970(SystemTime::now()).unwrap_or_default(),
        offset_minutes: 0,
    }
}

/// A project that has been read as the document the shared code works on,
/// with the time the file system gives a single file.
pub(crate) fn document(path: &Path, project: Project) -> Document {
    let mut document = Document::new(1, path.to_path_buf(), project);
    let modified = std::fs::metadata(path)
        .ok()
        .filter(|found| found.is_file())
        .and_then(|found| found.modified().ok());
    document.written = modified.and_then(since_1970).map(|at_ms| Written {
        at_ms,
        teller: Teller::Disk,
    });
    document
}

/// The tag-role model, when its weights are found and load.
fn model(env: &Env) -> Option<RoleModel> {
    RoleModel::read(env.roles.as_ref()?).ok()
}

/// A document with its tags labelled when the model is there. Without the
/// model what is written has no kinds in it, and is otherwise the same.
fn labelled(path: &Path, project: Project, model: Option<&RoleModel>) -> Document {
    let document = document(path, project);
    rung_session::roles::label_with(&document, model, &|| true);
    document
}

/// Why `to` is not written, when it is a file `input` was read from or lies
/// in a folder `input` was read from.
fn read_there(to: &Path, input: &Path) -> Option<String> {
    Some(match rung_formats::written_over(to, input)? {
        Over::TheFile => format!(
            "{} was read by this command and is not written over.",
            to.display()
        ),
        Over::Inside(read) => format!(
            "{} is in {}, which was read by this command, and is not written.",
            to.display(),
            read.display()
        ),
    })
}

/// Writes a file whole or not at all: into a new file beside `to`, which
/// then takes its name. A link at `to` is replaced, not written through.
/// What was read (`read`) is not written over or into: neither a file, nor
/// any place in a folder that was read as a project.
pub(crate) fn write_whole(to: &Path, bytes: &[u8], read: &[&Path]) -> Result<(), CliError> {
    let problem = |error: std::io::Error| {
        CliError::new("io", format!("cannot write {}: {error}.", to.display()))
    };
    if let Some(refusal) = read.iter().find_map(|input| read_there(to, input)) {
        return Err(CliError::new("io", refusal));
    }
    // Something that is there and is not a file (a device, a pipe) is
    // written to as it is.
    if to
        .symlink_metadata()
        .is_ok_and(|found| !found.is_file() && !found.is_symlink())
    {
        return std::fs::write(to, bytes).map_err(problem);
    }
    let name = to.file_name().ok_or_else(|| {
        CliError::new("io", format!("{} is not the name of a file.", to.display()))
    })?;
    let mut part = std::ffi::OsString::from(".");
    part.push(name);
    part.push(format!(".{}.part", std::process::id()));
    let part = to.with_file_name(part);
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        std::fs::rename(&part, to)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map_err(problem)
}

fn write(path: &Path, saved: &Saved, read: &[&Path]) -> Result<(), CliError> {
    write_whole(path, &saved.bytes, read)
}

fn made(problem: String) -> CliError {
    CliError::new("output", problem)
}

/// Says what was saved: a line a file, or one JSON object.
fn report_saved(command: &str, saved: &[(&Path, usize)], printer: &mut Printer<'_>) {
    if printer.style.json {
        let files: Vec<serde_json::Value> = saved
            .iter()
            .map(|(path, bytes)| json!({ "path": path.display().to_string(), "bytes": bytes }))
            .collect();
        printer.json(&json!({ "version": JSON_VERSION, "command": command, "saved": files }));
        return;
    }
    for (path, bytes) in saved {
        printer.line(&format!("Saved {} ({bytes} bytes)", path.display()));
    }
}

/// Two files compared, once: as they were read, or as the labelled
/// documents a change report is drawn from.
pub(crate) enum Compared {
    Read(Box<(Project, Project, ProjectDiff)>),
    Labelled(Box<Comparison>),
}

impl Compared {
    /// Compares `old` with `new`. `for_report`: a change report will be
    /// written, so the tags of both files are labelled first.
    pub(crate) fn of(
        old: (&Path, Project),
        new: (&Path, Project),
        for_report: bool,
        env: &Env,
    ) -> Self {
        if !for_report {
            let diff = rung_diff::diff(&old.1, &new.1, &rung_diff::DiffOptions::default());
            return Self::Read(Box::new((old.1, new.1, diff)));
        }
        let model = model(env);
        let old = Arc::new(labelled(old.0, old.1, model.as_ref()));
        let new = Arc::new(labelled(new.0, new.1, model.as_ref()));
        Self::Labelled(Box::new(Comparison::new(1, old, new)))
    }

    /// The old file, the new file, and what differs.
    pub(crate) fn parts(&self) -> (&Project, &Project, &ProjectDiff) {
        match self {
            Self::Read(read) => (&read.0, &read.1, &read.2),
            Self::Labelled(comparison) => (
                &comparison.old.project,
                &comparison.new.project,
                &comparison.diff,
            ),
        }
    }

    /// Writes the change report. Nothing is written of files compared
    /// without `for_report`.
    pub(crate) fn report(&self, to: &Path, shown: Shown, paper: Paper) -> Result<(), CliError> {
        let Self::Labelled(comparison) = self else {
            return Ok(());
        };
        let saved = save::report_pdf(comparison, shown, paper, &clock()).map_err(made)?;
        write(to, &saved, &[&comparison.old.path, &comparison.new.path])
    }
}

/// The number of the routine named `name`, as `Routine` or `Program/Routine`.
fn routine_number(project: &Project, name: &str, path: &Path) -> Result<u32, CliError> {
    let all = project.routines();
    let found = project.find_routines(name);
    let see = crate::commands::typed("rung show", &[&path.display().to_string()], "");
    match found.as_slice() {
        [one] => all
            .iter()
            .position(|item| std::ptr::eq(item.routine, one.routine))
            .and_then(|position| u32::try_from(position).ok())
            .ok_or_else(|| {
                CliError::new("not-found", format!("no routine named {name}."))
                    .maybe_next(see.clone())
            }),
        [] => Err(CliError::new("not-found", format!("no routine named {name}.")).maybe_next(see)),
        several => {
            let names: Vec<String> = several
                .iter()
                .map(|item| format!("{}/{}", item.owner, item.routine.name))
                .collect();
            Err(CliError::new(
                "ambiguous",
                format!(
                    "{name} is the name of {} routines: {}.",
                    several.len(),
                    names.join(", ")
                ),
            )
            .maybe_next(see))
        }
    }
}

/// How a routine is put on paper.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sheets {
    /// Whether each rung is followed by where its tags are used.
    pub xref: bool,
    /// The paper.
    pub paper: Paper,
}

/// `rung print`: one routine or every routine as a PDF.
pub(crate) fn print(
    path: &Path,
    project: Project,
    routine: Option<&str>,
    pdf: &Path,
    sheets: Sheets,
    env: &Env,
    printer: &mut Printer<'_>,
) -> Result<i32, CliError> {
    let which = match routine {
        Some(name) => Which::One(routine_number(&project, name, path)?),
        None => Which::All,
    };
    let document = labelled(path, project, model(env).as_ref());
    let saved =
        save::routines_pdf(&document, which, sheets.xref, sheets.paper, &clock()).map_err(made)?;
    write(pdf, &saved, &[path])?;
    report_saved("print", &[(pdf, saved.bytes.len())], printer);
    Ok(EXIT_OK)
}

/// Writes one table of a labelled document in each form asked for.
fn tables(
    document: &Document,
    kind: TableKind,
    to: &Tables,
    command: &str,
    printer: &mut Printer<'_>,
) -> Result<i32, CliError> {
    let clock = clock();
    let mut written: Vec<(&Path, usize)> = Vec::new();
    for (path, format) in [(&to.xlsx, TableFormat::Xlsx), (&to.csv, TableFormat::Csv)] {
        let Some(path) = path else { continue };
        let saved = save::table(document, kind, format, &clock).map_err(made)?;
        write(path, &saved, &[&document.path])?;
        written.push((path, saved.bytes.len()));
    }
    report_saved(command, &written, printer);
    Ok(EXIT_OK)
}

/// `rung tags`: every tag as a workbook or as CSV.
pub(crate) fn tags(
    path: &Path,
    project: Project,
    to: &Tables,
    env: &Env,
    printer: &mut Printer<'_>,
) -> Result<i32, CliError> {
    tables(
        &labelled(path, project, model(env).as_ref()),
        TableKind::Tags,
        to,
        "tags",
        printer,
    )
}

/// `rung roles --xlsx` and `--csv`: the tags `model` points out, as a table.
pub(crate) fn protection(
    path: &Path,
    project: Project,
    model: &RoleModel,
    to: &Tables,
    printer: &mut Printer<'_>,
) -> Result<i32, CliError> {
    tables(
        &labelled(path, project, Some(model)),
        TableKind::Protection,
        to,
        "roles",
        printer,
    )
}
