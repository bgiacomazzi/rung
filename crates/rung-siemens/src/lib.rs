//! Reader for Siemens TIA Portal files: SimaticML block exports, external
//! source text, SIMATIC SD text and Version Control Interface workspaces.
//!
//! | Input | What comes out |
//! |---|---|
//! | SimaticML `.xml` (Openness export, VCI workspace file) | Blocks with their interface; LAD networks as series/parallel trees; SCL networks as text rebuilt from tokens; FBD, GRAPH and anything not understood as opaque blocks with a diagnostic; PLC data types; tag tables |
//! | `.scl`, `.awl` / `.stl`, `.db`, `.udt` | One block per `FUNCTION_BLOCK` ... section, declaration and body as text; a statement list body as networks of lines |
//! | `.s7dcl` (+ `.s7res`) | Blocks split into networks, each kept as text; ladder is not drawn |
//! | A folder | Every file above, as one project |
//!
//! # Rules this reader keeps
//!
//! * An operand or a network that is not understood is never guessed: the
//!   network becomes an [`rung_model::OpaqueBlock`] and a diagnostic says why.
//! * `ID` and `UId` counters, export dates, compile state and the namespace
//!   version are left out, so two exports of the same logic compare equal.
//! * Hostile input gives an error or diagnostics, never a panic.

mod access;
mod flgnet;
mod instructions;
mod interface;
mod ladder;
mod mltext;
mod opaque;
mod scl;
mod sd;
mod simaticml;
mod source;
mod stl;
#[cfg(test)]
mod testnet;
mod vci;
mod xmlutil;

use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{
    Convention, DateKind, Diagnostic, ExportKind, FileDate, Location, Project, SourceFormat,
};
use rung_safe::xml::{self, XmlLimits};

/// Reader name used in errors.
pub(crate) const NAME: &str = "Siemens TIA Portal";

/// Where an Openness export keeps the moment it was written.
pub(crate) const EXPORT_DATE: &str = "DocumentInfo Created";

/// [`SourceFormat::Other`] name for SIMATIC SD files.
pub(crate) const SD_FORMAT: &str = "Siemens SIMATIC SD";

/// Every reader this crate provides, for the registry in `rung-formats`.
pub fn readers() -> Vec<Box<dyn Reader>> {
    vec![Box::new(SiemensReader)]
}

/// The TIA Portal versions the SimaticML reader knows. Files from
/// other versions are read the same way and get an `untested-version`
/// diagnostic.
pub const KNOWN_VERSIONS: [&str; 2] = simaticml::KNOWN_VERSIONS;

/// Reader for Siemens SimaticML, external source text, SIMATIC SD text and
/// VCI workspace folders.
#[derive(Debug, Clone, Copy, Default)]
pub struct SiemensReader;

/// What kind of file a name and its first bytes say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileKind {
    SimaticMl,
    SourceText,
    SimaticSd,
}

/// The first bytes of a file as text, for sniffing. Handles the UTF-8 and
/// UTF-16 byte order marks; undecodable bytes become replacement characters.
pub(crate) fn head_text(bytes: &[u8]) -> String {
    let head = bytes.get(..bytes.len().min(4096)).unwrap_or(bytes);
    let utf16 = |unit: fn([u8; 2]) -> u16, rest: &[u8]| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| unit([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = head.strip_prefix(&[0xff, 0xfe]) {
        utf16(u16::from_le_bytes, rest)
    } else if let Some(rest) = head.strip_prefix(&[0xfe, 0xff]) {
        utf16(u16::from_be_bytes, rest)
    } else {
        String::from_utf8_lossy(head)
            .trim_start_matches('\u{feff}')
            .to_string()
    }
}

/// The source as a folder, when it is one: on disk or held in memory.
fn folder_of<'a>(source: &Source<'a>) -> Option<rung_safe::fs::Folder<'a>> {
    match source {
        Source::Folder { path } => Some(rung_safe::fs::Folder::Disk(path)),
        Source::Files { name, files } => Some(rung_safe::fs::Folder::Memory { name, files }),
        Source::File { .. } => None,
    }
}

fn file_kind(source: &Source<'_>) -> (Option<FileKind>, Sniff) {
    let head = head_text(source.head(4096));
    if simaticml::looks_like(&head) {
        return (Some(FileKind::SimaticMl), Sniff::Yes);
    }
    match source.extension().as_str() {
        "scl" | "awl" | "stl" | "udt" => (
            Some(FileKind::SourceText),
            if source::looks_like(&head) {
                Sniff::Yes
            } else {
                Sniff::Maybe
            },
        ),
        // Many tools call their database files `.db`; only content decides.
        "db" if source::looks_like(&head) => (Some(FileKind::SourceText), Sniff::Yes),
        "s7dcl" => (
            Some(FileKind::SimaticSd),
            if sd::looks_like(&head) {
                Sniff::Yes
            } else {
                Sniff::Maybe
            },
        ),
        _ => (None, Sniff::No),
    }
}

/// The diagnostic for a TIA Portal version outside [`KNOWN_VERSIONS`].
pub(crate) fn unknown_version(version: &str) -> Option<Diagnostic> {
    if KNOWN_VERSIONS.contains(&version) {
        return None;
    }
    Some(Diagnostic::warning(
        "untested-version",
        Location::project(),
        format!(
            "This was exported from TIA Portal {version}. That version is outside what this reader knows, so treat what is shown as best-effort."
        ),
    ))
}

/// The standing notice on every project that holds SIMATIC SD files.
pub(crate) fn sd_notice(location: Location) -> Diagnostic {
    Diagnostic::warning(
        "sd-best-effort",
        location,
        "SIMATIC SD files (.s7dcl) are read in a limited way: declarations and networks are kept and compared as text, variables are not listed, and ladder is not drawn.",
    )
}

impl Reader for SiemensReader {
    fn id(&self) -> &'static str {
        "siemens"
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["xml", "scl", "awl", "stl", "db", "udt", "s7dcl"]
    }

    fn sniff(&self, source: &Source<'_>) -> Sniff {
        match folder_of(source) {
            Some(folder) => vci::sniff(folder),
            None => file_kind(source).1,
        }
    }

    fn read(&self, source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError> {
        let table = instructions::table();
        if let Some(folder) = folder_of(source) {
            return vci::read(folder, options, &table);
        }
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
        let Some(kind) = file_kind(source).0 else {
            return Err(ReadError::Unrecognised {
                name: source.name().to_string(),
            });
        };
        let text = xml::decode(bytes, &XmlLimits::default())
            .map_err(|error| ReadError::refused(NAME, error.to_string()))?;
        match kind {
            FileKind::SimaticMl => read_simaticml(&text, &table),
            FileKind::SourceText => read_source_text(&text, &source.extension()),
            FileKind::SimaticSd => read_sd(&text),
        }
    }
}

fn read_simaticml(text: &str, table: &rung_model::InstructionSet) -> Result<Project, ReadError> {
    let loaded = simaticml::load(text, &simaticml::Settings::default(), table)?;
    if loaded.kinds.is_empty() {
        return Err(ReadError::unsupported(
            NAME,
            "the file holds no block, PLC data type or tag table",
        ));
    }
    let mut project = Project::new(SourceFormat::SiemensSimaticMl, Convention::Siemens, "");
    project.source.software = Some("TIA Portal".to_string());
    project.source.software_version = loaded.engineering.clone();
    if !loaded.schemas.is_empty() {
        project.source.schema_version = Some(
            loaded
                .schemas
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    project.source.export = ExportKind::Partial(loaded.kinds.join(", "));
    project.source.omitted.timestamps = loaded.timestamps;
    project.source.properties = loaded.properties;
    // An Openness export states one date: when the document was written.
    project.source.dates = loaded
        .created
        .into_iter()
        .map(|created| FileDate::new(DateKind::Exported, EXPORT_DATE, created))
        .collect();
    project.controller.programs = loaded.programs;
    project.controller.data_types = loaded.data_types;
    project.controller.tags = loaded.tags;
    project.diagnostics = loaded.diagnostics;
    match loaded.engineering.as_deref() {
        Some(version) => project.diagnostics.extend(unknown_version(version)),
        None => project.diagnose(Diagnostic::warning(
            "untested-version",
            Location::project(),
            "The file does not say which TIA Portal version exported it, so treat what is shown as best-effort.",
        )),
    }
    Ok(project)
}

fn read_source_text(text: &str, extension: &str) -> Result<Project, ReadError> {
    let loaded = source::load(text, vci::source_language(extension), None, None);
    if loaded.programs.is_empty() && loaded.data_types.is_empty() {
        return Err(ReadError::malformed(
            NAME,
            "no block was found: the file has no FUNCTION_BLOCK, FUNCTION, ORGANIZATION_BLOCK, DATA_BLOCK or TYPE line",
        ));
    }
    let mut project = Project::new(SourceFormat::SiemensSource, Convention::Siemens, "");
    project.source.software = Some("TIA Portal".to_string());
    project.source.export = ExportKind::Partial("source file".to_string());
    project.controller.programs = loaded.programs;
    project.controller.data_types = loaded.data_types;
    project.diagnostics = loaded.diagnostics;
    Ok(project)
}

fn read_sd(text: &str) -> Result<Project, ReadError> {
    let loaded = sd::load(text, None, None, None, None);
    if loaded.programs.is_empty() && loaded.data_types.is_empty() {
        return Err(ReadError::malformed(
            NAME,
            "no block was found in the SIMATIC SD file",
        ));
    }
    let mut project = Project::new(
        SourceFormat::Other(SD_FORMAT.to_string()),
        Convention::Siemens,
        "",
    );
    project.source.software = Some("TIA Portal".to_string());
    project.source.export = ExportKind::Partial("SIMATIC SD file".to_string());
    project.controller.programs = loaded.programs;
    project.controller.data_types = loaded.data_types;
    project.diagnostics = loaded.diagnostics;
    project.diagnose(sd_notice(Location::project()));
    project.diagnose(Diagnostic::info(
        "sd-titles-need-folder",
        Location::project(),
        "Network titles of a SIMATIC SD file are in the .s7res file beside it. Open the folder to see them.",
    ));
    Ok(project)
}
