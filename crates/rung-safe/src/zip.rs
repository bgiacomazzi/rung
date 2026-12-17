//! Reading zip archives from people Rung does not trust.
//!
//! The container is read by this module's own code; only the deflate stream
//! and the CRC-32 come from `flate2`. Nothing is written to disk and no path
//! is ever built: an archive is a list of names and byte buffers in memory.
//!
//! [`Archive::open`] checks the whole directory before one byte is expanded:
//! entry count, every name, every declared size, the compression ratio, and
//! that each entry's local header says the same as the central directory.
//! [`Archive::read`] then expands one entry, stopping at the size the
//! directory declared (which has already passed the caps), and refuses the
//! entry when the data is longer, shorter or has another CRC-32.
//!
//! Refused outright, with a [`ZipError`] that says which: encrypted entries,
//! archives split over several disks, symbolic links and device files,
//! compression methods other than stored and deflate, names that are
//! absolute, carry a drive letter, climb with `..`, or hold control
//! characters, two entries with the same name once case and separators are
//! evened out, and entries whose data overlaps.
//!
//! A zip inside a zip is not opened unless the caller asks with
//! [`Archive::read_nested`]. That hands back the inner archive's files as
//! bytes and opens nothing it finds in them, so one call goes exactly
//! [`MAX_NESTING`] level down and both archives share one set of caps.

use std::collections::HashSet;
use std::fmt;
use std::io::Read;

/// How many levels of archive inside an archive [`Archive::read_nested`]
/// opens. Callers must not open what it returns as archives again.
pub const MAX_NESTING: usize = 1;

/// The entries of an archive: name (with `/` separators) and content, sorted by name.
pub type Files = Vec<(String, Vec<u8>)>;

/// Caps for one archive, including anything nested in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipLimits {
    /// Most entries, folders included.
    pub max_entries: usize,
    /// Largest expanded size of one entry, in bytes.
    pub max_entry_bytes: u64,
    /// Largest expanded size of everything read, in bytes.
    pub max_total_bytes: u64,
    /// Largest expanded size of an entry as a multiple of its compressed size.
    pub max_ratio: u64,
    /// Entries that expand to no more than this are not held to the ratio:
    /// a short run of blanks compresses very well and harms nobody.
    pub ratio_floor_bytes: u64,
    /// Longest entry name, in bytes.
    pub max_name_bytes: usize,
    /// Deepest folder nesting in an entry name.
    pub max_name_depth: usize,
}

impl Default for ZipLimits {
    fn default() -> Self {
        Self {
            max_entries: 20_000,
            max_entry_bytes: 512 * 1024 * 1024,
            max_total_bytes: 1024 * 1024 * 1024,
            max_ratio: 200,
            ratio_floor_bytes: 1024 * 1024,
            max_name_bytes: 1024,
            max_name_depth: 32,
        }
    }
}

impl ZipLimits {
    /// True when an entry of `size` bytes packed into `compressed` bytes
    /// expands by more than [`max_ratio`](Self::max_ratio) allows.
    fn refuses_ratio(&self, size: u64, compressed: u64) -> bool {
        size > self.ratio_floor_bytes && size / self.max_ratio.max(1) > compressed
    }
}

/// What is wrong with an entry's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRefusal {
    /// The name is empty.
    Empty,
    /// The name is longer than the limit.
    TooLong,
    /// The name holds a NUL or another control character.
    ControlCharacter,
    /// The name starts at the root (`/x`, `\x`, `\\server\x`).
    Absolute,
    /// The name holds a colon: a drive letter or a named stream.
    DriveLetter,
    /// A part of the name is `..`.
    Parent,
    /// A part of the name is empty or `.`.
    EmptyPart,
    /// The name is nested deeper than the limit.
    TooDeep,
}

impl fmt::Display for NameRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NameRefusal::Empty => "it is empty",
            NameRefusal::TooLong => "it is longer than the limit",
            NameRefusal::ControlCharacter => "it holds a control character",
            NameRefusal::Absolute => "it is an absolute path",
            NameRefusal::DriveLetter => "it holds a colon (a drive letter or a named stream)",
            NameRefusal::Parent => "it climbs out with ..",
            NameRefusal::EmptyPart => "it has an empty or . part",
            NameRefusal::TooDeep => "it is nested deeper than the limit",
        })
    }
}

/// Why an archive was refused. Names in here are already made safe to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipError {
    /// The bytes do not start like a zip archive.
    NotZip,
    /// The archive is cut short or its records do not fit together.
    Damaged {
        /// What does not fit.
        what: &'static str,
    },
    /// The archive is one part of a set split over several disks.
    MultiDisk,
    /// More entries than the limit.
    TooManyEntries {
        /// The limit.
        limit: usize,
    },
    /// One entry expands to more than the limit.
    EntryTooLarge {
        /// The entry.
        name: String,
        /// The limit in bytes.
        limit: u64,
    },
    /// Everything together expands to more than the limit.
    TotalTooLarge {
        /// The limit in bytes.
        limit: u64,
    },
    /// An entry expands to more than the allowed multiple of its compressed size.
    Ratio {
        /// The entry.
        name: String,
        /// The allowed multiple.
        limit: u64,
    },
    /// An entry's name is not a plain relative path.
    Name {
        /// The name.
        name: String,
        /// What is wrong with it.
        why: NameRefusal,
    },
    /// Two entries have the same name, or one is a folder the other needs to be a file.
    Duplicate {
        /// The name.
        name: String,
    },
    /// An entry is a symbolic link, a device or another special file.
    Special {
        /// The entry.
        name: String,
    },
    /// An entry is encrypted. Rung does not try to open it.
    Encrypted {
        /// The entry.
        name: String,
    },
    /// An entry uses a compression method other than stored or deflate.
    Method {
        /// The entry.
        name: String,
        /// The method number.
        method: u16,
    },
    /// An entry's own header, or its data, disagrees with the central directory.
    Mismatch {
        /// The entry.
        name: String,
        /// What disagrees.
        what: &'static str,
    },
    /// Two entries claim the same bytes of the archive.
    Overlap {
        /// The second of the two.
        name: String,
    },
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZipError::NotZip => f.write_str("this is not a zip archive"),
            ZipError::Damaged { what } => write!(f, "the zip archive is damaged: {what}"),
            ZipError::MultiDisk => f.write_str("the zip archive is one part of a set split over several disks"),
            ZipError::TooManyEntries { limit } => write!(f, "the zip archive holds more than {limit} entries"),
            ZipError::EntryTooLarge { name, limit } => {
                write!(f, "\"{name}\" in the zip archive expands to more than the limit of {limit} bytes")
            }
            ZipError::TotalTooLarge { limit } => {
                write!(f, "the zip archive expands to more than the limit of {limit} bytes")
            }
            ZipError::Ratio { name, limit } => write!(
                f,
                "\"{name}\" in the zip archive expands to more than {limit} times its compressed size, which is how an archive made to fill memory looks"
            ),
            ZipError::Name { name, why } => {
                write!(f, "the zip archive has an entry named \"{name}\", which is refused: {why}")
            }
            ZipError::Duplicate { name } => write!(f, "the zip archive has two entries named \"{name}\""),
            ZipError::Special { name } => {
                write!(f, "\"{name}\" in the zip archive is a symbolic link or a device, not a file")
            }
            ZipError::Encrypted { name } => {
                write!(f, "\"{name}\" in the zip archive is encrypted; Rung leaves it closed")
            }
            ZipError::Method { name, method } => write!(
                f,
                "\"{name}\" in the zip archive is packed with method {method}; Rung reads stored and deflate only"
            ),
            ZipError::Mismatch { name, what } => {
                write!(f, "\"{name}\" in the zip archive does not match the archive's directory: {what}")
            }
            ZipError::Overlap { name } => {
                write!(f, "\"{name}\" in the zip archive shares its bytes with another entry")
            }
        }
    }
}

impl std::error::Error for ZipError {}

const LOCAL: [u8; 4] = *b"PK\x03\x04";
const CENTRAL: [u8; 4] = *b"PK\x01\x02";
const END: [u8; 4] = *b"PK\x05\x06";
const END64: [u8; 4] = *b"PK\x06\x06";
const LOCATOR64: [u8; 4] = *b"PK\x06\x07";

const LOCAL_LEN: usize = 30;
const CENTRAL_LEN: usize = 46;
const END_LEN: usize = 22;
const END64_LEN: usize = 56;
const LOCATOR64_LEN: usize = 20;

/// Encrypted (bit 0), strong encryption (bit 6), masked headers (bit 13).
const FLAGS_ENCRYPTED: u16 = 1 | 1 << 6 | 1 << 13;
/// Sizes and CRC follow the data instead of sitting in the local header.
const FLAG_DESCRIPTOR: u16 = 1 << 3;

/// True when the bytes start like a zip archive (a first entry, or the end
/// record of an empty archive).
pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(&LOCAL) || bytes.starts_with(&END)
}

/// A name from an archive as it may be printed: at most 80 characters, with
/// control and direction characters written as escapes.
fn shown(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let mut out = String::new();
    for (count, c) in text.chars().enumerate() {
        if count == 80 {
            out.push_str("...");
            break;
        }
        let direction = matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}');
        if c.is_control() || direction || c == '"' || c == '\\' {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// Turns the name bytes of an entry into a relative path with `/`
/// separators, or says why not. Backslashes count as separators, so a name
/// cannot use them to slip past a check. The second value is true for a
/// folder entry (a name that ends in a separator).
fn clean_name(raw: &[u8], limits: &ZipLimits) -> Result<(String, bool), NameRefusal> {
    if raw.is_empty() {
        return Err(NameRefusal::Empty);
    }
    if raw.len() > limits.max_name_bytes {
        return Err(NameRefusal::TooLong);
    }
    // Bytes that are not UTF-8 become U+FFFD: shown as unknown, never guessed.
    let text = String::from_utf8_lossy(raw).replace('\\', "/");
    if text.chars().any(char::is_control) {
        return Err(NameRefusal::ControlCharacter);
    }
    if text.starts_with('/') {
        return Err(NameRefusal::Absolute);
    }
    if text.contains(':') {
        return Err(NameRefusal::DriveLetter);
    }
    let (path, is_folder) = match text.strip_suffix('/') {
        Some(path) => (path, true),
        None => (text.as_str(), false),
    };
    let mut depth = 0usize;
    for part in path.split('/') {
        match part {
            "" | "." => return Err(NameRefusal::EmptyPart),
            ".." => return Err(NameRefusal::Parent),
            _ => depth += 1,
        }
    }
    if depth > limits.max_name_depth.saturating_add(1) {
        return Err(NameRefusal::TooDeep);
    }
    Ok((path.to_string(), is_folder))
}

/// The form of a name in which two names that Windows or macOS would treat
/// as one file are equal: lower case, and no dots or spaces at the end of a
/// part.
fn fold(name: &str) -> String {
    let parts: Vec<String> = name
        .split('/')
        .map(|part| part.trim_end_matches(['.', ' ']).to_lowercase())
        .collect();
    parts.join("/")
}

/// Reads little-endian numbers from a slice whose length was checked.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.0[at], self.0[at + 1]])
    }

    fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }

    fn u64(&self, at: usize) -> u64 {
        u64::from(self.u32(at)) | u64::from(self.u32(at + 4)) << 32
    }
}

/// `bytes[start..start + len]`, or `None` when that is not all inside.
fn slice(bytes: &[u8], start: u64, len: u64) -> Option<&[u8]> {
    let start = usize::try_from(start).ok()?;
    let len = usize::try_from(len).ok()?;
    bytes.get(start..start.checked_add(len)?)
}

/// The 64-bit values of a zip64 extra field (id 1), in file order.
fn zip64_extra(extra: &[u8]) -> Option<&[u8]> {
    let mut rest = extra;
    while rest.len() >= 4 {
        let fields = Fields(rest);
        let (id, len) = (fields.u16(0), usize::from(fields.u16(2)));
        let body = rest.get(4..4 + len)?;
        if id == 1 {
            return Some(body);
        }
        rest = &rest[4 + len..];
    }
    None
}

/// Replaces each value that holds the 32-bit placeholder with the next
/// 64-bit value of the zip64 extra field. `None` when one is missing.
fn widen(values: &mut [&mut u64], extra: &[u8]) -> Option<()> {
    if values.iter().all(|value| **value != u64::from(u32::MAX)) {
        return Some(());
    }
    let mut wide = zip64_extra(extra)?.chunks_exact(8);
    for value in values
        .iter_mut()
        .filter(|value| ***value == u64::from(u32::MAX))
    {
        **value = Fields(wide.next()?).u64(0);
    }
    Some(())
}

#[derive(Debug, Clone)]
struct Member {
    name: String,
    stored: bool,
    crc: u32,
    /// Where the entry's data starts in the archive.
    data: usize,
    compressed: usize,
    size: u64,
}

/// What the end record says, after the zip64 record when there is one.
struct End {
    entries: u64,
    directory_size: u64,
    directory_offset: u64,
    /// Where the end records start: the directory must stop exactly here.
    records_start: u64,
}

fn end_record(bytes: &[u8]) -> Result<End, ZipError> {
    let damaged = |what| ZipError::Damaged { what };
    // The end record is the last thing in the file, after a comment of at
    // most 65,535 bytes whose length it gives.
    let earliest = bytes.len().saturating_sub(END_LEN + usize::from(u16::MAX));
    let latest = bytes
        .len()
        .checked_sub(END_LEN)
        .ok_or(damaged("it is shorter than an end record"))?;
    let at = (earliest..=latest)
        .rev()
        .find(|&at| {
            bytes[at..at + 4] == END
                && at + END_LEN + usize::from(Fields(&bytes[at..]).u16(20)) == bytes.len()
        })
        .ok_or(damaged("it has no end record"))?;
    let fields = Fields(&bytes[at..]);
    if fields.u16(4) != 0 || fields.u16(6) != 0 || fields.u16(8) != fields.u16(10) {
        return Err(ZipError::MultiDisk);
    }
    let mut end = End {
        entries: u64::from(fields.u16(10)),
        directory_size: u64::from(fields.u32(12)),
        directory_offset: u64::from(fields.u32(16)),
        records_start: at as u64,
    };
    // A zip64 locator sits straight before the end record and points at
    // the record that holds the same counts in 64 bits.
    let Some(locator_at) = at
        .checked_sub(LOCATOR64_LEN)
        .filter(|&l| bytes[l..l + 4] == LOCATOR64)
    else {
        return Ok(end);
    };
    let locator = Fields(&bytes[locator_at..]);
    if locator.u32(4) != 0 || locator.u32(16) > 1 {
        return Err(ZipError::MultiDisk);
    }
    let record_at = locator.u64(8);
    let record = slice(bytes, record_at, END64_LEN as u64)
        .filter(|record| record[..4] == END64)
        .ok_or(damaged(
            "the zip64 end record is not where its locator says",
        ))?;
    let record = Fields(record);
    // The record's own size field does not count its first 12 bytes.
    if record
        .u64(4)
        .checked_add(12)
        .and_then(|len| record_at.checked_add(len))
        != Some(locator_at as u64)
    {
        return Err(damaged("the zip64 end record has the wrong length"));
    }
    if record.u32(16) != 0 || record.u32(20) != 0 || record.u64(24) != record.u64(32) {
        return Err(ZipError::MultiDisk);
    }
    end.entries = record.u64(32);
    end.directory_size = record.u64(40);
    end.directory_offset = record.u64(48);
    end.records_start = record_at;
    Ok(end)
}

/// An archive whose directory has passed every check.
#[derive(Debug, Clone)]
pub struct Archive<'a> {
    bytes: &'a [u8],
    limits: ZipLimits,
    members: Vec<Member>,
    /// Entries counted so far, folders and nested entries included.
    entries: usize,
    /// Expanded bytes still allowed.
    remaining: u64,
}

impl<'a> Archive<'a> {
    /// Checks the directory of the archive in `bytes`. Nothing is expanded.
    pub fn open(bytes: &'a [u8], limits: &ZipLimits) -> Result<Self, ZipError> {
        Self::check(bytes, limits.clone())
    }

    fn check(bytes: &'a [u8], limits: ZipLimits) -> Result<Self, ZipError> {
        if !is_zip(bytes) {
            return Err(ZipError::NotZip);
        }
        let damaged = |what| ZipError::Damaged { what };
        let end = end_record(bytes)?;
        if end.entries > limits.max_entries as u64 {
            return Err(ZipError::TooManyEntries {
                limit: limits.max_entries,
            });
        }
        if end.directory_offset.checked_add(end.directory_size) != Some(end.records_start) {
            return Err(damaged(
                "the central directory is not where the end record says",
            ));
        }
        let directory = slice(bytes, end.directory_offset, end.directory_size)
            .ok_or(damaged("the central directory is not inside the file"))?;
        let count = end.entries as usize;
        if count.saturating_mul(CENTRAL_LEN) > directory.len() {
            return Err(damaged(
                "the central directory is too short for its entry count",
            ));
        }

        let mut members: Vec<Member> = Vec::with_capacity(count);
        let mut spans: Vec<(u64, u64, usize)> = Vec::with_capacity(count);
        let mut seen: HashSet<String> = HashSet::with_capacity(count);
        let mut total = 0u64;
        let mut rest = directory;
        for _ in 0..count {
            if rest.len() < CENTRAL_LEN || rest[..4] != CENTRAL {
                return Err(damaged("a central directory entry is missing"));
            }
            let fields = Fields(rest);
            let (name_len, extra_len, comment_len) = (
                usize::from(fields.u16(28)),
                usize::from(fields.u16(30)),
                usize::from(fields.u16(32)),
            );
            let record_len = CENTRAL_LEN + name_len + extra_len + comment_len;
            if rest.len() < record_len {
                return Err(damaged("a central directory entry is cut short"));
            }
            let raw_name = &rest[CENTRAL_LEN..CENTRAL_LEN + name_len];
            let extra = &rest[CENTRAL_LEN + name_len..CENTRAL_LEN + name_len + extra_len];
            let (flags, method, crc) = (fields.u16(8), fields.u16(10), fields.u32(16));
            let mut compressed = u64::from(fields.u32(20));
            let mut size = u64::from(fields.u32(24));
            let mut offset = u64::from(fields.u32(42));
            let mode = fields.u32(38) >> 16;
            rest = &rest[record_len..];

            let label = || shown(raw_name);
            let mismatch = |what| ZipError::Mismatch {
                name: shown(raw_name),
                what,
            };
            let (name, is_folder) = clean_name(raw_name, &limits)
                .map_err(|why| ZipError::Name { name: label(), why })?;
            if flags & FLAGS_ENCRYPTED != 0 {
                return Err(ZipError::Encrypted { name: label() });
            }
            // Unix writers keep the file type in the top bits of the
            // external attributes: only plain files and folders pass.
            if !matches!(mode & 0o170000, 0 | 0o100000 | 0o040000) {
                return Err(ZipError::Special { name: label() });
            }
            // Any disk but the first, the zip64 placeholder included.
            if fields.u16(34) != 0 {
                return Err(ZipError::MultiDisk);
            }
            widen(&mut [&mut size, &mut compressed, &mut offset], extra)
                .ok_or(damaged("a zip64 entry lacks its 64-bit sizes"))?;
            if method != 0 && method != 8 {
                return Err(ZipError::Method {
                    name: label(),
                    method,
                });
            }
            if size > limits.max_entry_bytes {
                return Err(ZipError::EntryTooLarge {
                    name: label(),
                    limit: limits.max_entry_bytes,
                });
            }
            total = total.saturating_add(size);
            if total > limits.max_total_bytes {
                return Err(ZipError::TotalTooLarge {
                    limit: limits.max_total_bytes,
                });
            }
            if limits.refuses_ratio(size, compressed) {
                return Err(ZipError::Ratio {
                    name: label(),
                    limit: limits.max_ratio,
                });
            }
            if method == 0 && compressed != size {
                return Err(mismatch("a stored entry has two different sizes"));
            }
            if is_folder && size != 0 {
                return Err(mismatch("a folder entry holds data"));
            }

            // The entry's own header must say the same as the directory.
            let local = slice(bytes, offset, LOCAL_LEN as u64)
                .filter(|local| local[..4] == LOCAL)
                .ok_or(mismatch("there is no entry where the directory points"))?;
            let local = Fields(local);
            let (local_flags, local_name_len, local_extra_len) = (
                local.u16(6),
                u64::from(local.u16(26)),
                u64::from(local.u16(28)),
            );
            let local_name = slice(bytes, offset + LOCAL_LEN as u64, local_name_len);
            let local_extra = slice(
                bytes,
                offset + LOCAL_LEN as u64 + local_name_len,
                local_extra_len,
            )
            .ok_or(mismatch("the entry's header is cut short"))?;
            if local_name != Some(raw_name) {
                return Err(mismatch("the entry's header gives another name"));
            }
            if local_flags & FLAGS_ENCRYPTED != 0 {
                return Err(ZipError::Encrypted { name: label() });
            }
            if local.u16(8) != method {
                return Err(mismatch(
                    "the entry's header gives another compression method",
                ));
            }
            let (mut local_size, mut local_compressed) =
                (u64::from(local.u32(22)), u64::from(local.u32(18)));
            widen(&mut [&mut local_size, &mut local_compressed], local_extra)
                .ok_or(mismatch("the entry's header lacks its 64-bit sizes"))?;
            // With a data descriptor the header may leave these three at zero.
            let deferred = local_flags & FLAG_DESCRIPTOR != 0;
            let agrees = |own: u64, listed: u64| own == listed || (deferred && own == 0);
            if !agrees(u64::from(local.u32(14)), u64::from(crc))
                || !agrees(local_size, size)
                || !agrees(local_compressed, compressed)
            {
                return Err(mismatch(
                    "the entry's header gives another size or checksum",
                ));
            }
            let data = offset + LOCAL_LEN as u64 + local_name_len + local_extra_len;
            let data_end = data
                .checked_add(compressed)
                .filter(|&e| e <= end.directory_offset);
            let data_end = data_end.ok_or(mismatch("the entry's data runs into the directory"))?;

            if !seen.insert(fold(&name)) {
                return Err(ZipError::Duplicate { name: label() });
            }
            if is_folder {
                // Kept in `seen` so a file of the same name is refused; not listed.
                spans.push((offset, data_end, usize::MAX));
                continue;
            }
            spans.push((offset, data_end, members.len()));
            members.push(Member {
                name,
                stored: method == 0,
                crc,
                data: data as usize,
                compressed: compressed as usize,
                size,
            });
        }
        if !rest.is_empty() {
            return Err(damaged(
                "the central directory holds more than its entry count",
            ));
        }

        // A file may not also be a folder on the way to another entry.
        let folded: HashSet<String> = members.iter().map(|member| fold(&member.name)).collect();
        for member in &members {
            let key = fold(&member.name);
            let mut cut = key.as_str();
            while let Some((above, _)) = cut.rsplit_once('/') {
                if folded.contains(above) {
                    return Err(ZipError::Duplicate {
                        name: shown(above.as_bytes()),
                    });
                }
                cut = above;
            }
        }

        // No two entries may share bytes of the archive.
        spans.sort_unstable();
        for pair in spans.windows(2) {
            if pair[1].0 < pair[0].1 {
                let name = match members.get(pair[1].2) {
                    Some(member) => shown(member.name.as_bytes()),
                    None => String::from("a folder entry"),
                };
                return Err(ZipError::Overlap { name });
            }
        }

        let remaining = limits.max_total_bytes;
        Ok(Self {
            bytes,
            limits,
            members,
            entries: count,
            remaining,
        })
    }

    /// How many files the archive holds (folder entries are not counted).
    pub fn len(&self) -> usize {
        self.members.len()
    }

    /// True when the archive holds no file.
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// The name of file `index`, with `/` separators.
    pub fn name(&self, index: usize) -> Option<&str> {
        self.members.get(index).map(|member| member.name.as_str())
    }

    /// The expanded size of file `index` as the directory declares it. The
    /// content is never longer: [`read`](Self::read) refuses an entry that is.
    pub fn size(&self, index: usize) -> Option<u64> {
        self.members.get(index).map(|member| member.size)
    }

    /// Holds file `index` to the compression ratio of `limits`. For an
    /// archive that was opened with a looser ratio to learn its names:
    /// before one of its files is expanded after all, that file must pass
    /// the ratio it would have been held to.
    pub fn check_ratio(&self, index: usize, limits: &ZipLimits) -> Result<(), ZipError> {
        let member = self.members.get(index).ok_or(ZipError::Damaged {
            what: "there is no such entry",
        })?;
        if limits.refuses_ratio(member.size, member.compressed as u64) {
            return Err(ZipError::Ratio {
                name: shown(member.name.as_bytes()),
                limit: limits.max_ratio,
            });
        }
        Ok(())
    }

    /// Expanded bytes still allowed for this archive.
    pub fn remaining_bytes(&self) -> u64 {
        self.remaining
    }

    /// Expands file `index` into memory and counts it against the total.
    pub fn read(&mut self, index: usize) -> Result<Vec<u8>, ZipError> {
        let member = self.members.get(index).ok_or(ZipError::Damaged {
            what: "there is no such entry",
        })?;
        let mismatch = |what| ZipError::Mismatch {
            name: shown(member.name.as_bytes()),
            what,
        };
        if member.size > self.remaining {
            return Err(ZipError::TotalTooLarge {
                limit: self.limits.max_total_bytes,
            });
        }
        let packed = &self.bytes[member.data..member.data + member.compressed];
        let content = if member.stored {
            packed.to_vec()
        } else {
            // The declared size has passed the caps; one byte more than it
            // is the most that is ever expanded. (With no cap at all the
            // declared size can be the largest number there is.)
            let mut decoder = flate2::read::DeflateDecoder::new(packed);
            let mut content = Vec::new();
            (&mut decoder)
                .take(member.size.saturating_add(1))
                .read_to_end(&mut content)
                .map_err(|_| mismatch("the compressed data is damaged"))?;
            if content.len() as u64 > member.size {
                return Err(mismatch("the data is longer than the directory says"));
            }
            if decoder.total_in() != member.compressed as u64 {
                return Err(mismatch(
                    "the compressed data is not the length the directory says",
                ));
            }
            content
        };
        if content.len() as u64 != member.size {
            return Err(mismatch("the data is shorter than the directory says"));
        }
        let mut crc = flate2::Crc::new();
        crc.update(&content);
        if crc.sum() != member.crc {
            return Err(mismatch("the data does not match its checksum"));
        }
        self.remaining -= member.size;
        Ok(content)
    }

    /// Expands every file, sorted by name.
    pub fn read_all(&mut self) -> Result<Files, ZipError> {
        let mut files = Vec::with_capacity(self.members.len());
        for index in 0..self.members.len() {
            let content = self.read(index)?;
            files.push((self.members[index].name.clone(), content));
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(files)
    }

    /// Opens an archive that was an entry of this one and expands all of
    /// it. Its entries and bytes count against this archive's caps. Archives
    /// among the files handed back are left as they are.
    pub fn read_nested(&mut self, inner: &[u8]) -> Result<Files, ZipError> {
        let limits = ZipLimits {
            max_entries: self.limits.max_entries.saturating_sub(self.entries),
            max_total_bytes: self.remaining,
            ..self.limits.clone()
        };
        let mut nested = Archive::check(inner, limits).map_err(|error| self.outer(error))?;
        let files = nested.read_all().map_err(|error| self.outer(error))?;
        self.entries += nested.entries;
        self.remaining = nested.remaining;
        Ok(files)
    }

    /// A cap hit inside a nested archive, reported with this archive's limit.
    fn outer(&self, error: ZipError) -> ZipError {
        match error {
            ZipError::TooManyEntries { .. } => ZipError::TooManyEntries {
                limit: self.limits.max_entries,
            },
            ZipError::TotalTooLarge { .. } => ZipError::TotalTooLarge {
                limit: self.limits.max_total_bytes,
            },
            other => other,
        }
    }
}
