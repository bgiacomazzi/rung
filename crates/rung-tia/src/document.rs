//! The project as the documents an export would hold.
//!
//! Every block, PLC data type and tag table of the project is written as a
//! SimaticML document, in memory, and the set is read by the SimaticML
//! reader. A project and an export of it therefore reach the model through
//! the same code, and a difference between the two is a difference in what
//! the files say.
//!
//! A know-how-protected block is written with its name, kind, number and
//! language and marked protected. Its networks are not looked at.

use crate::ident::Table;
use crate::interface;
use crate::inventory::{BlockInfo, Inventory};
use crate::network::{self, escape};
use crate::object::{Obj, Store, Texts};
use crate::scl;
use crate::stl;
use crate::stored::{self, StoredInterface};
use std::collections::{BTreeMap, HashMap};

/// Counts kept while the documents are written.
#[derive(Debug, Default, Clone)]
pub struct Tally {
    /// Blocks and data types written.
    pub blocks: usize,
    /// Blocks listed as protected and not read.
    pub protected: usize,
    /// Networks met in open blocks.
    pub networks: usize,
    /// Networks without content.
    pub empty: usize,
    /// Networks handed on as ladder or function block diagram.
    pub graphic: usize,
    /// SCL networks rebuilt as text.
    pub scl: usize,
    /// STL networks handed on as statements.
    pub stl: usize,
    /// Networks not understood, by reason.
    pub refused: BTreeMap<String, usize>,
    /// Networks in languages this reader does not read, by language.
    pub unread_languages: BTreeMap<String, usize>,
    /// The blocks that hold such networks, by the name of the language as
    /// a user knows it.
    pub unread_blocks: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// SCL names taken from the reference table.
    pub scl_from_table: usize,
    /// SCL self-check: names the table gives the same as the code.
    pub scl_check_same: usize,
    /// SCL self-check: names the table gives differently.
    pub scl_check_other: usize,
    /// Data blocks that are an instance of a function block or data type.
    pub instances: usize,
    /// Instances whose function block or data type was found.
    pub instances_resolved: usize,
    /// The first few names for which the table and the token differ, for
    /// working on the reader: the table's, then the token's.
    pub scl_check_examples: Vec<(String, String)>,
    /// Interface members written.
    pub members: usize,
    /// Interface members whose type has no name in this reader.
    pub unnamed_types: usize,
    /// Interfaces that could not be read.
    pub interface_problems: usize,
    /// Why, by reason.
    pub interface_reasons: BTreeMap<String, usize>,
    /// Tags written.
    pub tags: usize,
    /// Data block members whose block was renamed after the table was written.
    pub renamed_bases: usize,
}

/// The documents and what was counted.
#[derive(Debug, Default)]
pub struct Documents {
    /// Path and content of each document, sorted by path.
    pub files: Vec<(String, Vec<u8>)>,
    /// Counts.
    pub tally: Tally,
}

/// The culture name of a Windows language id; ids not in the table are
/// written as `lcid-N`.
pub fn culture(language: u16) -> String {
    let name = match language {
        1025 => "ar-SA",
        1028 => "zh-TW",
        1029 => "cs-CZ",
        1030 => "da-DK",
        1031 => "de-DE",
        1032 => "el-GR",
        1033 => "en-US",
        1034 | 3082 => "es-ES",
        1035 => "fi-FI",
        1036 => "fr-FR",
        1038 => "hu-HU",
        1040 => "it-IT",
        1041 => "ja-JP",
        1042 => "ko-KR",
        1043 => "nl-NL",
        1044 => "nb-NO",
        1045 => "pl-PL",
        1046 => "pt-BR",
        1048 => "ro-RO",
        1049 => "ru-RU",
        1053 => "sv-SE",
        1055 => "tr-TR",
        1058 => "uk-UA",
        2052 => "zh-CN",
        2055 => "de-CH",
        2057 => "en-GB",
        2058 => "es-MX",
        2070 => "pt-PT",
        3079 => "de-AT",
        other => return format!("lcid-{other}"),
    };
    name.to_string()
}

fn multilingual(composition: &str, texts: &Texts) -> String {
    if texts.iter().all(|(_, text)| text.trim().is_empty()) {
        return String::new();
    }
    let mut items = String::new();
    for (language, text) in texts {
        items.push_str(&format!(
            "<MultilingualTextItem CompositionName=\"Items\"><AttributeList><Culture>{}</Culture><Text>{}</Text></AttributeList></MultilingualTextItem>",
            culture(*language),
            escape(text)
        ));
    }
    format!("<MultilingualText CompositionName=\"{composition}\"><ObjectList>{items}</ObjectList></MultilingualText>")
}

fn plain_language(stored: &str) -> &str {
    stored.trim_end_matches("_CLASSIC").trim_end_matches("_IEC")
}

fn file_part(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '\0') {
                '_'
            } else {
                c
            }
        })
        .collect();
    // A leading dot would make a hidden folder or file, which the reader
    // of the written documents passes over.
    match cleaned.strip_prefix('.') {
        _ if cleaned.is_empty() || cleaned == "." || cleaned == ".." => "_".to_string(),
        Some(rest) => format!("_{rest}"),
        None => cleaned,
    }
}

fn bump(map: &mut BTreeMap<String, usize>, key: &str) {
    *map.entry(key.to_string()).or_insert(0) += 1;
}

/// A reason without the parts that vary from network to network, so equal
/// causes count together.
fn reason_class(reason: &str) -> String {
    let mut out = String::new();
    let mut in_digits = false;
    for c in reason.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('N');
            }
            in_digits = true;
        } else {
            in_digits = false;
            out.push(c);
        }
    }
    out.chars().take(120).collect()
}

fn not_read(reason: &str) -> String {
    format!("<NotRead Reason=\"{}\"/>", escape(reason))
}

/// The compile units of an open block. `None` when a network turns out to
/// be encrypted: the block is then protected whatever its attributes say.
/// The language of a network this reader does not read, as a user knows
/// it: the editor's name, with what it is for where the name says little.
fn known_as(language: &str) -> String {
    if language.starts_with("GRAPH") {
        "GRAPH (sequencers)".to_string()
    } else if language == "CEM" {
        "CEM (cause and effect matrix)".to_string()
    } else if language.starts_with("ProDiag") {
        "ProDiag (supervisions)".to_string()
    } else {
        language.to_string()
    }
}

fn units_xml(
    store: &Store<'_>,
    block: &Obj<'_, '_>,
    older: bool,
    tally: &mut Tally,
) -> Option<String> {
    let units = stored::units(store, block);
    if units
        .iter()
        .any(|unit| unit.data.as_deref().is_some_and(stored::is_encrypted))
    {
        return None;
    }
    let mut table = Table::read(&stored::ident_parts(store, block));
    if table.cut {
        store.note_cut_short();
    }
    table.link(&stored::ident_links(store, block));
    tally.renamed_bases += table.renamed_bases;
    let mut uses = network::Uses::default();
    let mut out = String::new();
    // The networks of a block are part of one document, which is counted
    // against the allowance when it is whole. A network is held to what is
    // left of it while it is written, so one that names a long operand a
    // million times is given up before that text exists.
    let allowed = store.room();
    for unit in &units {
        let room = network::Room::new(allowed.saturating_sub(out.len()));
        tally.networks += 1;
        let language = plain_language(&unit.language);
        let source = match (&unit.data, language) {
            (None, _) => {
                tally.empty += 1;
                String::new()
            }
            // V13 keeps the reference table in another form, which this
            // reader does not follow: its networks are listed, not read.
            (Some(_), language) if older => {
                bump(&mut tally.unread_languages, &format!("{language} (V13)"));
                tally
                    .unread_blocks
                    .entry(format!("{language} as TIA Portal V13 stores it"))
                    .or_default()
                    .insert(block.name());
                not_read("a network of a V13 project, whose networks this reader does not read")
            }
            (Some(data), "LAD" | "FBD" | "F_LAD" | "F_FBD") => {
                match network::convert(data, &table, unit.ref_id, &mut uses, &room) {
                    Ok(xml) => {
                        if xml.is_empty() {
                            tally.empty += 1;
                        } else {
                            tally.graphic += 1;
                        }
                        xml
                    }
                    Err(reason) => {
                        bump(&mut tally.refused, &reason_class(&reason));
                        not_read(&reason)
                    }
                }
            }
            (Some(data), "SCL") => match scl::text(data, &table, &unit.inner_comments) {
                Ok(rebuilt) => {
                    tally.scl += 1;
                    tally.scl_from_table += rebuilt.from_table;
                    let room = 40usize.saturating_sub(tally.scl_check_examples.len());
                    tally
                        .scl_check_examples
                        .extend(rebuilt.check_examples.iter().take(room).cloned());
                    tally.scl_check_same += rebuilt.check_same;
                    tally.scl_check_other += rebuilt.check_other;
                    format!(
                        "<StructuredText><Text>{}</Text></StructuredText>",
                        escape(&rebuilt.text)
                    )
                }
                Err(reason) => {
                    bump(&mut tally.refused, &reason_class(&reason));
                    not_read(&reason)
                }
            },
            (Some(data), "STL" | "F_STL") => match stl::convert(data, &table, &room) {
                Ok(xml) => {
                    if xml.is_empty() {
                        tally.empty += 1;
                    } else {
                        tally.stl += 1;
                    }
                    xml
                }
                Err(reason) => {
                    bump(
                        &mut tally.refused,
                        &format!("STL: {}", reason_class(&reason)),
                    );
                    not_read(&reason)
                }
            },
            (Some(_), other) => {
                bump(&mut tally.unread_languages, other);
                tally
                    .unread_blocks
                    .entry(known_as(other))
                    .or_default()
                    .insert(block.name());
                not_read("a network in a language this reader does not read from a project")
            }
        };
        let source = if source.is_empty() {
            String::new()
        } else {
            format!("<NetworkSource>{source}</NetworkSource>")
        };
        out.push_str(&format!(
            "<SW.Blocks.CompileUnit CompositionName=\"CompileUnits\"><AttributeList>{source}<ProgrammingLanguage>{}</ProgrammingLanguage></AttributeList><ObjectList>{}{}</ObjectList></SW.Blocks.CompileUnit>",
            escape(language),
            multilingual("Comment", &unit.comment),
            multilingual("Title", &unit.title)
        ));
        if room.over() || out.len() > allowed {
            store.note_over_allowance();
            break;
        }
    }
    Some(out)
}

/// What the documents of a block are written from besides the block: the
/// other blocks and types of the project, for what a block shares with them.
struct Context<'c, 's, 'a> {
    store: &'s Store<'a>,
    inventory: &'c Inventory,
    /// Open function blocks and data types by the identity of their
    /// interface, as places in the inventory.
    origins: HashMap<String, usize>,
}

/// The interface a block shows, the shape to write it in, and for a data
/// block that is an instance, whether what it is an instance of was found.
struct Shown {
    interface: StoredInterface,
    shape: &'static str,
    instance: Option<bool>,
}

impl<'c, 's, 'a> Context<'c, 's, 'a> {
    fn new(store: &'s Store<'a>, inventory: &'c Inventory) -> Self {
        let mut origins = HashMap::new();
        for (index, info) in inventory.blocks.iter().enumerate() {
            if !info.is_user() || info.protection.is_closed() {
                continue;
            }
            if !matches!(info.kind.as_str(), "FB" | "UDT") {
                continue;
            }
            let Some(block) = store.get(info.reference) else {
                continue;
            };
            if let Some(guid) = stored::interface_root(store, &block)
                .as_deref()
                .and_then(stored::interface_guid)
            {
                origins.entry(guid.to_string()).or_insert(index);
            }
        }
        Context {
            store,
            inventory,
            origins,
        }
    }

    /// The interface a block shows. An instance data block keeps the top of
    /// the interface it was made from, a function block's or a data type's,
    /// and its own start values. The members are with the block or type
    /// that has the same interface now; when none has, the data block is
    /// out of date and its members are not shown.
    fn shown(&self, info: &BlockInfo, block: &Obj<'_, '_>) -> Shown {
        let mut own = stored::interface(self.store, block);
        let shape = match info.kind.as_str() {
            "DB" => "DB",
            "UDT" => "UDT",
            _ => "Code",
        };
        if info.kind != "DB"
            || own
                .root
                .as_deref()
                .is_some_and(|text| text.contains("<Root"))
        {
            return Shown {
                interface: own,
                shape,
                instance: None,
            };
        }
        let origin = own
            .parts
            .iter()
            .flatten()
            .find_map(|part| stored::interface_guid(part))
            .and_then(|guid| self.origins.get(guid))
            .and_then(|index| self.inventory.blocks.get(*index));
        let Some((origin, object)) =
            origin.and_then(|origin| Some((origin, self.store.get(origin.reference)?)))
        else {
            return Shown {
                interface: own,
                shape,
                instance: Some(false),
            };
        };
        let values = own
            .parts
            .into_iter()
            .flatten()
            .filter(|part| part.trim_start().starts_with("<Values"));
        own = stored::interface(self.store, &object);
        own.parts.extend(values.map(Some));
        Shown {
            interface: own,
            shape: if origin.kind == "FB" {
                "Instance"
            } else {
                "DB"
            },
            instance: Some(true),
        }
    }
}

fn block_document(
    context: &Context<'_, '_, '_>,
    index: usize,
    version: &str,
    older: bool,
    tally: &mut Tally,
) -> Option<String> {
    let (store, inventory) = (context.store, context.inventory);
    let info = inventory.blocks.get(index)?;
    let block = store.get(info.reference)?;
    let element = match info.kind.as_str() {
        "OB" => "SW.Blocks.OB",
        "FB" => "SW.Blocks.FB",
        "FC" => "SW.Blocks.FC",
        "DB" => "SW.Blocks.GlobalDB",
        "UDT" => "SW.Types.PlcStruct",
        _ => return None,
    };
    let is_code = matches!(info.kind.as_str(), "OB" | "FB" | "FC");
    let mut protected = info.protection.is_closed();
    let mut interface_xml = "<Sections></Sections>".to_string();
    let mut units = String::new();
    if !protected {
        if is_code {
            match units_xml(store, &block, older, tally) {
                Some(xml) => units = xml,
                None => protected = true,
            }
        }
        if !protected {
            let shown = context.shown(info, &block);
            if let Some(found) = shown.instance {
                tally.instances += 1;
                tally.instances_resolved += usize::from(found);
            }
            let sections = interface::sections(&shown.interface, shown.shape);
            if sections.cut {
                context.store.note_cut_short();
            }
            tally.members += sections.members;
            tally.unnamed_types += sections.unnamed_types;
            tally.interface_problems += usize::from(sections.problem.is_some());
            if let Some(problem) = &sections.problem {
                bump(&mut tally.interface_reasons, &reason_class(problem));
            }
            interface_xml = sections.xml;
        }
    }
    if protected {
        tally.protected += 1;
        units.clear();
    }
    tally.blocks += 1;
    let comment = if protected {
        String::new()
    } else {
        let texts = block
            .one("BlockComment")
            .and_then(|reference| store.get(reference))
            .map(|text| text.texts("ICoreTextData", "Text"));
        multilingual("Comment", &texts.unwrap_or_default())
    };
    Some(format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><Document><Engineering version=\"{}\"/><{element} ID=\"0\"><AttributeList><Interface>{interface_xml}</Interface>{}<Name>{}</Name><Number>{}</Number><ProgrammingLanguage>{}</ProgrammingLanguage></AttributeList><ObjectList>{comment}{units}</ObjectList></{element}></Document>",
        escape(version),
        if protected { "<IsKnowHowProtected>true</IsKnowHowProtected>" } else { "" },
        escape(&info.name),
        info.number,
        escape(info.shown_language()),
    ))
}

fn tag_table_document(
    store: &Store<'_>,
    inventory: &Inventory,
    table: &crate::inventory::TagTableInfo,
    version: &str,
    tally: &mut Tally,
) -> String {
    let mut tags = String::new();
    for reference in inventory
        .tags
        .get(&table.reference)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let Some(tag) = store.get(*reference) else {
            continue;
        };
        tally.tags += 1;
        let field = |name: &str, value: Option<String>| {
            value
                .filter(|text| !text.is_empty())
                .map(|text| format!("<{name}>{}</{name}>", escape(&text)))
                .unwrap_or_default()
        };
        tags.push_str(&format!(
            "<SW.Tags.PlcTag CompositionName=\"Tags\"><AttributeList>{}{}<Name>{}</Name></AttributeList><ObjectList>{}</ObjectList></SW.Tags.PlcTag>",
            field("DataTypeName", tag.string("IStructureItem", "DisplayTypeName")),
            field("LogicalAddress", tag.string("ITagAddress", "LogicalAddress")),
            escape(&tag.name()),
            multilingual("Comment", &tag.texts("ICoreAttributes", "Comment")),
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><Document><Engineering version=\"{}\"/><SW.Tags.PlcTagTable ID=\"0\"><AttributeList><Name>{}</Name></AttributeList><ObjectList>{tags}</ObjectList></SW.Tags.PlcTagTable></Document>",
        escape(version),
        escape(&table.name)
    )
}

/// Writes every user block, data type and tag table of the project.
pub fn write(store: &Store<'_>, inventory: &Inventory, version: &str) -> Documents {
    let older = store.container.layout == crate::container::Layout::Older;
    let mut out = Documents::default();
    let several = inventory.plcs.len() > 1;
    let plc_folder = |plc: Option<crate::object::Ref>| -> String {
        if !several {
            return String::new();
        }
        let name = inventory
            .plcs
            .iter()
            .find(|candidate| Some(candidate.reference) == plc)
            .map(|plc| plc.name.as_str());
        format!("{}/", file_part(name.unwrap_or("PLC")))
    };
    let mut taken: BTreeMap<String, usize> = BTreeMap::new();
    let mut place = |folder: String, name: &str| -> String {
        let path = format!("{folder}{}", file_part(name));
        let count = taken.entry(path.clone()).or_insert(0);
        *count += 1;
        if *count == 1 {
            format!("{path}.xml")
        } else {
            format!("{path} ({count}).xml")
        }
    };
    let context = Context::new(store, inventory);
    for (index, info) in inventory
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.is_user())
    {
        let Some(document) = block_document(&context, index, version, older, &mut out.tally) else {
            continue;
        };
        let top = if info.kind == "UDT" {
            "PLC data types"
        } else {
            "Program blocks"
        };
        let mut folder = format!("{}{top}/", plc_folder(info.plc));
        for part in &info.folder {
            folder.push_str(&file_part(part));
            folder.push('/');
        }
        if store.over_allowance() || !store.charge(document.len()) {
            break;
        }
        out.files
            .push((place(folder, &info.name), document.into_bytes()));
    }
    for table in &inventory.tag_tables {
        let document = tag_table_document(store, inventory, table, version, &mut out.tally);
        let mut folder = format!("{}PLC tags/", plc_folder(table.plc));
        for part in &table.folder {
            folder.push_str(&file_part(part));
            folder.push('/');
        }
        if !store.charge(document.len()) {
            break;
        }
        out.files
            .push((place(folder, &table.name), document.into_bytes()));
    }
    out.files.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(culture(1031), "de-DE");
        assert_eq!(culture(9999), "lcid-9999");
        assert_eq!(file_part("a/b\\c"), "a_b_c");
        assert_eq!(file_part(".."), "_");
        assert_eq!(file_part(".vci"), "_vci");
        assert_eq!(
            reason_class("reference 123 is not in table 4"),
            "reference N is not in table N"
        );
        assert_eq!(multilingual("Title", &vec![(1033, " ".to_string())]), "");
        assert!(multilingual("Title", &vec![(1033, "a<b".to_string())])
            .contains("<Culture>en-US</Culture><Text>a&lt;b</Text>"));
        assert_eq!(plain_language("LAD_CLASSIC"), "LAD");
        assert_eq!(plain_language("F_LAD"), "F_LAD");
        assert_eq!(known_as("GRAPH_ACTIONS"), known_as("GRAPH_SEQUENCE"));
        assert_eq!(known_as("CEM"), "CEM (cause and effect matrix)");
        assert_eq!(known_as("ProDiag_OB"), "ProDiag (supervisions)");
        assert_eq!(known_as("Other"), "Other");
    }
}
