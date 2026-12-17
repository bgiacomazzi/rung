//! Are these two files the same program, and which is the older?
//!
//! Before a change list means anything, the two files have to be two
//! versions of one program. This module measures what the two files have in
//! common ([`Evidence`]), reads a [`Verdict`] off it, and reads the files'
//! own stamps to say which was edited last ([`Order`]).
//!
//! What is measured, all of it from the model:
//!
//! * the vendor family of each file (Rockwell, Siemens, IEC);
//! * the controller or project name, when the file itself carries one (a
//!   name taken from the file or folder name says nothing);
//! * an origin mark, for the formats that carry one: the creation stamp of a
//!   Rockwell project, the first save of an ACD, the project identifier of a
//!   TwinCAT project. A file saved under a new name keeps it, so two equal
//!   marks mean one origin. Two different marks mean little: an export made
//!   by a tool, or a project brought in through an import, gets a new one;
//! * how many declared names and pieces of logic (a rung, a line of text)
//!   are in both files.
//!
//! Each overlap is a share of the smaller file, so one routine exported
//! alone is still found inside its whole project.
//!
//! The verdict:
//!
//! | Verdict | When |
//! |---|---|
//! | other vendor | the files are for two vendor families |
//! | unrelated | under a tenth of the logic and under four tenths of the names are shared, and the origin marks are not equal |
//! | related | something is shared, but the files carry two different names, or less than half of the logic and of the names is shared |
//! | same | the rest: at least half of the logic or of the names is shared and the names do not differ |
//! | too little | a file holds too little to weigh (one or two things, or a handful that a file many times the size also has), no mark of origin is equal, and the files neither carry two different names nor one name with content in common |

use rung_model::{
    Convention, DateKind, FileTime, Project, RoutineBody, RungContent, SourceFormat, Tag,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// A rung or line shorter than this says nothing about where it came from:
/// `END_IF;`, `NOP()`, `ELSE`.
const MIN_LOGIC_LENGTH: usize = 12;

/// How much of one kind of thing two files share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Overlap {
    /// Distinct items in the old file.
    pub old: usize,
    /// Distinct items in the new file.
    pub new: usize,
    /// Distinct items in both.
    pub shared: usize,
}

impl Overlap {
    fn of(old: &BTreeSet<String>, new: &BTreeSet<String>) -> Self {
        Self {
            old: old.len(),
            new: new.len(),
            shared: old.intersection(new).count(),
        }
    }

    /// The size of the smaller side.
    pub fn smaller(&self) -> usize {
        self.old.min(self.new)
    }

    /// The share of the smaller side that is also in the other, from 0 to 1.
    /// Zero when a side has nothing.
    pub fn share(&self) -> f32 {
        match self.smaller() {
            0 => 0.0,
            smaller => self.shared as f32 / smaller as f32,
        }
    }
}

/// What two files have in common.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Evidence {
    /// Both files are for one vendor family's controllers.
    pub same_vendor: bool,
    /// Both files name their controller or project, and the names are equal
    /// (letter case aside).
    pub same_name: Option<bool>,
    /// Both files carry a creation stamp, and the stamps are equal.
    pub same_origin: Option<bool>,
    /// Routine names, each with its program.
    pub routines: Overlap,
    /// Declared names: tags, data types, Add-On Instructions.
    pub names: Overlap,
    /// Rungs and text lines.
    pub logic: Overlap,
    /// Rungs that are the same once renamed names are read as their new
    /// ones: what a copy adapted for another machine still has in common.
    pub renamed: Overlap,
}

/// Rockwell, Siemens or IEC (PLCopen, CODESYS, TwinCAT), as a word.
pub fn vendor_word(convention: Convention) -> &'static str {
    match convention {
        Convention::Rockwell => "Rockwell",
        Convention::Siemens => "Siemens",
        Convention::Iec => "IEC 61131-3",
    }
}

/// The source properties that mark where a project came from, for the
/// files with no creation date: the first save of an ACD that has no
/// creation line, the project identifier of a TwinCAT project.
const ORIGIN_KEYS: &[(&str, &str)] = &[
    ("first_saved", "first saved at the same moment"),
    ("ProjectGuid", "one project identifier"),
];

/// The mark of origin both files carry, compared: when each says it was
/// created, else the first of [`ORIGIN_KEYS`] both have. The words for the
/// mark, and whether the two are equal. `None` when they carry none in
/// common.
fn origin(old: &Project, new: &Project) -> Option<(&'static str, bool)> {
    let created = |project: &Project| {
        project
            .source
            .dates
            .iter()
            .find(|date| date.kind == DateKind::Created)
            .and_then(|date| date.time)
    };
    if let Some((a, b)) = created(old).zip(created(new)) {
        return Some(("created at the same moment", a.same_moment(&b)));
    }
    let mark = |project: &Project, key: &str| {
        project
            .source
            .properties
            .get(key)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    ORIGIN_KEYS.iter().find_map(|(key, phrase)| {
        mark(old, key)
            .zip(mark(new, key))
            .map(|(a, b)| (*phrase, a == b))
    })
}

fn routine_names(project: &Project) -> BTreeSet<String> {
    project
        .routines()
        .iter()
        .map(|entry| format!("{}/{}", entry.owner, entry.routine.name).to_lowercase())
        .collect()
}

fn tag_names(tags: &[Tag], out: &mut BTreeSet<String>) {
    out.extend(tags.iter().map(|tag| tag.name.to_lowercase()));
}

fn declared_names(project: &Project) -> BTreeSet<String> {
    let controller = &project.controller;
    let mut out = BTreeSet::new();
    tag_names(&controller.tags, &mut out);
    for program in &controller.programs {
        tag_names(&program.tags, &mut out);
    }
    out.extend(
        controller
            .data_types
            .iter()
            .map(|data_type| data_type.name.to_lowercase()),
    );
    out.extend(
        controller
            .add_ons
            .iter()
            .map(|add_on| add_on.name.to_lowercase()),
    );
    out
}

fn keep_logic(text: &str, out: &mut BTreeSet<String>) {
    let text = text.trim();
    if text.len() >= MIN_LOGIC_LENGTH {
        out.insert(text.to_string());
    }
}

/// The pieces of logic of a project that say where it came from.
pub fn logic(project: &Project) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for entry in project.routines() {
        match &entry.routine.body {
            RoutineBody::Rungs(rungs) => {
                for rung in rungs {
                    match &rung.content {
                        RungContent::Text { lines, .. } => {
                            lines.iter().for_each(|line| keep_logic(line, &mut out))
                        }
                        RungContent::Ladder(_) | RungContent::Opaque(_) => {
                            keep_logic(&rung.canonical_line(), &mut out)
                        }
                    }
                }
            }
            RoutineBody::Text(lines) => lines.iter().for_each(|line| keep_logic(line, &mut out)),
            // A chart is one piece: its lines are the same scaffolding in every file.
            RoutineBody::Opaque(block) => keep_logic(&block.text, &mut out),
            RoutineBody::Empty => {}
        }
    }
    out
}

/// The name the file itself gives its controller or project. `None` when
/// there is none, or when the reader took it from the file or folder name.
pub(crate) fn own_name(project: &Project) -> Option<&str> {
    let name = project.controller.name.trim();
    if name.is_empty() {
        return None;
    }
    // A Rockwell file always names its controller. The other readers fall
    // back on the file or folder name when the file has no name inside.
    if matches!(
        project.source.format,
        SourceFormat::RockwellL5x | SourceFormat::RockwellAcd
    ) {
        return Some(name);
    }
    let file = project.source.file_name.as_deref().unwrap_or("");
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    (!name.eq_ignore_ascii_case(file) && !name.eq_ignore_ascii_case(stem)).then_some(name)
}

/// True when both files are for one vendor family's controllers. A
/// project built in memory has no format and no vendor.
pub(crate) fn same_vendor(old: &Project, new: &Project) -> bool {
    old.source.convention == new.source.convention
        || [old, new]
            .iter()
            .any(|project| matches!(project.source.format, SourceFormat::Unknown))
}

/// Measures what two files have in common. `same_rungs`: how many rungs
/// the comparison found the same on both sides, renames read through.
fn evidence(old: &Project, new: &Project, same_rungs: usize) -> Evidence {
    Evidence {
        same_vendor: same_vendor(old, new),
        same_name: own_name(old)
            .zip(own_name(new))
            .map(|(a, b)| a.eq_ignore_ascii_case(b)),
        same_origin: origin(old, new).map(|(_, same)| same),
        routines: Overlap::of(&routine_names(old), &routine_names(new)),
        names: Overlap::of(&declared_names(old), &declared_names(new)),
        logic: Overlap::of(&logic(old), &logic(new)),
        renamed: Overlap {
            old: old.rung_count(),
            new: new.rung_count(),
            shared: same_rungs,
        },
    }
}

// ----- the verdict -----------------------------------------------------------

/// Fewer items than this on the smaller side say nothing.
const MIN_ITEMS: usize = 3;
/// Fewer items than this are a handful: a few names such as `Start` and
/// `Main` are found in any file [`MANY_TIMES`] the size.
const HANDFUL: usize = 8;
/// See [`HANDFUL`].
const MANY_TIMES: usize = 10;
/// Under this share of the logic, and under [`FEW_NAMES`] of the names: unrelated.
const LITTLE_LOGIC: f32 = 0.1;
/// See [`LITTLE_LOGIC`]. Names such as `Start` and `Stop` are in most programs.
const FEW_NAMES: f32 = 0.4;
/// At least this share of the logic or of the names: the same program.
const MOST: f32 = 0.5;

/// What two files are to each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    /// Two versions of one program.
    Same,
    /// A common origin or common parts, but not two versions of one program:
    /// a copy adapted for another machine, two programs built on one library.
    Related,
    /// Nothing in common worth a review.
    Unrelated,
    /// The files are for two vendor families. They are not compared.
    OtherVendor,
    /// A file holds too little to say: a new project with a rung or two,
    /// an empty one. An equal name such as `Untitled1` is no evidence.
    TooLittle,
}

/// Whether two files are the same program, with the reasons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// The verdict.
    pub kind: Relation,
    /// The verdict as one sentence.
    pub line: String,
    /// The reasons, a few words each.
    pub evidence: Vec<String>,
    /// What was measured.
    pub measured: Evidence,
}

impl Verdict {
    /// True when a change list between the two files is worth showing
    /// without being asked for.
    pub fn comparable(&self) -> bool {
        matches!(
            self.kind,
            Relation::Same | Relation::Related | Relation::TooLittle
        )
    }

    /// The sentence and its reasons on one line.
    pub fn sentence(&self) -> String {
        if self.evidence.is_empty() {
            self.line.clone()
        } else {
            format!("{} {}.", self.line, self.evidence.join("; "))
        }
    }
}

/// The share of the smaller side that both files hold, when that says
/// something: not for a side of one or two items, and not for a handful of
/// items found in a file many times the size.
fn weighed(overlap: &Overlap) -> Option<f32> {
    let (smaller, larger) = (overlap.smaller(), overlap.old.max(overlap.new));
    let says_something =
        smaller >= MIN_ITEMS && (smaller >= HANDFUL || larger <= MANY_TIMES * smaller);
    says_something.then(|| overlap.share())
}

/// `identical`: the two logic fingerprints are equal.
fn relation(evidence: &Evidence, identical: bool) -> Relation {
    if !evidence.same_vendor {
        return Relation::OtherVendor;
    }
    if identical {
        return Relation::Same;
    }
    let (logic, names) = match (weighed(&evidence.logic), weighed(&evidence.names)) {
        (None, None) => {
            // Too little in a file to weigh either measure by itself: both
            // are weighed as one. When that says nothing either (an empty
            // project against a full one), the marks of the files are all
            // there is. An equal mark of origin is one origin, two names
            // are two programs, and so are a few things of which none is
            // in the other file. An equal name alone is what every new
            // project has (`Untitled1`, `PLC_1`): it says nothing unless
            // something of the content is in both files as well.
            let both = Overlap {
                old: evidence.logic.old + evidence.names.old,
                new: evidence.logic.new + evidence.names.new,
                shared: evidence.logic.shared + evidence.names.shared,
            };
            let Some(share) = weighed(&both) else {
                let nothing_shared = both.shared == 0 && both.smaller() >= MIN_ITEMS;
                return match (evidence.same_origin, evidence.same_name) {
                    (Some(true), _) => Relation::Same,
                    (_, Some(false)) => Relation::Unrelated,
                    (_, Some(true)) if both.shared > 0 => Relation::Same,
                    _ if nothing_shared => Relation::Unrelated,
                    _ => Relation::TooLittle,
                };
            };
            (share, share)
        }
        (logic, names) => (logic.unwrap_or(0.0), names.unwrap_or(0.0)),
    };
    let unrelated = logic < LITTLE_LOGIC && names < FEW_NAMES && evidence.same_origin != Some(true);
    if unrelated && weighed(&evidence.renamed).is_some_and(|share| share >= MOST) {
        // Nothing in common as written, most of it in common once the
        // renames are read through: a copy with every name changed.
        Relation::Related
    } else if unrelated {
        Relation::Unrelated
    } else if evidence.same_name == Some(false) || logic.max(names) < MOST {
        Relation::Related
    } else {
        Relation::Same
    }
}

fn shared_phrase(overlap: &Overlap, one: &str, many: &str) -> Option<String> {
    let smaller = overlap.smaller();
    match (smaller, overlap.shared) {
        (0, _) => None,
        (_, 0) => Some(format!("no {many} in common")),
        (1, _) => Some(format!("the 1 {one} is in both")),
        (_, shared) if shared == smaller => Some(format!("all {smaller} {many} are in both")),
        (_, shared) => Some(format!("{shared} of {smaller} {many} are in both")),
    }
}

fn reasons(old: &Project, new: &Project, evidence: &Evidence) -> Vec<String> {
    let mut out = Vec::new();
    match (own_name(old), own_name(new), evidence.same_name) {
        (Some(name), _, Some(true)) => out.push(format!("both are named {name}")),
        (Some(a), Some(b), Some(false)) => out.push(format!("named {a} and {b}")),
        _ => {}
    }
    if let Some((phrase, true)) = origin(old, new) {
        out.push(phrase.to_string());
    }
    out.extend(shared_phrase(
        &evidence.logic,
        "rung or line",
        "rungs and lines",
    ));
    // The names are said where the logic does not speak for itself.
    if evidence.logic.shared == 0 {
        out.extend(shared_phrase(&evidence.names, "name", "names"));
    }
    if evidence.logic.share() < MOST
        && weighed(&evidence.renamed).is_some_and(|share| share >= MOST)
    {
        out.push(format!(
            "{} of {} rungs are the same under new names",
            evidence.renamed.shared,
            evidence.renamed.smaller()
        ));
    }
    out
}

/// Says whether two files are the same program.
///
/// `identical`: the two logic fingerprints are equal. `same_rungs`: how
/// many rungs the comparison found the same on both sides.
pub(crate) fn verdict(old: &Project, new: &Project, identical: bool, same_rungs: usize) -> Verdict {
    let measured = evidence(old, new, same_rungs);
    let kind = relation(&measured, identical);
    let (line, evidence) = match kind {
        Relation::OtherVendor => (
            format!(
                "These files are for two kinds of controller ({} and {}). They are not compared.",
                vendor_word(old.source.convention),
                vendor_word(new.source.convention)
            ),
            Vec::new(),
        ),
        Relation::Same => (
            "Two versions of one program:".to_string(),
            reasons(old, new, &measured),
        ),
        Relation::Related => (
            "Related programs, not two versions of one:".to_string(),
            reasons(old, new, &measured),
        ),
        Relation::Unrelated => (
            "Two different programs:".to_string(),
            reasons(old, new, &measured),
        ),
        Relation::TooLittle => (
            "Too little in these files to say whether they are one program:".to_string(),
            reasons(old, new, &measured),
        ),
    };
    let line = if evidence.is_empty() {
        line.trim_end_matches(':').to_string()
    } else {
        line
    };
    let line = if evidence.is_empty() && !line.ends_with('.') {
        format!("{line}.")
    } else {
        line
    };
    Verdict {
        kind,
        line,
        evidence,
        measured,
    }
}

// ----- which is older --------------------------------------------------------

/// A moment a file states about itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    /// What the moment is: `saved`, `modified`, `exported`.
    pub what: String,
    /// `2026-09-25 12:26`, the clock time as the file writes it.
    pub shown: String,
    /// The time as the reader read it.
    pub time: FileTime,
}

/// Which of the two files is the older, going by their own stamps.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Order {
    /// `Some(true)`: the file given as old is the older, or as old.
    /// `Some(false)`: it is the newer. `None`: the files do not say.
    pub old_is_older: Option<bool>,
    /// The stamp of the file given as old.
    pub old: Option<Stamp>,
    /// The stamp of the file given as new.
    pub new: Option<Stamp>,
    /// The order in one sentence.
    pub line: String,
    /// A remark on the software versions that saved the files, when they differ.
    pub versions: Option<String>,
}

/// The kinds of date that say when a file was last worked on, best first,
/// with the word for each. When the project was created says where it came
/// from, not how old this state of it is.
const WORKED_ON: &[(DateKind, &str)] = &[
    (DateKind::Saved, "saved"),
    (DateKind::Modified, "modified"),
    (DateKind::Exported, "exported"),
];

/// The date of `kind` that `project` states and its reader could read.
fn stamp(project: &Project, kind: DateKind, what: &str) -> Option<Stamp> {
    let time = project
        .source
        .dates
        .iter()
        .find(|date| date.kind == kind)?
        .time?;
    let at = time.civil();
    Some(Stamp {
        what: what.to_string(),
        shown: format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            at.year, at.month, at.day, at.hour, at.minute
        ),
        time,
    })
}

/// The stamps to order two files by: the best kind of date both carry and
/// differ in (two exports of one saved state differ only in when they were
/// exported), else the best both carry, else the best of each.
fn stamps(old: &Project, new: &Project) -> (Option<Stamp>, Option<Stamp>) {
    let in_both: Vec<(Stamp, Stamp)> = WORKED_ON
        .iter()
        .filter_map(|(kind, what)| stamp(old, *kind, what).zip(stamp(new, *kind, what)))
        .collect();
    let chosen = in_both
        .iter()
        .find(|(a, b)| !a.time.same_moment(&b.time))
        .or(in_both.first())
        .cloned();
    let best = |project: &Project| {
        WORKED_ON
            .iter()
            .find_map(|(kind, what)| stamp(project, *kind, what))
    };
    match chosen {
        Some((a, b)) => (Some(a), Some(b)),
        None => (best(old), best(new)),
    }
}

/// The numbers of a version as written: `V20.05` gives 20, 5.
fn version_numbers(text: &str) -> Vec<u32> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect()
}

fn versions_remark(old: &Project, new: &Project, old_is_older: Option<bool>) -> Option<String> {
    let same_software =
        old.source.software == new.source.software && old.source.format == new.source.format;
    let (a, b) = (
        old.source.software_version.as_deref()?,
        new.source.software_version.as_deref()?,
    );
    if !same_software || matches!(old.source.format, SourceFormat::Unknown) || a == b {
        return None;
    }
    let software = old.source.software.as_deref().unwrap_or("software");
    let (older, newer) = if old_is_older == Some(false) {
        (b, a)
    } else {
        (a, b)
    };
    let went_back = old_is_older.is_some() && version_numbers(newer) < version_numbers(older);
    Some(if went_back {
        format!("The newer file was saved by an older {software} ({newer} after {older}).")
    } else {
        format!("Saved by two versions of {software}: {older} and {newer}.")
    })
}

/// Says which of two files is the older, going by what the files say.
pub fn order(old: &Project, new: &Project) -> Order {
    let (old_stamp, new_stamp) = stamps(old, new);
    let old_is_older = old_stamp
        .as_ref()
        .zip(new_stamp.as_ref())
        .map(|(a, b)| a.time.not_after(&b.time));
    let line = match (&old_stamp, &new_stamp, old_is_older) {
        (Some(a), Some(b), Some(_))
            if a.time.same_moment(&b.time) && a.what == b.what && a.shown == b.shown =>
        {
            format!("Both files were {} {}.", a.what, a.shown)
        }
        // One moment on two clocks: each file's own, the earlier clock first
        // so that the sentence is the same whichever file is given first.
        (Some(a), Some(b), Some(_)) if a.time.same_moment(&b.time) && a.what == b.what => {
            let (first, second) = if a.shown <= b.shown { (a, b) } else { (b, a) };
            format!(
                "Both files were {} at the same moment: {} and {} on their own clocks.",
                a.what, first.shown, second.shown
            )
        }
        (Some(a), Some(b), Some(true)) => format!(
            "The older file was {} {}, the newer {} {}.",
            a.what, a.shown, b.what, b.shown
        ),
        (Some(a), Some(b), Some(false)) => format!(
            "The file shown as older is the newer: {} {}, against {} {}.",
            a.what, a.shown, b.what, b.shown
        ),
        _ => "The files do not say which is the older.".to_string(),
    };
    Order {
        old_is_older,
        versions: versions_remark(old, new, old_is_older),
        old: old_stamp,
        new: new_stamp,
        line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_numbers_compare_as_numbers() {
        assert!(version_numbers("V9.00") < version_numbers("V20.05"));
        assert_eq!(version_numbers("3.1.4024.66"), vec![3, 1, 4024, 66]);
    }
}
