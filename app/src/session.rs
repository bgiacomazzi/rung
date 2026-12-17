//! Opening from disk. What is open, and everything the page asks about it,
//! is `rung-session` ([`rung_session::session`]); this is the reading the
//! desktop app does to put something there.
//!
//! The functions that take a path are called only with paths that came from
//! the system dialog, from a drop on the window, from the command line or
//! from the list of recent files. The page never supplies a path.

pub use rung_session::session::*;

use crate::view::Opened;
use rung_formats::{ReadError, ReadOptions};
use rung_model::Project;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::document::Document;
use rung_session::facts::{Teller, Written};

fn read(path: &Path) -> Result<Project, ReadError> {
    rung_formats::open(path, &ReadOptions::default())
}

/// What was read from `path`, with when the file system says a file was
/// last written. A folder is many files and has no one such time.
fn as_read(path: &Path, project: Project) -> Read {
    let written = modified(path).filter(|_| path.is_file()).and_then(|time| {
        let since = time.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(Written {
            at_ms: u64::try_from(since.as_millis()).ok()?,
            teller: Teller::Disk,
        })
    });
    Read {
        path: path.to_path_buf(),
        written,
        project,
    }
}

fn load_path(shared: &Shared, path: &Path) -> Result<Arc<Document>, String> {
    let project = guarded("reading the file", || {
        read(path).map_err(|error| read_error(path, &error))
    })?;
    Ok(load(shared, as_read(path, project)))
}

/// What there is at a path that was asked for.
enum Found {
    /// One project.
    Project(Box<Project>),
    /// An archive that holds several.
    Archive(rung_formats::Contents),
    /// A folder that is not itself a project.
    Folder,
}

/// Opens a file or a folder. A folder that is not itself a project, and an
/// archive that holds more than one, give the list of controller programs
/// found in them, for the person to choose one.
pub fn open_path(shared: &Shared, path: &Path) -> Result<Opened, String> {
    let found = guarded("reading the file", || {
        match rung_formats::open_any(path, &ReadOptions::default()) {
            Ok(rung_formats::Opened::Project(project)) => Ok(Found::Project(project)),
            Ok(rung_formats::Opened::Several(contents)) => Ok(Found::Archive(contents)),
            Err(ReadError::Unrecognised { .. }) if path.is_dir() => Ok(Found::Folder),
            Err(error) => Err(read_error(path, &error)),
        }
    })?;
    match found {
        Found::Project(project) => show_document(shared, as_read(path, *project)),
        Found::Archive(contents) => show_archive(shared, path.to_path_buf(), contents, true),
        Found::Folder => {
            let contents = guarded("looking through the folder", || {
                rung_formats::folder::list(path, &ReadOptions::default())
            })?;
            show_listing(shared, path.to_path_buf(), contents)
        }
    }
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// Compares two files, `old` against `new`.
pub fn compare_paths(shared: &Shared, old: &Path, new: &Path) -> Result<Opened, String> {
    let old = load_path(shared, old)?;
    let new = load_path(shared, new)?;
    compare(shared, old, new)
}

/// One path opens; two are compared, older first going by what the files
/// say about themselves.
pub fn open_paths(shared: &Shared, paths: &[PathBuf]) -> Result<Opened, String> {
    match paths {
        [one] => open_path(shared, one),
        [first, second] => {
            let first = load_path(shared, first)?;
            let second = load_path(shared, second)?;
            compare_in_order(shared, first, second)
        }
        _ => Err(ONE_OR_TWO.to_string()),
    }
}
