//! Opening what a host holds in memory, where there is no disk to read: a
//! browser hands over the files a person chose or dropped, and that is all
//! there is of them.
//!
//! Files and folders open here as they do from disk in the desktop app: one
//! file is viewed, two are compared with the older first, and a folder is a
//! project or a list of the controller programs in it.

use crate::facts::{Teller, Written};
use crate::session::{self, guarded, read_error, Read, Shared, ONE_OR_TWO};
use crate::view::Opened;
use rung_formats::{ReadError, ReadOptions};
use rung_model::Project;
use std::path::{Path, PathBuf};

/// One file held in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldFile {
    /// The file's name, without a folder.
    pub name: String,
    /// The whole file.
    pub bytes: Vec<u8>,
    /// When it was last written, in milliseconds since 1970, when known.
    pub modified: Option<u64>,
}

/// A folder held in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldFolder {
    /// The folder's name.
    pub name: String,
    /// Every file in it: its path below the folder, with `/` separators,
    /// and its content.
    pub files: Vec<(String, Vec<u8>)>,
}

/// Says whether something is small enough to be handed over at all: called
/// with the name of a file or folder, how many files it is and their size
/// in all, before any of it is read into memory.
pub fn admit(name: &str, files: usize, bytes: u64) -> Result<(), String> {
    let options = ReadOptions::default();
    if files > options.max_files {
        return Err(rung_formats::folder::too_many_files(options.max_files));
    }
    if bytes > options.max_file_bytes {
        return Err(format!(
            "{name} is larger than {} bytes.",
            options.max_file_bytes
        ));
    }
    Ok(())
}

fn read(file: &HeldFile) -> Result<Read, String> {
    let project: Project = guarded("reading the file", || {
        rung_formats::read_bytes(&file.name, &file.bytes, &ReadOptions::default())
            .map_err(|error| read_error(Path::new(&file.name), &error))
    })?;
    let written = file.modified.map(|at_ms| Written {
        at_ms,
        teller: Teller::Browser,
    });
    Ok(Read {
        path: PathBuf::from(&file.name),
        written,
        project,
    })
}

/// Opens one file.
pub fn open_file(shared: &Shared, file: &HeldFile) -> Result<Opened, String> {
    session::show_document(shared, read(file)?)
}

/// Compares two files, `old` against `new`.
pub fn compare_files(shared: &Shared, old: &HeldFile, new: &HeldFile) -> Result<Opened, String> {
    let old = session::load(shared, read(old)?);
    let new = session::load(shared, read(new)?);
    session::compare(shared, old, new)
}

/// One file opens; two are compared, older first going by what the files
/// say about themselves.
pub fn open_files(shared: &Shared, files: &[HeldFile]) -> Result<Opened, String> {
    match files {
        [one] => open_file(shared, one),
        [first, second] => {
            let first = session::load(shared, read(first)?);
            let second = session::load(shared, read(second)?);
            session::compare_in_order(shared, first, second)
        }
        _ => Err(ONE_OR_TWO.to_string()),
    }
}

/// Opens a folder. A folder that is not itself a project gives the list of
/// controller programs found in it; [`open_listed`] opens one of them.
pub fn open_folder(shared: &Shared, folder: &HeldFolder) -> Result<Opened, String> {
    let options = ReadOptions::default();
    let path = PathBuf::from(&folder.name);
    let project = guarded("reading the file", || match rung_formats::open_held_folder(
        &folder.name,
        &folder.files,
        &options,
    ) {
        Ok(project) => Ok(Some(project)),
        Err(ReadError::Unrecognised { .. }) => Ok(None),
        Err(error) => Err(read_error(&path, &error)),
    })?;
    match project {
        Some(project) => session::show_document(
            shared,
            Read {
                path,
                written: None,
                project,
            },
        ),
        None => {
            let contents = guarded("looking through the folder", || {
                rung_formats::folder::list_held(&folder.files, &options)
            })?;
            session::show_listing(shared, path, contents)
        }
    }
}

/// Opens one file of the listing that [`open_folder`] gave for `folder`.
pub fn open_listed(
    shared: &Shared,
    folder: &HeldFolder,
    listing: u32,
    index: u32,
) -> Result<Opened, String> {
    let below = session::listed_path(shared, listing, index)?;
    let path = Path::new(&folder.name).join(&below);
    let project = guarded("reading the file", || {
        rung_formats::open_held(
            &folder.name,
            &folder.files,
            &below.to_string_lossy(),
            &ReadOptions::default(),
        )
        .map_err(|error| read_error(&path, &error))
    })?;
    session::show_document(
        shared,
        Read {
            path,
            written: None,
            project,
        },
    )
}
