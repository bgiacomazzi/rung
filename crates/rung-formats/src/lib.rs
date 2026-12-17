//! Opening files: the reader contract, the registry of every reader, and
//! format detection.
//!
//! ```no_run
//! use rung_formats::{open, ReadOptions};
//! let project = open(std::path::Path::new("Line4.L5X"), &ReadOptions::default())?;
//! println!("{} rungs", project.rung_count());
//! # Ok::<(), rung_formats::ReadError>(())
//! ```
//!
//! What a file is goes by its content first and its name second. A zip
//! archive is known by its first bytes and opened by what it holds
//! ([`archive`]); a vendor project file Rung does not read yet is named
//! ([`native`]).
//!
//! The [`Reader`] trait itself is defined in `rung_model::reader`, so that a
//! format crate needs only the model and `rung-safe` and never this crate.
//! (Three format crates also use a sibling's parser, so that two forms of
//! the same program give the same model: `rung-acd` uses `rung-rockwell`,
//! `rung-tia` uses `rung-siemens`, `rung-codesys` uses `rung-twincat`. The
//! reasons are in `docs/ARCHITECTURE.md`.) This crate depends on every
//! format crate and is the one place that lists them.

pub mod archive;
pub mod folder;
mod json;
mod native;

pub use archive::{Contents, Inside, Opened};
pub use json::JsonReader;
pub use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};

use rung_model::Project;
use std::path::{Path, PathBuf};

/// The file types an installed Rung offers itself for, so that a program
/// file can be opened from the system's file manager: extensions in lower
/// case, without the dot. They are the ones the readers take that belong
/// to controller programs and to nothing else. A type many programs use
/// (`xml`, `zip`, `json`, a text source such as `scl` or `awl`) is not
/// here, though Rung reads it.
///
/// The desktop app's installers and the web build's manifest each write
/// this list in their own form; tests hold them to it.
pub const OFFERED_EXTENSIONS: &[&str] = &[
    // Rockwell
    "acd",
    "l5x",
    // Siemens TIA Portal: project files and archives, V13 to V21
    "ap13",
    "ap14",
    "ap15",
    "ap16",
    "ap17",
    "ap18",
    "ap19",
    "ap20",
    "ap21",
    "ap15_1",
    "zap13",
    "zap14",
    "zap15",
    "zap16",
    "zap17",
    "zap18",
    "zap19",
    "zap20",
    "zap21",
    "zap15_1",
    // TwinCAT 3
    "tsproj",
    "plcproj",
    "tnzip",
    "tszip",
    "tpzip",
    "tcpou",
    "tcdut",
    "tcgvl",
    "tcio",
    "tctto",
    // CODESYS
    "project",
    "projectarchive",
];

/// Every reader, in the order they are asked.
///
/// Each format crate exposes one `readers()` constructor. A format crate that
/// gains a second reader adds it to its own `readers()`; this function does
/// not change.
pub fn readers() -> Vec<Box<dyn Reader>> {
    let mut all: Vec<Box<dyn Reader>> = Vec::new();
    all.extend(rung_rockwell::readers());
    all.extend(rung_acd::readers());
    all.extend(rung_plcopen::readers());
    // A TIA Portal project folder is known by its data file, and may hold
    // TwinCAT or exported Siemens files somewhere below: it is asked first.
    all.extend(rung_tia::readers());
    // A CODESYS project file is known by its signature, or is a zip with
    // one of its own three extensions. It answers no to everything else, so
    // it takes nothing from the readers after it, and being asked before
    // them it keeps its own files on a tie.
    all.extend(rung_codesys::readers());
    all.extend(rung_twincat::readers());
    all.extend(rung_siemens::readers());
    all.push(Box::new(JsonReader));
    all
}

/// The reader that claims `source` most firmly; on a tie, the earlier one in
/// [`readers`] order. `None` when every reader says no.
pub fn detect<'r>(readers: &'r [Box<dyn Reader>], source: &Source<'_>) -> Option<&'r dyn Reader> {
    let mut best: Option<(&dyn Reader, Sniff)> = None;
    for reader in readers {
        let answer = reader.sniff(source);
        if answer == Sniff::No {
            continue;
        }
        if best.is_none_or(|(_, current)| answer > current) {
            best = Some((reader.as_ref(), answer));
        }
    }
    best.map(|(reader, _)| reader)
}

/// Why an XML file that no reader recognised would have been refused anyway.
///
/// A file that opens with a DOCTYPE, or nests thousands of elements, never
/// gets as far as looking like a known format. Saying "refused, it has a
/// DOCTYPE" is more use to the person than "unknown format".
fn refused_xml(source: &Source<'_>) -> Option<ReadError> {
    let bytes = source.bytes()?;
    let start = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let looks_like_xml = start.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'<')
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF]);
    if !looks_like_xml {
        return None;
    }
    let limits = rung_safe::xml::XmlLimits::default();
    let text = rung_safe::xml::decode(bytes, &limits).ok()?;
    match rung_safe::xml::check(&text, &limits) {
        Ok(_) => None,
        Err(error) => Some(ReadError::refused("XML", error.to_string())),
    }
}

/// The vendor project `source` is, when it is one Rung does not read (or a
/// TIA Portal project file given without its data).
fn unread_native(source: &Source<'_>) -> Option<ReadError> {
    let bytes = source.bytes()?;
    let native = native::of_file(source.name(), &bytes[..bytes.len().min(4096)])?;
    Some(native.error(source.name()))
}

/// The one door every project passes on its way out of a reader: it is
/// held to the model's nesting limits (`Project::check_depth`), so that
/// nothing after this point can meet ladder or members too deep to walk.
/// `format` names the reader in the refusal.
pub(crate) fn admitted(project: Project, format: &str) -> Result<Project, ReadError> {
    match project.check_depth() {
        Ok(()) => Ok(project),
        Err(too_deep) => Err(ReadError::refused(format, too_deep.to_string())),
    }
}

/// Reads a source with whichever reader recognises it.
pub fn read_source(source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError> {
    let all = readers();
    let detected = detect(&all, source);
    // A reader that is sure of the content wins. One that only likes the
    // name gives way to a vendor project file known by its name.
    if detected.is_none_or(|reader| reader.sniff(source) != Sniff::Yes) {
        if let Some(error) = unread_native(source) {
            return Err(error);
        }
    }
    let Some(reader) = detected else {
        // A stub recognises nothing. If the extension belongs to a reader that
        // is not written yet, say that instead of "unknown format".
        let extension = source.extension();
        let pending = all
            .iter()
            .find(|r| !r.implemented() && r.extensions().contains(&extension.as_str()));
        return Err(match pending {
            Some(reader) => ReadError::NotImplemented {
                format: reader.name().to_string(),
            },
            None => refused_xml(source).unwrap_or_else(|| ReadError::Unrecognised {
                name: source.name().to_string(),
            }),
        });
    };
    let mut project = admitted(reader.read(source, options)?, reader.name())?;
    if project.source.reader.is_empty() {
        project.source.reader = reader.id().to_string();
    }
    if project.source.file_name.is_none() {
        project.source.file_name = Some(source.name().to_string());
    }
    Ok(project)
}

/// Reads a file that is already in memory: one project, or the list of
/// what an archive holds. `name` is used for its extension and for
/// messages; nothing is opened. `inside` names a file or folder in an
/// archive.
pub fn read_bytes_any(
    name: &str,
    bytes: &[u8],
    inside: Option<&str>,
    options: &ReadOptions,
) -> Result<Opened, ReadError> {
    if bytes.len() as u64 > options.max_file_bytes {
        return Err(ReadError::TooLarge {
            message: format!("{name} is larger than {} bytes", options.max_file_bytes),
        });
    }
    // A CODESYS project file is a zip of its own kind, and a project
    // archive is a zip that holds one: both go to their reader whole.
    if inside.is_none() && rung_codesys::claims(name, bytes, options) {
        let mut project = admitted(
            rung_codesys::read_bytes(name, bytes, options)?,
            rung_codesys::NAME,
        )?;
        project.source.file_name = Some(name.to_string());
        return Ok(Opened::Project(Box::new(project)));
    }
    // The project file of a project archive, named after the archive
    // (`Line.projectarchive/Line.project`), is the project the archive
    // opens as.
    if let Some(path) = inside {
        let project_file = rung_codesys::archived_project_name(bytes, options);
        if project_file.is_some_and(|file| file == path.trim_matches('/'))
            && rung_codesys::claims(name, bytes, options)
        {
            let mut project = admitted(
                rung_codesys::read_bytes(name, bytes, options)?,
                rung_codesys::NAME,
            )?;
            project.source.file_name = Some(name.to_string());
            return Ok(Opened::Project(Box::new(project)));
        }
    }
    if rung_safe::zip::is_zip(bytes) {
        return archive::open_bytes(name, bytes, inside, options);
    }
    if inside.is_some() {
        return Err(ReadError::unsupported(
            archive::NAME,
            format!("{name} is one file, not an archive or a folder"),
        ));
    }
    read_source(&Source::File { name, bytes }, options)
        .map(|project| Opened::Project(Box::new(project)))
}

/// Reads a file that is already in memory. An archive that holds several
/// projects is an error that names them.
pub fn read_bytes(name: &str, bytes: &[u8], options: &ReadOptions) -> Result<Project, ReadError> {
    one(read_bytes_any(name, bytes, None, options)?)
}

fn one(opened: Opened) -> Result<Project, ReadError> {
    match opened {
        Opened::Project(project) => Ok(*project),
        Opened::Several(contents) => Err(contents.error()),
    }
}

/// File types that only list the files of a project. Opening one means
/// opening the folder it sits in, because the reader needs the files it
/// names: a TwinCAT `.plcproj` (PLC project) and `.tsproj` (solution).
const PROJECT_LIST_EXTENSIONS: &[&str] = &["plcproj", "tsproj"];

/// True when opening the file called `name` means opening the folder it
/// sits in: a project list file, or the project file of a TIA Portal
/// project (`Line4.ap19`) that has its data file beside it. `has_file` says
/// whether a path below that folder is a file.
fn opens_its_folder(name: &str, has_file: impl Fn(&str) -> bool) -> bool {
    let extension = Source::File { name, bytes: &[] }.extension();
    if native::is_tia_project_file(&extension) {
        return ["System/PEData.plf", "system/PEData.plf"]
            .into_iter()
            .any(has_file);
    }
    PROJECT_LIST_EXTENSIONS.contains(&extension.as_str())
}

/// The folder to read instead of `path`, when `path` is a file that opens
/// the folder it sits in ([`opens_its_folder`]).
fn project_folder(path: &Path) -> Option<&Path> {
    let name = path.file_name()?.to_str()?;
    let parent = path.parent().map(|parent| {
        if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        }
    })?;
    opens_its_folder(name, |file| parent.join(file).is_file()).then_some(parent)
}

/// Opens a folder held in memory, as [`open`] opens one on disk. `files`
/// are the folder's files by their path below it, with `/` separators.
pub fn open_held_folder(
    name: &str,
    files: &[(String, Vec<u8>)],
    options: &ReadOptions,
) -> Result<Project, ReadError> {
    let mut sorted = files.to_vec();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    read_source(
        &Source::Files {
            name,
            files: &sorted,
        },
        options,
    )
}

/// Opens the file at `path` among the files of a folder held in memory, as
/// [`open`] opens a file on disk: a file that stands for the folder it
/// sits in opens that folder. `folder` is what the whole folder is called.
pub fn open_held(
    folder: &str,
    files: &[(String, Vec<u8>)],
    path: &str,
    options: &ReadOptions,
) -> Result<Project, ReadError> {
    let Some((_, bytes)) = files.iter().find(|(held, _)| held == path) else {
        return Err(ReadError::Io {
            path: path.to_string(),
            message: "it is not in the folder".to_string(),
        });
    };
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    // A held path as it is called from the file's own folder; `None` outside it.
    let beside = |held: &str| -> Option<String> {
        if parent.is_empty() {
            return Some(held.to_string());
        }
        held.strip_prefix(parent)?
            .strip_prefix('/')
            .map(str::to_string)
    };
    if !opens_its_folder(name, |wanted| {
        files
            .iter()
            .any(|(held, _)| beside(held).as_deref() == Some(wanted))
    }) {
        return read_bytes(name, bytes, options);
    }
    let below: Vec<(String, Vec<u8>)> = files
        .iter()
        .filter_map(|(held, bytes)| Some((beside(held)?, bytes.clone())))
        .collect();
    let parent_name = parent
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(folder);
    open_held_folder(parent_name, &below, options)
}

/// Splits a path that does not exist into a file that does and the rest:
/// `plant.zip/Line4/PLC` is the archive `plant.zip` and `Line4/PLC` in it.
fn file_and_inside(path: &Path) -> Option<(&Path, String)> {
    let mut inside: Vec<&str> = Vec::new();
    let mut outer = path;
    while inside.len() < 64 {
        inside.push(outer.file_name()?.to_str()?);
        outer = outer.parent()?;
        if outer.is_file() {
            inside.reverse();
            return Some((outer, inside.join("/")));
        }
    }
    None
}

/// The file or folder on disk that [`open_any`] reads for `path`: a folder
/// itself, the folder a project list file stands for, the archive of a
/// path that goes on inside one, and any other file itself. `None` when
/// nothing is there.
pub fn read_from(path: &Path) -> Option<&Path> {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Some(path),
        Ok(_) => Some(project_folder(path).unwrap_or(path)),
        Err(_) => file_and_inside(path).map(|(file, _)| file),
    }
}

/// How a file that would be written lies with something that was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Over {
    /// It is the file that was read.
    TheFile,
    /// It is in this folder, which was read as a project.
    Inside(PathBuf),
}

/// Where a file written at `to` would be, with every link on the way
/// followed. A file that is not there yet is placed by its folder.
fn place(to: &Path) -> Option<PathBuf> {
    to.canonicalize().ok().or_else(|| {
        let folder = to
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Some(folder.canonicalize().ok()?.join(to.file_name()?))
    })
}

/// Whether writing a file at `to` would write over what was read for
/// `input` ([`read_from`]), or into a folder that was read, by any path to
/// either. Nothing that saves a file writes where this gives an answer.
pub fn written_over(to: &Path, input: &Path) -> Option<Over> {
    let read = read_from(input)?.canonicalize().ok()?;
    let target = place(to)?;
    if target == read {
        Some(Over::TheFile)
    } else if target.starts_with(&read) {
        Some(Over::Inside(read))
    } else {
        None
    }
}

/// Opens a file or a folder from disk.
///
/// A file is read whole, up to [`ReadOptions::max_file_bytes`], and handed to
/// the readers as bytes. A folder is handed over as a path for a
/// folder-based reader to walk. A project list file (`.plcproj`, `.tsproj`)
/// is opened as the folder it sits in. A zip archive is opened as the one
/// project it holds; when it holds several, the error names them, and
/// [`open_any`] returns the list instead.
pub fn open(path: &Path, options: &ReadOptions) -> Result<Project, ReadError> {
    one(open_any(path, options)?)
}

/// Opens a file or a folder from disk, as [`open`] does, and returns the
/// list of what an archive holds when that is more than one project. The
/// path of an archive followed by a path inside it (`plant.zip/Line4`)
/// opens that file or folder of the archive.
pub fn open_any(path: &Path, options: &ReadOptions) -> Result<Opened, ReadError> {
    let project = |result: Result<Project, ReadError>| {
        result.map(|project| Opened::Project(Box::new(project)))
    };
    let (path, inside) = match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => {
            return project(read_source(&Source::Folder { path }, options))
        }
        Ok(_) => (path, None),
        Err(error) => match file_and_inside(path) {
            Some((file, inside)) => (file, Some(inside)),
            None => return Err(ReadError::io(path, &error)),
        },
    };
    if inside.is_none() {
        if let Some(folder) = project_folder(path) {
            return project(read_source(&Source::Folder { path: folder }, options));
        }
    }
    let bytes =
        rung_safe::fs::read_file(path, options.max_file_bytes).map_err(|error| match error {
            rung_safe::SafeError::TooLarge { limit, .. } => ReadError::TooLarge {
                message: format!("{} is larger than {limit} bytes", path.display()),
            },
            other => ReadError::Io {
                path: path.display().to_string(),
                message: other.to_string(),
            },
        })?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    read_bytes_any(name, &bytes, inside.as_deref(), options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_lists_every_format_once() {
        let all = readers();
        let ids: Vec<&str> = all.iter().map(|r| r.id()).collect();
        assert_eq!(
            ids,
            vec![
                "rockwell-l5x",
                "rockwell-acd",
                "plcopen-xml",
                "tia",
                "codesys-project",
                "twincat",
                "siemens",
                "rung-json"
            ]
        );
        for reader in &all {
            assert!(!reader.name().is_empty());
            assert!(!reader.extensions().is_empty());
            for extension in reader.extensions() {
                assert_eq!(*extension, extension.to_ascii_lowercase());
                assert!(!extension.starts_with('.'));
            }
        }
    }

    #[test]
    fn what_was_read_is_not_written_over_or_into_by_any_path_to_it() {
        let root = std::env::temp_dir().join(format!("rung-formats-over-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("project");
        std::fs::create_dir_all(project.join("POUs")).unwrap();
        let file = root.join("line.L5X");
        std::fs::write(&file, b"<RSLogix5000Content/>").unwrap();
        let folder = project.canonicalize().unwrap();

        assert_eq!(written_over(&file, &file), Some(Over::TheFile));
        assert_eq!(
            written_over(&root.join("project/../line.L5X"), &file),
            Some(Over::TheFile)
        );
        assert_eq!(written_over(&root.join("line.pdf"), &file), None);
        assert_eq!(
            written_over(&project.join("POUs/new.pdf"), &project),
            Some(Over::Inside(folder.clone()))
        );
        assert_eq!(written_over(&root.join("new.pdf"), &project), None);
        // Nothing was read from a path where nothing is.
        assert_eq!(written_over(&file, &root.join("gone.L5X")), None);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&file, root.join("other-name")).unwrap();
            std::os::unix::fs::symlink(&project, root.join("other-folder")).unwrap();
            assert_eq!(
                written_over(&root.join("other-name"), &file),
                Some(Over::TheFile)
            );
            assert_eq!(
                written_over(&root.join("other-folder/new.pdf"), &project),
                Some(Over::Inside(folder))
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Every type Rung offers itself for is one a reader takes, and none is
    /// a type that many programs use.
    #[test]
    fn the_offered_types_are_read_and_are_not_general_ones() {
        let all = readers();
        let mut seen = std::collections::BTreeSet::new();
        for extension in OFFERED_EXTENSIONS {
            assert!(seen.insert(*extension), "{extension} is listed twice");
            assert_eq!(*extension, extension.to_ascii_lowercase());
            let taken = all
                .iter()
                .any(|reader| reader.extensions().contains(extension))
                || native::of_file(&format!("x.{extension}"), b"")
                    .is_some_and(|native| native.is_tia());
            assert!(taken, "no reader takes .{extension}");
            assert!(
                !["xml", "zip", "json", "txt", "scl", "awl", "stl", "db", "udt", "library"]
                    .contains(extension),
                "{extension} belongs to other programs too"
            );
        }
    }

    /// The readers that do not say no to a file, with their answers.
    fn answers(name: &str, bytes: &[u8]) -> Vec<(&'static str, Sniff)> {
        let source = Source::File { name, bytes };
        readers()
            .iter()
            .map(|r| (r.id(), r.sniff(&source)))
            .filter(|(_, answer)| *answer != Sniff::No)
            .collect()
    }

    #[test]
    fn a_codesys_file_is_claimed_by_its_reader_alone_and_it_claims_no_other() {
        let mut sealed = vec![
            0x23, 0x89, 0xed, 0x33, 0x14, 0xbd, 0x93, 0x4b, 0x8d, 0xa9, 0x5d, 0x91, 0x08, 0xc5,
            0x32, 0x35,
        ];
        sealed.extend([7u8; 64]);
        let zip = b"PK\x03\x04rest of a zip";
        // Its own files: the signature under any name, a zip under its names.
        for name in [
            "Line.project",
            "Line.library",
            "Line.projectarchive",
            "Line.xml",
            "Line.acd",
            "PEData.plf",
            "Line.tnzip",
        ] {
            let found = answers(name, &sealed);
            assert!(
                found.contains(&(rung_codesys::ID, Sniff::Yes)),
                "{name}: {found:?}"
            );
            assert!(
                !found
                    .iter()
                    .any(|(id, answer)| *id != rung_codesys::ID && *answer == Sniff::Yes),
                "{name}: {found:?}"
            );
            assert_eq!(
                detect(
                    &readers(),
                    &Source::File {
                        name,
                        bytes: &sealed
                    }
                )
                .map(|r| r.id()),
                Some(rung_codesys::ID)
            );
        }
        for name in ["Line.project", "Line.LIBRARY", "Line.projectarchive"] {
            assert_eq!(
                answers(name, zip),
                vec![(rung_codesys::ID, Sniff::Maybe)],
                "{name}"
            );
        }
        // Other programs' files with the same extensions, and other vendors' files.
        let eclipse =
            b"<?xml version=\"1.0\"?>\n<projectDescription><name>x</name></projectDescription>";
        for (name, bytes) in [
            ("app.project", &eclipse[..]),
            (".project", &eclipse[..]),
            ("notes.library", &b"plain text"[..]),
            ("data.project", &[0u8, 1, 2, 3][..]),
            ("Line.tnzip", &zip[..]),
            ("Line.zap19", &zip[..]),
            ("plant.zip", &zip[..]),
            ("Main.TcPOU", &b"<TcPlcObject>"[..]),
            ("Line.L5X", &b"<RSLogix5000Content>"[..]),
            ("PEData.plf", &[0x40, 0, 0, 0, 1][..]),
        ] {
            let found = answers(name, bytes);
            assert!(
                !found.iter().any(|(id, _)| *id == rung_codesys::ID),
                "{name}: {found:?}"
            );
        }
        assert!(matches!(
            read_bytes("app.project", eclipse, &ReadOptions::default()),
            Err(ReadError::Unrecognised { .. })
        ));
    }

    #[test]
    fn unknown_input_is_an_error_not_a_panic() {
        let options = ReadOptions::default();
        for (name, bytes) in [
            ("notes.txt", &b"hello"[..]),
            ("empty", &b""[..]),
            ("binary.bin", &[0u8, 159, 146, 150, 255][..]),
            ("x.json", &b"{\"not\": \"a project\"}"[..]),
        ] {
            let error = read_bytes(name, bytes, &options).unwrap_err();
            assert!(
                matches!(error, ReadError::Unrecognised { .. }),
                "{name}: {error:?}"
            );
        }
    }

    #[test]
    fn hostile_xml_of_no_known_format_is_refused_with_the_reason() {
        let options = ReadOptions::default();
        let bomb = b"<?xml version=\"1.0\"?>\n<!DOCTYPE a [<!ENTITY b \"c\">]>\n<a>&b;</a>";
        let error = read_bytes("bomb.xml", bomb, &options).unwrap_err();
        assert!(matches!(error, ReadError::Refused { .. }), "{error:?}");
        assert!(error.to_string().contains("DOCTYPE"), "{error}");
        let deep = format!("{}{}", "<a>".repeat(5000), "</a>".repeat(5000));
        let error = read_bytes("deep.xml", deep.as_bytes(), &options).unwrap_err();
        assert!(matches!(error, ReadError::Refused { .. }), "{error:?}");
        // Harmless XML of an unknown kind is still just unrecognised.
        let error = read_bytes("notes.xml", b"<notes><n/></notes>", &options).unwrap_err();
        assert!(matches!(error, ReadError::Unrecognised { .. }), "{error:?}");
    }

    #[test]
    fn missing_file_is_an_io_error() {
        let error = open(
            Path::new("/definitely/not/here.L5X"),
            &ReadOptions::default(),
        )
        .unwrap_err();
        assert!(matches!(error, ReadError::Io { .. }));
    }

    #[test]
    fn a_project_list_file_opens_the_folder_it_sits_in() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/third_party/twincat/tcunit");
        let options = ReadOptions::default();
        let by_folder = open(&fixtures.join("TcUnit/TcUnit"), &options).unwrap();
        let by_file = open(&fixtures.join("TcUnit/TcUnit/TcUnit.plcproj"), &options).unwrap();
        assert!(!by_file.controller.programs.is_empty());
        assert_eq!(by_file.fingerprint(), by_folder.fingerprint());
        let by_solution = open(&fixtures.join("TcUnit/TcUnit.tsproj"), &options).unwrap();
        assert_eq!(
            by_solution.controller.programs.len(),
            by_folder.controller.programs.len()
        );
        assert_eq!(
            project_folder(Path::new("Line.plcproj")),
            Some(Path::new("."))
        );
        assert_eq!(project_folder(Path::new("Line.L5X")), None);
    }

    /// Every file below `folder`, by its path below it.
    fn held(folder: &Path) -> Vec<(String, Vec<u8>)> {
        let limits = rung_safe::fs::WalkLimits {
            max_files: 20_000,
            max_depth: 32,
        };
        let entries = rung_safe::fs::walk(folder, &limits).unwrap();
        entries
            .into_iter()
            .map(|entry| (entry.relative, std::fs::read(&entry.path).unwrap()))
            .collect()
    }

    #[test]
    fn a_folder_held_in_memory_opens_as_it_does_from_disk() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/third_party/twincat/tcunit");
        let options = ReadOptions::default();
        let on_disk = open(&fixtures.join("TcUnit/TcUnit"), &options).unwrap();
        let project = held(&fixtures.join("TcUnit/TcUnit"));
        assert_eq!(
            open_held_folder("TcUnit", &project, &options)
                .unwrap()
                .fingerprint(),
            on_disk.fingerprint()
        );
        // A project list file opens the folder it sits in, wherever that is below the folder given.
        let above = held(&fixtures);
        let by_file =
            open_held("tcunit", &above, "TcUnit/TcUnit/TcUnit.plcproj", &options).unwrap();
        assert_eq!(by_file.fingerprint(), on_disk.fingerprint());
        let at_the_top = open_held("TcUnit", &project, "TcUnit.plcproj", &options).unwrap();
        assert_eq!(at_the_top.fingerprint(), on_disk.fingerprint());
        assert!(matches!(
            open_held("tcunit", &above, "not/here.L5X", &options),
            Err(ReadError::Io { .. })
        ));
    }

    #[test]
    fn a_folder_held_in_memory_is_listed_as_it_is_from_disk() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let options = ReadOptions::default();
        let on_disk = folder::list(&examples, &options).unwrap();
        let in_memory = folder::list_held(&held(&examples), &options).unwrap();
        assert!(!on_disk.files.is_empty());
        let facts = |contents: &folder::Contents| -> Vec<(String, String, bool)> {
            contents
                .files
                .iter()
                .map(|file| (file.relative.clone(), file.format.clone(), file.readable))
                .collect()
        };
        assert_eq!(facts(&in_memory), facts(&on_disk));
        for file in &in_memory.files {
            let opened = open_held("examples", &held(&examples), &file.relative, &options).unwrap();
            assert_eq!(
                opened.fingerprint(),
                open(&examples.join(&file.relative), &options)
                    .unwrap()
                    .fingerprint()
            );
        }
    }

    #[test]
    fn size_limit_applies_to_bytes_in_memory() {
        let options = ReadOptions {
            max_file_bytes: 4,
            ..ReadOptions::default()
        };
        assert!(matches!(
            read_bytes("a.L5X", b"12345", &options),
            Err(ReadError::TooLarge { .. })
        ));
    }
}
