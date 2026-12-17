//! What is open: one file to look through, one comparison, one folder
//! listing. This is everything a host remembers while it runs.
//!
//! Nothing here reads a file. The host reads, from disk (the desktop app)
//! or from what the browser handed over ([`crate::held`]), and gives the
//! project it read to be shown. The page never supplies a path: it refers
//! to what is open by number, and a number that is no longer current gets
//! an error rather than someone else's content.
//!
//! The lock is held only to look up or replace what is open, never while
//! reading or comparing, so a hover card on the file that is already open
//! is answered while a large one loads.

use crate::compare::Comparison;
use crate::document::{name_and_folder, Document};
use crate::facts::Written;
use crate::view::{ListedFile, ListingView, Opened};
use rung_formats::folder::{Contents, Found};
use rung_formats::ReadError;
use rung_model::Project;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// The controller programs found in a folder the person chose, or in an
/// archive that holds more than one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    /// Identifies it in requests from the page.
    pub id: u32,
    /// The folder, or the archive.
    pub folder: PathBuf,
    /// True when it is an archive.
    pub archive: bool,
    /// What was found, sorted by path.
    pub files: Vec<Found>,
    /// How many more were found than are listed.
    pub more: usize,
}

/// What is open.
#[derive(Default)]
pub struct Session {
    next_id: u32,
    document: Option<Arc<Document>>,
    comparison: Option<Arc<Comparison>>,
    listing: Option<Listing>,
}

/// The session as commands share it.
pub type Shared = Mutex<Session>;

fn lock(shared: &Shared) -> MutexGuard<'_, Session> {
    // A panic elsewhere must not take the whole app down with it.
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn next_id(shared: &Shared) -> u32 {
    let mut session = lock(shared);
    session.next_id = session.next_id.wrapping_add(1);
    session.next_id
}

/// Runs `work`, turning a panic into an error message. Readers are written
/// never to panic; if one does, the app says so and stays up.
pub fn guarded<T>(what: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(stopped(what)))
}

/// The sentence for work that panicked. A host where a panic cannot be
/// caught (a browser) says the same when it finds the work has stopped.
pub fn stopped(what: &str) -> String {
    format!(
        "Rung stopped while {what}: it met something it did not expect. Nothing was changed. \
         If you can share the file, please report it."
    )
}

/// The sentence for a file that could not be read.
pub fn read_error(path: &Path, error: &ReadError) -> String {
    let (name, _) = name_and_folder(path);
    match error {
        ReadError::Unrecognised { .. } => format!(
            "{name} is not a file format Rung reads. It reads Rockwell .ACD and .L5X, PLCopen XML, \
             TwinCAT 3 files, CODESYS project files, TIA Portal projects and exports, and zip archives of these."
        ),
        ReadError::NotImplemented { format } => {
            format!("{name} looks like {format}, and that reader is not built yet.")
        }
        ReadError::Io { message, .. } => format!("Cannot read {name}: {message}."),
        ReadError::TooLarge { message } => format!("{message}."),
        ReadError::Refused { .. } | ReadError::Malformed { .. } | ReadError::Unsupported { .. } => {
            format!("{name}: {error}.")
        }
    }
}

/// What a host read: the project, where it was read from and, for a
/// single file, when the computer says the file was last written.
pub struct Read {
    /// Where it was read from.
    pub path: PathBuf,
    /// When the file was last written, when that is known.
    pub written: Option<Written>,
    /// What the reader produced.
    pub project: Project,
}

/// Numbers a project that was just read, without showing it: one side of
/// a comparison to come.
pub fn load(shared: &Shared, read: Read) -> Arc<Document> {
    let mut document = Document::new(next_id(shared), read.path, read.project);
    document.written = read.written;
    Arc::new(document)
}

/// Shows a project that was just read as the open file. The page puts it
/// in place of the file and of the folder listing it showed before, so
/// both go; a comparison is shown beside the open file, and stays.
pub fn show_document(shared: &Shared, read: Read) -> Result<Opened, String> {
    let document = load(shared, read);
    let view = guarded("laying out the project", || Ok(document.view()))?;
    let mut session = lock(shared);
    session.document = Some(document);
    session.listing = None;
    Ok(Opened::Document { document: view })
}

/// Closes everything: the open file, the comparison and the folder
/// listing. Their numbers stop being answered for.
pub fn close(shared: &Shared) {
    let mut session = lock(shared);
    // Numbers are never given out twice, so a late request about what was
    // closed cannot reach what is opened next.
    *session = Session {
        next_id: session.next_id,
        ..Session::default()
    };
}

/// Closes the folder listing with this number, when it is the open one.
pub fn close_listing(shared: &Shared, listing: u32) {
    let mut session = lock(shared);
    if session
        .listing
        .as_ref()
        .is_some_and(|open| open.id == listing)
    {
        session.listing = None;
    }
}

/// Whether a folder listing is open: a host that holds the folder's files
/// for it keeps them only that long.
pub fn has_listing(shared: &Shared) -> bool {
    lock(shared).listing.is_some()
}

fn listing_view(listing: &Listing) -> ListingView {
    let (folder, _) = name_and_folder(&listing.folder);
    ListingView {
        id: listing.id,
        folder,
        files: listing
            .files
            .iter()
            .map(|file| ListedFile {
                name: file.relative.clone(),
                // Choosing a file that cannot be read gives the reason in full.
                format: if file.readable {
                    file.format.clone()
                } else {
                    format!("{}, not read", file.format)
                },
            })
            .collect(),
        note: (listing.more > 0).then(|| format!("{} more are not listed.", listing.more)),
    }
}

/// Shows the controller programs found in `folder`, which is not itself a
/// project, as the open listing.
pub fn show_listing(
    shared: &Shared,
    folder: PathBuf,
    contents: Contents,
) -> Result<Opened, String> {
    list(shared, folder, false, contents)
}

/// Shows the controller programs of `archive`, which holds more than one,
/// as the open listing, each under its path inside the archive.
/// [`listed_path`] then gives, for an archive `on_disk`, the archive's path
/// followed by the path inside it, which opens the program from disk; for
/// one held in memory, the path inside it alone.
pub fn show_archive(
    shared: &Shared,
    archive: PathBuf,
    contents: rung_formats::Contents,
    on_disk: bool,
) -> Result<Opened, String> {
    let files = contents
        .items
        .into_iter()
        .map(|item| Found {
            path: if on_disk {
                archive.join(&item.path)
            } else {
                PathBuf::from(&item.path)
            },
            relative: item.path,
            format: item.format,
            readable: item.readable,
            note: item.note,
        })
        .collect();
    let contents = Contents {
        files,
        more: contents.more,
    };
    list(shared, archive, true, contents)
}

fn list(
    shared: &Shared,
    folder: PathBuf,
    archive: bool,
    contents: Contents,
) -> Result<Opened, String> {
    if contents.files.is_empty() {
        let (name, _) = name_and_folder(&folder);
        return Err(format!("No controller programs were found in {name}."));
    }
    let listing = Listing {
        id: next_id(shared),
        folder,
        archive,
        files: contents.files,
        more: contents.more,
    };
    let view = listing_view(&listing);
    lock(shared).listing = Some(listing);
    Ok(Opened::Listing { listing: view })
}

/// Compares two documents, `old` against `new`, and shows the comparison.
pub fn compare(shared: &Shared, old: Arc<Document>, new: Arc<Document>) -> Result<Opened, String> {
    show_comparison(shared, |id| Comparison::new(id, old, new))
}

/// Compares two documents given in no order, the older first going by what
/// the files say about themselves, and shows the comparison.
pub fn compare_in_order(
    shared: &Shared,
    first: Arc<Document>,
    second: Arc<Document>,
) -> Result<Opened, String> {
    show_comparison(shared, |id| Comparison::in_order(id, first, second))
}

fn show_comparison(
    shared: &Shared,
    compare: impl FnOnce(u32) -> Comparison,
) -> Result<Opened, String> {
    let id = next_id(shared);
    let comparison = guarded("comparing the files", || Ok(Arc::new(compare(id))))?;
    let view = guarded("listing the changes", || Ok(comparison.view(false)))?;
    lock(shared).comparison = Some(comparison);
    Ok(Opened::Comparison { comparison: view })
}

/// What the status bar says while the files called `names` are read.
pub fn reading(names: &[String]) -> String {
    format!("Reading {}", names.join(" and "))
}

/// What the status bar says while a comparison is turned round.
pub const COMPARING_SWAPPED: &str = "Comparing the other way round";

/// What a host says when it is given neither one file nor two.
pub const ONE_OR_TWO: &str = "Drop one file to view it, or two files to compare them.";

/// The same comparison the other way round.
pub fn swap_sides(shared: &Shared, comparison: u32) -> Result<Opened, String> {
    let current = self::comparison(shared, comparison)?;
    compare(shared, current.new.clone(), current.old.clone())
}

const GONE: &str = "That file is no longer open.";

/// The open document with this number: the one in the explorer, or either
/// side of the comparison.
pub fn document(shared: &Shared, id: u32) -> Result<Arc<Document>, String> {
    let session = lock(shared);
    let sides = session
        .comparison
        .iter()
        .flat_map(|comparison| [&comparison.old, &comparison.new]);
    let found = session
        .document
        .iter()
        .chain(sides)
        .find(|document| document.id == id)
        .cloned();
    found.ok_or_else(|| GONE.to_string())
}

/// Where everything that is open was read from: the document in the
/// explorer and both sides of the comparison.
pub fn sources(shared: &Shared) -> Vec<PathBuf> {
    let session = lock(shared);
    let sides = session
        .comparison
        .iter()
        .flat_map(|comparison| [&comparison.old, &comparison.new]);
    session
        .document
        .iter()
        .chain(sides)
        .map(|document| document.path.clone())
        .collect()
}

/// The open comparison with this number.
pub fn comparison(shared: &Shared, id: u32) -> Result<Arc<Comparison>, String> {
    lock(shared)
        .comparison
        .clone()
        .filter(|comparison| comparison.id == id)
        .ok_or_else(|| "That comparison is no longer open.".to_string())
}

/// The path of one file in the folder listing with this number: on disk
/// for a folder read from disk, below the folder for one held in memory.
pub fn listed_path(shared: &Shared, listing: u32, index: u32) -> Result<PathBuf, String> {
    lock(shared)
        .listing
        .as_ref()
        .filter(|current| current.id == listing)
        .and_then(|current| current.files.get(index as usize))
        .map(|file| file.path.clone())
        .ok_or_else(|| "That folder listing is no longer open.".to_string())
}

/// Format and controller of what was opened, for the list of recent files.
pub fn recent_detail(shared: &Shared, opened: &Opened) -> Option<(Vec<PathBuf>, String)> {
    let session = lock(shared);
    match opened {
        Opened::Document { document } => {
            let current = session.document.as_ref().filter(|d| d.id == document.id)?;
            let mut detail = vec![document.format.clone()];
            if !document.title.is_empty() {
                detail.push(document.title.clone());
            }
            Some((vec![current.path.clone()], detail.join(" \u{b7} ")))
        }
        Opened::Comparison { comparison } => {
            let current = session
                .comparison
                .as_ref()
                .filter(|c| c.id == comparison.id)?;
            Some((
                vec![current.old.path.clone(), current.new.path.clone()],
                "Comparison".to_string(),
            ))
        }
        Opened::Listing { .. } => {
            let listing = session.listing.as_ref()?;
            let what = if listing.archive { "Archive" } else { "Folder" };
            Some((vec![listing.folder.clone()], what.to_string()))
        }
        Opened::Cancelled => None,
    }
}
