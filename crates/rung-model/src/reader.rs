//! The reader contract: how a file format plugs into Rung.
//!
//! The trait lives here, next to the model, so that each format crate depends
//! only on `rung-model` and `rung-safe`. `rung-formats` re-exports everything
//! in this module and adds the registry and `open`.

use crate::Project;
use std::fmt;
use std::path::Path;

/// What a reader is asked to look at.
#[derive(Debug, Clone, Copy)]
pub enum Source<'a> {
    /// One file, already in memory. Readers never open the path themselves.
    File {
        /// File name without its directory, as the user gave it.
        name: &'a str,
        /// The whole file.
        bytes: &'a [u8],
    },
    /// A folder (a TwinCAT project, a Siemens VCI workspace). The reader
    /// walks it with the bounded helpers in `rung_safe::fs`.
    Folder {
        /// The folder.
        path: &'a Path,
    },
    /// A folder held in memory: the files of an archive, already expanded
    /// within the caps of `rung_safe::zip`. Read like a folder; nothing is
    /// on disk.
    Files {
        /// What to call it (the archive's name without its extension).
        name: &'a str,
        /// Name (with `/` separators) and content of every file, sorted by name.
        files: &'a [(String, Vec<u8>)],
    },
}

impl<'a> Source<'a> {
    /// The file or folder name without its directory.
    pub fn name(&self) -> &'a str {
        match self {
            Source::File { name, .. } => name,
            Source::Folder { path } => path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
            Source::Files { name, .. } => name,
        }
    }

    /// The extension in lower case without the dot; empty for a folder or a
    /// name with no extension.
    pub fn extension(&self) -> String {
        match self {
            Source::File { name, .. } => match name.rsplit_once('.') {
                Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
                _ => String::new(),
            },
            Source::Folder { .. } | Source::Files { .. } => String::new(),
        }
    }

    /// The file's bytes; `None` for a folder.
    pub fn bytes(&self) -> Option<&'a [u8]> {
        match self {
            Source::File { bytes, .. } => Some(bytes),
            Source::Folder { .. } | Source::Files { .. } => None,
        }
    }

    /// Up to the first `max` bytes of a file, for sniffing; empty for a folder.
    pub fn head(&self, max: usize) -> &'a [u8] {
        match self {
            Source::File { bytes, .. } => &bytes[..bytes.len().min(max)],
            Source::Folder { .. } | Source::Files { .. } => &[],
        }
    }

    /// The folder path; `None` for a file and for files held in memory.
    pub fn folder(&self) -> Option<&'a Path> {
        match self {
            Source::File { .. } | Source::Files { .. } => None,
            Source::Folder { path } => Some(path),
        }
    }
}

/// A reader's answer to "is this yours?".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sniff {
    /// Not this format.
    No,
    /// Could be: the extension fits but the content was not conclusive.
    Maybe,
    /// The content says it is this format.
    Yes,
}

/// Limits a reader works within. The defaults are generous for real projects
/// and small enough to stop a hostile file early.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOptions {
    /// Largest single file, in bytes.
    pub max_file_bytes: u64,
    /// Most files read from one folder.
    pub max_files: usize,
    /// Deepest folder nesting walked.
    pub max_folder_depth: usize,
    /// Largest total size of everything expanded from compressed members, in bytes.
    pub max_expanded_bytes: u64,
}

impl Default for ReadOptions {
    fn default() -> Self {
        Self {
            max_file_bytes: 512 * 1024 * 1024,
            max_files: 20_000,
            max_folder_depth: 32,
            max_expanded_bytes: 1024 * 1024 * 1024,
        }
    }
}

/// Why a file could not be read at all.
///
/// A reader returns an error only when it can produce no project. Anything
/// less (one routine unreadable, a language not drawn) is a
/// [`Diagnostic`](crate::Diagnostic) on a project that is still returned.
/// Readers never panic on any input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// No reader recognised the input.
    Unrecognised {
        /// What was looked at.
        name: String,
    },
    /// The reader for this format is not written yet.
    NotImplemented {
        /// Reader name.
        format: String,
    },
    /// The file or folder could not be read from disk.
    Io {
        /// Path or name.
        path: String,
        /// The operating system's message.
        message: String,
    },
    /// The input is larger than a limit allows.
    TooLarge {
        /// What was too large, and the limit, in words.
        message: String,
    },
    /// The input was refused by a safety check (a DOCTYPE, too deep, a
    /// decompression bomb).
    Refused {
        /// Reader name.
        format: String,
        /// What was refused and why.
        message: String,
    },
    /// The input is not a well-formed file of this format.
    Malformed {
        /// Reader name.
        format: String,
        /// What is wrong, in words.
        message: String,
    },
    /// The file is this format but a kind or version the reader does not handle.
    Unsupported {
        /// Reader name.
        format: String,
        /// What is not handled.
        message: String,
    },
}

impl ReadError {
    /// A [`ReadError::Malformed`].
    pub fn malformed(format: &str, message: impl Into<String>) -> Self {
        ReadError::Malformed {
            format: format.to_string(),
            message: message.into(),
        }
    }

    /// A [`ReadError::Refused`]. Use it for errors from `rung-safe`:
    /// `.map_err(|e| ReadError::refused(NAME, e.to_string()))`.
    pub fn refused(format: &str, message: impl Into<String>) -> Self {
        ReadError::Refused {
            format: format.to_string(),
            message: message.into(),
        }
    }

    /// A [`ReadError::Unsupported`].
    pub fn unsupported(format: &str, message: impl Into<String>) -> Self {
        ReadError::Unsupported {
            format: format.to_string(),
            message: message.into(),
        }
    }

    /// A [`ReadError::Io`].
    pub fn io(path: &Path, error: &std::io::Error) -> Self {
        ReadError::Io {
            path: path.display().to_string(),
            message: error.to_string(),
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Unrecognised { name } => {
                write!(f, "{name} is not a file format Rung can read")
            }
            ReadError::NotImplemented { format } => {
                write!(f, "the {format} reader is not implemented yet")
            }
            ReadError::Io { path, message } => write!(f, "cannot read {path}: {message}"),
            ReadError::TooLarge { message } => write!(f, "too large: {message}"),
            ReadError::Refused { format, message } => write!(f, "{format}: refused: {message}"),
            ReadError::Malformed { format, message } => {
                write!(f, "{format}: the file is damaged or not valid: {message}")
            }
            ReadError::Unsupported { format, message } => {
                write!(f, "{format}: not supported: {message}")
            }
        }
    }
}

impl std::error::Error for ReadError {}

/// One file format.
///
/// Implementations are stateless. They must return an error, never panic, on
/// any input, and must not write to disk or open the network.
pub trait Reader: Send + Sync {
    /// Short stable identifier in kebab-case (`rockwell-l5x`). Stored in
    /// [`SourceInfo::reader`](crate::SourceInfo::reader).
    fn id(&self) -> &'static str;

    /// Name for people (`Rockwell L5X`).
    fn name(&self) -> &'static str;

    /// File extensions this reader usually handles, lower case, no dot. Used
    /// for help text only; [`sniff`](Self::sniff) decides.
    fn extensions(&self) -> &'static [&'static str];

    /// False while the reader is a stub. `rung doctor` lists it as not built.
    fn implemented(&self) -> bool {
        true
    }

    /// Whether this input is this reader's format. Must be cheap: look at the
    /// name and the first few kilobytes (or, for a folder, at which files
    /// exist), not at the whole content.
    fn sniff(&self, source: &Source<'_>) -> Sniff;

    /// Reads the input into the neutral model, with diagnostics for
    /// everything read best-effort or not at all.
    fn read(&self, source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_helpers() {
        let file = Source::File {
            name: "Line4.L5X",
            bytes: b"<?xml",
        };
        assert_eq!(file.name(), "Line4.L5X");
        assert_eq!(file.extension(), "l5x");
        assert_eq!(file.head(2), b"<?");
        assert_eq!(file.head(99), b"<?xml");
        assert!(file.folder().is_none());
        let hidden = Source::File {
            name: ".gitignore",
            bytes: b"",
        };
        assert_eq!(hidden.extension(), "");
        let folder = Source::Folder {
            path: Path::new("/tmp/plant/PLC1"),
        };
        assert_eq!(folder.name(), "PLC1");
        assert!(folder.bytes().is_none());
        assert_eq!(folder.head(10), b"");
    }

    #[test]
    fn errors_read_as_sentences() {
        let e = ReadError::NotImplemented {
            format: "Rockwell ACD".into(),
        };
        assert_eq!(
            e.to_string(),
            "the Rockwell ACD reader is not implemented yet"
        );
        assert!(Sniff::Yes > Sniff::Maybe && Sniff::Maybe > Sniff::No);
    }
}
