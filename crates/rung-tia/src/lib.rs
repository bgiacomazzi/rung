//! Reader for Siemens TIA Portal projects as they are on disk: the project
//! folder (`Name.ap17` beside `System/PEData.plf`) and the project archive
//! (`.zap17`, a zip of that folder).
//!
//! Rung reads the file format. It doesn't use, modify or include any
//! Siemens software.
//!
//! # Rules this reader keeps
//!
//! * Read-only. Nothing is written, nothing in the project is run.
//! * The saved state only. A project file keeps earlier versions of its
//!   objects after a save; this reader takes the last version of each object
//!   and never shows an earlier one.
//! * Closed stays closed. A know-how-protected block is listed with its
//!   name, kind and number and marked protected. Its code is not read, in
//!   any version of the block the file may hold.
//! * Every size and offset in the file is checked before it is used. A
//!   damaged or hostile file gives an error or a diagnostic, never a panic.

mod bytes;
pub mod container;
pub mod document;
pub mod ident;
mod interface;
pub mod inventory;
mod locate;
mod meta;
pub mod network;
pub mod object;
pub mod scl;
pub mod stl;
pub mod stored;

use container::{Container, Layout};
use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{
    Convention, DateKind, Diagnostic, ExportKind, FileDate, FileTime, Location, Project,
    SourceFormat,
};

/// Reader id in the registry.
pub const ID: &str = "tia";

/// Reader name used in errors and listings.
pub const NAME: &str = "TIA Portal project";

/// Every reader this crate provides, for the registry in `rung-formats`.
pub fn readers() -> Vec<Box<dyn Reader>> {
    vec![Box::new(TiaReader)]
}

/// Read-only reader for TIA Portal project folders and archives.
#[derive(Debug, Clone, Copy, Default)]
pub struct TiaReader;

impl Reader for TiaReader {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["plf"]
    }

    fn sniff(&self, source: &Source<'_>) -> Sniff {
        locate::sniff(source)
    }

    fn read(&self, source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError> {
        let located = locate::locate(source, options)?;
        let mut project = read_data_with(&located.data, options)?.0;
        project.source.file_name = located.project_file.clone().or(project.source.file_name);
        for note in located.notes {
            project.diagnose(note);
        }
        Ok(project)
    }
}

/// Order number, type name and firmware of the controller the blocks
/// belong to, under the file's own attribute names, for showing.
///
/// A project file can hold more than one object that owns blocks or tag
/// tables (an operator panel has tag tables too), so the facts are given
/// only when every object that owns a block states the same three.
fn controller_hardware(inventory: &inventory::Inventory) -> Vec<(&'static str, String)> {
    let mut stated = inventory
        .plcs
        .iter()
        .filter(|plc| {
            inventory
                .blocks
                .iter()
                .any(|block| block.plc == Some(plc.reference))
        })
        .map(|plc| (&plc.order_number, &plc.type_name, &plc.firmware));
    let Some(first) = stated.next() else {
        return Vec::new();
    };
    if stated.any(|other| other != first) {
        return Vec::new();
    }
    [
        ("OrderNumber", first.0),
        ("InvariantTypeName", first.1),
        ("FwVersion", first.2),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key, value.clone()?)))
    .collect()
}

/// A stored point in time, when it is one in UTC.
///
/// A time attribute is 8 bytes: the low 62 bits count 100-nanosecond steps
/// from 0001-01-01, the top two bits say what clock it is (1 is UTC). A
/// count of zero is "not set". Any other clock is not read: the file would
/// not say which zone it stood in.
fn stored_time(raw: i64) -> Option<FileTime> {
    const UTC: u64 = 1;
    let raw = raw as u64;
    let steps = i64::try_from(raw & ((1 << 62) - 1)).ok()?;
    FileTime::from_year_one(steps, Some(0)).filter(|_| raw >> 62 == UTC)
}

/// When the project was created and last changed: the two times of the
/// project object. Given for the newer file layout only.
fn project_dates(layout: Layout, times: Option<(Option<i64>, Option<i64>)>) -> Vec<FileDate> {
    let (Layout::Newer, Some((created, modified))) = (layout, times) else {
        return Vec::new();
    };
    [
        (DateKind::Created, "ProjectData CreationTime", created),
        (DateKind::Modified, "ProjectData ModifiedTime", modified),
    ]
    .into_iter()
    .filter_map(|(kind, name, raw)| Some(FileDate::at(kind, name, stored_time(raw?)?)))
    .collect()
}

/// Reads the bytes of a data file (`PEData.plf`).
pub fn read_data(bytes: &[u8]) -> Result<Project, ReadError> {
    read_data_with(bytes, &ReadOptions::default()).map(|(project, _)| project)
}

/// Reads the bytes of a data file and also returns what was counted on the
/// way: networks by outcome, names found, members written.
pub fn read_data_with(
    bytes: &[u8],
    options: &ReadOptions,
) -> Result<(Project, document::Tally), ReadError> {
    let container =
        Container::open(bytes).map_err(|error| ReadError::malformed(NAME, error.to_string()))?;
    let version = container.version;
    let layout = container.layout;
    let store = object::Store::open_within(container, options.max_expanded_bytes)
        .map_err(|message| ReadError::malformed(NAME, message))?;
    let inventory = inventory::Inventory::read(&store);
    let documents = document::write(&store, &inventory, &version.name());
    if store.over_allowance() {
        return Err(ReadError::TooLarge {
            message: format!(
                "the networks and interfaces of the project expand to more than {} bytes",
                options.max_expanded_bytes
            ),
        });
    }
    let tally = documents.tally.clone();

    let name = if inventory.project.is_empty() {
        "project".to_string()
    } else {
        inventory.project.clone()
    };
    let mut project = if documents.files.is_empty() {
        Project::new(
            SourceFormat::Other(NAME.to_string()),
            Convention::Siemens,
            ID,
        )
    } else {
        // The documents were written here, one per block and table, and
        // counted against the allowance: the caller's limits on a folder
        // of files are not limits on how many blocks a project may have.
        let written = ReadOptions {
            max_files: usize::MAX,
            max_folder_depth: 256,
            ..options.clone()
        };
        let source = Source::Files {
            name: &name,
            files: &documents.files,
        };
        rung_siemens::SiemensReader.read(&source, &written)?
    };
    project.source.format = SourceFormat::Other(NAME.to_string());
    project.source.reader = ID.to_string();
    project.source.software = Some("TIA Portal".to_string());
    project.source.software_version = Some(version.name());
    project.source.schema_version = None;
    project.source.export = ExportKind::Full;
    project
        .source
        .properties
        .insert("ProductVersion".to_string(), version.dotted());
    project.source.properties.insert(
        "FileLayout".to_string(),
        match layout {
            Layout::Older => "older (V13)".to_string(),
            Layout::Newer => "newer (V14 and later)".to_string(),
        },
    );
    project.controller.name = match inventory.plcs.as_slice() {
        [one] => one.name.clone(),
        _ => name,
    };
    if let [one] = inventory.plcs.as_slice() {
        project.controller.processor = one.order_number.clone().or(one.type_name.clone());
        project.controller.revision = one.firmware.clone();
    }
    for (key, value) in controller_hardware(&inventory) {
        project.source.properties.insert(key.to_string(), value);
    }
    project.source.dates = project_dates(layout, inventory.project_times);
    // Notices of the export reader that do not apply to a project file.
    project.diagnostics.retain(|diagnostic| {
        diagnostic.code != "untested-version"
            && !(diagnostic.code == "unrecognised-network"
                && diagnostic
                    .message
                    .contains("a network source named `NotRead`"))
    });
    project.diagnose(Diagnostic::info(
        "saved-state-only",
        Location::project(),
        "A TIA Portal project file keeps earlier versions of its objects. Rung shows the saved state only.",
    ));
    if inventory.plcs.len() > 1 {
        project.diagnose(Diagnostic::info(
            "several-plcs",
            Location::project(),
            format!("The project holds {} PLCs. Their blocks are shown together, each under a folder named after its PLC.", inventory.plcs.len()),
        ));
    }
    if tally.protected > 0 {
        project.diagnose(Diagnostic::info(
            "protected-blocks",
            Location::project(),
            format!("{} block{} know-how protected. They are listed by name, kind and number; their code is not read.", tally.protected, if tally.protected == 1 { " is" } else { "s are" }),
        ));
    }
    for (language, blocks) in &tally.unread_blocks {
        // Name the blocks, so the user knows where the unread logic is.
        let mut names: Vec<String> = blocks
            .iter()
            .take(8)
            .map(|name| format!("`{name}`"))
            .collect();
        if blocks.len() > names.len() {
            names.push(format!("{} more", blocks.len() - names.len()));
        }
        project.diagnose(Diagnostic::warning(
            "language-not-read",
            Location::project(),
            format!(
                "{} block{} written in {language}, which Rung does not read from a project file: {}. Each is listed with its interface; its networks are placeholders.",
                blocks.len(),
                if blocks.len() == 1 { " is" } else { "s are" },
                names.join(", ")
            ),
        ));
    }
    for (reason, count) in &tally.refused {
        project.diagnose(Diagnostic::warning(
            "network-not-understood",
            Location::project(),
            format!(
                "{count} network{} not understood and kept as placeholders: {reason}.",
                if *count == 1 { " was" } else { "s were" }
            ),
        ));
    }
    if store.cut_short() > 0 {
        let lists = store.cut_short();
        project.diagnose(Diagnostic::warning(
            "lists-cut-short",
            Location::project(),
            format!(
                "{lists} list{} in the project file longer or nested deeper than Rung reads (networks of a block, members of an interface, entries of a reference table, relations of an object, languages of a text). What lies past the limit is missing from the project shown.",
                if lists == 1 { " is" } else { "s are" }
            ),
        ));
    }
    if tally.unnamed_types > 0 || tally.interface_problems > 0 {
        project.diagnose(Diagnostic::warning(
            "interface-incomplete",
            Location::project(),
            format!("{} interface member{} a type this reader has no name for, and {} interface{} could not be read.", tally.unnamed_types, if tally.unnamed_types == 1 { " has" } else { "s have" }, tally.interface_problems, if tally.interface_problems == 1 { "" } else { "s" }),
        ));
    }
    Ok((project, tally))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_built_file_without_plc_objects_opens_empty() {
        let data = object::testobjects::file();
        let project = read_data(&data).unwrap();
        assert_eq!(project.source.reader, ID);
        assert_eq!(project.source.software_version.as_deref(), Some("V17"));
        assert!(project.controller.programs.is_empty());
        assert!(project
            .diagnostics
            .iter()
            .any(|d| d.code == "saved-state-only"));
        // No project object, so no dates.
        assert!(project.source.dates.is_empty());
    }

    /// The two times of the project object of a V15.1 project, as stored.
    const CREATED: i64 = 0x48d8_2478_7f19_79d4;
    const MODIFIED: i64 = 0x48d8_4414_f945_e011;

    #[test]
    fn hardware_is_given_only_when_every_owner_of_blocks_states_the_same() {
        use inventory::{BlockInfo, Inventory, Plc, Protection};
        use object::Ref;
        let plc = |id: u64, order: &str, firmware: &str| Plc {
            reference: Ref {
                type_id: 1,
                object_id: id,
            },
            name: format!("PLC_{id}"),
            type_name: Some("CPU 1215C DC/DC/DC".into()),
            order_number: Some(order.into()),
            firmware: Some(firmware.into()),
        };
        let block = |owner: u64| BlockInfo {
            reference: Ref {
                type_id: 2,
                object_id: 100 + owner,
            },
            plc: Some(Ref {
                type_id: 1,
                object_id: owner,
            }),
            name: "Main".into(),
            kind: "OB".into(),
            number: 1,
            language: "LAD".into(),
            protection: Protection::Open,
            folder: Vec::new(),
            top_folder: "ProgramBlocksFolder".into(),
            system: false,
        };
        // Two objects for one controller, and a panel that owns no block.
        let mut inventory = Inventory {
            plcs: vec![
                plc(1, "6ES7 215-1AG40-0XB0", "V4.2"),
                plc(2, "6ES7 215-1AG40-0XB0", "V4.2"),
                plc(3, "6AV2 123-2GB03-0AX0", "15.1.0.0"),
            ],
            blocks: vec![block(1), block(2)],
            ..Inventory::default()
        };
        assert_eq!(
            controller_hardware(&inventory),
            [
                ("OrderNumber", "6ES7 215-1AG40-0XB0".to_string()),
                ("InvariantTypeName", "CPU 1215C DC/DC/DC".to_string()),
                ("FwVersion", "V4.2".to_string())
            ]
        );
        inventory.plcs[1].firmware = Some("V4.4".into());
        assert!(
            controller_hardware(&inventory).is_empty(),
            "two controllers that differ"
        );
        inventory.blocks.clear();
        assert!(
            controller_hardware(&inventory).is_empty(),
            "no block, no controller"
        );
    }

    #[test]
    fn a_stored_time_in_utc_is_read_to_the_second() {
        assert_eq!(
            stored_time(CREATED).unwrap().to_string(),
            "2020-07-10T02:25:21Z"
        );
        assert_eq!(
            stored_time(MODIFIED).unwrap().to_string(),
            "2020-08-19T07:53:34Z"
        );
        // The moment a block's interface document writes as
        // 2020-08-05T04:01:58.8268178Z, as the same file stores it.
        let steps = (63_732_182_400i64 + 4 * 3_600 + 60 + 58) * 10_000_000 + 8_268_178;
        assert_eq!(
            stored_time(steps | 1 << 62).unwrap().to_string(),
            "2020-08-05T04:01:58Z"
        );
    }

    #[test]
    fn a_time_that_is_not_set_or_not_utc_is_not_read() {
        let steps = CREATED & ((1 << 62) - 1);
        assert_eq!(stored_time(0), None);
        assert_eq!(stored_time(1 << 62), None, "UTC and zero steps is not set");
        assert_eq!(stored_time(steps), None, "no clock named");
        assert_eq!(stored_time(steps | i64::MIN), None, "local clock");
        assert_eq!(stored_time(steps | (3 << 62)), None);
        assert_eq!(stored_time(-1), None);
        assert_eq!(stored_time(i64::MAX), None, "past the year 9999");
        assert_eq!(stored_time(i64::MIN), None);
    }

    #[test]
    fn the_project_dates_are_created_then_modified_under_the_files_names() {
        let dates = project_dates(Layout::Newer, Some((Some(CREATED), Some(MODIFIED))));
        let facts: Vec<_> = dates
            .iter()
            .map(|d| {
                (
                    d.kind,
                    d.name.as_str(),
                    d.written.as_str(),
                    d.time.unwrap().offset_minutes,
                )
            })
            .collect();
        assert_eq!(
            facts,
            [
                (
                    DateKind::Created,
                    "ProjectData CreationTime",
                    "2020-07-10T02:25:21Z",
                    Some(0)
                ),
                (
                    DateKind::Modified,
                    "ProjectData ModifiedTime",
                    "2020-08-19T07:53:34Z",
                    Some(0)
                ),
            ]
        );
        let only_modified = project_dates(Layout::Newer, Some((Some(0), Some(MODIFIED))));
        assert_eq!(only_modified.len(), 1);
        assert_eq!(only_modified[0].kind, DateKind::Modified);
        assert!(project_dates(Layout::Newer, Some((None, None))).is_empty());
        assert!(
            project_dates(Layout::Newer, None).is_empty(),
            "no project object, or more than one"
        );
        assert!(project_dates(Layout::Older, Some((Some(CREATED), Some(MODIFIED)))).is_empty());
    }

    #[test]
    fn what_the_file_expands_to_counts_against_the_callers_limit() {
        let data = object::testobjects::file();
        let options = ReadOptions {
            max_expanded_bytes: 16,
            ..ReadOptions::default()
        };
        assert!(read_data_with(&data, &options).is_err());
    }

    #[test]
    fn what_is_not_a_data_file_is_an_error() {
        for bytes in [
            &b""[..],
            b"@",
            b"\x40\x00\x00\x00",
            b"PK\x03\x04",
            &[0x40, 0, 0, 0, 1, 0, 0, 0, 9, 9, 9, 9][..],
        ] {
            assert!(read_data(bytes).is_err());
        }
        // A file that is only a header has no type model.
        let header = container::testfile::header(Layout::Newer, [1700, 0, 1, 1]);
        assert!(read_data(&header).is_err());
        let older = container::testfile::header(Layout::Older, [1300, 0, 1, 1]);
        assert!(read_data(&older).is_err());
    }
}
