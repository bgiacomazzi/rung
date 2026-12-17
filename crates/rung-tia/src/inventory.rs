//! What a project holds, as TIA Portal's project tree lists it: PLCs,
//! blocks with kind, number, language and protection state, PLC data types,
//! tag tables. Nothing here reads logic.

use crate::object::{Obj, Ref, Store};
use std::collections::HashMap;

/// Folders followed upward from an object before giving up.
const MAX_FOLDER_DEPTH: usize = 64;

/// A controller of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plc {
    /// The object.
    pub reference: Ref,
    /// Name in the project tree.
    pub name: String,
    /// Type as the hardware catalog names it.
    pub type_name: Option<String>,
    /// Order number.
    pub order_number: Option<String>,
    /// Firmware version.
    pub firmware: Option<String>,
}

/// Whether a block's code may be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    /// Not protected.
    Open,
    /// Know-how protected by its author. Listed, never read.
    KnowHow,
    /// A protected block of a Siemens library. Listed, never read.
    System,
    /// Another state the file names. Treated as closed.
    Other,
}

impl Protection {
    /// True when the block's code must not be read.
    pub fn is_closed(self) -> bool {
        self != Protection::Open
    }
}

/// A block or PLC data type as the project tree lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockInfo {
    /// The object.
    pub reference: Ref,
    /// The PLC it belongs to.
    pub plc: Option<Ref>,
    /// Name.
    pub name: String,
    /// `OB`, `FB`, `FC`, `DB`, `UDT` and for system objects `SFB`, `SFC`, `SDT`.
    pub kind: String,
    /// Block number.
    pub number: i64,
    /// Language as the file names it: `LAD_CLASSIC`, `SCL`, `DB`, ...
    pub language: String,
    /// Protection state.
    pub protection: Protection,
    /// Group folders from the top folder down, without the top folder.
    pub folder: Vec<String>,
    /// Kind of the top folder, such as `ProgramBlocksFolder`.
    pub top_folder: String,
    /// True for what lies under "System blocks": instructions and system
    /// data types the program uses, put there by TIA Portal.
    pub system: bool,
}

impl BlockInfo {
    /// The language as TIA Portal shows and exports it: `LAD`, `FBD`, `SCL`.
    pub fn shown_language(&self) -> &str {
        self.language
            .strip_suffix("_CLASSIC")
            .or_else(|| self.language.strip_suffix("_IEC"))
            .unwrap_or(&self.language)
    }

    /// True for what TIA Portal lists under "Program blocks" or "PLC data
    /// types": not a system block, not a system data type.
    pub fn is_user(&self) -> bool {
        !self.system
            && matches!(
                self.top_folder.as_str(),
                "ProgramBlocksFolder" | "ControllerDataTypeFolder"
            )
    }
}

/// A PLC tag table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagTableInfo {
    /// The object.
    pub reference: Ref,
    /// The PLC it belongs to.
    pub plc: Option<Ref>,
    /// Name.
    pub name: String,
    /// Group folders above it.
    pub folder: Vec<String>,
}

/// The project tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inventory {
    /// Project name.
    pub project: String,
    /// `CreationTime` and `ModifiedTime` of the project object, as stored,
    /// when the file holds exactly one project object.
    pub project_times: Option<(Option<i64>, Option<i64>)>,
    /// Controllers.
    pub plcs: Vec<Plc>,
    /// Blocks and PLC data types of the PLCs.
    pub blocks: Vec<BlockInfo>,
    /// Tag tables of the PLCs.
    pub tag_tables: Vec<TagTableInfo>,
    /// Tags per tag table object.
    pub tags: HashMap<Ref, Vec<Ref>>,
    /// User constants per tag table object.
    pub constants: HashMap<Ref, Vec<Ref>>,
}

/// The attribute set that holds kind, number and language of a block: one
/// name from V14 on, another in V13.
pub(crate) fn block_set(object: &Obj<'_, '_>) -> Option<&'static str> {
    ["IGeneralBlockSourceData", "IGeneralBlockData"]
        .into_iter()
        .find(|set| object.layout.set(set).is_some())
}

fn protection(object: &Obj<'_, '_>) -> Protection {
    match object.enumeration("ICoreAttributes", "Protection") {
        Some("KnowHowProtection") => Protection::KnowHow,
        Some("SystemKnowHowProtection") => Protection::System,
        Some("NoProtection") | None if !object.flag("ICoreAttributes", "IsKnowHowProtected") => {
            Protection::Open
        }
        Some("NoProtection") | None => Protection::KnowHow,
        Some(_) => Protection::Other,
    }
}

/// Folder names above an object, top first; the kind of the top folder; and
/// whether one of the folders is a system folder.
fn folder_path(store: &Store<'_>, object: &Obj<'_, '_>) -> (Vec<String>, String, bool) {
    let mut names = Vec::new();
    let mut top = String::new();
    let mut system = false;
    let mut next = object.one("AggregatingFolder");
    for _ in 0..MAX_FOLDER_DEPTH {
        let Some(folder) = next.and_then(|reference| store.get(reference)) else {
            break;
        };
        let subtype = folder
            .string("ICoreAttributes", "Subtype")
            .unwrap_or_default();
        next = folder.one("AggregatingFolder");
        system |= matches!(
            subtype.as_str(),
            "SystemBlocksFolder" | "ProgramResourcesFolder" | "SystemDataTypeFolder"
        );
        if next.is_none() || !subtype.ends_with(".Subfolder") {
            top = subtype.trim_end_matches(".Subfolder").to_string();
            if next.is_some() {
                // A folder that is not a group but still lies in another one
                // (Program resources under System blocks): keep its name.
                names.push(folder.name());
                continue;
            }
            break;
        }
        names.push(folder.name());
    }
    names.reverse();
    (names, top, system)
}

impl Inventory {
    /// Lists the project tree.
    pub fn read(store: &Store<'_>) -> Self {
        let mut inventory = Inventory::default();
        let mut plc_refs: Vec<Ref> = Vec::new();
        let mut projects = 0usize;
        for object in store.objects() {
            if object.type_name() == "ProjectData" {
                inventory.project = object.name();
                projects += 1;
                inventory.project_times = (projects == 1).then(|| {
                    (
                        object.number("ICoreAttributes", "CreationTime"),
                        object.number("ICoreAttributes", "ModifiedTime"),
                    )
                });
            }
            let Some(target) = object.one("Target") else {
                continue;
            };
            if let Some(set) = block_set(&object) {
                // V13 names the kind `DosType`; later versions `BlockType`.
                let kind = object
                    .enumeration(set, "BlockType")
                    .or_else(|| object.enumeration(set, "DosType"));
                let (folder, top_folder, system) = folder_path(store, &object);
                if top_folder.is_empty() {
                    continue;
                }
                inventory.blocks.push(BlockInfo {
                    reference: object.reference(),
                    plc: Some(target),
                    name: object.name(),
                    kind: kind.unwrap_or("").to_string(),
                    number: object.number(set, "Number").unwrap_or(0),
                    language: object
                        .enumeration(set, "BlockLanguage")
                        .unwrap_or("")
                        .to_string(),
                    protection: protection(&object),
                    folder,
                    top_folder,
                    system,
                });
            } else if object.is_a("TagTableData") {
                let (folder, _, _) = folder_path(store, &object);
                inventory.tag_tables.push(TagTableInfo {
                    reference: object.reference(),
                    plc: Some(target),
                    name: object.name(),
                    folder,
                });
            } else if object.is_a("TagTableContentData") || object.is_a("ConstantTagData") {
                let Some(table) = object.one("TagTable") else {
                    continue;
                };
                if object.is_a("ConstantTagData") {
                    if !object.flag("IStructureRoot", "IsSystemDefined") {
                        inventory
                            .constants
                            .entry(table)
                            .or_default()
                            .push(object.reference());
                    }
                } else {
                    inventory
                        .tags
                        .entry(table)
                        .or_default()
                        .push(object.reference());
                }
                continue;
            } else {
                continue;
            }
            if !plc_refs.contains(&target) {
                plc_refs.push(target);
            }
        }
        plc_refs.sort();
        for reference in plc_refs {
            let Some(object) = store.get(reference) else {
                continue;
            };
            inventory.plcs.push(Plc {
                reference,
                name: object.name(),
                type_name: object
                    .string("IDeviceItemData", "InvariantTypeName")
                    .filter(|s| !s.is_empty()),
                order_number: object
                    .string("IDeviceItemData", "OrderNumber")
                    .filter(|s| !s.is_empty()),
                firmware: object
                    .string("IDeviceItemData", "FwVersion")
                    .filter(|s| !s.is_empty()),
            });
        }
        inventory
    }
}
