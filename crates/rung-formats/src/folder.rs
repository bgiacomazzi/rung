//! A folder that is not itself a project: which controller programs are in it.
//!
//! Only the first few kilobytes of each file are read, the same amount every
//! reader looks at to recognise its format. One kind of file is opened
//! further: a zip named as a CODESYS project file, whose first bytes say
//! only "a zip". Its directory is read to see whether it is a project, so
//! that the list says which of these files open and why the others do not.

use crate::{readers, ReadError, ReadOptions, Reader, Sniff, Source};
use rung_safe::fs::{walk, WalkLimits};
use rung_safe::SafeError;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Most files looked at in one folder.
pub const MAX_FILES: usize = 5_000;
/// Deepest nesting looked at.
pub const MAX_DEPTH: usize = 8;
/// Most files listed.
pub const MAX_LISTED: usize = 500;
/// How much of a file a reader looks at to recognise it.
const HEAD: u64 = 4096;

/// One controller program found in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Full path, from the walk of a folder the person chose.
    pub path: PathBuf,
    /// Path below the folder, for display.
    pub relative: String,
    /// The format's name.
    pub format: String,
    /// False for a file that is known for what it is and cannot be read.
    pub readable: bool,
    /// Why it cannot be read, when it cannot.
    pub note: Option<String>,
}

/// What a folder holds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Contents {
    /// What was found, in the order the folder was walked (sorted by path).
    pub files: Vec<Found>,
    /// How many more were found than are listed.
    pub more: usize,
}

fn head(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(HEAD)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// The reader that is sure about a file, going by its name and first bytes.
pub(crate) fn recognise<'r>(
    readers: &'r [Box<dyn Reader>],
    name: &str,
    head: &[u8],
) -> Option<&'r dyn Reader> {
    let source = Source::File { name, bytes: head };
    readers
        .iter()
        .find(|reader| reader.implemented() && reader.sniff(&source) == Sniff::Yes)
        .map(|reader| reader.as_ref())
}

/// What the first bytes of a file say about it as a CODESYS project file.
pub(crate) enum CodesysHead {
    /// The integrity-check container, or a compiled library in it: known,
    /// and not read. The error says why.
    Closed(ReadError),
    /// A zip under one of the reader's own names. Whether it holds a
    /// project is in its directory ([`rung_codesys::check`]).
    Zip,
}

/// Looks at a file's name and first bytes for a CODESYS project file.
/// `None` for anything else, which the readers are then asked about.
pub(crate) fn codesys_head(name: &str, head: &[u8], options: &ReadOptions) -> Option<CodesysHead> {
    use rung_codesys::container::{outer, Outer};
    match outer(head) {
        // The signature alone decides; the reader's error for it is the reason.
        Outer::Sealed => rung_codesys::read_bytes(name, head, options)
            .err()
            .map(CodesysHead::Closed),
        Outer::Zip => {
            let source = Source::File { name, bytes: head };
            rung_codesys::EXTENSIONS
                .contains(&source.extension().as_str())
                .then_some(CodesysHead::Zip)
        }
        Outer::Other => None,
    }
}

/// A zip named as a CODESYS project file, read whole to look at its
/// directory: `None` when it is not a project after all, otherwise whether
/// it can be read. `left` is what remains of the bytes this listing may
/// read whole; a file past it is listed by its name and not looked into.
fn codesys_zip(
    path: &Path,
    name: &str,
    left: &mut u64,
    options: &ReadOptions,
) -> Option<Result<(), String>> {
    let size = std::fs::metadata(path).ok()?.len();
    if size > options.max_file_bytes {
        return Some(Err(format!(
            "{name} is larger than {} bytes",
            options.max_file_bytes
        )));
    }
    if size > *left {
        return Some(Ok(()));
    }
    let bytes = rung_safe::fs::read_file(path, options.max_file_bytes).ok()?;
    *left = left.saturating_sub(bytes.len() as u64);
    rung_codesys::check(name, &bytes, options)
        .map(|answer| answer.map_err(|error| error.to_string()))
}

/// The sentence for a folder that holds more than `limit` files.
pub fn too_many_files(limit: usize) -> String {
    format!("This folder holds more than {limit} files. Choose a folder nearer the controller programs.")
}

fn too_deep() -> String {
    format!("This folder is nested more than {MAX_DEPTH} levels deep. Choose a folder nearer the controller programs.")
}

/// What one file of a folder is, going by its name and first bytes: the
/// format's name and, when it cannot be read, why. `None` for a file that
/// is no controller program. `codesys_zip` looks into a zip named as a
/// CODESYS project file.
fn classify(
    readers: &[Box<dyn Reader>],
    name: &str,
    head: &[u8],
    options: &ReadOptions,
    codesys_zip: impl FnOnce() -> Option<Result<(), String>>,
) -> Option<(&'static str, Option<String>)> {
    match codesys_head(name, head, options) {
        Some(CodesysHead::Closed(error)) => Some((rung_codesys::NAME, Some(error.to_string()))),
        Some(CodesysHead::Zip) => codesys_zip().map(|answer| (rung_codesys::NAME, answer.err())),
        None => recognise(readers, name, head).map(|reader| (reader.name(), None)),
    }
}

impl Contents {
    /// Adds a file, or counts it once [`MAX_LISTED`] are listed.
    fn add(&mut self, path: PathBuf, relative: String, (format, note): (&str, Option<String>)) {
        if self.files.len() < MAX_LISTED {
            self.files.push(Found {
                path,
                relative,
                format: format.to_string(),
                readable: note.is_none(),
                note,
            });
        } else {
            self.more += 1;
        }
    }
}

/// Lists the controller programs under `folder`, within the caller's
/// limits for one file and for what is read in all. The error is a
/// sentence for the person.
pub fn list(folder: &Path, options: &ReadOptions) -> Result<Contents, String> {
    let limits = WalkLimits {
        max_files: MAX_FILES,
        max_depth: MAX_DEPTH,
    };
    let entries = walk(folder, &limits).map_err(|error| match error {
        SafeError::TooManyMembers { .. } => too_many_files(MAX_FILES),
        SafeError::TooDeep { .. } => too_deep(),
        other => format!("Cannot read the folder: {other}."),
    })?;
    let readers = readers();
    let mut contents = Contents::default();
    let mut left = options.max_expanded_bytes;
    for entry in entries {
        let name = entry
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(bytes) = head(&entry.path) else {
            continue;
        };
        let found = classify(&readers, &name, &bytes, options, || {
            codesys_zip(&entry.path, &name, &mut left, options)
        });
        if let Some(found) = found {
            contents.add(entry.path, entry.relative, found);
        }
    }
    Ok(contents)
}

/// Lists the controller programs among the files of a folder held in
/// memory, as [`list`] does for one on disk. `files` are the folder's
/// files by their path below it, with `/` separators. A file's
/// [`Found::path`] is that path.
pub fn list_held(files: &[(String, Vec<u8>)], options: &ReadOptions) -> Result<Contents, String> {
    if files.len() > MAX_FILES {
        return Err(too_many_files(MAX_FILES));
    }
    if files
        .iter()
        .any(|(path, _)| path.matches('/').count() > MAX_DEPTH)
    {
        return Err(too_deep());
    }
    let readers = readers();
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut contents = Contents::default();
    for (path, bytes) in sorted {
        let name = path.rsplit('/').next().unwrap_or(path);
        let head = &bytes[..bytes.len().min(HEAD as usize)];
        let codesys_zip = || {
            rung_codesys::check(name, bytes, options)
                .map(|answer| answer.map_err(|error| error.to_string()))
        };
        if let Some(found) = classify(&readers, name, head, options, codesys_zip) {
            contents.add(PathBuf::from(path), path.clone(), found);
        }
    }
    Ok(contents)
}
