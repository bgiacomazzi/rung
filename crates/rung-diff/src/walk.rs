//! Walking two projects side by side and writing the change list.

use crate::declare;
use crate::identity;
use crate::lines::{self, Hunk};
use crate::names;
use crate::rename::{self, Candidates, Named, Renames};
use crate::rungs::{self, Op};
use crate::sentence::{self, plural};
use crate::structure::{self, Move};
use crate::tree;
use crate::types::*;
use rung_model::{
    AddOn, Controller, Convention, DataType, Location, Module, Node, Program, ProgramKind, Project,
    Routine, RoutineBody, Rung, RungContent, Tag, TagUsage, Task, MAX_NODE_DEPTH, MAX_TAG_DEPTH,
};
use std::collections::HashMap;

mod code;
mod declarations;
mod logic;
mod renames;
mod settings;

pub(crate) use code::program_word;
use declarations::member_clauses;
pub(crate) use logic::describe_pair;
use logic::{added_pair, removed_pair};
use renames::find_renames;
use renames::keys;

/// What a rung is called in this project's editor.
#[derive(Clone, Copy)]
struct RungWord {
    one: &'static str,
    many: &'static str,
    lower: &'static str,
}

impl RungWord {
    fn of(project: &Project) -> Self {
        match project.source.convention {
            Convention::Rockwell => RungWord {
                one: "Rung",
                many: "Rungs",
                lower: "rung",
            },
            Convention::Iec | Convention::Siemens => RungWord {
                one: "Network",
                many: "Networks",
                lower: "network",
            },
        }
    }

    /// "Rung 4" or "Rungs 4 to 9".
    fn span(&self, numbers: &[u32]) -> String {
        match (numbers.first(), numbers.last()) {
            (Some(first), Some(last)) if numbers.len() > 1 => {
                format!("{} {first} to {last}", self.many)
            }
            (Some(first), _) => format!("{} {first}", self.one),
            _ => self.one.to_string(),
        }
    }
}

/// Where a routine sits.
#[derive(Clone, Copy)]
struct Place<'a> {
    owner: &'a str,
    routine: &'a str,
    safety: bool,
}

impl Place<'_> {
    fn location(&self) -> Location {
        Location::routine(self.owner, self.routine)
    }
}

/// The rungs and text lines one confirmed rename touches.
#[derive(Default)]
struct RenameHits {
    rungs: Vec<RungPair>,
    lines: usize,
    safety: bool,
}

struct Walk<'a> {
    options: &'a DiffOptions,
    word: RungWord,
    renames: Renames,
    hits: Vec<RenameHits>,
    changes: Vec<Change>,
    unchanged_rungs: usize,
    /// Rungs that are the same once renamed names are read as their new
    /// ones. A rung that changed besides is not one of them.
    renamed_rungs: usize,
    /// True once a difference in comments or spacing of text was found:
    /// the fingerprints differ for it, the logic does not.
    layout_only: bool,
}

fn change(
    kind: ChangeKind,
    subject: Subject,
    category: Category,
    location: Location,
    sentence: String,
) -> Change {
    Change {
        id: String::new(),
        kind,
        subject,
        category,
        location,
        safety: false,
        sentence,
        terms: Vec::new(),
        rungs: Vec::new(),
        lines: Vec::new(),
        occurrences: 1,
    }
}

/// What a change is about and where.
struct What {
    subject: Subject,
    category: Category,
    location: Location,
    safety: bool,
}

fn or_nothing(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("nothing")
}

/// `- line` and `+ line` for the differing lines of two declarations, and
/// the lines laid side by side with a little context.
fn text_difference(old: &[String], new: &[String], context: usize) -> (Vec<String>, Vec<LinePair>) {
    let mut terms = Vec::new();
    let mut pairs = Vec::new();
    for hunk in lines::hunks(old, old, new, context) {
        terms.extend(hunk.terms);
        pairs.extend(hunk.pairs);
    }
    (lines::limit_terms(terms), pairs)
}

/// Compares two projects.
pub(crate) fn run(old: &Project, new: &Project, options: &DiffOptions) -> ProjectDiff {
    if old.check_depth().is_err() || new.check_depth().is_err() {
        return not_walked(old, new);
    }
    let old_side = Side::of(old);
    let new_side = Side::of(new);
    let order = identity::order(old, new);
    if !identity::same_vendor(old, new) {
        // Two vendors name and build everything differently: every line
        // would be a change and none of them would mean anything.
        return ProjectDiff {
            version: DIFF_VERSION,
            verdict: Some(identity::verdict(old, new, false, 0)),
            old: old_side,
            new: new_side,
            identical: false,
            changes: Vec::new(),
            unchanged_rungs: 0,
            not_compared: 0,
            order: Some(order),
        };
    }
    let (whole_old, whole_new) = (old, new);
    // Files of two formats are compared on what both readers read; see `level`.
    let levelled = crate::level::mixed(old, new).then(|| crate::level::level(old, new));
    let not_compared = levelled
        .as_ref()
        .map_or(0, |levelled| levelled.not_compared);
    let (old, new) = match &levelled {
        Some(levelled) => (&levelled.old, &levelled.new),
        None => (old, new),
    };
    let mixed = levelled.is_some();
    let identical = old_side.fingerprint == new_side.fingerprint;

    // The old project laid out as the new one: renamed programs and routines
    // under their new names, moved routines in their new programs, and every
    // renamed name read as its new one where text is compared as text.
    let mut structure = if identical {
        structure::Structure {
            old: old.clone(),
            renames: Vec::new(),
            moves: Vec::new(),
        }
    } else {
        structure::align(old, new)
    };
    let renames = if options.detect_renames && !identical {
        find_renames(&structure.old, new)
    } else {
        Renames::default()
    };
    let renames = renames.with_containers(std::mem::take(&mut structure.renames));
    structure::read_through(&mut structure.old, &renames);
    // A name the reader took from the file or folder is not the program's:
    // another folder is not a rename.
    if identity::own_name(old).is_none() || identity::own_name(new).is_none() {
        structure
            .old
            .controller
            .name
            .clone_from(&new.controller.name);
    }
    let old = &structure.old;

    let mut walk = Walk {
        options,
        word: RungWord::of(new),
        hits: renames.list.iter().map(|_| RenameHits::default()).collect(),
        renames,
        changes: Vec::new(),
        unchanged_rungs: 0,
        renamed_rungs: 0,
        layout_only: false,
    };
    walk.controller(&old.controller, &new.controller);
    walk.tasks(&old.controller.tasks, &new.controller.tasks);
    walk.programs(&old.controller.programs, &new.controller.programs);
    walk.add_ons(&old.controller.add_ons, &new.controller.add_ons);
    walk.data_types(&old.controller.data_types, &new.controller.data_types);
    walk.tags(&old.controller.tags, &new.controller.tags, None, false);
    walk.modules(&old.controller.modules, &new.controller.modules);

    let mut changes = walk.rename_changes();
    changes.extend(structure.moves.iter().map(moved_routine));
    changes.append(&mut walk.changes);
    crate::fanout::state(new, &mut changes);
    let logic_change = changes
        .iter()
        .any(|change| change.category != Category::Documentation);
    // Across formats the fingerprints always differ (each reader reads a
    // different share), so there "identical" means nothing was found in what
    // both read.
    // Comments and spacing of text are in the fingerprint and are not logic.
    let identical = if mixed {
        !logic_change
    } else {
        identical || (walk.layout_only && !logic_change)
    };
    if !identical && !logic_change {
        // The fingerprints differ and nothing above explains why. Say so
        // rather than report two different files as the same.
        changes.push(change(
            ChangeKind::Changed,
            Subject::Controller,
            Category::Logic,
            Location::project(),
            "The two files differ in a way this comparison does not itemise.".to_string(),
        ));
    }
    for (index, change) in changes.iter_mut().enumerate() {
        change.id = format!("c{}", index + 1);
    }
    ProjectDiff {
        version: DIFF_VERSION,
        old: old_side,
        new: new_side,
        identical,
        changes,
        unchanged_rungs: walk.unchanged_rungs,
        not_compared,
        verdict: Some(identity::verdict(
            whole_old,
            whole_new,
            identical,
            walk.unchanged_rungs + walk.renamed_rungs,
        )),
        order: Some(order),
    }
}

/// The result for two files of which one nests deeper than is walked:
/// nothing of either is read past its names.
fn not_walked(old: &Project, new: &Project) -> ProjectDiff {
    let side = |project: &Project| Side {
        name: project.controller.name.clone(),
        file_name: project.source.file_name.clone(),
        format: project.source.format.to_string(),
        fingerprint: rung_model::Fingerprint::of(b""),
        omitted: project.source.omitted,
    };
    let mut only = change(
        ChangeKind::Changed,
        Subject::Controller,
        Category::Logic,
        Location::project(),
        format!(
            "Not compared: one of the files nests deeper than {} levels.",
            MAX_NODE_DEPTH.max(MAX_TAG_DEPTH)
        ),
    );
    only.id = "c1".to_string();
    ProjectDiff {
        version: DIFF_VERSION,
        old: side(old),
        new: side(new),
        identical: false,
        changes: vec![only],
        unchanged_rungs: 0,
        not_compared: 0,
        verdict: None,
        order: None,
    }
}

/// The change that reports a routine now in another program.
fn moved_routine(moved: &Move) -> Change {
    let mut entry = change(
        ChangeKind::Moved,
        Subject::Routine,
        Category::Logic,
        Location::routine(&moved.to, &moved.routine),
        format!(
            "Routine {} moved from {} to {}.",
            moved.routine, moved.from, moved.to
        ),
    );
    entry.safety = moved.safety;
    entry.terms = vec![format!("{} -> {}", moved.from, moved.to)];
    entry
}

/// How the items of two lists pair up by name.
pub(crate) struct ByName {
    /// For each new item, the old item with the same name.
    pub old_of_new: Vec<Option<usize>>,
    /// Old items with no partner, in order.
    pub only_old: Vec<usize>,
}

/// Pairs items by name. `old_names` are the names to look for on the new
/// side (an old tag is looked up under its new name when it was renamed).
pub(crate) fn by_name(old_names: &[&str], new_names: &[&str]) -> ByName {
    let mut waiting: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, name) in old_names.iter().enumerate().rev() {
        waiting.entry(*name).or_default().push(index);
    }
    let old_of_new: Vec<Option<usize>> = new_names
        .iter()
        .map(|name| waiting.get_mut(name).and_then(Vec::pop))
        .collect();
    let mut only_old: Vec<usize> = waiting.into_values().flatten().collect();
    only_old.sort_unstable();
    ByName {
        old_of_new,
        only_old,
    }
}

impl Walk<'_> {
    fn push(&mut self, change: Change) {
        self.changes.push(change);
    }

    fn documentation(
        &mut self,
        subject: Subject,
        location: Location,
        what: String,
        old: &Option<String>,
        new: &Option<String>,
    ) {
        if !self.options.documentation || old == new {
            return;
        }
        let verb = match (old, new) {
            (None, Some(_)) => "was added",
            (Some(_), None) => "was removed",
            _ => "changed",
        };
        let mut entry = change(
            ChangeKind::Changed,
            subject,
            Category::Documentation,
            location,
            format!("{what} {verb}."),
        );
        entry
            .terms
            .extend(old.iter().map(|text| format!("- {text}")));
        entry
            .terms
            .extend(new.iter().map(|text| format!("+ {text}")));
        self.push(entry);
    }

    /// A declaration or setting that differs, with its lines as terms.
    fn declared(&mut self, what: What, sentence: String, old: &[String], new: &[String]) {
        let (terms, pairs) = text_difference(old, new, self.options.context_lines);
        let mut entry = change(
            ChangeKind::Changed,
            what.subject,
            what.category,
            what.location,
            sentence,
        );
        entry.safety = what.safety;
        entry.terms = terms;
        entry.lines = pairs;
        self.push(entry);
    }

    /// A text that differs only in comments and spacing: documentation.
    /// `only` says that the code of the two texts is the same.
    fn layout(&mut self, what: What, sentence: String, old: &[String], new: &[String], only: bool) {
        self.layout_only |= only;
        if self.options.documentation {
            self.declared(
                What {
                    category: Category::Documentation,
                    ..what
                },
                sentence,
                old,
                new,
            );
        }
    }

    /// A declaration kept as text that differs. `title` is what it is the
    /// declaration of, as a sentence starts with it.
    fn declaration(&mut self, what: What, title: &str, old: &Option<String>, new: &Option<String>) {
        let (a, b) = (declare::text_lines(old), declare::text_lines(new));
        if a == b {
            return;
        }
        let hunks = lines::hunks_by(
            &a,
            &lines::code(&a),
            &b,
            &lines::code(&b),
            self.options.context_lines,
        );
        if hunks.is_empty() {
            return self.layout(
                what,
                format!(
                    "Comments or spacing changed in {}; the code is the same.",
                    lower_first(title)
                ),
                &a,
                &b,
                true,
            );
        }
        let mut entry = change(
            ChangeKind::Changed,
            what.subject,
            what.category,
            what.location,
            format!("{title} changed."),
        );
        entry.safety = what.safety;
        for hunk in hunks {
            entry.terms.extend(hunk.terms);
            entry.lines.extend(hunk.pairs);
        }
        entry.terms = lines::limit_terms(std::mem::take(&mut entry.terms));
        self.push(entry);
    }

    /// Something that was added or removed whole, with its lines as terms.
    fn existence(&mut self, kind: ChangeKind, what: What, sentence: String, lines: &[String]) {
        let sign = kind.sign();
        let mut entry = change(kind, what.subject, what.category, what.location, sentence);
        entry.safety = what.safety;
        entry.terms = lines::limit_terms(
            lines
                .iter()
                .map(|line| format!("{sign} {}", line.trim()))
                .collect(),
        );
        self.push(entry);
    }
}

fn rung_count<'a>(routines: impl IntoIterator<Item = &'a Routine>) -> usize {
    routines
        .into_iter()
        .map(|routine| routine.rungs().len())
        .sum()
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn number_span(numbers: &[u32]) -> String {
    match (numbers.first(), numbers.last()) {
        (Some(first), Some(last)) if numbers.len() > 1 => format!("{first}-{last}"),
        (Some(first), _) => first.to_string(),
        _ => String::new(),
    }
}

fn numbered(index: usize, text: &str) -> NumberedLine {
    NumberedLine {
        number: u32::try_from(index.saturating_add(1)).unwrap_or(u32::MAX),
        text: text.to_string(),
    }
}
