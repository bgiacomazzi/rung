//! One open file: the project the reader produced, and everything the page
//! asks about it.
//!
//! Nothing here is drawn or indexed before it is asked for. A routine is
//! drawn a few rungs at a time as it scrolls into view, and the
//! cross-reference index is built the first time a tag is hovered or
//! searched for, so a large file opens as fast as it reads.

use crate::facts::Written;
use crate::svg;
use crate::to_u32;
use crate::tree;
use crate::view::{
    DiagnosticView, DocumentView, HitView, HoverCard, RoutineView, RungView, TagRow, TagScope,
    TagTable, Target, TextNetwork, Words, XrefAlso, XrefBinding, XrefContainer, XrefMember,
    XrefRow, XrefView,
};
use rung_model::{
    Access, Convention, ExportKind, Location, Project, Routine, RoutineBody, RoutineRef, Rung,
    RungContent, Severity, SourceFormat, Tag, TagKind, TagUsage,
};
use rung_render::words::plural;
use rung_xref::{HitKind, Index, SearchOptions, TagEntry};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Most rungs drawn in one request.
pub const MAX_RUNGS_PER_REQUEST: usize = 60;
/// Most text lines given in one request.
pub const MAX_LINES_PER_REQUEST: usize = 2_000;
/// Most lines of one text network given with its rung.
const MAX_NETWORK_LINES: usize = 400;
/// Most cross-reference rows given for one tag.
pub const MAX_XREF_ROWS: usize = 2_000;
/// Most search results given.
pub const MAX_HITS: usize = 200;
/// Most rows of a tag table given in one request.
pub const MAX_TAG_ROWS: usize = 500;
/// How many writers a hover card names.
const CARD_WRITERS: usize = 3;
/// Deepest nesting of structured tag members listed in a table.
const MAX_MEMBER_DEPTH: u32 = 8;

/// An open file or project folder.
pub struct Document {
    /// Identifies it in requests from the page.
    pub id: u32,
    /// Where it was read from.
    pub path: PathBuf,
    /// What the reader produced.
    pub project: Project,
    /// When the file was last written, going by the computer it came from.
    /// A folder has no such time.
    pub written: Option<Written>,
    index: OnceLock<Index>,
    /// What a model says its tags are for; filled in after it is open.
    pub(crate) roles: crate::roles::RoleState,
    /// Routine number by owner and routine name.
    routine_ids: HashMap<(String, String), u32>,
    /// First routine of each owner.
    first_routine: HashMap<String, u32>,
}

/// The vendor's words for a convention.
pub fn words(convention: Convention) -> Words {
    match convention {
        Convention::Rockwell => Words {
            rung: "Rung",
            rungs: "rungs",
            program: "program",
            programs: "programs",
        },
        Convention::Iec => Words {
            rung: "Network",
            rungs: "networks",
            program: "object",
            programs: "objects",
        },
        Convention::Siemens => Words {
            rung: "Network",
            rungs: "networks",
            program: "block",
            programs: "blocks",
        },
    }
}

pub use rung_render::words::language_badge as badge;

/// File name and parent folder of a path, for display.
pub fn name_and_folder(path: &Path) -> (String, String) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let folder = path
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    (name, folder)
}

fn split_lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}

impl Document {
    /// Wraps a project that was just read.
    pub fn new(id: u32, path: PathBuf, project: Project) -> Self {
        let mut routine_ids = HashMap::new();
        let mut first_routine = HashMap::new();
        let mut programs_seen = HashSet::new();
        // Programs come after Add-On Instructions in the list, so where the
        // two share a name the program's routines are the ones found.
        for (number, item) in project.routines().iter().enumerate() {
            let number = to_u32(number);
            routine_ids.insert((item.owner.to_string(), item.routine.name.clone()), number);
            if item.in_add_on {
                first_routine
                    .entry(item.owner.to_string())
                    .or_insert(number);
            } else if programs_seen.insert(item.owner.to_string()) {
                first_routine.insert(item.owner.to_string(), number);
            }
        }
        Self {
            id,
            path,
            project,
            written: None,
            index: OnceLock::new(),
            roles: Default::default(),
            routine_ids,
            first_routine,
        }
    }

    /// The cross-reference index, built on first use.
    pub fn index(&self) -> &Index {
        self.index.get_or_init(|| rung_xref::build(&self.project))
    }

    pub(crate) fn convention(&self) -> Convention {
        self.project.source.convention
    }

    fn words(&self) -> Words {
        words(self.convention())
    }

    fn routine_ref(&self, routine: u32) -> Result<RoutineRef<'_>, String> {
        self.project
            .routines()
            .get(routine as usize)
            .copied()
            .ok_or_else(|| "That routine is not in this file.".to_string())
    }

    /// The routine a location names, with the rung or line as a position.
    pub fn target_of(&self, location: &Location) -> Option<Target> {
        let owner = location.program.as_deref()?;
        let routine = match location.routine.as_deref() {
            Some(name) => *self
                .routine_ids
                .get(&(owner.to_string(), name.to_string()))?,
            None => *self.first_routine.get(owner)?,
        };
        let item = self.project.routines().get(routine as usize).copied()?;
        let position = match &item.routine.body {
            RoutineBody::Rungs(rungs) => location
                .rung
                .and_then(|number| rung_position(rungs, number)),
            RoutineBody::Text(_) => location.line.map(|line| line.saturating_sub(1)),
            _ => None,
        };
        Some(Target::Routine { routine, position })
    }

    /// `Rung 14`, `Network 3, line 2`, `Line 7`.
    fn place_in_routine(&self, location: &Location) -> String {
        let word = self.words().rung;
        match (location.rung, location.line) {
            (Some(rung), Some(line)) => format!("{word} {rung}, line {line}"),
            (Some(rung), None) => format!("{word} {rung}"),
            (None, Some(line)) => format!("Line {line}"),
            (None, None) => String::new(),
        }
    }

    /// A location in words: `MainProgram › Interlocks · Rung 14`.
    pub fn place(&self, location: &Location) -> String {
        let mut path: Vec<&str> = Vec::new();
        for part in [&location.file, &location.program, &location.routine]
            .into_iter()
            .flatten()
        {
            if path.last() != Some(&part.as_str()) {
                path.push(part);
            }
        }
        let mut out = path.join(" \u{203a} ");
        let inside = self.place_in_routine(location);
        for extra in [Some(inside), location.detail.clone()]
            .into_iter()
            .flatten()
        {
            if extra.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str(" \u{b7} ");
            }
            out.push_str(&extra);
        }
        out
    }

    /// What the page needs to show the file: facts, the tree, diagnostics.
    pub fn view(&self) -> DocumentView {
        let project = &self.project;
        let controller = &project.controller;
        let source = &project.source;
        let (file_name, folder) = name_and_folder(&self.path);
        let words = self.words();
        let software = rung_render::words::software(
            source.software.as_deref(),
            source.software_version.as_deref(),
        );
        let processor = rung_render::words::processor(
            controller.processor.as_deref(),
            controller.revision.as_deref(),
        );
        let routines = project.routines();
        let lines: usize = routines.iter().map(|item| item.routine.lines().len()).sum();
        let tags = controller.tags.len()
            + controller
                .programs
                .iter()
                .map(|p| p.tags.len())
                .sum::<usize>();
        let mut summary = vec![
            plural(controller.programs.len(), words.program, words.programs),
            plural(routines.len(), "routine", "routines"),
            plural(
                project.rung_count(),
                &words.rung.to_lowercase(),
                words.rungs,
            ),
        ];
        for (count, one, many) in [
            (lines, "line of text", "lines of text"),
            (tags, "tag", "tags"),
        ] {
            if count > 0 {
                summary.push(plural(count, one, many));
            }
        }
        DocumentView {
            id: self.id,
            file_name,
            folder,
            title: controller.name.clone(),
            format: source.format.to_string(),
            software,
            processor,
            read_note: (source.format == SourceFormat::RockwellAcd)
                .then(|| "Read without Studio 5000".to_string()),
            convention: match self.convention() {
                Convention::Rockwell => "rockwell",
                Convention::Iec => "iec",
                Convention::Siemens => "siemens",
            },
            words,
            partial: matches!(source.export, ExportKind::Partial(_)),
            summary: summary.join(" \u{b7} "),
            fingerprint: project.fingerprint().to_string(),
            tree_title: tree::title(self.convention()),
            tree: tree::build(project),
            diagnostics: project
                .diagnostics
                .iter()
                .map(|d| self.diagnostic(d))
                .collect(),
            first: tree::first_routine(project),
            routines: to_u32(routines.len()),
        }
    }

    fn diagnostic(&self, diagnostic: &rung_model::Diagnostic) -> DiagnosticView {
        DiagnosticView {
            severity: match diagnostic.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Info => "info",
            },
            code: diagnostic.code.clone(),
            message: diagnostic.message.clone(),
            place: self.place(&diagnostic.location),
            target: self.target_of(&diagnostic.location),
        }
    }

    /// A routine's heading and size, without its content.
    pub fn routine(&self, routine: u32) -> Result<RoutineView, String> {
        let item = self.routine_ref(routine)?;
        let body = &item.routine.body;
        let (kind, count, notice) = match body {
            RoutineBody::Empty => ("empty", 0, None),
            RoutineBody::Rungs(rungs) => ("rungs", rungs.len(), None),
            RoutineBody::Text(lines) => ("text", lines.len(), None),
            RoutineBody::Opaque(block) => (
                "opaque",
                block.text.lines().count(),
                Some(svg::opaque_notice(block)),
            ),
        };
        let (file_name, _) = name_and_folder(&self.path);
        let mut crumbs = vec![file_name];
        if item.in_add_on {
            crumbs.push("Add-On Instructions".to_string());
        }
        crumbs.push(item.owner.to_string());
        if item.routine.name != item.owner {
            crumbs.push(item.routine.name.clone());
        }
        Ok(RoutineView {
            id: routine,
            name: item.routine.name.clone(),
            owner: item.owner.to_string(),
            crumbs,
            language: item.routine.language.to_string(),
            badge: badge(&item.routine.language, self.convention()),
            safety: item.routine.safety,
            description: item
                .routine
                .description
                .clone()
                .filter(|d| !d.trim().is_empty()),
            body: kind,
            count: to_u32(count),
            notice,
            pending_edits: item.routine.pending_edits,
            declaration: item
                .routine
                .declaration
                .as_deref()
                .map(split_lines)
                .unwrap_or_default(),
        })
    }

    /// Some rungs of a routine, drawn. Asking past the end gives fewer, or none.
    pub fn rungs(&self, routine: u32, start: u32, count: u32) -> Result<Vec<RungView>, String> {
        let item = self.routine_ref(routine)?;
        let rungs = item.routine.rungs();
        let start = (start as usize).min(rungs.len());
        let end = start
            .saturating_add((count as usize).min(MAX_RUNGS_PER_REQUEST))
            .min(rungs.len());
        let convention = self.convention();
        Ok(rungs
            .get(start..end)
            .unwrap_or(&[])
            .iter()
            .enumerate()
            .map(|(offset, rung)| rung_view(rung, to_u32(start + offset), convention))
            .collect())
    }

    /// Some lines of a text routine, or of the text an opaque routine is kept as.
    pub fn lines(&self, routine: u32, start: u32, count: u32) -> Result<Vec<String>, String> {
        let item = self.routine_ref(routine)?;
        let count = (count as usize).min(MAX_LINES_PER_REQUEST);
        Ok(match &item.routine.body {
            RoutineBody::Text(lines) => lines
                .iter()
                .skip(start as usize)
                .take(count)
                .cloned()
                .collect(),
            RoutineBody::Opaque(block) => block
                .text
                .lines()
                .skip(start as usize)
                .take(count)
                .map(str::to_string)
                .collect(),
            _ => Vec::new(),
        })
    }

    fn owner_of(&self, routine: Option<u32>) -> Option<&str> {
        self.project
            .routines()
            .get(routine? as usize)
            .map(|item| item.owner)
    }

    /// The index entry a tag reference means when written in `routine`.
    fn entry(&self, routine: Option<u32>, tag: &str) -> Option<&TagEntry> {
        let index = self.index();
        self.owner_of(routine)
            .and_then(|owner| index.lookup_in(owner, tag))
            .or_else(|| index.lookup(tag))
    }

    pub(crate) fn scope_words(&self, entry: &TagEntry) -> String {
        match entry.declaration.as_ref() {
            None => "Not declared in this file".to_string(),
            Some(declaration) => match &declaration.scope.program {
                Some(program) => program.clone(),
                None if self.convention() == Convention::Rockwell => "Controller tag".to_string(),
                None => "Global".to_string(),
            },
        }
    }

    /// The hover card of a tag, or of a routine named on a rung.
    pub fn hover(&self, routine: Option<u32>, kind: &str, text: &str) -> Option<HoverCard> {
        if kind == "name" {
            let owner = self.owner_of(routine)?;
            let target = self.target_of(&Location::routine(owner, text))?;
            return Some(HoverCard {
                name: text.to_string(),
                routine: Some(target),
                ..HoverCard::default()
            });
        }
        let entry = self.entry(routine, text)?;
        let declaration = entry.declaration.as_ref();
        let data_type = declaration.map(|d| d.data_type.clone()).unwrap_or_default();
        // A block input is written where a caller connects something to it.
        let mut writers: Vec<&Location> = entry.writers().iter().map(|r| &r.location).collect();
        writers.extend(
            entry
                .bindings
                .iter()
                .filter(|b| b.writes())
                .map(|b| &b.location),
        );
        Some(HoverCard {
            name: entry.name.clone(),
            writers_label: if data_type.eq_ignore_ascii_case("BOOL") {
                "Turned on in"
            } else {
                "Written in"
            },
            data_type,
            description: declaration
                .and_then(|d| d.description.clone())
                .filter(|d| !d.trim().is_empty()),
            scope: self.scope_words(entry),
            writers: writers
                .iter()
                .take(CARD_WRITERS)
                .map(|location| self.place(location))
                .collect(),
            writer_count: to_u32(writers.len()),
            uses: to_u32(entry.references.len()),
            undeclared: declaration.is_none(),
            alias_for: declaration.and_then(|d| d.alias_for.clone()),
            routine: None,
            role: self.role_mark(routine, text),
        })
    }

    fn xref_rows(&self, entry: &TagEntry, limit: usize) -> Vec<XrefRow> {
        entry
            .references
            .iter()
            .take(limit)
            .map(|reference| XrefRow {
                operand: reference.operand.clone(),
                owner: reference.location.program.clone().unwrap_or_default(),
                routine: reference.location.routine.clone().unwrap_or_default(),
                place: self.place_in_routine(&reference.location),
                instruction: reference.instruction.clone(),
                access: match reference.access {
                    Access::Read => "reads",
                    Access::Write => "writes",
                    Access::ReadWrite => "reads and writes",
                    _ => "",
                },
                context: reference.context.clone(),
                target: self.target_of(&reference.location),
            })
            .collect()
    }

    fn xref_bindings(&self, entry: &TagEntry) -> Vec<XrefBinding> {
        entry
            .bindings
            .iter()
            .take(MAX_XREF_ROWS)
            .map(|binding| XrefBinding {
                owner: binding.location.program.clone().unwrap_or_default(),
                routine: binding.location.routine.clone().unwrap_or_default(),
                place: self.place_in_routine(&binding.location),
                word: if binding.writes() {
                    "bound by caller"
                } else {
                    "read by caller"
                },
                text: binding.text(),
                context: binding.context.clone(),
                target: self.target_of(&binding.location),
            })
            .collect()
    }

    /// Every use of a tag.
    ///
    /// Asked from a routine, the name means what it means there. Asked from
    /// anywhere else (search, the palette), a bare name that several scopes
    /// declare gives each scope's tag: the first as the view's own, the
    /// others in `also`, so no use is left out.
    pub fn xref(&self, routine: Option<u32>, tag: &str) -> XrefView {
        let index = self.index();
        let unread = index.unread();
        let unread = (unread.routines + unread.rungs > 0).then(|| {
            format!(
                "Not searched: {} and {} kept as text or protected.",
                plural(unread.routines, "routine", "routines"),
                plural(
                    unread.rungs,
                    &self.words().rung.to_lowercase(),
                    self.words().rungs
                )
            )
        });
        let asked = match self.owner_of(routine) {
            Some(owner) => index.ask_in(owner, tag),
            None => index.ask(tag),
        };
        let container = asked.container.as_ref().map(|container| XrefContainer {
            name: container.name.clone(),
            kind: container.kind.clone(),
            total: to_u32(container.members.len() + container.members_omitted),
            members: container
                .members
                .iter()
                .map(|member| XrefMember {
                    name: member.name.clone(),
                    data_type: member.data_type.clone(),
                    uses: to_u32(member.uses),
                    ask: format!("{}.{}", container.name, member.name),
                })
                .collect(),
        });
        let Some(first) = asked.matches.first() else {
            return XrefView {
                asked: tag.to_string(),
                unread,
                container,
                ..XrefView::default()
            };
        };
        let entry = first.entry;
        let declaration = entry.declaration.as_ref();
        let mut operands: Vec<String> = Vec::new();
        for reference in &entry.references {
            if !operands.contains(&reference.operand) && operands.len() < MAX_XREF_ROWS {
                operands.push(reference.operand.clone());
            }
        }
        // The other tags of this name share what is left of the row limit.
        let others = asked.matches.len().saturating_sub(1).max(1);
        let also = asked
            .matches
            .iter()
            .skip(1)
            .map(|other| XrefAlso {
                name: other.entry.name.clone(),
                data_type: other
                    .entry
                    .declaration
                    .as_ref()
                    .map(|d| d.data_type.clone())
                    .unwrap_or_default(),
                scope: self.scope_words(other.entry),
                total: to_u32(other.entry.references.len()),
                rows: self.xref_rows(other.entry, MAX_XREF_ROWS / others),
                bindings: self.xref_bindings(other.entry),
            })
            .collect();
        XrefView {
            asked: tag.to_string(),
            name: entry.name.clone(),
            data_type: declaration.map(|d| d.data_type.clone()).unwrap_or_default(),
            description: declaration
                .and_then(|d| d.description.clone())
                .filter(|d| !d.trim().is_empty()),
            scope: self.scope_words(entry),
            total: to_u32(entry.references.len()),
            rows: self.xref_rows(entry, MAX_XREF_ROWS),
            operands,
            unread,
            bindings: self.xref_bindings(entry),
            also,
            more_scopes: to_u32(asked.scopes.saturating_sub(asked.matches.len())),
            container,
        }
    }

    /// Ranked search over tags, names, comments, logic and text.
    pub fn search(&self, query: &str, limit: u32) -> Vec<HitView> {
        let options = SearchOptions {
            limit: (limit as usize).min(MAX_HITS),
            kinds: None,
        };
        self.index()
            .search_with(query, &options)
            .into_iter()
            .map(|hit| {
                let is_tag = hit.kind == HitKind::Tag;
                // A tag's location is its scope with the name as the detail;
                // the name is already the hit's text.
                let location = if is_tag {
                    Location {
                        detail: None,
                        ..hit.location
                    }
                } else {
                    hit.location
                };
                HitView {
                    kind: match hit.kind {
                        HitKind::Tag => "tag",
                        HitKind::Name => "name",
                        HitKind::Logic => "logic",
                        HitKind::Text => "text",
                        HitKind::Comment => "comment",
                    },
                    place: self.place(&location),
                    target: if is_tag {
                        None
                    } else {
                        self.target_of(&location)
                    },
                    tag: is_tag.then(|| hit.text.clone()),
                    text: hit.text,
                    detail: hit.detail,
                }
            })
            .collect()
    }

    /// A page of a tag table.
    pub fn tags(&self, scope: TagScope, start: u32, count: u32) -> Result<TagTable, String> {
        let controller = &self.project.controller;
        let (file_name, _) = name_and_folder(&self.path);
        let missing = || "That table is not in this file.".to_string();
        let rockwell = self.convention() == Convention::Rockwell;
        let (title, crumbs, tags, declaration): (String, Vec<String>, &[Tag], Option<&str>) =
            match scope {
                TagScope::Controller => {
                    let title = match self.convention() {
                        Convention::Rockwell => "Controller Tags",
                        Convention::Siemens => "PLC tags",
                        Convention::Iec => "Global variables",
                    };
                    (title.to_string(), vec![], &controller.tags, None)
                }
                TagScope::Program { index } => {
                    let program = controller
                        .programs
                        .get(index as usize)
                        .ok_or_else(missing)?;
                    let title = if rockwell {
                        "Program Tags"
                    } else {
                        "Variables"
                    };
                    (
                        title.to_string(),
                        vec![program.name.clone()],
                        &program.tags,
                        program.declaration.as_deref(),
                    )
                }
                TagScope::Parameters { index } => {
                    let add_on = controller.add_ons.get(index as usize).ok_or_else(missing)?;
                    (
                        "Parameters".to_string(),
                        vec!["Add-On Instructions".into(), add_on.name.clone()],
                        &add_on.parameters,
                        None,
                    )
                }
                TagScope::LocalTags { index } => {
                    let add_on = controller.add_ons.get(index as usize).ok_or_else(missing)?;
                    (
                        "Local Tags".to_string(),
                        vec!["Add-On Instructions".into(), add_on.name.clone()],
                        &add_on.local_tags,
                        None,
                    )
                }
                TagScope::DataType { index } => {
                    let data_type = controller
                        .data_types
                        .get(index as usize)
                        .ok_or_else(missing)?;
                    let heading = if rockwell { "Data Types" } else { "Data types" };
                    (
                        data_type.name.clone(),
                        vec![heading.to_string()],
                        &data_type.members,
                        data_type.declaration.as_deref(),
                    )
                }
            };
        let mut all = Vec::new();
        flatten_tags(tags, 0, &mut all);
        let mut path = vec![file_name];
        path.extend(crumbs);
        path.push(title.clone());
        let count = (count as usize).min(MAX_TAG_ROWS);
        Ok(TagTable {
            title,
            crumbs: path,
            total: to_u32(all.len()),
            start,
            rows: all
                .into_iter()
                .skip(start as usize)
                .take(count)
                .map(|(tag, depth)| tag_row(tag, depth))
                .collect(),
            declaration: if start == 0 {
                declaration.map(split_lines).unwrap_or_default()
            } else {
                Vec::new()
            },
        })
    }
}

/// Position of the rung with this number. Numbers nearly always run in
/// step with positions, so that is tried before a search.
fn rung_position(rungs: &[Rung], number: u32) -> Option<u32> {
    let first = rungs.first()?.number;
    let guess = number.checked_sub(first).map(|offset| offset as usize);
    if let Some(position) =
        guess.filter(|at| rungs.get(*at).is_some_and(|rung| rung.number == number))
    {
        return Some(to_u32(position));
    }
    rungs
        .iter()
        .position(|rung| rung.number == number)
        .map(to_u32)
}

fn text_network(
    rung: &Rung,
    convention: Convention,
    notice: String,
    lines: &mut dyn Iterator<Item = &str>,
) -> TextNetwork {
    let mut shown: Vec<String> = Vec::new();
    let mut more = 0usize;
    for line in lines {
        if shown.len() < MAX_NETWORK_LINES {
            shown.push(line.to_string());
        } else {
            more += 1;
        }
    }
    TextNetwork {
        heading: svg::heading_lines(rung, convention),
        comment: rung.comment.clone().filter(|c| !c.trim().is_empty()),
        notice,
        lines: shown,
        more: to_u32(more),
    }
}

fn rung_view(rung: &Rung, position: u32, convention: Convention) -> RungView {
    let (drawing, text) = match &rung.content {
        RungContent::Ladder(_) => (Some(svg::rung(rung, convention)), None),
        RungContent::Text { language, lines } => {
            let mut lines = lines.iter().map(String::as_str);
            (
                None,
                Some(text_network(
                    rung,
                    convention,
                    language.to_string(),
                    &mut lines,
                )),
            )
        }
        RungContent::Opaque(block) => (
            None,
            Some(text_network(
                rung,
                convention,
                svg::opaque_notice(block),
                &mut block.text.lines(),
            )),
        ),
    };
    RungView {
        number: rung.number,
        position,
        svg: drawing,
        text,
    }
}

fn flatten_tags<'a>(tags: &'a [Tag], depth: u32, out: &mut Vec<(&'a Tag, u32)>) {
    for tag in tags {
        out.push((tag, depth));
        if depth < MAX_MEMBER_DEPTH {
            flatten_tags(&tag.members, depth + 1, out);
        }
    }
}

fn tag_row(tag: &Tag, depth: u32) -> TagRow {
    let data_type = match tag.dimensions.as_deref().filter(|d| !d.is_empty()) {
        Some(dimensions) => format!("{}[{dimensions}]", tag.data_type),
        None => tag.data_type.clone(),
    };
    let mut usage: Vec<String> = Vec::new();
    match &tag.usage {
        TagUsage::Input => usage.push("input".into()),
        TagUsage::Output => usage.push("output".into()),
        TagUsage::InOut => usage.push("in-out".into()),
        TagUsage::Static => usage.push("static".into()),
        TagUsage::Temp => usage.push("temp".into()),
        TagUsage::Return => usage.push("return".into()),
        TagUsage::External => usage.push("external".into()),
        TagUsage::Other(name) => usage.push(name.clone()),
        TagUsage::Unspecified
        | TagUsage::Global
        | TagUsage::Local
        | TagUsage::Constant
        | TagUsage::Member => {}
    }
    match &tag.kind {
        TagKind::Base => {}
        TagKind::Alias => usage.push("alias".into()),
        TagKind::Produced => usage.push("produced".into()),
        TagKind::Consumed => usage.push("consumed".into()),
        TagKind::Other(name) => usage.push(name.clone()),
    }
    if tag.constant || tag.usage == TagUsage::Constant {
        usage.push("constant".into());
    }
    if tag.safety {
        usage.push("safety".into());
    }
    let mut detail: Vec<String> = Vec::new();
    if let Some(alias) = &tag.alias_for {
        detail.push(format!("alias for {alias}"));
    }
    if let Some(address) = &tag.address {
        detail.push(address.clone());
    }
    if let Some(value) = &tag.initial_value {
        detail.push(format!(":= {value}"));
    }
    TagRow {
        name: tag.name.clone(),
        depth,
        data_type,
        usage: usage.join(", "),
        detail: detail.join(", "),
        description: tag.description.clone().unwrap_or_default(),
    }
}

/// True when a routine has something to draw.
pub fn has_rungs(routine: &Routine) -> bool {
    !routine.rungs().is_empty()
}
