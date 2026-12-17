//! A small zip writer for tests. It writes honest archives and, field by
//! field, dishonest ones: every value an archive states about an entry can
//! be overridden to say something else.
//!
//! Other crates' tests include this file with `#[path]`.
#![allow(dead_code)]

use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::io::Write;
use std::path::Path;

/// One entry and everything the archive will claim about it.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub name: Vec<u8>,
    pub data: Vec<u8>,
    /// 0 stored, 8 deflate.
    pub method: u16,
    pub flags: u16,
    /// Flags in the entry's own header, when they should differ.
    pub local_flags: Option<u16>,
    pub external: u32,
    pub made_by: u16,
    pub disk: u16,
    /// The expanded size the directory states, when it should lie.
    pub central_size: Option<u64>,
    /// The expanded size the entry's own header states, when it should lie.
    pub local_size: Option<u64>,
    pub central_crc: Option<u32>,
    pub local_name: Option<Vec<u8>>,
    pub local_method: Option<u16>,
    /// The compressed bytes, when they should not be `data` compressed.
    pub packed: Option<Vec<u8>>,
    /// Sizes in 64-bit extra fields.
    pub zip64: bool,
    /// Leave the 64-bit extra field out although the sizes point at it.
    pub zip64_without_extra: bool,
    /// Sizes and checksum after the data, zeros in the entry's own header.
    pub descriptor: bool,
    /// Do not write the entry's own header; the directory points here instead.
    pub at: Option<u32>,
}

/// A deflated entry.
pub(crate) fn entry(name: &str, data: &[u8]) -> Entry {
    Entry {
        name: name.as_bytes().to_vec(),
        data: data.to_vec(),
        method: 8,
        flags: 0,
        local_flags: None,
        external: 0,
        made_by: 20,
        disk: 0,
        central_size: None,
        local_size: None,
        central_crc: None,
        local_name: None,
        local_method: None,
        packed: None,
        zip64: false,
        zip64_without_extra: false,
        descriptor: false,
        at: None,
    }
}

/// A stored entry.
pub(crate) fn stored(name: &str, data: &[u8]) -> Entry {
    Entry {
        method: 0,
        ..entry(name, data)
    }
}

/// An entry with Unix file type bits (`0o120000` is a symbolic link).
pub(crate) fn unix(name: &str, data: &[u8], mode: u32) -> Entry {
    Entry {
        external: mode << 16,
        made_by: 3 << 8 | 20,
        ..stored(name, data)
    }
}

/// What the end of the archive will claim.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tail {
    pub disk: u16,
    pub directory_disk: u16,
    pub entries_here: Option<u16>,
    pub entries: Option<u16>,
    pub directory_offset: Option<u32>,
    pub comment: Vec<u8>,
    /// Write a zip64 end record and locator stating this many entries.
    pub zip64_entries: Option<u64>,
    /// How many disks the zip64 locator states.
    pub zip64_disks: u32,
    /// Bytes after the end record.
    pub trailing: Vec<u8>,
}

pub(crate) fn deflate(data: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

pub(crate) fn crc(data: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    crc.sum()
}

fn packed(entry: &Entry) -> Vec<u8> {
    match (&entry.packed, entry.method) {
        (Some(packed), _) => packed.clone(),
        (None, 8) => deflate(&entry.data),
        (None, _) => entry.data.clone(),
    }
}

fn narrow(value: u64, zip64: bool) -> u32 {
    if zip64 {
        u32::MAX
    } else {
        value as u32
    }
}

fn extra64(values: &[u64]) -> Vec<u8> {
    let mut out = vec![1, 0];
    out.extend(((values.len() * 8) as u16).to_le_bytes());
    for value in values {
        out.extend(value.to_le_bytes());
    }
    out
}

/// The entry's own header and data, as they stand in the archive.
pub(crate) fn local_record(entry: &Entry) -> Vec<u8> {
    let packed = packed(entry);
    let name = entry.local_name.as_ref().unwrap_or(&entry.name);
    let size = entry.local_size.unwrap_or(entry.data.len() as u64);
    let flags = entry.local_flags.unwrap_or(entry.flags) | if entry.descriptor { 8 } else { 0 };
    let (crc_field, size_field, packed_field) = if entry.descriptor {
        (0, 0, 0)
    } else {
        (
            crc(&entry.data),
            narrow(size, entry.zip64),
            narrow(packed.len() as u64, entry.zip64),
        )
    };
    let extra = if entry.zip64 && !entry.zip64_without_extra {
        extra64(&[size, packed.len() as u64])
    } else {
        Vec::new()
    };
    let mut out = b"PK\x03\x04".to_vec();
    out.extend(20u16.to_le_bytes());
    out.extend(flags.to_le_bytes());
    out.extend(entry.local_method.unwrap_or(entry.method).to_le_bytes());
    out.extend([0u8; 4]);
    out.extend(crc_field.to_le_bytes());
    out.extend(packed_field.to_le_bytes());
    out.extend(size_field.to_le_bytes());
    out.extend((name.len() as u16).to_le_bytes());
    out.extend((extra.len() as u16).to_le_bytes());
    out.extend(name);
    out.extend(extra);
    out.extend(&packed);
    if entry.descriptor {
        out.extend(b"PK\x07\x08");
        out.extend(crc(&entry.data).to_le_bytes());
        out.extend((packed.len() as u32).to_le_bytes());
        out.extend((entry.data.len() as u32).to_le_bytes());
    }
    out
}

fn central_record(entry: &Entry, offset: u32) -> Vec<u8> {
    let packed = packed(entry);
    let size = entry.central_size.unwrap_or(entry.data.len() as u64);
    let flags = entry.flags | if entry.descriptor { 8 } else { 0 };
    let extra = if entry.zip64 && !entry.zip64_without_extra {
        extra64(&[size, packed.len() as u64])
    } else {
        Vec::new()
    };
    let mut out = b"PK\x01\x02".to_vec();
    out.extend(entry.made_by.to_le_bytes());
    out.extend(20u16.to_le_bytes());
    out.extend(flags.to_le_bytes());
    out.extend(entry.method.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend(
        entry
            .central_crc
            .unwrap_or_else(|| crc(&entry.data))
            .to_le_bytes(),
    );
    out.extend(narrow(packed.len() as u64, entry.zip64).to_le_bytes());
    out.extend(narrow(size, entry.zip64).to_le_bytes());
    out.extend((entry.name.len() as u16).to_le_bytes());
    out.extend((extra.len() as u16).to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(entry.disk.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(entry.external.to_le_bytes());
    out.extend(offset.to_le_bytes());
    out.extend(&entry.name);
    out.extend(extra);
    out
}

/// The archive, with an end that states what `tail` says.
pub(crate) fn build_with(entries: &[Entry], tail: &Tail) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for entry in entries {
        let offset = match entry.at {
            Some(at) => at,
            None => {
                let offset = out.len() as u32;
                out.extend(local_record(entry));
                offset
            }
        };
        directory.extend(central_record(entry, offset));
    }
    let directory_offset = out.len() as u64;
    out.extend(&directory);
    let count = entries.len() as u16;
    if let Some(stated) = tail.zip64_entries {
        let record_offset = out.len() as u64;
        out.extend(b"PK\x06\x06");
        out.extend(44u64.to_le_bytes());
        out.extend(45u16.to_le_bytes());
        out.extend(45u16.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(stated.to_le_bytes());
        out.extend(stated.to_le_bytes());
        out.extend((directory.len() as u64).to_le_bytes());
        out.extend(directory_offset.to_le_bytes());
        out.extend(b"PK\x06\x07");
        out.extend(0u32.to_le_bytes());
        out.extend(record_offset.to_le_bytes());
        out.extend(tail.zip64_disks.to_le_bytes());
    }
    out.extend(b"PK\x05\x06");
    out.extend(tail.disk.to_le_bytes());
    out.extend(tail.directory_disk.to_le_bytes());
    out.extend(tail.entries_here.unwrap_or(count).to_le_bytes());
    out.extend(tail.entries.unwrap_or(count).to_le_bytes());
    out.extend((directory.len() as u32).to_le_bytes());
    out.extend(
        tail.directory_offset
            .unwrap_or(directory_offset as u32)
            .to_le_bytes(),
    );
    out.extend((tail.comment.len() as u16).to_le_bytes());
    out.extend(&tail.comment);
    out.extend(&tail.trailing);
    out
}

/// An honest archive of these entries.
pub(crate) fn build(entries: &[Entry]) -> Vec<u8> {
    build_with(
        entries,
        &Tail {
            zip64_disks: 1,
            ..Tail::default()
        },
    )
}

/// An archive of every file under `root`, named by its path below `root`
/// with `prefix` in front. Files with one of the `skip` extensions are left out.
pub(crate) fn zip_folder(root: &Path, prefix: &str, skip: &[&str]) -> Vec<u8> {
    let listing = rung_safe::fs::walk(root, &rung_safe::fs::WalkLimits::default()).unwrap();
    let entries: Vec<Entry> = listing
        .iter()
        .filter(|file| {
            !skip
                .iter()
                .any(|extension| file.relative.ends_with(extension))
        })
        .map(|file| {
            entry(
                &format!("{prefix}{}", file.relative),
                &std::fs::read(&file.path).unwrap(),
            )
        })
        .collect();
    assert!(
        !entries.is_empty(),
        "nothing to zip under {}",
        root.display()
    );
    build(&entries)
}
