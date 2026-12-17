//! Naming vendor project files Rung does not read where they are.
//!
//! Someone who drops a STEP 7 project on Rung, or an archive with a
//! CODESYS project somewhere inside it, should be told that it is one,
//! which version when a plain part of the file says so, and what to do
//! instead. "Unknown file" helps nobody. A TIA Portal project is found the
//! same way; `rung-tia` reads it from its data file, and what is left for
//! this module is the project file met without its data. (A CODESYS
//! project file given on its own is read by `rung-codesys`.)
//!
//! Nothing here reads the vendor's data. A TIA Portal project is known by
//! the name of its project file (`Line4.ap19`) or of its data file
//! (`System/PEData.plf`); a CODESYS V3 project is a zip whose members are
//! `<guid>.meta` and `<guid>.object` pairs beside a string table.

use rung_model::reader::ReadError;
use rung_safe::fs::{extension, parent};

/// A vendor project file that is recognised by its name. Most are not
/// read. A TIA Portal project is read from its data file; one met here
/// without it (the project file alone) is named and the error says where
/// the data is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Native {
    /// The product, with its version when known (`Siemens TIA Portal V15.1`).
    pub product: String,
    /// What to do instead, as a sentence.
    pub advice: &'static str,
    /// Why it is not read, as a sentence.
    pub why: &'static str,
}

const NOT_YET: &str = "Rung does not read these project files yet.";
const NOT_INSIDE: &str =
    "Rung reads a CODESYS project file given on its own, not one inside another archive.";
/// A TIA Portal project met here is one without its data.
const TIA_NO_DATA: &str = "The project's data is not in this file.";

const TIA_ADVICE: &str = "Rung reads a TIA Portal project from its folder (the one that holds this file and System/PEData.plf) or from a .zap archive of it: open one of those. V11 and V12 projects are not read; for those, export the blocks from TIA Portal (SimaticML, or a version control workspace) and open the export.";
const STEP7_ADVICE: &str =
    "Generate sources from the blocks in STEP 7 (.awl, .scl) and open those.";
const CODESYS_ADVICE: &str = "Export the project from CODESYS as PLCopen XML and open the export.";
const CODESYS_INSIDE_ADVICE: &str = "Take the project file out of the archive and open it.";

impl Native {
    /// The format name as a list shows it.
    pub(crate) fn label(&self) -> String {
        if self.is_tia() {
            return format!("{} project (its data file is not here)", self.product);
        }
        if self.why == NOT_INSIDE {
            return format!(
                "{} project (open the project file on its own)",
                self.product
            );
        }
        format!("{} project (not read yet)", self.product)
    }

    /// The error for someone who asked to open it.
    pub(crate) fn error(&self, name: &str) -> ReadError {
        let shown: String = name.chars().take(80).collect();
        ReadError::unsupported(
            &self.product,
            format!(
                "{shown} is a {} project. {} {}",
                self.product, self.why, self.advice
            ),
        )
    }
}

/// The extension of a name in lower case, without the dot.
/// `ap15_1` and `zap15_1` give `15.1`; `ap19` gives `19`. `None` for any
/// other extension.
fn tia_version(extension: &str) -> Option<String> {
    let digits = extension
        .strip_prefix("zap")
        .or_else(|| extension.strip_prefix("ap"))?;
    let numeric = |text: &str| {
        !text.is_empty() && text.len() <= 2 && text.bytes().all(|b| b.is_ascii_digit())
    };
    match digits.split_once('_') {
        Some((major, minor)) if numeric(major) && numeric(minor) => {
            Some(format!("{major}.{minor}"))
        }
        None if numeric(digits) => Some(digits.to_string()),
        _ => None,
    }
}

/// True for the extension of a TIA Portal project file (`ap13` to `ap21`,
/// `ap15_1`), not of an archive.
pub(crate) fn is_tia_project_file(extension: &str) -> bool {
    !extension.starts_with("zap") && tia_version(extension).is_some()
}

impl Native {
    /// True for a TIA Portal project.
    pub(crate) fn is_tia(&self) -> bool {
        self.product.starts_with("Siemens TIA Portal")
    }
}

fn tia(version: Option<String>) -> Native {
    let product = match version {
        Some(version) => format!("Siemens TIA Portal V{version}"),
        None => "Siemens TIA Portal".to_string(),
    };
    Native {
        product,
        advice: TIA_ADVICE,
        why: TIA_NO_DATA,
    }
}

/// A CODESYS project that sits where it is not read: deeper in an archive.
pub(crate) fn codesys_inside() -> Native {
    codesys(None)
}

fn codesys(device_version: Option<String>) -> Native {
    let product = match device_version {
        Some(version) => format!("CODESYS V3 (device version {version})"),
        None => "CODESYS V3".to_string(),
    };
    Native {
        product,
        advice: CODESYS_INSIDE_ADVICE,
        why: NOT_INSIDE,
    }
}

/// A file given on its own that is not a zip: what its name, and for the
/// TIA Portal data file its first bytes, say it is.
pub(crate) fn of_file(name: &str, head: &[u8]) -> Option<Native> {
    let extension = extension(name);
    if let Some(version) = tia_version(&extension) {
        return Some(tia(Some(version)));
    }
    let binary = head.contains(&0);
    match extension.as_str() {
        // The data file of a TIA Portal project starts 40 00 00 00 or 40 00 01 00.
        "plf" if head.starts_with(&[0x40, 0, 0, 0]) || head.starts_with(&[0x40, 0, 1, 0]) => {
            Some(tia(None))
        }
        "s7p" => Some(Native {
            product: "Siemens STEP 7".to_string(),
            advice: STEP7_ADVICE,
            why: NOT_YET,
        }),
        // A CODESYS V3 project in either of its containers is read (or
        // reported) by its reader before this is asked; what is left is
        // some other binary file with the name. A zip is the reader's.
        "project" | "projectarchive" if binary && !rung_safe::zip::is_zip(head) => Some(Native {
            product: "CODESYS V3".to_string(),
            advice: CODESYS_ADVICE,
            why: NOT_YET,
        }),
        // Other tools use .pro for text files; a CODESYS V2.3 project is binary.
        "pro" if binary => Some(Native {
            product: "CODESYS V2.3".to_string(),
            advice: CODESYS_ADVICE,
            why: NOT_YET,
        }),
        _ => None,
    }
}

/// A vendor project among the names of an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Held {
    /// The folder inside the archive that is the project (empty for the
    /// archive itself), with `/` separators.
    pub folder: String,
    /// What it is.
    pub native: Native,
}

const STRING_TABLE: &str = "__shared_data_storage_string_table__.auxiliary";
const DEVICES: &str = "devicesmetainformation.auxiliary";

/// The vendor projects among `names` (entry names with `/` separators).
/// `read` hands back a small member by name, for the one plain-text part
/// that may carry a version; it may refuse.
pub(crate) fn held(names: &[&str], mut read: impl FnMut(&str) -> Option<Vec<u8>>) -> Vec<Held> {
    let mut found: Vec<Held> = Vec::new();
    for name in names {
        let base = name.rsplit('/').next().unwrap_or(name);
        let folder = parent(name);
        let extension = extension(name);
        let native = if let Some(version) =
            tia_version(&extension).filter(|_| !extension.starts_with("zap"))
        {
            Some((folder, tia(Some(version))))
        } else if base.eq_ignore_ascii_case("PEData.plf") {
            // The data file sits in System/ below the project folder.
            let project = if folder
                .rsplit('/')
                .next()
                .is_some_and(|last| last.eq_ignore_ascii_case("System"))
            {
                parent(folder)
            } else {
                folder
            };
            Some((project, tia(None)))
        } else if base == STRING_TABLE {
            let devices = if folder.is_empty() {
                DEVICES.to_string()
            } else {
                format!("{folder}/{DEVICES}")
            };
            let version = names
                .contains(&devices.as_str())
                .then(|| read(&devices))
                .flatten();
            Some((folder, codesys(version.as_deref().and_then(device_version))))
        } else {
            None
        };
        let Some((folder, native)) = native else {
            continue;
        };
        match found.iter_mut().find(|held| held.folder == folder) {
            // The project file names the version; the data file does not.
            Some(held) if native.product.len() > held.native.product.len() => held.native = native,
            Some(_) => {}
            None => found.push(Held {
                folder: folder.to_string(),
                native,
            }),
        }
    }
    found
}

/// The first `DeviceVersion` in the devices member of a CODESYS project,
/// written as an attribute or as an element, when it looks like a version.
fn device_version(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let after = text.split_once("DeviceVersion")?.1;
    let value = match after.strip_prefix("=\"") {
        Some(rest) => rest.split_once('"')?.0,
        None => after.strip_prefix('>')?.split_once('<')?.0,
    };
    let value = value.trim();
    let plausible = !value.is_empty()
        && value.len() <= 32
        && value.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    plausible.then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tia_versions_come_from_the_extension() {
        assert_eq!(tia_version("ap15_1").as_deref(), Some("15.1"));
        assert_eq!(tia_version("zap19").as_deref(), Some("19"));
        assert_eq!(tia_version("ap13").as_deref(), Some("13"));
        for other in ["ap", "apx", "ap1_", "ap123", "app", "zip", "ap15_1_2", ""] {
            assert_eq!(tia_version(other), None, "{other}");
        }
    }

    #[test]
    fn files_given_alone_are_named() {
        let named = |name: &str, head: &[u8]| of_file(name, head).map(|native| native.product);
        assert_eq!(
            named("Line4.ap15_1", b"<?xml").as_deref(),
            Some("Siemens TIA Portal V15.1")
        );
        assert_eq!(
            named("PEData.plf", &[0x40, 0, 0, 0, 1]).as_deref(),
            Some("Siemens TIA Portal")
        );
        assert_eq!(named("other.plf", b"text"), None);
        assert_eq!(named("Old.s7p", b"").as_deref(), Some("Siemens STEP 7"));
        assert_eq!(
            named("Mixer.pro", &[1, 0, 2]).as_deref(),
            Some("CODESYS V2.3")
        );
        assert_eq!(named("app.pro", b"QT += core"), None);
        assert_eq!(
            named("Line.project", &[0, 1]).as_deref(),
            Some("CODESYS V3")
        );
        assert_eq!(named("Line.project", b"PK\x03\x04\0\0"), None);
        assert_eq!(named("notes.txt", b"hello"), None);
        let error = of_file("Line4.ap19", b"")
            .unwrap()
            .error("Line4.ap19")
            .to_string();
        assert!(
            error.contains("TIA Portal V19 project") && error.contains("SimaticML"),
            "{error}"
        );
    }

    #[test]
    fn projects_inside_an_archive_are_found_by_their_member_names() {
        let names = [
            "Line4/Line4.ap19",
            "Line4/System/PEData.plf",
            "Line4/System/PEData.idx",
            "readme.txt",
        ];
        let found = held(&names, |_| None);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].folder.as_str(), found[0].native.product.as_str()),
            ("Line4", "Siemens TIA Portal V19")
        );

        let names = ["a.meta", "a.object", STRING_TABLE, DEVICES];
        let devices =
            |_: &str| Some(b"<Device><DeviceVersion>3.5.21.50</DeviceVersion></Device>".to_vec());
        let found = held(&names, devices);
        assert_eq!(found[0].folder, "");
        assert_eq!(
            found[0].native.product,
            "CODESYS V3 (device version 3.5.21.50)"
        );
        let attribute = |_: &str| Some(b"<Device DeviceVersion=\"3.5.19.0\"/>".to_vec());
        assert_eq!(
            held(&names, attribute)[0].native.product,
            "CODESYS V3 (device version 3.5.19.0)"
        );
        let hostile = |_: &str| Some(b"<DeviceVersion>\x1b[2J<script></DeviceVersion>".to_vec());
        assert_eq!(held(&names, hostile)[0].native.product, "CODESYS V3");
    }
}
