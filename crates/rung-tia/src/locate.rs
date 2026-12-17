//! Finding the data file of a project in what the user opened: a project
//! folder, the files of an archive, or the data file itself. A project is
//! known by its content: a `System/PEData.plf` that starts like a data file.
//! The extension of the project file (`.ap17`) is never trusted for the
//! version; the header of the data file says it.

use crate::{container, NAME};
use rung_model::reader::{ReadError, ReadOptions, Sniff, Source};
use rung_model::{Diagnostic, Location};
use rung_safe::fs::{Folder, WalkLimits};
use std::io::Read;

const DATA_FILE: &str = "system/pedata.plf";

/// What was found.
pub(crate) struct Located {
    /// The bytes of `System/PEData.plf`.
    pub data: Vec<u8>,
    /// The project file beside `System` (`Name.ap17`), when there is one.
    pub project_file: Option<String>,
    /// Things the user should know: other projects in the same folder,
    /// further data files that are not read.
    pub notes: Vec<Diagnostic>,
}

fn is_data_file(relative: &str) -> bool {
    let lower = relative.to_ascii_lowercase();
    lower == DATA_FILE || lower.ends_with(&format!("/{DATA_FILE}"))
}

/// The project folder of a data file path: what is above `System`.
fn root_of(relative: &str) -> &str {
    let cut = relative.len().saturating_sub(DATA_FILE.len());
    relative.get(..cut).unwrap_or("").trim_end_matches('/')
}

fn is_project_file(base: &str) -> bool {
    let Some((stem, extension)) = base.rsplit_once('.') else {
        return false;
    };
    let extension = extension.to_ascii_lowercase();
    let digits = extension.strip_prefix("ap").unwrap_or("x");
    !stem.is_empty()
        && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit() || b == b'_')
}

fn folder_of<'a>(source: &Source<'a>) -> Option<Folder<'a>> {
    match source {
        Source::Folder { path } => Some(Folder::Disk(path)),
        Source::Files { name, files } => Some(Folder::Memory { name, files }),
        Source::File { .. } => None,
    }
}

/// The first bytes of the data file of a project folder on disk; empty
/// when there is none. Only a plain file is opened: a link or a pipe of
/// that name is not followed or waited on.
fn disk_head(folder: &std::path::Path) -> Vec<u8> {
    let mut head = Vec::new();
    for system in ["System", "system"] {
        let path = folder.join(system).join("PEData.plf");
        if !std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            continue;
        }
        if let Ok(file) = std::fs::File::open(&path) {
            let _ = file.take(8).read_to_end(&mut head);
            break;
        }
    }
    head
}

pub(crate) fn sniff(source: &Source<'_>) -> Sniff {
    let yes = |found: bool| if found { Sniff::Yes } else { Sniff::No };
    match source {
        Source::File { bytes, .. } => yes(container::looks_like(bytes)),
        Source::Folder { path } => yes(container::looks_like(&disk_head(path))),
        Source::Files { files, .. } => yes(files
            .iter()
            .any(|(name, bytes)| is_data_file(name) && container::looks_like(bytes))),
    }
}

fn refused(error: rung_safe::SafeError) -> ReadError {
    ReadError::refused(NAME, error.to_string())
}

pub(crate) fn locate(source: &Source<'_>, options: &ReadOptions) -> Result<Located, ReadError> {
    let Some(folder) = folder_of(source) else {
        let bytes = source.bytes().unwrap_or(&[]);
        if bytes.len() as u64 > options.max_file_bytes {
            return Err(ReadError::TooLarge {
                message: format!(
                    "{} is larger than {} bytes",
                    source.name(),
                    options.max_file_bytes
                ),
            });
        }
        return Ok(Located {
            data: bytes.to_vec(),
            project_file: None,
            notes: Vec::new(),
        });
    };
    let limits = WalkLimits {
        max_files: options.max_files,
        max_depth: options.max_folder_depth,
    };
    let entries = folder.walk(&limits).map_err(refused)?;
    let mut candidates: Vec<&str> = entries
        .iter()
        .map(|e| e.relative.as_str())
        .filter(|name| is_data_file(name))
        .collect();
    candidates.sort_by_key(|name| (name.matches('/').count(), *name));
    let Some(chosen) = candidates.first().copied() else {
        return Err(ReadError::unsupported(
            NAME,
            "the folder has no System/PEData.plf. That file holds the project; without it there is nothing to read.",
        ));
    };
    let root = root_of(chosen);
    let data = folder
        .read_relative(chosen, options.max_file_bytes)
        .map_err(|error| match error {
            rung_safe::SafeError::TooLarge { limit, .. } => ReadError::TooLarge {
                message: format!("{chosen} is larger than {limit} bytes"),
            },
            other => refused(other),
        })?;

    fn under<'n>(root: &str, name: &'n str) -> Option<&'n str> {
        match root {
            "" => Some(name),
            root => name
                .strip_prefix(root)
                .and_then(|rest| rest.strip_prefix('/')),
        }
    }
    let project_file = entries
        .iter()
        .filter_map(|entry| under(root, &entry.relative))
        .find(|rest| !rest.contains('/') && is_project_file(rest))
        .map(str::to_string);

    let mut notes = Vec::new();
    if candidates.len() > 1 {
        notes.push(Diagnostic::warning(
            "several-projects",
            Location::project(),
            format!(
                "The folder holds {} TIA Portal projects. The outermost one was read; open another by its own folder.",
                candidates.len()
            ),
        ));
    }
    let more_data = entries
        .iter()
        .filter_map(|entry| under(root, &entry.relative))
        .filter(|rest| {
            let lower = rest.to_ascii_lowercase();
            lower.starts_with("system/pedata-") && lower.ends_with(".plf")
        })
        .count();
    if more_data > 0 {
        notes.push(Diagnostic::warning(
            "more-data-files",
            Location::project(),
            format!(
                "The project spreads its data over {} more file(s) beside PEData.plf. They are not read, so parts of the project may be missing here.",
                more_data
            ),
        ));
    }
    Ok(Located {
        data,
        project_file,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert!(is_data_file("System/PEData.plf"));
        assert!(is_data_file("Line4/system/pedata.PLF"));
        assert!(!is_data_file("System/PEData.idx"));
        assert!(!is_data_file("MySystem/PEData.plf"));
        assert_eq!(root_of("System/PEData.plf"), "");
        assert_eq!(root_of("a/b/System/PEData.plf"), "a/b");
        assert!(is_project_file("Line4.ap17"));
        assert!(is_project_file("Line4.ap15_1"));
        assert!(!is_project_file("Line4.apk"));
        assert!(!is_project_file("Line4.zap17"));
        assert!(!is_project_file(".ap17"));
    }
}
