//! Folders: a TIA Portal Version Control Interface (VCI) workspace, or any
//! folder tree of exported files.
//!
//! A workspace is a plain directory with one file per object:
//!
//! ```text
//! .vci/workspace.vci.config                 <WorkspaceLanguage>en-US</WorkspaceLanguage>
//! CON100/.vci/workspace.vci.config          CON100 is the PLC
//! CON100/Program blocks/<group>/<Block>.xml
//! CON100/PLC data types/<group>/<Type>.xml
//! CON100/PLC tags/<Table>.xml
//! ```
//!
//! Folder names depend on the workspace language and the root may be the PLC
//! folder or the one above it, so nothing here relies on names or depth:
//! every file is read for what its content says it is. Files are read only
//! through the bounded helpers in `rung_safe::fs`; symbolic links are not
//! followed.

use crate::{sd, simaticml, source, NAME};
use rung_model::reader::{ReadError, ReadOptions, Sniff};
use rung_model::{
    Convention, DateKind, Diagnostic, ExportKind, FileDate, InstructionSet, Language, Location,
    Project, SourceFormat,
};
use rung_safe::fs::{extension, parent, Folder, WalkEntry, WalkLimits};
use rung_safe::xml::{self, XmlLimits};
use std::collections::{BTreeMap, BTreeSet};

const CONFIG_FILE: &str = ".vci/workspace.vci.config";

/// How much of a folder `sniff` is willing to look at.
const SNIFF_LIMITS: WalkLimits = WalkLimits {
    max_files: 5000,
    max_depth: 8,
};
const SNIFF_MAX_FILE_BYTES: u64 = 1024 * 1024;
const SNIFF_MAX_FILES_READ: usize = 3;

/// Is this folder ours? `Yes` for a VCI workspace, `Maybe` for a folder that
/// holds SimaticML or TIA Portal source files without the workspace marker.
pub(crate) fn sniff(folder: Folder<'_>) -> Sniff {
    if folder.read_relative(CONFIG_FILE, 64 * 1024).is_ok() {
        return Sniff::Yes;
    }
    let Ok(entries) = folder.walk(&SNIFF_LIMITS) else {
        return Sniff::No;
    };
    if entries.iter().any(|entry| is_config(&entry.relative)) {
        return Sniff::Yes;
    }
    if entries
        .iter()
        .any(|entry| matches!(extension(&entry.relative).as_str(), "s7dcl" | "scl"))
    {
        return Sniff::Maybe;
    }
    let candidates = entries
        .iter()
        .filter(|entry| extension(&entry.relative) == "xml" && entry.size <= SNIFF_MAX_FILE_BYTES)
        .take(SNIFF_MAX_FILES_READ);
    for entry in candidates {
        let Ok(bytes) = folder.read(entry, SNIFF_MAX_FILE_BYTES) else {
            continue;
        };
        if simaticml::looks_like(&crate::head_text(&bytes)) {
            return Sniff::Maybe;
        }
    }
    Sniff::No
}

fn is_config(relative: &str) -> bool {
    relative == CONFIG_FILE || relative.ends_with(&format!("/{CONFIG_FILE}"))
}

/// `<WorkspaceLanguage>en-US</WorkspaceLanguage>`.
fn workspace_language(config: &str) -> Option<String> {
    let after = config.split_once("<WorkspaceLanguage>")?.1;
    let value = after.split_once("</WorkspaceLanguage>")?.0.trim();
    let plausible = !value.is_empty()
        && value.len() <= 16
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    plausible.then(|| value.to_string())
}

/// Reads a folder into one project.
pub(crate) fn read(
    folder: Folder<'_>,
    options: &ReadOptions,
    table: &InstructionSet,
) -> Result<Project, ReadError> {
    let limits = WalkLimits {
        max_files: options.max_files,
        max_depth: options.max_folder_depth,
    };
    let entries = folder.walk(&limits).map_err(|error| match error {
        rung_safe::SafeError::Io { path, message } => ReadError::Io { path, message },
        other => ReadError::refused(NAME, other.to_string()),
    })?;

    // The workspace marker gives the language and says where the PLC is.
    let mut culture = None;
    let mut plc_folders: BTreeSet<&str> = BTreeSet::new();
    for entry in entries.iter().filter(|entry| is_config(&entry.relative)) {
        let plc = entry
            .relative
            .strip_suffix(CONFIG_FILE)
            .unwrap_or("")
            .trim_end_matches('/');
        if !plc.is_empty() {
            plc_folders.insert(plc);
        }
        if culture.is_none() {
            culture = folder
                .read(entry, 64 * 1024)
                .ok()
                .and_then(|bytes| xml::decode(&bytes, &XmlLimits::default()).ok())
                .and_then(|text| workspace_language(&text));
        }
    }
    let plc = match plc_folders.len() {
        1 => plc_folders.iter().next().copied(),
        _ => None,
    };

    let mut project = Project::new(SourceFormat::SiemensSimaticMl, Convention::Siemens, "");
    project.source.software = Some("TIA Portal".to_string());
    project.source.export = ExportKind::Full;
    let folder_name = folder.name();
    project.controller.name = plc
        .map(|path| path.rsplit('/').next().unwrap_or(path))
        .unwrap_or(folder_name)
        .to_string();
    if plc_folders.len() > 1 {
        project.diagnose(Diagnostic::info(
            "several-plcs",
            Location::project(),
            format!("The folder holds {} PLC folders. Their blocks are shown together; open one PLC folder to see it alone.", plc_folders.len()),
        ));
    }

    let by_path: BTreeMap<&str, &WalkEntry> = entries
        .iter()
        .map(|entry| (entry.relative.as_str(), entry))
        .collect();
    let mut walk = Walk {
        folder,
        options,
        table,
        culture: culture.as_deref(),
        budget: options.max_expanded_bytes,
        project,
        versions: BTreeSet::new(),
        schemas: BTreeSet::new(),
        other: BTreeMap::new(),
        counts: Counts::default(),
        exported: Newest::default(),
    };
    for entry in &entries {
        if entry.relative.split('/').any(|part| part == ".vci") {
            continue;
        }
        let directory = parent(&entry.relative);
        let shown_folder = match plc {
            Some(plc) => directory
                .strip_prefix(plc)
                .map(|rest| rest.trim_start_matches('/'))
                .unwrap_or(directory),
            None => directory,
        };
        let shown_folder = (!shown_folder.is_empty()).then_some(shown_folder);
        walk.file(entry, shown_folder, &by_path);
    }
    walk.finish()
}

#[derive(Default)]
struct Counts {
    simaticml: usize,
    source: usize,
    sd: usize,
}

struct Walk<'a> {
    folder: Folder<'a>,
    options: &'a ReadOptions,
    table: &'a InstructionSet,
    culture: Option<&'a str>,
    /// Bytes still allowed to be read from the folder in total.
    budget: u64,
    project: Project,
    versions: BTreeSet<String>,
    schemas: BTreeSet<String>,
    /// Files not read, counted by extension.
    other: BTreeMap<String, usize>,
    counts: Counts,
    exported: Newest,
}

/// The newest export date among the files of a folder.
///
/// Each exported file states when it was written, and the files of one
/// folder are written at different times. The folder as a whole gets the
/// newest of them, and only when every date met could be placed in time:
/// with one that cannot be, which is newest is not known.
#[derive(Default)]
struct Newest {
    newest: Option<(i64, FileDate)>,
    unplaced: bool,
}

impl Newest {
    fn add(&mut self, written: String) {
        let date = FileDate::new(
            DateKind::Exported,
            format!("newest {}", crate::EXPORT_DATE),
            written,
        );
        match date.time.and_then(|time| time.instant()) {
            Some(instant)
                if self
                    .newest
                    .as_ref()
                    .is_none_or(|(newest, _)| instant > *newest) =>
            {
                self.newest = Some((instant, date))
            }
            Some(_) => {}
            None => self.unplaced = true,
        }
    }

    fn dates(self) -> Vec<FileDate> {
        if self.unplaced {
            return Vec::new();
        }
        self.newest.into_iter().map(|(_, date)| date).collect()
    }
}

impl Walk<'_> {
    fn skip(&mut self, entry: &WalkEntry) {
        let ext = extension(&entry.relative);
        *self
            .other
            .entry(if ext.is_empty() {
                "no extension".to_string()
            } else {
                format!(".{ext}")
            })
            .or_default() += 1;
    }

    fn failed(&mut self, entry: &WalkEntry, message: String) {
        self.project.diagnose(Diagnostic::error(
            "file-not-read",
            Location::file(entry.relative.clone()),
            format!("{} could not be read: {message}", entry.relative),
        ));
    }

    /// The file's bytes, or `None` after recording why not.
    fn bytes(&mut self, entry: &WalkEntry) -> Option<Vec<u8>> {
        if entry.size > self.budget {
            self.failed(
                entry,
                "the folder holds more data than the reading limit allows".to_string(),
            );
            return None;
        }
        match self
            .folder
            .read(entry, self.options.max_file_bytes.min(self.budget))
        {
            Ok(bytes) => {
                self.budget = self.budget.saturating_sub(bytes.len() as u64);
                Some(bytes)
            }
            Err(error) => {
                self.failed(entry, error.to_string());
                None
            }
        }
    }

    fn decode(&mut self, entry: &WalkEntry, bytes: &[u8]) -> Option<String> {
        match xml::decode(bytes, &XmlLimits::default()) {
            Ok(text) => Some(text),
            Err(error) => {
                self.failed(entry, error.to_string());
                None
            }
        }
    }

    /// The file as text, or `None` after recording why not.
    fn text(&mut self, entry: &WalkEntry) -> Option<String> {
        let bytes = self.bytes(entry)?;
        self.decode(entry, &bytes)
    }

    fn file(
        &mut self,
        entry: &WalkEntry,
        folder: Option<&str>,
        by_path: &BTreeMap<&str, &WalkEntry>,
    ) {
        let ext = extension(&entry.relative);
        match ext.as_str() {
            "xml" => {
                let Some(text) = self.text(entry) else { return };
                if !simaticml::looks_like(text.get(..floor_boundary(&text, 4096)).unwrap_or(&text))
                {
                    self.skip(entry);
                    return;
                }
                let settings = simaticml::Settings {
                    file: Some(&entry.relative),
                    culture: self.culture,
                    folder,
                };
                match simaticml::load(&text, &settings, self.table) {
                    Ok(loaded) => {
                        self.counts.simaticml += 1;
                        self.versions.extend(loaded.engineering);
                        self.schemas.extend(loaded.schemas);
                        self.project.source.omitted.timestamps += loaded.timestamps;
                        if let Some(created) = loaded.created {
                            self.exported.add(created);
                        }
                        self.project.controller.programs.extend(loaded.programs);
                        self.project.controller.data_types.extend(loaded.data_types);
                        self.project.controller.tags.extend(loaded.tags);
                        self.project.diagnostics.extend(loaded.diagnostics);
                    }
                    Err(error) => self.failed(entry, error.to_string()),
                }
            }
            "scl" | "awl" | "stl" | "db" | "udt" => {
                let Some(bytes) = self.bytes(entry) else {
                    return;
                };
                // `.db` is also what other tools call their database files.
                if ext == "db" && !source::looks_like(&crate::head_text(&bytes)) {
                    self.skip(entry);
                    return;
                }
                let Some(text) = self.decode(entry, &bytes) else {
                    return;
                };
                let loaded =
                    source::load(&text, source_language(&ext), Some(&entry.relative), folder);
                if loaded.programs.is_empty() && loaded.data_types.is_empty() {
                    self.failed(entry, "no block was found in it".to_string());
                    return;
                }
                self.counts.source += 1;
                self.project.controller.programs.extend(loaded.programs);
                self.project.controller.data_types.extend(loaded.data_types);
                self.project.diagnostics.extend(loaded.diagnostics);
            }
            "s7dcl" => {
                let Some(text) = self.text(entry) else { return };
                let resource_path = format!(
                    "{}.s7res",
                    entry
                        .relative
                        .strip_suffix(".s7dcl")
                        .unwrap_or(&entry.relative)
                );
                let resources = by_path
                    .get(resource_path.as_str())
                    .and_then(|resource| self.text(resource))
                    .map(|text| sd::parse_resources(&text));
                let loaded = sd::load(
                    &text,
                    resources.as_ref(),
                    self.culture,
                    Some(&entry.relative),
                    folder,
                );
                if loaded.programs.is_empty() && loaded.data_types.is_empty() {
                    self.failed(entry, "no block was found in it".to_string());
                    return;
                }
                self.counts.sd += 1;
                self.project.controller.programs.extend(loaded.programs);
                self.project.controller.data_types.extend(loaded.data_types);
                self.project.diagnostics.extend(loaded.diagnostics);
            }
            // Read together with the `.s7dcl` file of the same name.
            "s7res" => {
                let partner = format!(
                    "{}.s7dcl",
                    entry
                        .relative
                        .strip_suffix(".s7res")
                        .unwrap_or(&entry.relative)
                );
                if !by_path.contains_key(partner.as_str()) {
                    self.skip(entry);
                }
            }
            _ => self.skip(entry),
        }
    }

    fn finish(mut self) -> Result<Project, ReadError> {
        let read = self.counts.simaticml + self.counts.source + self.counts.sd;
        if read == 0 {
            return Err(ReadError::unsupported(
                NAME,
                "the folder holds no SimaticML export, TIA Portal source file or SIMATIC SD file",
            ));
        }
        if self.counts.simaticml == 0 {
            self.project.source.format = if self.counts.sd == 0 {
                SourceFormat::SiemensSource
            } else {
                SourceFormat::Other(crate::SD_FORMAT.to_string())
            };
        }
        if self.counts.sd > 0 {
            self.project.diagnose(crate::sd_notice(Location::project()));
        }
        self.project.source.dates = std::mem::take(&mut self.exported).dates();
        let versions: Vec<&str> = self.versions.iter().map(String::as_str).collect();
        if !versions.is_empty() {
            self.project.source.software_version = Some(versions.join(", "));
        }
        for version in &versions {
            if let Some(diagnostic) = crate::unknown_version(version) {
                self.project.diagnose(diagnostic);
            }
        }
        if !self.schemas.is_empty() {
            self.project.source.schema_version =
                Some(self.schemas.iter().cloned().collect::<Vec<_>>().join(", "));
        }
        if !self.other.is_empty() {
            let total: usize = self.other.values().sum();
            let kinds: Vec<String> = self
                .other
                .iter()
                .take(12)
                .map(|(ext, count)| format!("{count} {ext}"))
                .collect();
            self.project.diagnose(Diagnostic::info(
                "files-not-read",
                Location::project(),
                format!("{total} file(s) in the folder are not TIA Portal blocks, types or tag tables and were not read ({}).", kinds.join(", ")),
            ));
        }
        Ok(self.project)
    }
}

/// The language of code in a source file with this extension.
pub(crate) fn source_language(extension: &str) -> Language {
    match extension {
        "awl" | "stl" => Language::InstructionList,
        _ => Language::StructuredText,
    }
}

/// The largest index not above `max` that is a character boundary.
pub(crate) fn floor_boundary(text: &str, max: usize) -> usize {
    let mut index = max.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_config() {
        assert!(is_config(".vci/workspace.vci.config"));
        assert!(is_config("CON100/.vci/workspace.vci.config"));
        assert!(!is_config("CON100/x.vci/workspace.vci.config.bak"));
        assert_eq!(extension("a/b/Block.XML"), "xml");
        assert_eq!(extension("a.b/.hidden"), "");
        assert_eq!(parent("a/b/c.xml"), "a/b");
        assert_eq!(parent("c.xml"), "");
        assert_eq!(
            workspace_language("\u{feff}<WorkspaceLanguage>en-US</WorkspaceLanguage>").as_deref(),
            Some("en-US")
        );
        assert_eq!(
            workspace_language("<WorkspaceLanguage>../../etc</WorkspaceLanguage>"),
            None
        );
        assert_eq!(workspace_language("nothing"), None);
        assert_eq!(floor_boundary("aé", 2), 1);
    }

    #[test]
    fn a_folder_gets_the_newest_export_date_of_its_files() {
        let mut newest = Newest::default();
        assert!(Newest::default().dates().is_empty());
        for written in [
            "2022-04-18T16:31:00.6078216Z",
            "2024-09-03T16:17:04.5561184Z",
            "2024-09-03T18:01:16.173304+02:00",
        ] {
            newest.add(written.to_string());
        }
        let dates = newest.dates();
        assert_eq!(dates.len(), 1);
        assert_eq!(dates[0].kind, DateKind::Exported);
        assert_eq!(dates[0].name, "newest DocumentInfo Created");
        assert_eq!(dates[0].written, "2024-09-03T16:17:04.5561184Z");
        assert_eq!(dates[0].time.unwrap().to_string(), "2024-09-03T16:17:04Z");
    }

    #[test]
    fn one_date_that_cannot_be_placed_leaves_the_folder_without_a_date() {
        for odd in ["soon", "", "2024-09-03T16:17:04"] {
            let mut newest = Newest::default();
            newest.add("2022-04-18T16:31:00Z".to_string());
            newest.add(odd.to_string());
            newest.add("2023-04-18T16:31:00Z".to_string());
            assert!(newest.dates().is_empty(), "{odd:?}");
        }
    }
}
