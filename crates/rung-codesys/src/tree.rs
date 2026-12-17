//! The project tree: one entry per `.meta` member.

use crate::kinds::{kind, Kind};
use crate::value::{Object, Value};
use std::collections::{HashMap, HashSet};

/// The parent of an object at the top of the tree.
pub(crate) const NO_PARENT: &str = "00000000-0000-0000-0000-000000000000";

/// What the `.meta` member of an object says.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub guid: String,
    pub parent: String,
    pub name: String,
    pub type_id: String,
    pub kind: Kind,
    /// The folder the object is shown in, when it is in one.
    pub folder: Option<String>,
    /// "Exclude from build" in the object's properties.
    pub excluded: bool,
    /// When the object was last changed, in 100 ns steps since year 1.
    pub changed: Option<i64>,
}

/// True for the 36-character form of a GUID. Member names are built from
/// GUIDs read out of the file, so nothing else may pass.
pub(crate) fn is_guid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

impl Entry {
    pub(crate) fn from_meta(meta: &Object) -> Option<Entry> {
        let guid = meta
            .get("Guid")?
            .as_guid()
            .filter(|guid| is_guid(guid))?
            .to_ascii_lowercase();
        let parent = meta
            .get("ParentGuid")
            .and_then(Value::as_guid)
            .unwrap_or(NO_PARENT)
            .to_ascii_lowercase();
        let type_id = meta
            .get("TypeGuid")
            .and_then(Value::as_guid)
            .unwrap_or("")
            .to_ascii_lowercase();
        let name = meta
            .get("Name")
            .and_then(Value::as_name)
            .unwrap_or("")
            .to_string();
        let mut folder = None;
        let mut excluded = false;
        if let Some(Value::Map(properties)) = meta.get("Properties") {
            for (_, property) in properties {
                let Some(property) = property.as_object() else {
                    continue;
                };
                if let Some(Value::Map(parents)) = property.get("ParentObjects") {
                    folder = parents
                        .first()
                        .and_then(|(_, folder)| folder.as_guid())
                        .map(str::to_ascii_lowercase);
                }
                if property.flag("ExcludeFromBuild") == Some(true) {
                    excluded = true;
                }
            }
        }
        let changed = meta.get("Timestamp").and_then(Value::as_i64);
        Some(Entry {
            kind: kind(&type_id),
            guid,
            parent,
            name,
            type_id,
            folder,
            excluded,
            changed,
        })
    }
}

/// Every entry, with who is under whom.
#[derive(Debug, Default)]
pub(crate) struct Tree {
    pub entries: Vec<Entry>,
    by_guid: HashMap<String, usize>,
    children: HashMap<String, Vec<usize>>,
}

/// Longest chain of parents or folders followed; a loop in the file ends here.
const MAX_CHAIN: usize = 64;

impl Tree {
    pub(crate) fn new(mut entries: Vec<Entry>) -> Self {
        entries.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.guid.clone()));
        // An object is one entry however many members claim its GUID: the
        // first by name stands for it.
        let mut seen = HashSet::with_capacity(entries.len());
        entries.retain(|entry| seen.insert(entry.guid.clone()));
        let mut by_guid = HashMap::with_capacity(entries.len());
        let mut children: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, entry) in entries.iter().enumerate() {
            by_guid.insert(entry.guid.clone(), at);
            children.entry(entry.parent.clone()).or_default().push(at);
        }
        Self {
            entries,
            by_guid,
            children,
        }
    }

    pub(crate) fn get(&self, guid: &str) -> Option<&Entry> {
        self.by_guid.get(guid).and_then(|at| self.entries.get(*at))
    }

    /// The objects directly under `guid`, by name.
    pub(crate) fn children(&self, guid: &str) -> impl Iterator<Item = &Entry> {
        self.children
            .get(guid)
            .into_iter()
            .flatten()
            .filter_map(|at| self.entries.get(*at))
    }

    /// Where the object sits, as the vendor tree shows it: the devices and
    /// applications above it, then its folders.
    pub(crate) fn path(&self, entry: &Entry) -> Option<String> {
        let mut parts = Vec::new();
        let mut folder = entry.folder.as_deref();
        for _ in 0..MAX_CHAIN {
            let Some(found) = folder.and_then(|guid| self.get(guid)) else {
                break;
            };
            parts.push(found.name.clone());
            folder = found.folder.as_deref();
        }
        let mut above = self.get(&entry.parent);
        for _ in 0..MAX_CHAIN {
            let Some(found) = above else { break };
            if matches!(found.kind, Kind::Device | Kind::Application) {
                parts.push(found.name.clone());
            }
            above = self.get(&found.parent);
        }
        parts.reverse();
        let path = parts.join("/");
        (!path.is_empty()).then_some(path)
    }
}
