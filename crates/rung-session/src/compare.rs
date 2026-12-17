//! Two files compared: the list of sentences, and each change drawn when
//! the page asks for it.

use crate::document::{name_and_folder, words, Document};
use crate::svg;
use crate::to_u32;
use crate::view::{ChangeDetail, ChangeRow, CompareView, LineRow, SideView};
use rung_diff::identity::Relation;
use rung_diff::{Category, Change, ChangeKind, DiffOptions, ProjectDiff};
use rung_render::words::plural;
use rung_render::DiffLayout;
use std::sync::Arc;

/// Most rung pairs drawn for one change. A rename across hundreds of rungs
/// shows its first few.
pub const MAX_DRAWINGS: usize = 12;
/// Most text lines listed for one change.
pub const MAX_CHANGE_LINES: usize = 600;

/// Two documents and what differs between them.
pub struct Comparison {
    /// Identifies it in requests from the page.
    pub id: u32,
    /// The older file.
    pub old: Arc<Document>,
    /// The newer file.
    pub new: Arc<Document>,
    /// The change list.
    pub diff: ProjectDiff,
}

impl Comparison {
    /// Compares two documents given in no order. The one whose own stamps
    /// say it is the newer becomes `new`; files that do not say stay as
    /// given, and the comparison says that they do not.
    pub fn in_order(id: u32, first: Arc<Document>, second: Arc<Document>) -> Self {
        let newer_first =
            rung_diff::identity::order(&first.project, &second.project).old_is_older == Some(false);
        if newer_first {
            Self::new(id, second, first)
        } else {
            Self::new(id, first, second)
        }
    }

    /// Compares two documents, `old` against `new`.
    pub fn new(id: u32, old: Arc<Document>, new: Arc<Document>) -> Self {
        let diff = rung_diff::diff(&old.project, &new.project, &DiffOptions::default());
        Self { id, old, new, diff }
    }

    fn side(document: &Document) -> SideView {
        let (file_name, folder) = name_and_folder(&document.path);
        SideView {
            doc: document.id,
            file_name,
            folder,
            title: document.project.controller.name.clone(),
            format: document.project.source.format.to_string(),
            diagnostics: to_u32(document.project.diagnostics.len()),
        }
    }

    fn summary(&self) -> String {
        rung_render::words::diff_summary(&self.diff, self.new.project.source.convention)
    }

    fn row(&self, index: usize, change: &Change) -> ChangeRow {
        // Something removed is only in the old file; everything else is
        // found in the new one.
        let side = if change.kind == ChangeKind::Removed {
            &self.old
        } else {
            &self.new
        };
        ChangeRow {
            index: to_u32(index),
            sign: change.kind.sign().to_string(),
            kind: rung_render::words::change_kind(change.kind),
            sentence: change.sentence.clone(),
            place: side.place(&change.location),
            terms: change.terms.clone(),
            safety: change.safety,
            category: match change.category {
                Category::Logic => "logic",
                Category::Declaration => "declaration",
                Category::Configuration => "configuration",
                Category::Documentation => "documentation",
            },
            drawings: to_u32(change.rungs.len()),
            lines: to_u32(change.lines.len()),
        }
    }

    /// True when the changes are shown: the files are worth comparing, or
    /// the list was asked for with `anyway`.
    pub fn listed(&self, anyway: bool) -> bool {
        self.diff.held_back_line(anyway).is_none()
    }

    /// The comparison as the page shows it, without any drawing. The changes
    /// of two different programs are held back: they are in the view only
    /// when asked for with `anyway`.
    pub fn view(&self, anyway: bool) -> CompareView {
        let held_back = self.diff.held_back_line(anyway);
        let left = self.diff.left_out();
        let mut left_out = Vec::new();
        if left.timestamps > 0 {
            left_out.push(plural(left.timestamps as usize, "timestamp", "timestamps"));
        }
        if left.tag_values > 0 {
            left_out.push(plural(left.tag_values as usize, "tag value", "tag values"));
        }
        CompareView {
            id: self.id,
            old: Self::side(&self.old),
            new: Self::side(&self.new),
            identical: self.diff.identical,
            identity: self.diff.identity_lines(),
            relation: match self.diff.verdict.as_ref().map(|verdict| verdict.kind) {
                Some(Relation::Related) => "related",
                Some(Relation::Unrelated) => "unrelated",
                Some(Relation::OtherVendor) => "other_vendor",
                Some(Relation::TooLittle) => "too_little",
                Some(Relation::Same) | None => "same",
            },
            comparable: self.diff.comparable(),
            changes: match held_back {
                Some(_) => Vec::new(),
                None => self
                    .diff
                    .changes
                    .iter()
                    .enumerate()
                    .map(|(index, change)| self.row(index, change))
                    .collect(),
            },
            summary: if held_back.is_some() {
                String::new()
            } else {
                self.summary()
            },
            held_back,
            left_out,
            note: self.diff.mixed_formats_note(),
            words: words(self.new.project.source.convention),
        }
    }

    /// One change, drawn.
    pub fn change(&self, index: u32, layout: DiffLayout) -> Result<ChangeDetail, String> {
        let change = self
            .diff
            .changes
            .get(index as usize)
            .ok_or_else(|| "That change is not in this comparison.".to_string())?;
        let convention = self.new.project.source.convention;
        let drawn = change.rungs.len().min(MAX_DRAWINGS);
        let mut lines = Vec::new();
        for pair in &change.lines {
            match (&pair.old, &pair.new) {
                (Some(old), Some(new)) if old.text == new.text => {
                    lines.push(LineRow {
                        sign: ' ',
                        number: new.number,
                        text: new.text.clone(),
                    });
                }
                (old, new) => {
                    lines.extend(old.iter().map(|line| LineRow {
                        sign: '-',
                        number: line.number,
                        text: line.text.clone(),
                    }));
                    lines.extend(new.iter().map(|line| LineRow {
                        sign: '+',
                        number: line.number,
                        text: line.text.clone(),
                    }));
                }
            }
        }
        let more_lines = lines.len().saturating_sub(MAX_CHANGE_LINES);
        lines.truncate(MAX_CHANGE_LINES);
        Ok(ChangeDetail {
            svg: change
                .rungs
                .iter()
                .take(drawn)
                .map(|pair| svg::pair(pair, convention, layout))
                .collect(),
            more_drawings: to_u32(change.rungs.len() - drawn),
            lines,
            more_lines: to_u32(more_lines),
        })
    }
}
