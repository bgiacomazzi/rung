//! TwinCAT project folders: the `.plcproj` that lists the PLC source files,
//! the files it lists, and the little that is read from a `.tsproj`.
//!
//! No path is ever built from a name found in a file. The folder is listed
//! with `rung_safe::fs::walk` (which does not follow symbolic links), and a
//! name from the project file is only used to pick one of the listed files.

use crate::archive::{child, elements, tag, text_of};
use crate::object::{self, Origin};
use crate::{new_project, parse_error, safe_error, xml_limits, NAME};
use rung_model::reader::{ReadError, ReadOptions};
use rung_model::{Config, Diagnostic, ExportKind, Location, Project};
use rung_safe::fs::{extension, parent, Folder, WalkEntry, WalkLimits};
use rung_safe::xml::{self, roxmltree::Node};
use std::collections::{BTreeSet, HashMap};

/// Extensions of the object files this reader reads, lower case.
pub(crate) const OBJECT_EXTENSIONS: &[&str] =
    &["tcpou", "tcdut", "tcgvl", "tcio", "tctto", "tctleo"];

/// The extension of a path in lower case, without the dot.
/// What a `.plcproj` says.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct PlcProject {
    pub name: Option<String>,
    /// Facts worth showing, never compared (versions, title, company).
    pub properties: Config,
    /// Library references and their parameters; compared.
    pub config: Config,
    /// `Compile` entries in file order, as written (backslash separators).
    pub sources: Vec<String>,
}

/// Reads a `.plcproj` (MSBuild XML) from its root element.
pub(crate) fn plc_project(root: Node<'_, '_>) -> Result<PlcProject, ReadError> {
    if tag(root) != "Project" {
        return Err(ReadError::malformed(
            NAME,
            "the root element of the PLC project file is not Project",
        ));
    }
    let mut project = PlcProject::default();
    for group in elements(root) {
        match tag(group) {
            "PropertyGroup" => {
                for property in elements(group) {
                    let key = tag(property);
                    let value = text_of(property).trim().to_string();
                    match key {
                        "Name" if !value.is_empty() => project.name = Some(value),
                        // `ProjectGuid` is given once, when the project is made:
                        // two projects with the same one began as one.
                        "Title" | "Company" | "Author" | "ProjectVersion" | "ProgramVersion"
                        | "DefaultNamespace" | "ProjectGuid"
                            if !value.is_empty() =>
                        {
                            project.properties.insert(key.to_string(), value);
                        }
                        // Other GUIDs, write options and editor state: not read.
                        _ => {}
                    }
                }
            }
            "ItemGroup" => {
                for item in elements(group) {
                    let Some(include) = item.attribute("Include").filter(|i| !i.is_empty()) else {
                        continue;
                    };
                    match tag(item) {
                        "Compile" => project.sources.push(include.to_string()),
                        "PlaceholderReference" | "LibraryReference" => {
                            library(item, include, &mut project.config)
                        }
                        // Folders, the .tmc and other items carry no logic.
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(project)
}

fn library(item: Node<'_, '_>, include: &str, config: &mut Config) {
    let resolution = child(item, "DefaultResolution")
        .map(|r| text_of(r).trim().to_string())
        .unwrap_or_default();
    config.insert(format!("library.{include}"), resolution);
    let Some(parameters) = child(item, "Parameters") else {
        return;
    };
    for parameter in elements(parameters).filter(|p| tag(*p) == "Parameter") {
        let key = child(parameter, "Key")
            .map(|k| text_of(k).trim().to_string())
            .unwrap_or_default();
        let value = child(parameter, "Value")
            .map(|v| text_of(v).trim().to_string())
            .unwrap_or_default();
        if !key.is_empty() {
            config.insert(format!("library.{include}.parameter.{key}"), value);
        }
    }
}

/// A `.plcproj` opened on its own: the reader was given the file's bytes and
/// cannot see the files it lists.
pub(crate) fn plc_project_alone(root: Node<'_, '_>, file_name: &str) -> Result<Project, ReadError> {
    let plc = plc_project(root)?;
    let mut project = new_project();
    project.source.export = ExportKind::Partial("PLC project file".into());
    project.controller.name = plc
        .name
        .clone()
        .unwrap_or_else(|| stem(file_name).to_string());
    project.controller.config = plc.config;
    project.source.properties = plc.properties;
    project.diagnose(Diagnostic::error(
        "sources-not-read",
        Location::file(file_name),
        format!(
            "This is the PLC project file only. The {} source file(s) it lists are not read: \
             open the folder that contains it instead.",
            plc.sources.len()
        ),
    ));
    Ok(project)
}

/// A `.tsproj` opened on its own.
pub(crate) fn system_project_alone(
    root: Node<'_, '_>,
    file_name: &str,
) -> Result<Project, ReadError> {
    let mut project = new_project();
    project.source.export = ExportKind::Partial("TwinCAT project file".into());
    project.controller.name = stem(file_name).to_string();
    system_project(root, file_name, &mut project);
    project.diagnose(Diagnostic::error(
        "sources-not-read",
        Location::file(file_name),
        "This is the TwinCAT project file only. PLC code is in the PLC project folder beside it: open the folder instead.",
    ));
    Ok(project)
}

fn stem(file_name: &str) -> &str {
    file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem)
}

/// Takes the TwinCAT version from a `.tsproj` and says what is not read.
fn system_project(root: Node<'_, '_>, file: &str, project: &mut Project) {
    if tag(root) != "TcSmProject" {
        project.diagnose(Diagnostic::warning(
            "unreadable-file",
            Location::file(file),
            "The root element of the TwinCAT project file is not TcSmProject; nothing was read from it.",
        ));
        return;
    }
    if let Some(version) = root.attribute("TcVersion").filter(|v| !v.is_empty()) {
        project.source.software_version = Some(version.to_string());
        project
            .source
            .properties
            .insert("TcVersion".into(), version.to_string());
    }
    project.diagnose(Diagnostic::info(
        "system-configuration-not-read",
        Location::file(file),
        "The system configuration in the TwinCAT project file (I/O, real-time settings, variable links) is not read or compared.",
    ));
}

/// Turns a `Compile Include` value into a path below the project folder with
/// `/` separators, or `None` when it is not a plain relative path.
fn listed_path(base: &str, include: &str) -> Option<String> {
    let mut parts: Vec<&str> = if base.is_empty() {
        Vec::new()
    } else {
        base.split('/').collect()
    };
    for part in include.split(['\\', '/']) {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') {
            return None;
        }
        parts.push(part);
    }
    Some(parts.join("/"))
}

/// Reads a project folder, from disk or from the files of an archive.
pub(crate) fn read_folder(folder: Folder<'_>, options: &ReadOptions) -> Result<Project, ReadError> {
    let limits = WalkLimits {
        max_files: options.max_files,
        max_depth: options.max_folder_depth,
    };
    let entries = folder.walk(&limits).map_err(safe_error)?;
    let mut project = new_project();
    project.controller.name = folder.name().to_string();

    let plc_files: Vec<&WalkEntry> = entries
        .iter()
        .filter(|e| extension(&e.relative) == "plcproj")
        .collect();
    let sources: Vec<(&WalkEntry, String)> = match plc_files.as_slice() {
        [] => {
            let found: Vec<(&WalkEntry, String)> = entries
                .iter()
                .filter(|e| OBJECT_EXTENSIONS.contains(&extension(&e.relative).as_str()))
                .map(|e| (e, parent(&e.relative).to_string()))
                .collect();
            if found.is_empty() {
                return Err(ReadError::unsupported(
                    NAME,
                    "the folder holds no PLC project file (.plcproj) and no TwinCAT source files (.TcPOU, .TcDUT, .TcGVL)",
                ));
            }
            project.source.export = ExportKind::Partial("folder without a PLC project file".into());
            project.diagnose(Diagnostic::info(
                "no-project-file",
                Location::project(),
                format!(
                    "The folder has no PLC project file (.plcproj), so every TwinCAT source file found in it was read ({}).",
                    found.len()
                ),
            ));
            found
        }
        [plc_file] => listed_sources(folder, plc_file, &entries, options, &mut project)?,
        several => {
            let names: Vec<&str> = several
                .iter()
                .take(8)
                .map(|e| parent(&e.relative))
                .collect();
            return Err(ReadError::unsupported(
                NAME,
                format!(
                    "the folder holds {} PLC projects; open one of their folders: {}",
                    several.len(),
                    names.join(", ")
                ),
            ));
        }
    };

    let system_files: Vec<&WalkEntry> = entries
        .iter()
        .filter(|e| extension(&e.relative) == "tsproj")
        .collect();
    if let [system_file] = system_files.as_slice() {
        match read_text(folder, system_file, options) {
            Ok(text) => match xml::parse(&text, &xml_limits(options)) {
                Ok(document) => {
                    system_project(document.root_element(), &system_file.relative, &mut project)
                }
                Err(error) => unreadable(
                    &mut project,
                    &system_file.relative,
                    &parse_error(error).to_string(),
                ),
            },
            Err(error) => unreadable(&mut project, &system_file.relative, &error.to_string()),
        }
    }

    let mut file_versions = BTreeSet::new();
    let mut product_versions = BTreeSet::new();
    let mut room = options.max_expanded_bytes;
    for (entry, shown_folder) in sources {
        let origin = Origin {
            file: &entry.relative,
            folder: Some(&shown_folder),
        };
        // Set when the file would not fit what the project may still expand
        // to. That ends the reading: the files after it would not fit either.
        let mut over = None;
        let result = read_text(folder, entry, options).and_then(|text| {
            let document = xml::parse(&text, &xml_limits(options)).map_err(parse_error)?;
            let root = document.root_element();
            if let Err(error) = crate::archive::admit_text_forms(root, &entry.relative, &mut room) {
                over = Some(error.clone());
                return Err(error);
            }
            object::read(root, origin, &mut project)
        });
        if let Some(error) = over {
            return Err(error);
        }
        match result {
            Ok(envelope) => {
                file_versions.extend(envelope.file_version);
                product_versions.extend(envelope.product_version);
            }
            Err(error) => unreadable(&mut project, &entry.relative, &error.to_string()),
        }
    }
    let only = |set: &BTreeSet<String>| {
        if set.len() == 1 {
            set.iter().next().cloned()
        } else {
            None
        }
    };
    project.source.schema_version = only(&file_versions);
    if project.source.software_version.is_none() {
        project.source.software_version = only(&product_versions);
    }
    Ok(project)
}

fn unreadable(project: &mut Project, file: &str, message: &str) {
    project.diagnose(Diagnostic::error(
        "unreadable-file",
        Location::file(file),
        format!("This file could not be read and is missing from the project shown: {message}"),
    ));
}

fn read_text(
    folder: Folder<'_>,
    entry: &WalkEntry,
    options: &ReadOptions,
) -> Result<String, ReadError> {
    let bytes = folder
        .read(entry, options.max_file_bytes)
        .map_err(safe_error)?;
    xml::decode(&bytes, &xml_limits(options)).map_err(parse_error)
}

/// Reads the `.plcproj` and picks the files it lists out of the folder listing.
fn listed_sources<'a>(
    folder: Folder<'_>,
    plc_file: &WalkEntry,
    entries: &'a [WalkEntry],
    options: &ReadOptions,
    project: &mut Project,
) -> Result<Vec<(&'a WalkEntry, String)>, ReadError> {
    let text = read_text(folder, plc_file, options)?;
    let document = xml::parse(&text, &xml_limits(options)).map_err(parse_error)?;
    let plc = plc_project(document.root_element())?;
    if let Some(name) = plc.name {
        project.controller.name = name;
    }
    project.controller.config = plc.config;
    project.source.properties = plc.properties;

    let base = parent(&plc_file.relative);
    let exact: HashMap<&str, &WalkEntry> =
        entries.iter().map(|e| (e.relative.as_str(), e)).collect();
    // Windows file names are not case sensitive; fall back to a match that
    // ignores ASCII case when it is the only one.
    let mut folded: HashMap<String, Vec<&WalkEntry>> = HashMap::new();
    for entry in entries {
        folded
            .entry(entry.relative.to_ascii_lowercase())
            .or_default()
            .push(entry);
    }

    let mut sources = Vec::new();
    let mut listed = BTreeSet::new();
    let mut missing = Vec::new();
    let mut refused = Vec::new();
    let mut other_kinds = 0usize;
    for include in &plc.sources {
        let Some(relative) = listed_path(base, include) else {
            refused.push(include.as_str());
            continue;
        };
        if !OBJECT_EXTENSIONS.contains(&extension(&relative).as_str()) {
            other_kinds += 1;
            continue;
        }
        let found = exact.get(relative.as_str()).copied().or_else(|| {
            match folded
                .get(&relative.to_ascii_lowercase())
                .map(Vec::as_slice)
            {
                Some([only]) => Some(*only),
                _ => None,
            }
        });
        match found {
            Some(entry) => {
                if listed.insert(entry.relative.as_str()) {
                    let folder = parent(&relative)
                        .strip_prefix(base)
                        .unwrap_or("")
                        .trim_matches('/')
                        .to_string();
                    sources.push((entry, folder));
                }
            }
            None => missing.push(include.as_str()),
        }
    }

    let sample = |names: &[&str]| {
        let mut text = names.iter().take(5).copied().collect::<Vec<_>>().join(", ");
        if names.len() > 5 {
            text.push_str(&format!(" and {} more", names.len() - 5));
        }
        text
    };
    if !refused.is_empty() {
        project.diagnose(Diagnostic::error(
            "unsafe-path",
            Location::file(&plc_file.relative),
            format!(
                "{} listed file(s) have a path that is not a plain path inside the project folder and were not read: {}.",
                refused.len(),
                sample(&refused)
            ),
        ));
    }
    if !missing.is_empty() {
        project.diagnose(Diagnostic::error(
            "missing-file",
            Location::file(&plc_file.relative),
            format!(
                "{} file(s) listed in the PLC project were not found and are missing from the project shown: {}.",
                missing.len(),
                sample(&missing)
            ),
        ));
    }
    if other_kinds > 0 {
        project.diagnose(Diagnostic::info(
            "objects-not-read",
            Location::file(&plc_file.relative),
            format!(
                "{other_kinds} listed file(s) are of kinds this reader does not read (visualisations, text lists and others)."
            ),
        ));
    }
    let prefix = if base.is_empty() {
        String::new()
    } else {
        format!("{base}/")
    };
    let unlisted = entries
        .iter()
        .filter(|e| e.relative.starts_with(&prefix))
        .filter(|e| OBJECT_EXTENSIONS.contains(&extension(&e.relative).as_str()))
        .filter(|e| !listed.contains(e.relative.as_str()))
        .count();
    if unlisted > 0 {
        project.diagnose(Diagnostic::info(
            "unlisted-files",
            Location::file(&plc_file.relative),
            format!("{unlisted} TwinCAT source file(s) in the folder are not listed in the PLC project and were not read."),
        ));
    }
    Ok(sources)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listed_paths_stay_inside() {
        assert_eq!(
            listed_path("", "POUs\\MAIN.TcPOU").as_deref(),
            Some("POUs/MAIN.TcPOU")
        );
        assert_eq!(
            listed_path("PLC", "DUTs/sub\\E.TcDUT").as_deref(),
            Some("PLC/DUTs/sub/E.TcDUT")
        );
        for bad in [
            "..\\secret.TcPOU",
            "POUs\\..\\..\\x.TcPOU",
            "C:\\x.TcPOU",
            "\\\\server\\x.TcPOU",
            "/etc/x.TcPOU",
            "a\\\\b.TcPOU",
            ".\\a.TcPOU",
            "",
        ] {
            assert_eq!(listed_path("PLC", bad), None, "{bad}");
        }
    }
}
