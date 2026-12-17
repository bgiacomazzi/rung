//! What a block keeps beside its own attributes: its networks, its
//! interface and its reference table, each as the document the file stores.
//!
//! Nothing here interprets the documents; `ident`, `interface`, `network`
//! and `scl` do. This module only follows the relations.

use crate::object::{Obj, Store, Texts};

/// Most networks read from one block.
pub const MAX_UNITS: usize = 20_000;
/// Most parts read from one reference table or interface.
pub const MAX_PARTS: usize = 50_000;

/// One network (compile unit) of a block.
#[derive(Debug, Clone, Default)]
pub struct StoredUnit {
    /// Language of the network as stored (`LAD_CLASSIC`, `SCL`, ...).
    pub language: String,
    /// The network's document; `None` when there is none.
    pub data: Option<String>,
    /// The id other documents use for this network.
    pub ref_id: Option<i64>,
    /// Title, per language.
    pub title: Texts,
    /// Comment, per language.
    pub comment: Texts,
    /// Comments inside the code that are kept apart from it because they
    /// can be translated, each per language.
    pub inner_comments: Vec<Texts>,
}

/// True when a network's document is an encrypted one: the code of a
/// know-how-protected block. Such a document is never interpreted.
pub fn is_encrypted(document: &str) -> bool {
    // The first 512 bytes or a little less: the cut must not split a character.
    let mut cut = document.len().min(512);
    while !document.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = &document[..cut];
    // Find the root element: skip a declaration and white space.
    let mut rest = head.trim_start();
    while let Some(after) = rest.strip_prefix("<?") {
        rest = after
            .split_once("?>")
            .map(|(_, tail)| tail)
            .unwrap_or("")
            .trim_start();
    }
    let name = rest.strip_prefix('<').unwrap_or("");
    let name: String = name
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == ':' || *c == '_')
        .collect();
    name.rsplit(':')
        .next()
        .is_some_and(|local| local.starts_with("Encrypted"))
}

/// The networks of a block in stored order.
pub fn units(store: &Store<'_>, block: &Obj<'_, '_>) -> Vec<StoredUnit> {
    let mut out = Vec::new();
    for reference in store.capped(
        block.many("Sources", |object| object.is_a("CompileUnitData")),
        MAX_UNITS,
    ) {
        let Some(unit) = store.get(reference) else {
            continue;
        };
        if !unit.is_a("CompileUnitData") {
            continue;
        }
        let comment = unit
            .one("CompileUnitComment")
            .and_then(|reference| store.get(reference))
            .map(|text| text.texts("ICoreTextData", "Text"))
            .unwrap_or_default();
        let inner_comments: Vec<_> = unit
            .one("ElementComments")
            .into_iter()
            .chain(unit.keyed_many("ElementComments"))
            .collect();
        let inner_comments = store
            .capped(inner_comments, MAX_UNITS)
            .into_iter()
            .filter_map(|reference| store.get(reference))
            .map(|text| text.texts("ICoreTextRepository", "Text"))
            .collect();
        out.push(StoredUnit {
            inner_comments,
            language: unit
                .enumeration("ICompileUnitData", "ProgrammingLanguage")
                .unwrap_or("")
                .to_string(),
            data: unit
                .document("ICompileUnitData", "Data")
                .filter(|text| !text.trim().is_empty()),
            ref_id: unit.number("ICompileUnitData", "RefID"),
            title: unit.texts("ICoreAttributes", "Comment"),
            comment,
        });
    }
    out
}

/// The reference table objects of a block. A block can keep a second table
/// for another purpose in a list that looks the same; the right one points
/// back at the block with `IdentContainerInverse`.
fn containers<'s, 'a>(store: &'s Store<'a>, block: &Obj<'s, 'a>) -> Vec<Obj<'s, 'a>> {
    let keyed = block.keyed_many("CoreObject2IdentContainer");
    let candidates: Vec<_> = if keyed.is_empty() {
        block.unkeyed().into_iter().flatten().collect()
    } else {
        keyed
    };
    candidates
        .into_iter()
        .filter_map(|reference| store.get(reference))
        .filter(|object| {
            object.is_a("IdentContainerData")
                && object.one("IdentContainerInverse") == Some(block.reference())
        })
        .take(8)
        .collect()
}

/// The identity of the interface a root document describes. It changes
/// when the interface does.
pub fn interface_guid(root: &str) -> Option<&str> {
    let top = root.trim_start().strip_prefix("<Root")?;
    let top = &top[..top.find('>')?];
    let value = &top[top.find("InterfaceGuid=\"")? + 15..];
    Some(&value[..value.find('"')?]).filter(|guid| !guid.is_empty())
}

/// The documents of a block's reference table: every operand, constant,
/// block and instruction the networks refer to by number.
pub fn ident_parts(store: &Store<'_>, block: &Obj<'_, '_>) -> Vec<String> {
    let mut out = Vec::new();
    for container in containers(store, block) {
        for part in store.capped(
            container.many("IdentParts", |object| object.is_a("IdentPartData")),
            MAX_PARTS,
        ) {
            let Some(part) = store.get(part) else {
                continue;
            };
            if out.len() >= MAX_PARTS {
                // The tables of the block hold more parts together than are read.
                store.note_cut_short();
                return out;
            }
            if let Some(document) = part.document("IIdentPartData", "PayLoad") {
                out.push(document);
            }
        }
    }
    out
}

/// What a reference number is linked to: a tag, constant, block or data
/// type of the project, as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The reference number.
    pub number: u32,
    /// Name of the object now.
    pub name: String,
    /// `OB`, `FB`, `FC`, `DB`, `UDT` for a block or type; empty for a tag.
    pub block_kind: String,
    /// True for a user constant.
    pub constant: bool,
    /// True for an instruction of the instruction library.
    pub instruction: bool,
    /// True for a jump label.
    pub label: bool,
    /// The number of a block as it is now.
    pub block_number: Option<i64>,
}

/// The links of a block's reference table to objects of the project.
///
/// The table's index document (`FILCMetaInfo`) lists, per relation of the
/// table (`FILC@RelId`: 2 is the relation to tags, 3 the relation to blocks
/// and types), the place in that relation (`Idx@Value`) and the reference
/// number that stands for it (`Id@RefId`). Relation 4 leads to library
/// instructions: an object whose `Author` is the instruction's name and
/// whose `Name` is the identifier of its version. A linked object can be renamed
/// without the table being rewritten, so its name is taken from the object.
pub fn ident_links(store: &Store<'_>, block: &Obj<'_, '_>) -> Vec<Link> {
    let mut out = Vec::new();
    for container in containers(store, block) {
        // Entries kept as objects of their own, each with its number and
        // name (V14 projects): instructions, labels, data blocks.
        let has_number = |object: &Obj<'_, '_>| object.number("IIdentData", "RefId").is_some();
        for target in store.capped(container.many("IdentCoreObjects", has_number), MAX_PARTS) {
            let Some(object) = store.get(target) else {
                continue;
            };
            let Some(number) = object
                .number("IIdentData", "RefId")
                .and_then(|number| u32::try_from(number).ok())
            else {
                continue;
            };
            let block_kind = match object.type_name() {
                "InstructionData" | "LabelData" => "",
                "FBBlockData" => "FB",
                "FCBlockData" => "FC",
                "OBBlockData" => "OB",
                name if name.ends_with("DBBlockData") || name == "DataTypeBlockData" => "DB",
                _ => continue,
            };
            out.push(Link {
                number,
                name: object.string("IIdentData", "Name").unwrap_or_default(),
                block_kind: block_kind.to_string(),
                constant: false,
                instruction: object.type_name() == "InstructionData",
                label: object.type_name() == "LabelData",
                block_number: object
                    .number("ITypeOperandData", "Number")
                    .filter(|_| !block_kind.is_empty()),
            });
        }
        let Some(index) = container.document("IIdentContainerData", "FilcMetaPayload") else {
            continue;
        };
        let limits = rung_safe::xml::XmlLimits {
            max_bytes: 64 * 1024 * 1024,
            max_depth: 16,
            max_elements: 4_000_000,
        };
        let Ok(document) = rung_safe::xml::parse(&index, &limits) else {
            continue;
        };
        let is_block = |object: &Obj<'_, '_>| crate::inventory::block_set(object).is_some();
        let is_tag = |object: &Obj<'_, '_>| object.type_name().ends_with("TagData");
        let tags = container.many("SimpleAccessDataToTagData", is_tag);
        let blocks = container.many("TypeOperandToProgramObj", is_block);
        let instructions = container.many("InstructionToInstrProxy", |object| {
            object.type_name().ends_with("InstructionProxyData")
        });
        for relation in document
            .root_element()
            .children()
            .filter(|node| node.is_element())
        {
            let list = match relation.attribute("RelId") {
                Some("2") => &tags,
                Some("3") => &blocks,
                Some("4") => &instructions,
                _ => continue,
            };
            for place in relation.children().filter(|node| node.is_element()) {
                let Some(position) = place
                    .attribute("Value")
                    .and_then(|text| text.trim().parse::<usize>().ok())
                else {
                    continue;
                };
                let Some(target) = list
                    .get(position)
                    .and_then(|reference| store.get(*reference))
                else {
                    continue;
                };
                let block_kind = crate::inventory::block_set(&target)
                    .and_then(|set| {
                        target
                            .enumeration(set, "BlockType")
                            .or_else(|| target.enumeration(set, "DosType"))
                    })
                    .unwrap_or("");
                for id in place.children().filter(|node| node.is_element()) {
                    let Some(number) = id
                        .attribute("RefId")
                        .and_then(|text| text.trim().parse().ok())
                    else {
                        continue;
                    };
                    if out.len() >= MAX_PARTS {
                        store.note_cut_short();
                        return out;
                    }
                    let instruction = relation.attribute("RelId") == Some("4");
                    out.push(Link {
                        number,
                        instruction,
                        name: if instruction {
                            target
                                .string("ICoreAttributes", "Author")
                                .unwrap_or_default()
                        } else {
                            target.name()
                        },
                        block_kind: block_kind.to_string(),
                        constant: target.is_a("ConstantTagData"),
                        label: false,
                        block_number: crate::inventory::block_set(&target)
                            .and_then(|set| target.number(set, "Number")),
                    });
                }
            }
        }
    }
    out
}

/// The interface of a block: the root document and the documents of the
/// parts it uses, in stored order (a root member names a part by position).
#[derive(Debug, Clone, Default)]
pub struct StoredInterface {
    /// The root document.
    pub root: Option<String>,
    /// Part documents by position; `None` for an empty place.
    pub parts: Vec<Option<String>>,
    /// Member comments: the path of member ids (`53:51`) and the text per
    /// language.
    pub comments: Vec<(String, Texts)>,
}

/// The root document of a block's interface alone.
pub fn interface_root(store: &Store<'_>, block: &Obj<'_, '_>) -> Option<String> {
    store
        .get(block.one("CurrentInterface")?)?
        .document("IInterfacePartData", "Payload")
}

/// Follows a block to its interface.
pub fn interface(store: &Store<'_>, block: &Obj<'_, '_>) -> StoredInterface {
    let mut out = StoredInterface::default();
    if let Some(root) = block
        .one("CurrentInterface")
        .and_then(|reference| store.get(reference))
    {
        out.root = root.document("IInterfacePartData", "Payload");
        for part in store.capped(
            root.many("UsedParts", |object| object.is_a("InterfacePartData")),
            MAX_PARTS,
        ) {
            out.parts.push(
                store
                    .get(part)
                    .and_then(|part| part.document("IInterfacePartData", "Payload")),
            );
        }
    }
    if let Some(comments) = block
        .one("InterfaceComments")
        .and_then(|reference| store.get(reference))
    {
        out.comments = comments.named_texts("ICommentsExpandoAttributeSet");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identity_of_an_interface_is_on_its_root() {
        assert_eq!(
            interface_guid(
                "<Root InterfaceGuid=\"ab-12\" RIdSlots=\"0\"><Member Name=\"Input\"/></Root>"
            ),
            Some("ab-12")
        );
        assert_eq!(
            interface_guid("<Root RIdSlots=\"0\"><Member InterfaceGuid=\"no\"/></Root>"),
            None
        );
        assert_eq!(
            interface_guid("<Values><V p=\"51\" v=\"InterfaceGuid=\"/></Values>"),
            None
        );
        assert_eq!(interface_guid("<Root InterfaceGuid=\""), None);
    }

    #[test]
    fn encrypted_documents_are_told_by_their_root() {
        assert!(is_encrypted(
            "<EncryptedData xmlns=\"x\"><CipherData/></EncryptedData>"
        ));
        let long = format!("<EncryptedData>{}", "é".repeat(600));
        assert!(is_encrypted(&long[..]) && is_encrypted(&format!(" {long}")));
        assert!(is_encrypted(
            "<?xml version=\"1.0\"?>\n <xenc:EncryptedData/>"
        ));
        assert!(!is_encrypted("<FlgNet><Parts/></FlgNet>"));
        assert!(!is_encrypted("<SCLSource><x>EncryptedData</x></SCLSource>"));
        assert!(!is_encrypted(""));
    }
}
