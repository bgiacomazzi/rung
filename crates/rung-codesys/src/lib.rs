//! Reader for CODESYS V3 project files: `.project`, `.library` and
//! `.projectarchive`, and the same files written by the editions other
//! vendors build on CODESYS.
//!
//! The format has no public description. Rung reads the file format. It
//! doesn't use, modify or include any vendor software.
//!
//! Read: the zip container, the project tree, POUs with their methods,
//! actions, transitions and properties, data types, interfaces, variable
//! lists, tasks, devices and library references; declarations and
//! structured text as text.
//!
//! Not read, and reported as such: a project saved in the "integrity
//! check" container or encrypted (most projects saved by recent versions),
//! projects of CODESYS 3.0 to 3.2, compiled libraries, and every object
//! kind listed as not read in the diagnostics.

mod body;
mod build;
pub mod container;
mod dump;
mod kinds;
pub mod member;
mod network;
mod profile;
pub mod tables;
mod tree;
mod value;
mod wire;

pub use wire::{Allowance, Bad};

use container::{Outer, Store};
use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::Project;

/// The reader's name in messages.
pub const NAME: &str = "CODESYS project";

/// The reader's identifier in `SourceInfo::reader`.
pub const ID: &str = "codesys-project";

/// File extensions of the files this reader takes.
pub const EXTENSIONS: &[&str] = &["project", "library", "projectarchive"];

/// Every reader this crate provides, for the registry in `rung-formats`.
pub fn readers() -> Vec<Box<dyn Reader>> {
    vec![Box::new(CodesysReader)]
}

/// Reader for CODESYS V3 project files.
#[derive(Debug, Clone, Copy, Default)]
pub struct CodesysReader;

impl Reader for CodesysReader {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn extensions(&self) -> &'static [&'static str] {
        EXTENSIONS
    }

    fn sniff(&self, source: &Source<'_>) -> Sniff {
        let Some(bytes) = source.bytes() else {
            return Sniff::No;
        };
        let named = EXTENSIONS.contains(&source.extension().as_str());
        match container::outer(bytes) {
            Outer::Sealed => Sniff::Yes,
            Outer::Zip if named => Sniff::Maybe,
            _ => Sniff::No,
        }
    }

    fn read(&self, source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError> {
        let Some(bytes) = source.bytes() else {
            return Err(ReadError::Unrecognised {
                name: source.name().to_string(),
            });
        };
        read_bytes(source.name(), bytes, options)
    }
}

/// Reads a project file, library or project archive held in memory.
pub fn read_bytes(name: &str, bytes: &[u8], options: &ReadOptions) -> Result<Project, ReadError> {
    with_project(name, bytes, options, |store, name, archived| {
        let mut project = build::project(store, name)?;
        if archived {
            project
                .source
                .properties
                .insert("archive".to_string(), "project archive".to_string());
        }
        Ok(project)
    })
}

/// When the newest object in the file was last changed, as seconds since
/// 1970 (UTC is assumed; the file does not say). The project model leaves
/// timestamps out, so this is asked for separately.
///
/// `None` when the newest count is no time (not set, or outside the years 1
/// to 9999), as for the date the project shows.
pub fn latest_change(
    name: &str,
    bytes: &[u8],
    options: &ReadOptions,
) -> Result<Option<i64>, ReadError> {
    let newest = with_project(name, bytes, options, |store, _, _| {
        build::latest_change(store)
    })?;
    Ok(newest.map(|time| time.clock))
}

/// Extensions of libraries that are shipped compiled and protected by
/// their vendor. They are reported and never read.
const PROTECTED_EXTENSIONS: &[&str] = &["compiled-library", "compiled-library-v3"];

fn is_protected_library(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    PROTECTED_EXTENSIONS.iter().any(|extension| {
        lower
            .rsplit_once('.')
            .is_some_and(|(_, found)| found == *extension)
    })
}

fn has_own_extension(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// True when the file is this reader's to answer for, whatever it is
/// called: the integrity-check container, a zip with the members of a
/// project, a project archive, or a compiled library. Only the first bytes
/// and the zip directory are looked at.
pub fn claims(name: &str, bytes: &[u8], options: &ReadOptions) -> bool {
    if is_protected_library(name) {
        return true;
    }
    match container::outer(bytes) {
        Outer::Sealed => true,
        Outer::Other => false,
        Outer::Zip => match Store::open(bytes, &container::limits(options)) {
            Ok(store) => {
                store.is_project()
                    || (name.to_ascii_lowercase().ends_with(".projectarchive")
                        && store.archived_project().is_some())
            }
            // A zip the caps refuse cannot be looked into. Under one of
            // this reader's names it is this reader that says why.
            Err(_) => has_own_extension(name),
        },
    }
}

/// Whether a file this reader answers for can be read, without reading its
/// objects: what a list of files says of it. `None` when the file is not
/// this reader's ([`claims`]). The container is opened, and a project
/// archive is looked into as far as its project file, under the same caps
/// as a read.
pub fn check(name: &str, bytes: &[u8], options: &ReadOptions) -> Option<Result<(), ReadError>> {
    claims(name, bytes, options).then(|| with_project(name, bytes, options, |_, _, _| Ok(())))
}

/// The project file a project archive holds, when `bytes` is one: the
/// name to give after the archive's to open it (`Line.projectarchive/Line.project`).
pub fn archived_project_name(bytes: &[u8], options: &ReadOptions) -> Option<String> {
    if container::outer(bytes) != Outer::Zip {
        return None;
    }
    let store = Store::open(bytes, &container::limits(options)).ok()?;
    if store.is_project() {
        return None;
    }
    store.archived_project()
}

/// Opens the project in `bytes`, or the one inside a project archive, and
/// hands its members to `then` with its file name and whether it was archived.
fn with_project<T>(
    name: &str,
    bytes: &[u8],
    options: &ReadOptions,
    then: impl FnOnce(&mut Store<'_>, &str, bool) -> Result<T, ReadError>,
) -> Result<T, ReadError> {
    if is_protected_library(name) {
        return Err(ReadError::unsupported(
            NAME,
            format!(
                "{} is a compiled library, which its vendor ships protected. Rung reports it and does not read it.",
                profile::plain(name, 80)
            ),
        ));
    }
    match container::outer(bytes) {
        Outer::Sealed => Err(container::sealed_error(name, false)),
        Outer::Other => Err(ReadError::Unrecognised {
            name: name.to_string(),
        }),
        Outer::Zip => {
            let limits = container::limits(options);
            let mut store = Store::open(bytes, &limits)?;
            if store.is_project() {
                return then(&mut store, name, false);
            }
            let Some(inner_name) = store.archived_project() else {
                return Err(ReadError::unsupported(
                    NAME,
                    "the archive holds no CODESYS project",
                ));
            };
            let inner = store
                .read(&inner_name)
                .map_err(container::zip_error)?
                .unwrap_or_default();
            match container::outer(&inner) {
                Outer::Sealed => Err(container::sealed_error(name, true)),
                Outer::Other => Err(ReadError::malformed(
                    NAME,
                    "the project inside the archive is not a project file",
                )),
                Outer::Zip => {
                    // The project inside shares the archive's caps.
                    let mut inner_limits = limits.clone();
                    inner_limits.max_total_bytes = store.remaining_bytes();
                    inner_limits.max_entries = limits.max_entries.saturating_sub(store.len());
                    let mut inner_store = Store::open(&inner, &inner_limits)?;
                    if !inner_store.is_project() {
                        return Err(ReadError::malformed(
                            NAME,
                            "the project inside the archive holds no objects",
                        ));
                    }
                    then(&mut inner_store, &inner_name, true)
                }
            }
        }
    }
}
