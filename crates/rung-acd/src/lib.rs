//! Read-only reader for Rockwell Logix Designer project files (`.ACD`).
//!
//! An ACD is a container of gzip members holding a set of small databases.
//! This crate reads them in memory, never writes anything, never decrypts
//! source-protected content, and returns the neutral model with a diagnostic
//! for everything it could not stand behind.
//!
//! The format has no public description.
//!
//! Module map: `container` (members) → `dat` (record framing) → `comps`
//! (object tree), `regions` (logic text and its order), `nameless`
//! (structured text), `comments`, `info` (the two XML members) → `build`
//! (the model).

mod audit;
mod build;
mod bytes;
mod comments;
mod comps;
mod container;
mod dat;
mod error;
mod info;
mod nameless;
mod regions;
mod resolve;
#[cfg(test)]
mod shared_entry_tests;
#[cfg(test)]
mod synthetic_tests;
mod xrefs;

pub use audit::{Audit, NameCheck};
pub use build::RoutineListing;

use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::Project;

/// Every reader this crate provides, for the registry in `rung-formats`.
pub fn readers() -> Vec<Box<dyn Reader>> {
    vec![Box::new(AcdReader)]
}

/// Read-only reader for Rockwell Logix Designer project files (`.ACD`).
#[derive(Debug, Clone, Copy, Default)]
pub struct AcdReader;

impl Reader for AcdReader {
    fn id(&self) -> &'static str {
        build::READER_ID
    }

    fn name(&self) -> &'static str {
        error::FORMAT
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["acd"]
    }

    fn sniff(&self, source: &Source<'_>) -> Sniff {
        if source.bytes().is_none() {
            return Sniff::No;
        }
        if source.head(container::SIGNATURE.len()) == container::SIGNATURE {
            Sniff::Yes
        } else if source.extension() == "acd" {
            Sniff::Maybe
        } else {
            Sniff::No
        }
    }

    fn read(&self, source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError> {
        let Some(bytes) = source.bytes() else {
            return Err(ReadError::malformed(
                error::FORMAT,
                "an ACD is a single file, not a folder",
            ));
        };
        Ok(build::read(bytes, options)?.project)
    }
}

/// The logic text of every routine as the file stores it, with tag
/// references resolved: ladder rungs in the neutral text an L5X export
/// carries, structured text line by line. Sorted by owner and routine name,
/// programs before Add-On Instructions.
///
/// This is for comparing an ACD with an export of the same project, and for
/// tools that want the text rather than the tree.
pub fn routine_listings(
    bytes: &[u8],
    options: &ReadOptions,
) -> Result<Vec<RoutineListing>, ReadError> {
    Ok(build::read(bytes, options)?.listing)
}

/// One read with everything it produced: the project, the stored logic text
/// and the file's own second records held against it.
#[derive(Debug)]
pub struct Audited {
    pub project: Project,
    pub listing: Vec<RoutineListing>,
    pub audit: Audit,
}

/// Reads a file once and returns the project, the listing of
/// [`routine_listings`] and the [`Audit`].
pub fn read_audited(bytes: &[u8], options: &ReadOptions) -> Result<Audited, ReadError> {
    let output = build::read(bytes, options)?;
    Ok(Audited {
        project: output.project,
        listing: output.listing,
        audit: output.audit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffing_goes_by_content_then_extension() {
        let reader = AcdReader;
        let mut real = container::SIGNATURE.to_vec();
        real.extend_from_slice(b".\r\n");
        assert_eq!(
            reader.sniff(&Source::File {
                name: "anything.bin",
                bytes: &real
            }),
            Sniff::Yes
        );
        assert_eq!(
            reader.sniff(&Source::File {
                name: "x.ACD",
                bytes: b"noise"
            }),
            Sniff::Maybe
        );
        assert_eq!(
            reader.sniff(&Source::File {
                name: "x.L5X",
                bytes: b"<xml/>"
            }),
            Sniff::No
        );
        assert_eq!(
            reader.sniff(&Source::Folder {
                path: std::path::Path::new(".")
            }),
            Sniff::No
        );
        assert_eq!(readers().len(), 1);
        assert!(reader.implemented());
        assert_eq!(reader.id(), "rockwell-acd");
    }

    #[test]
    fn noise_is_an_error_not_a_panic() {
        let reader = AcdReader;
        let options = ReadOptions::default();
        for bytes in [&b""[..], b"noise", container::SIGNATURE] {
            let result = reader.read(
                &Source::File {
                    name: "x.acd",
                    bytes,
                },
                &options,
            );
            assert!(
                matches!(result, Err(ReadError::Malformed { .. })),
                "{result:?}"
            );
        }
        let folder = Source::Folder {
            path: std::path::Path::new("."),
        };
        assert!(reader.read(&folder, &options).is_err());
    }
}
