//! What kind of file this is, and its members.
//!
//! A CODESYS V3 project is stored in one of two containers.
//!
//! * A zip archive whose members are `<guid>.meta` and `<guid>.object`
//!   pairs and `.auxiliary` members. This is the one read here, through
//!   `rung_safe::zip`.
//! * A file that starts with a fixed 16-byte signature followed by data in
//!   which no structure is visible: what the vendor's documentation calls
//!   the "integrity check" format. It is recognised and reported, not read.
//!
//! A `.projectarchive` is a zip that holds one project file (in either
//! container) beside the libraries and device descriptions it needs.

use rung_model::reader::{ReadError, ReadOptions};
use rung_safe::zip::{Archive, ZipError, ZipLimits};
use std::collections::HashMap;

use crate::NAME;

/// The first 16 bytes of a project saved in the integrity-check container.
pub const SEALED_SIGNATURE: [u8; 16] = [
    0x23, 0x89, 0xed, 0x33, 0x14, 0xbd, 0x93, 0x4b, 0x8d, 0xa9, 0x5d, 0x91, 0x08, 0xc5, 0x32, 0x35,
];

pub const STRING_TABLE: &str = "__shared_data_storage_string_table__.auxiliary";
pub const SCHEMA_TABLE: &str = "__shared_data_storage_schema_table__.auxiliary";
pub const PROFILE: &str = "profile.auxiliary";

/// A project of real size has tens of thousands of members (two per object).
const MAX_MEMBERS: usize = 400_000;

/// What the first bytes say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outer {
    /// The integrity-check container.
    Sealed,
    Zip,
    Other,
}

pub fn outer(bytes: &[u8]) -> Outer {
    if bytes.starts_with(&SEALED_SIGNATURE) {
        Outer::Sealed
    } else if rung_safe::zip::is_zip(bytes) {
        Outer::Zip
    } else {
        Outer::Other
    }
}

/// The error for a project in the integrity-check container.
pub fn sealed_error(name: &str, inside_archive: bool) -> ReadError {
    let shown = crate::profile::plain(name, 80);
    let what = if inside_archive {
        format!("the project inside {shown} is")
    } else {
        format!("{shown} is")
    };
    ReadError::unsupported(
        NAME,
        format!(
            "{what} saved in the CODESYS \"integrity check\" container (or encrypted): after a fixed signature the file shows no structure, and Rung does not read it. \
             In CODESYS, export the project as PLCopen XML and open the export."
        ),
    )
}

/// The members of a zip, by name.
pub struct Store<'a> {
    archive: Archive<'a>,
    index: HashMap<String, usize>,
}

pub fn limits(options: &ReadOptions) -> ZipLimits {
    ZipLimits {
        max_entries: MAX_MEMBERS,
        max_entry_bytes: options.max_file_bytes,
        max_total_bytes: options.max_expanded_bytes,
        ..ZipLimits::default()
    }
}

pub fn zip_error(error: ZipError) -> ReadError {
    match error {
        ZipError::NotZip | ZipError::Damaged { .. } | ZipError::Mismatch { .. } => {
            ReadError::malformed(NAME, error.to_string())
        }
        ZipError::Encrypted { .. } => ReadError::unsupported(
            NAME,
            format!("{error}. The project is protected; Rung reports it and does not read it."),
        ),
        other => ReadError::refused(NAME, other.to_string()),
    }
}

impl<'a> Store<'a> {
    pub fn open(bytes: &'a [u8], limits: &ZipLimits) -> Result<Self, ReadError> {
        let archive = Archive::open(bytes, limits).map_err(zip_error)?;
        let mut index = HashMap::with_capacity(archive.len());
        for at in 0..archive.len() {
            if let Some(name) = archive.name(at) {
                index.insert(name.to_string(), at);
            }
        }
        Ok(Self { archive, index })
    }

    pub fn has(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.index.keys().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn remaining_bytes(&self) -> u64 {
        self.archive.remaining_bytes()
    }

    /// The content of a member; `None` when there is no such member.
    pub fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, ZipError> {
        match self.index.get(name) {
            Some(at) => self.archive.read(*at).map(Some),
            None => Ok(None),
        }
    }

    /// True when the members are those of a project: the shared string
    /// table, or object members at the top level.
    pub fn is_project(&self) -> bool {
        self.has(STRING_TABLE)
            || self.has(PROFILE)
                && self
                    .names()
                    .any(|name| !name.contains('/') && name.ends_with(".meta"))
    }

    /// The project file a project archive holds: the one top-level member
    /// named `*.project` or `*.library`.
    pub fn archived_project(&self) -> Option<String> {
        let mut found = self.names().filter(|name| {
            let lower = name.to_ascii_lowercase();
            !name.contains('/') && (lower.ends_with(".project") || lower.ends_with(".library"))
        });
        let first = found.next()?.to_string();
        found.next().is_none().then_some(first)
    }
}
