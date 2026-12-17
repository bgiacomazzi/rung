//! Unused and never-written tags.

use crate::index::Index;
use crate::names::fold;
use crate::scan::single_path;
use crate::types::{Declaration, TagEntry, TagSummary, UsageReport};
use rung_model::{Access, TagKind, TagUsage};

/// An alias of an alias of an alias: chains longer than this are not followed.
const MAX_ALIAS_ROUNDS: usize = 16;

/// What is known about how a tag is used, shared between a tag and its aliases.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Seen {
    referenced: bool,
    written: bool,
    unknown: bool,
    mentioned: bool,
}

impl Seen {
    fn of(entry: &TagEntry) -> Self {
        Self {
            referenced: !entry.references.is_empty(),
            // A parameter a caller gives a value to is written, though not
            // by the block's own logic.
            written: entry.references.iter().any(|r| r.writes())
                || entry.bindings.iter().any(|b| b.writes()),
            unknown: entry.references.iter().any(|r| r.access == Access::Unknown),
            mentioned: !entry.unread_mentions.is_empty(),
        }
    }

    /// What the uses of one part of a tag say (`.3` of `Word.3`): the uses
    /// of that part, of anything inside it, and of the whole tag.
    fn of_part(entry: &TagEntry, part: &str) -> Self {
        let inside = |member: &str| {
            let member = fold(member);
            member.is_empty()
                || member
                    .strip_prefix(part)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
        };
        let uses = || {
            entry
                .references
                .iter()
                .filter(|reference| inside(&reference.member))
        };
        Self {
            referenced: uses().next().is_some(),
            written: uses().any(|reference| reference.writes())
                || entry.bindings.iter().any(|binding| binding.writes()),
            unknown: uses().any(|reference| reference.access == Access::Unknown),
            mentioned: !entry.unread_mentions.is_empty(),
        }
    }

    fn merged(self, other: Self) -> Self {
        Self {
            referenced: self.referenced || other.referenced,
            written: self.written || other.written,
            unknown: self.unknown || other.unknown,
            mentioned: self.mentioned || other.mentioned,
        }
    }
}

fn summary(entry: &TagEntry) -> TagSummary {
    let declaration = entry.declaration.as_ref();
    TagSummary {
        name: entry.name.clone(),
        scope: declaration.map(|d| d.scope.clone()).unwrap_or_default(),
        data_type: declaration.map(|d| d.data_type.clone()).unwrap_or_default(),
        description: declaration.and_then(|d| d.description.clone()),
        uses: entry.references.len(),
        note: declaration.and_then(note),
    }
}

/// A fact from the declaration that may explain why logic never writes the tag.
fn note(declaration: &Declaration) -> Option<String> {
    if let Some(target) = &declaration.alias_for {
        return Some(format!("alias of {target}"));
    }
    if let Some(address) = &declaration.address {
        return Some(format!("has the hardware address {address}"));
    }
    if declaration.constant || declaration.usage == TagUsage::Constant {
        return Some("constant".to_string());
    }
    match declaration.kind {
        TagKind::Consumed => return Some("consumed from another controller".to_string()),
        TagKind::Produced => return Some("produced for other controllers".to_string()),
        _ => {}
    }
    match declaration.usage {
        TagUsage::Input => Some("input parameter".to_string()),
        TagUsage::InOut => Some("in-out parameter".to_string()),
        TagUsage::External => Some("external variable".to_string()),
        _ => None,
    }
}

/// An alias and the tag it points at.
struct AliasLink {
    alias: usize,
    target: usize,
    /// What of the tag the alias names, folded (`.3` for an alias of
    /// `Word.3`); empty for an alias of the whole tag.
    part: String,
}

impl Index {
    /// For each entry that is an alias, the entry it points at.
    fn alias_links(&self) -> Vec<AliasLink> {
        let dialect = self.dialect();
        let mut links = Vec::new();
        for (number, entry) in self.entries.iter().enumerate() {
            let Some(declaration) = &entry.declaration else {
                continue;
            };
            let Some(target) = declaration.alias_for.as_deref() else {
                continue;
            };
            let Some(path) = single_path(target, dialect) else {
                continue;
            };
            let owner = declaration.scope.program.as_deref().and_then(|name| {
                let key = fold(name);
                self.names
                    .programs
                    .get(&key)
                    .or_else(|| self.names.add_ons.get(&key))
            });
            if let Some(target) = self.names.find(owner, &path, dialect.logix) {
                if target != number {
                    links.push(AliasLink {
                        alias: number,
                        target,
                        part: fold(path.after_base),
                    });
                }
            }
        }
        links
    }

    /// Unused tags, never-written tags, and how far to trust the lists.
    ///
    /// A tag and its aliases are one thing here: a write through an alias
    /// is a write of the tag, and a tag used only through an alias is used.
    /// An alias of one part of a tag (`Word.3`) is that part only: it is
    /// used and written with that part and with the whole tag, and not with
    /// the tag's other parts or their aliases.
    pub fn usage(&self) -> UsageReport {
        let mut seen: Vec<Seen> = self.entries.iter().map(Seen::of).collect();
        let links = self.alias_links();
        // An alias of a part starts with what the tag's own uses say of
        // that part.
        for link in links.iter().filter(|link| !link.part.is_empty()) {
            if let (Some(target), Some(slot)) =
                (self.entries.get(link.target), seen.get_mut(link.alias))
            {
                *slot = slot.merged(Seen::of_part(target, &link.part));
            }
        }
        // Two aliases of the same part are one thing; the first stands for
        // the others.
        let mut first_of_part: std::collections::HashMap<(usize, &str), usize> =
            std::collections::HashMap::new();
        // (from, to, both ways)
        let mut flows: Vec<(usize, usize, bool)> = Vec::new();
        for link in &links {
            if link.part.is_empty() {
                flows.push((link.alias, link.target, true));
                continue;
            }
            flows.push((link.alias, link.target, false));
            let first = *first_of_part
                .entry((link.target, link.part.as_str()))
                .or_insert(link.alias);
            if first != link.alias {
                flows.push((link.alias, first, true));
            }
        }
        for _ in 0..MAX_ALIAS_ROUNDS {
            let mut changed = false;
            for &(from, to, both_ways) in &flows {
                let (Some(a), Some(t)) = (seen.get(from).copied(), seen.get(to).copied()) else {
                    continue;
                };
                let both = a.merged(t);
                if both != t {
                    changed = true;
                    if let Some(slot) = seen.get_mut(to) {
                        *slot = both;
                    }
                }
                if both_ways && both != a {
                    changed = true;
                    if let Some(slot) = seen.get_mut(from) {
                        *slot = both;
                    }
                }
            }
            if !changed {
                break;
            }
        }

        let mut report = UsageReport {
            unread: self.unread,
            partial: self.partial,
            ..UsageReport::default()
        };
        // Report in name order, as `tags()` lists them.
        for number in self.by_name.values().flatten() {
            let (Some(entry), Some(seen)) = (self.entries.get(*number), seen.get(*number)) else {
                continue;
            };
            if entry.declaration.is_none() {
                report.undeclared.push(summary(entry));
            } else if !seen.referenced && seen.mentioned {
                report.mentioned_only_in_unread.push(summary(entry));
            } else if !seen.referenced {
                report.unused.push(summary(entry));
            } else if !seen.written && !seen.unknown {
                report.never_written.push(summary(entry));
            }
        }
        report
    }

    /// Declared tags with no use anywhere. See [`UsageReport::unused`].
    pub fn unused(&self) -> Vec<TagSummary> {
        self.usage().unused
    }

    /// Declared tags that are read and never written. See
    /// [`UsageReport::never_written`].
    pub fn never_written(&self) -> Vec<TagSummary> {
        self.usage().never_written
    }
}
