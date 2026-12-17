//! The index and how names are resolved in it.

use crate::names::fold;
use crate::scan::{leading_path, single_path, Dialect, PathTok};
use crate::search::Doc;
use crate::types::{CallGraph, TagEntry, Unread};
use rung_model::{Access, Convention, Diagnostic, Location, Role};
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use std::collections::BTreeMap;

/// A program, block or Add-On Instruction as a scope for names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Owner {
    /// Name as declared.
    pub name: String,
    /// Declared tags, folded name to entry.
    pub tags: BTreeMap<String, usize>,
    /// Routines, folded name to the name as declared.
    pub routines: BTreeMap<String, String>,
    /// The routine that runs when the owner is called, when that is clear.
    pub body: Option<String>,
    /// What the owner is, in the words of
    /// [`Container::kind`](crate::Container::kind).
    pub kind: String,
    /// A global variable list whose variables need the list's name in front.
    pub qualified_only: bool,
}

/// Which part of a written path names the tag it was resolved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Via {
    /// The first name: `Timer1` in `Timer1.DN`.
    Base,
    /// The name after the first dot: `Start` in `GVL.Start`, `"DB".Start`
    /// and `THIS^.Start`.
    Member,
}

impl Via {
    /// What `path` says after the tag's own name (`.DN`, `[3].Speed`).
    pub(crate) fn rest<'a>(self, path: &PathTok<'a>) -> &'a str {
        match self {
            Via::Base => path.after_base,
            Via::Member => path.after_member,
        }
    }
}

/// Every declared name, for resolving a reference to its entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Names {
    /// Controller-scope tags and global variables.
    pub controller: BTreeMap<String, usize>,
    /// Programs, POUs and blocks by folded name.
    pub programs: BTreeMap<String, Owner>,
    /// Add-On Instructions by folded name.
    pub add_ons: BTreeMap<String, Owner>,
    /// Names used in logic that nothing declares.
    pub undeclared: BTreeMap<String, usize>,
    /// IEC only: the variables of global variable lists that may be named
    /// without the list, folded name to entry. `None` when more than one
    /// such list declares the name, so the bare name does not say which.
    pub globals: BTreeMap<String, Option<usize>>,
}

impl Names {
    /// The entry a reference written inside `owner` points at, if the name
    /// is known.
    ///
    /// Order: a `\Program.Tag` reference goes to that program; otherwise the
    /// owner's own tags, then controller scope, then (IEC) a variable of a
    /// global variable list that may be named without the list, then
    /// (outside Logix) a tag of the program or data block named by the first
    /// part of the path (`GVL.Start`, `"HMI_DB".Start`), then names seen
    /// before without a declaration. A Siemens `#name` is only looked for in
    /// the owner, a quoted Siemens name only outside it.
    pub(crate) fn find(
        &self,
        owner: Option<&Owner>,
        path: &PathTok<'_>,
        logix: bool,
    ) -> Option<usize> {
        self.find_how(owner, path, logix).map(|(entry, _)| entry)
    }

    /// [`Names::find`], and which part of the path named the tag.
    pub(crate) fn find_how(
        &self,
        owner: Option<&Owner>,
        path: &PathTok<'_>,
        logix: bool,
    ) -> Option<(usize, Via)> {
        let (name, member, via) = effective_name(path);
        let undeclared = || {
            self.undeclared
                .get(&undeclared_key(owner, path))
                .map(|entry| (*entry, via))
        };
        if let Some(program) = path.program {
            let scoped = self
                .programs
                .get(&fold(program))
                .and_then(|p| p.tags.get(&fold(path.base)));
            return scoped.map(|entry| (*entry, Via::Base)).or_else(undeclared);
        }
        if !path.quoted {
            if let Some(found) = owner.and_then(|o| o.tags.get(&name)) {
                return Some((*found, via));
            }
        }
        if !path.local {
            if let Some(found) = self.controller.get(&name) {
                return Some((*found, via));
            }
            if !path.quoted {
                if let Some(Some(found)) = self.globals.get(&name) {
                    return Some((*found, via));
                }
            }
            if !logix && via == Via::Base {
                let through = member.and_then(|member| {
                    self.programs
                        .get(&name)
                        .and_then(|p| p.tags.get(&fold(member)))
                });
                if let Some(found) = through {
                    return Some((*found, Via::Member));
                }
            }
        }
        undeclared()
    }

    /// The program, block or Add-On Instruction of this name.
    pub(crate) fn owner(&self, name: &str) -> Option<&Owner> {
        let key = fold(name);
        self.programs.get(&key).or_else(|| self.add_ons.get(&key))
    }
}

/// The folded base name of a path, the member after it, and which of the
/// two the name is. `THIS^.x` and `SUPER^.x` name `x`.
fn effective_name<'a>(path: &PathTok<'a>) -> (String, Option<&'a str>, Via) {
    let name = fold(path.base);
    match path.member {
        Some(member) if crate::names::is_self_word(&name) && !path.quoted && !path.local => {
            (fold(member), None, Via::Member)
        }
        member => (name, member, Via::Base),
    }
}

/// Which part of a path names the tag when nothing declares it.
pub(crate) fn named_by(path: &PathTok<'_>) -> Via {
    effective_name(path).2
}

/// The key of an undeclared name. One key per base name across the
/// project: without a declaration there is no telling whether two programs
/// mean the same thing by it. The exception is a Siemens `#name`, which the
/// file itself marks as local to its block.
pub(crate) fn undeclared_key(owner: Option<&Owner>, path: &PathTok<'_>) -> String {
    let name = effective_name(path).0;
    match owner {
        Some(owner) if path.local => format!("#{}#{name}", fold(&owner.name)),
        _ => name,
    }
}

/// The display name of an undeclared path: the base as written.
pub(crate) fn undeclared_name(path: &PathTok<'_>) -> String {
    let name = fold(path.base);
    match path.member {
        Some(member) if crate::names::is_self_word(&name) && !path.quoted && !path.local => {
            member.to_string()
        }
        _ => path.base.to_string(),
    }
}

/// Where an instruction sits: which rung row, which step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Site {
    pub rung: u32,
    pub step: u32,
}

/// A tag used by a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepUse {
    pub entry: usize,
    pub operand: String,
    pub access: Access,
}

/// One instruction of a ladder rung, with its place in the power flow.
///
/// `x` is its position reading branch legs top to bottom, `y` reading them
/// bottom to top. Instruction A is upstream of B exactly when A comes first
/// in both readings: two instructions in series keep their order either way,
/// two on legs of the same branch swap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub mnemonic: String,
    pub text: String,
    pub role: Role,
    pub negated: bool,
    pub x: u32,
    pub y: u32,
    pub uses: Vec<StepUse>,
}

impl Step {
    /// True when this step is upstream of `other` on the rung.
    pub(crate) fn feeds(&self, other: &Step) -> bool {
        self.x < other.x && self.y < other.y
    }
}

/// The instructions of one ladder rung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RungRow {
    pub location: Location,
    pub steps: Vec<Step>,
    /// False for a rung with more instructions than
    /// [`MAX_FLOW_STEPS`](crate::MAX_FLOW_STEPS): its uses are indexed, its
    /// power flow is not worked out.
    pub analysed: bool,
}

/// The cross-reference of one project.
///
/// Built once by [`build`](crate::build); every question after that is
/// answered from memory without the project. Serialises to JSON as
/// `{"version", "tags", "call_graph", "diagnostics"}`; the tables behind
/// search and the power-flow questions are not written out, so an index is
/// rebuilt from the project rather than loaded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    pub(crate) convention: Convention,
    pub(crate) partial: bool,
    pub(crate) entries: Vec<TagEntry>,
    /// For each entry, the site of each of its references (`None` for text).
    pub(crate) sites: Vec<Vec<Option<Site>>>,
    /// Folded tag name to the entries with that name, controller scope first.
    pub(crate) by_name: BTreeMap<String, Vec<usize>>,
    pub(crate) names: Names,
    pub(crate) rungs: Vec<RungRow>,
    pub(crate) call_graph: CallGraph,
    pub(crate) docs: Vec<Doc>,
    pub(crate) unread: Unread,
    pub(crate) diagnostics: Vec<Diagnostic>,
}

impl Serialize for Index {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("Index", 4)?;
        out.serialize_field("version", &crate::XREF_VERSION)?;
        out.serialize_field("tags", &self.tags())?;
        out.serialize_field("call_graph", &self.call_graph)?;
        out.serialize_field("diagnostics", &self.diagnostics)?;
        out.end()
    }
}

impl Index {
    pub(crate) fn dialect(&self) -> Dialect {
        Dialect::operands(self.convention)
    }

    /// Entry numbers for what the user typed.
    pub(crate) fn find_all(&self, tag: &str, program: Option<&str>) -> Vec<usize> {
        self.resolve(tag, program)
            .into_iter()
            .map(|(entry, _)| entry)
            .collect()
    }

    /// The entries that what the user typed can mean, each with what the
    /// typed text says after the tag's own name (`.DN` of `Timer1.DN`,
    /// nothing for `MAIN.bMotor`, which names the variable `bMotor` of
    /// `MAIN`). Controller scope first, then the scopes in project order.
    pub(crate) fn resolve(&self, tag: &str, program: Option<&str>) -> Vec<(usize, String)> {
        let trimmed = tag.trim();
        let dialect = self.dialect();
        let Some(path) = single_path(trimmed, dialect).or_else(|| leading_path(trimmed, dialect))
        else {
            // Not a path in this vendor's spelling: try it as a bare name.
            return self
                .by_name
                .get(&fold(trimmed))
                .into_iter()
                .flatten()
                .map(|entry| (*entry, String::new()))
                .collect();
        };
        let owner = program.and_then(|name| self.names.owner(name));
        let mut found: Vec<(usize, String)> = Vec::new();
        if let Some((first, via)) = self.names.find_how(owner, &path, dialect.logix) {
            found.push((first, via.rest(&path).to_string()));
        }
        if program.is_some() {
            return found;
        }
        // `Program.Tag` typed by hand works for every vendor.
        if found.is_empty() {
            let through = path.member.and_then(|member| {
                let owner = self.names.owner(path.base)?;
                owner.tags.get(&fold(member)).copied()
            });
            found.extend(through.map(|entry| (entry, path.after_member.to_string())));
        }
        if path.program.is_none() {
            // The first is known; the others are only compared with it, so
            // a name declared in very many scopes costs one pass.
            let first = found.first().map(|(entry, _)| *entry);
            for other in self.by_name.get(&fold(path.base)).into_iter().flatten() {
                if Some(*other) != first {
                    found.push((*other, path.after_base.to_string()));
                }
            }
        }
        found
    }

    /// Everything about a tag.
    ///
    /// `tag` may be a base tag (`Motor1_Fault`) or a member or bit of one
    /// (`Motor1_Fault.Latched`, `Timer1.DN`, `Recipe[3].Speed`); the entry is
    /// the base tag's, and [`TagEntry::references_to`] narrows it. Letter
    /// case is ignored. `\Program.Tag` and `Program.Tag` reach a
    /// program-scope tag. When several scopes declare the name, the
    /// controller-scope one is returned; [`Index::lookup_all`] gives all.
    pub fn lookup(&self, tag: &str) -> Option<&TagEntry> {
        self.find_all(tag, None)
            .first()
            .and_then(|index| self.entries.get(*index))
    }

    /// Every tag with this name, controller scope first, then program scopes
    /// in project order.
    pub fn lookup_all(&self, tag: &str) -> Vec<&TagEntry> {
        self.find_all(tag, None)
            .iter()
            .filter_map(|index| self.entries.get(*index))
            .collect()
    }

    /// The tag that `tag` means when written inside `program` (a program,
    /// block or Add-On Instruction): its own tag if it declares one,
    /// otherwise the controller-scope one.
    pub fn lookup_in(&self, program: &str, tag: &str) -> Option<&TagEntry> {
        self.find_all(tag, Some(program))
            .first()
            .and_then(|index| self.entries.get(*index))
    }

    /// Every tag in the index, sorted by name without regard to case; tags
    /// with the same name in several scopes keep project order.
    pub fn tags(&self) -> Vec<&TagEntry> {
        self.by_name
            .values()
            .flatten()
            .filter_map(|index| self.entries.get(*index))
            .collect()
    }

    /// Every tag in the index in the order it was filed: the declared tags
    /// in project order (controller scope, then each Add-On Instruction,
    /// then each program or block), then the names logic uses and nothing
    /// declares.
    pub fn entries(&self) -> &[TagEntry] {
        &self.entries
    }

    /// Number of tags in the index.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when the index has no tags.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Which routines call which.
    pub fn call_graph(&self) -> &CallGraph {
        &self.call_graph
    }

    /// How much of the project could not be read as logic and so is not in
    /// the index.
    pub fn unread(&self) -> Unread {
        self.unread
    }

    /// What the index builder had to say: names declared twice in one
    /// scope, rungs nested too deeply to walk.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}
