//! Reader for TwinCAT 3 PLC files and project folders.
//!
//! * Single object files: `.TcPOU` (program, function block, function),
//!   `.TcDUT` (data type), `.TcGVL` (global variable list), `.TcIO`
//!   (interface) and `.TcTTO` (task).
//! * A project folder: the `.plcproj` lists the source files; they are read
//!   from the folder. A `.plcproj` or `.tsproj` opened as a single file gives
//!   only what that file says, with a diagnostic pointing at the folder.
//! * An archive saved by TwinCAT (`.tnzip` solution, `.tszip` TwinCAT
//!   project, `.tpzip` PLC project): expanded in memory within the caps of
//!   `rung_safe::zip` and read as the project folder it holds.
//!
//! Declarations and structured text are kept as text. Actions, methods and
//! property accessors are routines beside the POU's own body. Ladder written
//! by the build-4026 editor (`LADDER`, a JSON document) becomes the rung
//! tree. Ladder written by the classic network editor (`NWL`) becomes the
//! rung tree only for the shapes this reader knows; everything else is kept
//! as normalised text with a diagnostic. Object GUIDs, archive id counters,
//! network ids and `LineIds` never reach the compared text.

mod archive;
mod decl;
mod ladder;
mod note;
mod nwl;
mod object;
mod project;

/// The careful reading of IEC 61131-3 declaration text, for readers of other
/// files written by the same family of editors (CODESYS projects).
pub mod iec {
    pub use crate::decl::{enum_values, program_kind, type_shape, variables, TypeShape, Variables};

    /// One thing a body converter has to say about a routine or a network.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BodyNote {
        pub severity: rung_model::Severity,
        pub code: &'static str,
        /// Network number as the editor shows it, when the note is about one.
        pub rung: Option<u32>,
        pub message: String,
    }

    /// A ladder body read from the JSON document of the newer ladder editor.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct JsonLadder {
        pub body: rung_model::RoutineBody,
        pub description: Option<String>,
        pub notes: Vec<BodyNote>,
    }

    /// Reads the JSON document the newer ladder editor stores (`ModelJson`),
    /// which a CODESYS project file holds in the same form as a TwinCAT POU.
    pub fn json_ladder(text: &str) -> JsonLadder {
        let converted = crate::ladder::convert_json(text);
        JsonLadder {
            body: converted.body,
            description: converted.description,
            notes: converted
                .notes
                .into_iter()
                .map(|note| BodyNote {
                    severity: note.severity,
                    code: note.code,
                    rung: note.rung,
                    message: note.message,
                })
                .collect(),
        }
    }
}

use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{Convention, ExportKind, Project, SourceFormat};
use rung_safe::fs::{Folder, WalkLimits};
use rung_safe::xml::{self, XmlLimits};
use rung_safe::zip::{self, ZipLimits};
use rung_safe::SafeError;

/// The reader's name for people, used in errors.
pub const NAME: &str = "TwinCAT 3";

/// The reader's stable identifier.
pub const ID: &str = "twincat";

/// Every reader this crate provides, for the registry in `rung-formats`.
pub fn readers() -> Vec<Box<dyn Reader>> {
    vec![Box::new(TwincatReader)]
}

/// Reader for TwinCAT 3 files (`.TcPOU` and friends) and project folders.
#[derive(Debug, Clone, Copy, Default)]
pub struct TwincatReader;

pub(crate) fn new_project() -> Project {
    let mut project = Project::new(SourceFormat::Twincat, Convention::Iec, ID);
    project.source.software = Some("TwinCAT".into());
    project
}

/// XML limits for one file: the defaults, tightened to the caller's file cap.
pub(crate) fn xml_limits(options: &ReadOptions) -> XmlLimits {
    let defaults = XmlLimits::default();
    let cap = usize::try_from(options.max_file_bytes).unwrap_or(usize::MAX);
    XmlLimits {
        max_bytes: defaults.max_bytes.min(cap),
        ..defaults
    }
}

/// An error from `rung-safe` while walking or reading files.
pub(crate) fn safe_error(error: SafeError) -> ReadError {
    match error {
        SafeError::Io { path, message } => ReadError::Io { path, message },
        SafeError::TooLarge { .. } => ReadError::TooLarge {
            message: error.to_string(),
        },
        other => ReadError::refused(NAME, other.to_string()),
    }
}

/// An error from `rung-safe` while decoding or parsing XML.
pub(crate) fn parse_error(error: SafeError) -> ReadError {
    match error {
        SafeError::Xml { .. } | SafeError::Encoding { .. } => {
            ReadError::malformed(NAME, error.to_string())
        }
        other => safe_error(other),
    }
}

/// The first bytes of a file as text for sniffing: a byte order mark is
/// skipped and UTF-16 is read well enough to find an ASCII element name.
fn head_text(head: &[u8]) -> String {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| -> String {
        let units = rest.chunks_exact(2).map(|pair| unit([pair[0], pair[1]]));
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    if let Some(rest) = head.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        String::from_utf8_lossy(rest).into_owned()
    } else if let Some(rest) = head.strip_prefix(&[0xff, 0xfe]) {
        utf16(rest, u16::from_le_bytes)
    } else if let Some(rest) = head.strip_prefix(&[0xfe, 0xff]) {
        utf16(rest, u16::from_be_bytes)
    } else {
        String::from_utf8_lossy(head).into_owned()
    }
}

const FILE_EXTENSIONS: &[&str] = &[
    "tcpou", "tcdut", "tcgvl", "tcio", "tctto", "tctleo", "plcproj", "tsproj",
];

/// Archives TwinCAT saves: a solution, a TwinCAT project, a PLC project.
pub const ARCHIVE_EXTENSIONS: &[&str] = &["tnzip", "tszip", "tpzip"];

/// The source as a folder, when it is one: on disk or held in memory.
fn folder_of<'a>(source: &Source<'a>) -> Option<Folder<'a>> {
    match source {
        Source::Folder { path } => Some(Folder::Disk(path)),
        Source::Files { name, files } => Some(Folder::Memory { name, files }),
        Source::File { .. } => None,
    }
}

/// Reads an archive as the project folder it holds.
fn read_archive(name: &str, bytes: &[u8], options: &ReadOptions) -> Result<Project, ReadError> {
    let limits = ZipLimits {
        max_entries: options.max_files,
        max_entry_bytes: options.max_file_bytes,
        max_total_bytes: options.max_expanded_bytes,
        ..ZipLimits::default()
    };
    let refused = |error: zip::ZipError| ReadError::refused(NAME, error.to_string());
    let files = zip::Archive::open(bytes, &limits)
        .and_then(|mut archive| archive.read_all())
        .map_err(refused)?;
    let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    project::read_folder(
        Folder::Memory {
            name,
            files: &files,
        },
        options,
    )
}

impl Reader for TwincatReader {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn extensions(&self) -> &'static [&'static str] {
        &[
            "tcpou", "tcdut", "tcgvl", "tcio", "tctto", "plcproj", "tsproj", "tnzip", "tszip",
            "tpzip",
        ]
    }

    fn sniff(&self, source: &Source<'_>) -> Sniff {
        if let Some(folder) = folder_of(source) {
            let Ok(entries) = folder.walk(&WalkLimits::default()) else {
                return Sniff::No;
            };
            let mut answer = Sniff::No;
            for entry in &entries {
                let extension = rung_safe::fs::extension(&entry.relative);
                if extension == "plcproj" || extension == "tsproj" {
                    return Sniff::Yes;
                }
                if project::OBJECT_EXTENSIONS.contains(&extension.as_str()) {
                    answer = Sniff::Maybe;
                }
            }
            return answer;
        }
        let extension = source.extension();
        if zip::is_zip(source.head(4)) {
            // What is inside decides; only the name says so before it is opened.
            return if ARCHIVE_EXTENSIONS.contains(&extension.as_str()) {
                Sniff::Yes
            } else {
                Sniff::No
            };
        }
        let head = head_text(source.head(4096));
        if head.contains("<TcPlcObject") || head.contains("<TcSmProject") {
            return Sniff::Yes;
        }
        if extension == "plcproj"
            && head.contains("<Project")
            && head.contains("/developer/msbuild/")
        {
            return Sniff::Yes;
        }
        if FILE_EXTENSIONS.contains(&extension.as_str()) {
            Sniff::Maybe
        } else {
            Sniff::No
        }
    }

    fn read(&self, source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError> {
        if let Some(folder) = folder_of(source) {
            return project::read_folder(folder, options);
        }
        let (name, bytes) = (source.name(), source.bytes().unwrap_or(&[]));
        if bytes.len() as u64 > options.max_file_bytes {
            return Err(ReadError::TooLarge {
                message: format!(
                    "{name} is larger than the limit of {} bytes",
                    options.max_file_bytes
                ),
            });
        }
        if zip::is_zip(bytes) {
            return read_archive(name, bytes, options);
        }
        let limits = xml_limits(options);
        let text = xml::decode(bytes, &limits).map_err(parse_error)?;
        let document = xml::parse(&text, &limits).map_err(parse_error)?;
        let root = document.root_element();
        match root.tag_name().name() {
            "TcPlcObject" => {
                let mut room = options.max_expanded_bytes;
                archive::admit_text_forms(root, name, &mut room)?;
                let mut project = new_project();
                let envelope = object::read(
                    root,
                    object::Origin {
                        file: name,
                        folder: None,
                    },
                    &mut project,
                )?;
                let (kind, object_name) = envelope.objects.first().cloned().unwrap_or_default();
                project.controller.name = object_name;
                project.source.export = ExportKind::Partial(kind);
                project.source.schema_version = envelope.file_version;
                project.source.software_version = envelope.product_version;
                Ok(project)
            }
            "Project" => project::plc_project_alone(root, name),
            "TcSmProject" => project::system_project_alone(root, name),
            other => {
                let shown: String = other.chars().take(40).collect();
                Err(ReadError::malformed(
                    NAME,
                    format!("the root element is {shown}, which is not a TwinCAT file"),
                ))
            }
        }
    }
}
