//! The shape of a comparison: what `rung diff --json` writes and what
//! `rung-render` draws.

use crate::identity::{Order, Relation, Verdict};
use rung_model::{Fingerprint, Instruction, Location, NodePath, Omitted, Project, Rung};
use serde::{Deserialize, Serialize};

/// Version of the JSON shape of [`ProjectDiff`] (`rung diff --json`).
pub const DIFF_VERSION: u32 = 1;

/// What to compare and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffOptions {
    /// Also report changes to comments, titles and descriptions. They are
    /// reported with [`Category::Documentation`] and never affect
    /// [`ProjectDiff::identical`].
    pub documentation: bool,
    /// Report a consistent tag rename once instead of once per rung.
    pub detect_renames: bool,
    /// Report a rung that only changed position as moved.
    pub detect_moves: bool,
    /// Unchanged text lines to keep around a changed line in [`Change::lines`].
    pub context_lines: usize,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            documentation: true,
            detect_renames: true,
            detect_moves: true,
            context_lines: 3,
        }
    }
}

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Present only in the new project. Marked `+`.
    Added,
    /// Present only in the old project. Marked `-`.
    Removed,
    /// Present in both, different. Marked `~`.
    Changed,
    /// Same content, different position. Marked `>`.
    Moved,
    /// Same content under a new name (a tag, a routine).
    Renamed,
}

impl ChangeKind {
    /// The gutter sign, so a change is never marked by colour alone.
    pub fn sign(&self) -> char {
        match self {
            ChangeKind::Added => '+',
            ChangeKind::Removed => '-',
            ChangeKind::Changed | ChangeKind::Renamed => '~',
            ChangeKind::Moved => '>',
        }
    }
}

/// What kind of thing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    /// One or more rungs or networks.
    Rung,
    /// Lines of a text routine.
    Lines,
    /// A routine as a whole (added, removed, renamed, opaque content changed).
    Routine,
    /// A program, POU or block as a whole.
    Program,
    /// A tag declaration.
    Tag,
    /// A data type.
    DataType,
    /// An Add-On Instruction definition.
    AddOn,
    /// A task or its schedule.
    Task,
    /// A hardware module.
    Module,
    /// Controller settings.
    Controller,
}

/// How much a change matters to what the controller does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Logic: rungs, text lines, opaque logic blocks.
    Logic,
    /// Declarations: tags, data types, interfaces.
    Declaration,
    /// Configuration: tasks, schedule, controller and module settings.
    Configuration,
    /// Comments, titles and descriptions only.
    Documentation,
}

/// State of one instruction or branch inside a changed rung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkState {
    /// Only in the new rung.
    Added,
    /// Only in the old rung.
    Removed,
    /// In both, with different operands or modifiers.
    Changed,
}

/// A mark on one node of a rung. Nodes without a mark are unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeMark {
    /// Which node, as child indexes from the rung's root; see
    /// [`Node::get`](rung_model::Node::get).
    pub path: NodePath,
    /// What happened to it.
    pub state: MarkState,
}

/// One side of an aligned rung pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RungSide {
    /// The rung, with its number as that project shows it.
    pub rung: Rung,
    /// Marks on its nodes. On the old side only `Removed` and `Changed`
    /// appear; on the new side only `Added` and `Changed`.
    pub marks: Vec<NodeMark>,
}

/// An old rung aligned with a new rung.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RungPair {
    /// What happened to this rung. `Added` has no old side, `Removed` no new side.
    pub kind: ChangeKind,
    /// The rung in the old project.
    pub old: Option<RungSide>,
    /// The rung in the new project.
    pub new: Option<RungSide>,
}

/// One line of a text routine with its number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NumberedLine {
    /// Line number as the vendor editor shows it.
    pub number: u32,
    /// The line.
    pub text: String,
}

/// An old line aligned with a new line. Both present and equal is context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinePair {
    /// The line in the old text.
    pub old: Option<NumberedLine>,
    /// The line in the new text.
    pub new: Option<NumberedLine>,
}

/// One change, as a person would describe it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// Identifier unique within one [`ProjectDiff`] (`c1`, `c2`, ...), in
    /// reading order. Used for anchors in the HTML export.
    pub id: String,
    /// What happened.
    pub kind: ChangeKind,
    /// What kind of thing it happened to.
    pub subject: Subject,
    /// Logic, declaration, configuration or documentation.
    pub category: Category,
    /// Where: in the new project when the thing still exists, otherwise in the old.
    pub location: Location,
    /// True when a safety routine, program, tag or task is touched.
    pub safety: bool,
    /// One plain sentence, written from a template, no model involved:
    /// "A branch with XIC Guard_Bypass_Key was added around XIC Guard_Closed."
    pub sentence: String,
    /// The exact terms, for the line under the sentence:
    /// `["+ XIC Guard_Bypass_Key", "~ TON preset 2000 -> 5000"]`.
    pub terms: Vec<String>,
    /// For [`Subject::Rung`]: the rungs involved, aligned. A consistent
    /// rename lists every rung it touches.
    pub rungs: Vec<RungPair>,
    /// For [`Subject::Lines`]: the lines involved, aligned, with context.
    pub lines: Vec<LinePair>,
    /// How many places the change applies to (37 for "Tag A renamed to B, 37 rungs").
    pub occurrences: usize,
}

/// One of the two projects compared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    /// Controller or project name.
    pub name: String,
    /// File name as opened.
    pub file_name: Option<String>,
    /// Format, for display (`Rockwell L5X`).
    pub format: String,
    /// The project's logic fingerprint.
    pub fingerprint: Fingerprint,
    /// What its reader left out on purpose.
    pub omitted: Omitted,
}

impl Side {
    /// Summary of a project for a diff header.
    pub fn of(project: &Project) -> Self {
        Self {
            name: project.controller.name.clone(),
            file_name: project.source.file_name.clone(),
            format: project.source.format.to_string(),
            fingerprint: project.fingerprint(),
            omitted: project.source.omitted,
        }
    }
}

/// The result of comparing two projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDiff {
    /// [`DIFF_VERSION`].
    pub version: u32,
    /// The old project.
    pub old: Side,
    /// The new project.
    pub new: Side,
    /// True when the logic is the same: the two logic fingerprints are
    /// equal, or differ only in comments and spacing of text. Documentation
    /// changes may still be listed. For two files in different formats the
    /// fingerprints never match, and this is true when nothing differs in
    /// what both readers read.
    pub identical: bool,
    /// The changes, in the order the vendor editor would show their locations.
    pub changes: Vec<Change>,
    /// Rungs and networks that are the same on both sides.
    pub unchanged_rungs: usize,
    /// When the two files are in different formats: how many settings and
    /// details only one of the two readers read. They were left out of the
    /// comparison instead of being reported as changed. Zero otherwise.
    #[serde(default)]
    pub not_compared: usize,
    /// Whether the two files are the same program, with the reasons.
    /// `None` in a result written before this was measured.
    #[serde(default)]
    pub verdict: Option<Verdict>,
    /// Which file is the older, going by what the files say. `None` in a
    /// result written before this was measured.
    #[serde(default)]
    pub order: Option<Order>,
}

impl ProjectDiff {
    /// False when the change list is not worth showing without being asked
    /// for: the files are two different programs, or of two vendors.
    pub fn comparable(&self) -> bool {
        self.verdict.as_ref().is_none_or(Verdict::comparable)
    }

    /// True when the files were not compared at all: they are for two
    /// kinds of controller. The verdict says so.
    pub fn refused(&self) -> bool {
        self.verdict
            .as_ref()
            .is_some_and(|verdict| verdict.kind == Relation::OtherVendor)
    }

    /// The sentence that stands in for the change list of two different
    /// programs. `None` when the list is shown: the files are worth
    /// comparing, the list was asked for with `anyway`, there is nothing
    /// in it, or the files were not compared at all.
    pub fn held_back_line(&self, anyway: bool) -> Option<String> {
        if anyway || self.comparable() || self.refused() || self.changes.is_empty() {
            return None;
        }
        let count = self.changes.len();
        Some(if count == 1 {
            "1 change is not listed.".to_string()
        } else {
            format!("{count} changes are not listed.")
        })
    }

    /// What the two files are to each other, and for files worth comparing
    /// which is the older: one sentence per line, to show above the changes.
    pub fn identity_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.verdict.iter().map(Verdict::sentence).collect();
        if let Some(order) = self.order.as_ref().filter(|_| self.comparable()) {
            lines.push(order.line.clone());
            lines.extend(order.versions.clone());
        }
        lines
    }

    /// True when the logic differs. `rung diff` exits with 1 in that case.
    pub fn differs(&self) -> bool {
        !self.identical
    }

    /// What was not compared, counted over both files.
    pub fn left_out(&self) -> LeftOut {
        LeftOut {
            tag_values: self
                .old
                .omitted
                .tag_values
                .saturating_add(self.new.omitted.tag_values),
            timestamps: self
                .old
                .omitted
                .timestamps
                .saturating_add(self.new.omitted.timestamps),
        }
    }

    /// The "left out" line: what was not compared, counted over both files.
    /// `None` when nothing was left out.
    pub fn left_out_line(&self) -> Option<String> {
        self.left_out().line()
    }

    /// True when it can be said outright that the logic is the same: the
    /// fingerprints are equal. Never true across formats, where only a share
    /// of each file was compared.
    pub fn same_logic(&self) -> bool {
        self.identical && self.old.format == self.new.format
    }

    /// The line to print when there are no changes at all. Across formats it
    /// claims only what was compared.
    pub fn no_changes_line(&self) -> &'static str {
        if self.old.format == self.new.format {
            "No changes: the logic is the same in both files."
        } else {
            "No changes in what both readers read."
        }
    }

    /// A caution to print when the two files are in different formats, such
    /// as a Rockwell ACD against its L5X export. Each reader reads a
    /// different share of the settings, so a setting one reader does not
    /// read shows as changed. `None` when both files are in one format.
    pub fn mixed_formats_note(&self) -> Option<String> {
        if self.old.format == self.new.format || self.refused() {
            return None;
        }
        Some(format!(
            "The files are in different formats ({} and {}). Rungs, text lines and whatever both readers \
             read are compared like for like. Not compared: {} that only one of the two readers reads, \
             and routines that are not drawn (function block diagrams, charts). rung open lists what \
             each reader left out.",
            self.old.format,
            self.new.format,
            match self.not_compared {
                1 => "1 setting or detail".to_string(),
                count => format!("{count} settings and details"),
            }
        ))
    }
}

/// Counts of what the readers left out of both files on purpose. Timestamps
/// and tag values are never compared; they are counted here so the comparison
/// can say so instead of hiding it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LeftOut {
    /// Tag values and other runtime data, both files together.
    pub tag_values: u64,
    /// Timestamps and similar per-export facts, both files together.
    pub timestamps: u64,
}

impl LeftOut {
    /// True when nothing was left out.
    pub fn is_empty(&self) -> bool {
        self.tag_values == 0 && self.timestamps == 0
    }

    /// The line to print, or `None` when nothing was left out.
    pub fn line(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        Some(format!(
            "Left out: {} tag values, {} timestamps.",
            self.tag_values, self.timestamps
        ))
    }
}

/// Two rungs drawn as one: the in-place view of a [`RungPair`].
///
/// Built by [`merge`](crate::merge). The tree holds everything from both
/// sides once. What is only in the old rung is marked `Removed`, what is only
/// in the new rung `Added`, and an instruction whose operands changed is
/// shown as the new one, marked `Changed`, with the old one in
/// [`changed_from`](Self::changed_from). Where one instruction took the place
/// of another, the two sit on a small parallel branch, old above new.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergedRung {
    /// The merged rung: number, comment and label of the new rung (of the old
    /// one when the rung was removed), with the merged tree as its logic.
    pub rung: Rung,
    /// Marks on the merged tree. Nodes without a mark are in both rungs.
    pub marks: Vec<NodeMark>,
    /// For each `Changed` instruction, what it was before.
    pub changed_from: Vec<ChangedFrom>,
}

/// The old form of an instruction marked `Changed` in a [`MergedRung`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFrom {
    /// Path of the changed node in the merged tree.
    pub path: NodePath,
    /// The instruction as the old rung had it.
    pub old: Instruction,
}
