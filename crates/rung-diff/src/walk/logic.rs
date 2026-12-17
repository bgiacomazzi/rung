//! Rungs and text lines: the logic itself.

use super::*;

impl Walk<'_> {
    pub(super) fn rungs(&mut self, place: Place<'_>, old: &[Rung], new: &[Rung]) {
        // The old rungs as they are compared: with confirmed renames applied.
        let mut used: Vec<Vec<usize>> = Vec::with_capacity(old.len());
        let renamed: Vec<Option<Rung>> = old
            .iter()
            .map(|rung| {
                let mut which = Vec::new();
                let out = self.renames.apply_to_rung(rung, &mut which);
                used.push(which);
                out
            })
            .collect();
        let compared: Vec<&Rung> = old
            .iter()
            .zip(&renamed)
            .map(|(rung, renamed)| renamed.as_ref().unwrap_or(rung))
            .collect();
        let new_refs: Vec<&Rung> = new.iter().collect();
        let (old_keys, new_keys) = (keys(&compared), keys(&new_refs));
        let ops = rungs::align(
            &old_keys,
            &new_keys,
            &compared,
            &new_refs,
            self.options.detect_moves,
        );

        let mut at = 0;
        while at < ops.len() {
            let op = ops[at];
            at += 1;
            match op {
                Op::Equal(i, j) => {
                    let (Some(a), Some(b)) = (old.get(i), new.get(j)) else {
                        continue;
                    };
                    if used.get(i).is_some_and(|which| !which.is_empty()) {
                        self.renamed_rungs += 1;
                        self.rename_hit(place, &used[i], a, b);
                    } else {
                        self.unchanged_rungs += 1;
                    }
                    self.rung_documentation(place, a, b);
                }
                Op::Pair(i, j) => {
                    let (Some(a), Some(b), Some(c)) = (old.get(i), new.get(j), compared.get(i))
                    else {
                        continue;
                    };
                    // An edited rung is a place of a rename when it reads
                    // the old name before and the new name after: the same
                    // rungs whichever file is called the old one.
                    let both: Vec<usize> = used
                        .get(i)
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|&index| {
                            self.renames
                                .list
                                .get(index)
                                .is_some_and(|rename| renames::reads(b, &rename.to))
                        })
                        .collect();
                    if !both.is_empty() {
                        self.rename_hit(place, &both, a, b);
                    }
                    self.rung_changed(place, a, c, b);
                }
                Op::Add(j) => {
                    let mut last = j;
                    while let Some(Op::Add(next)) = ops.get(at).copied() {
                        if next != last + 1 {
                            break;
                        }
                        last = next;
                        at += 1;
                    }
                    self.rungs_added(place, new.get(j..=last).unwrap_or_default());
                }
                Op::Remove(i) => {
                    let mut last = i;
                    while let Some(Op::Remove(next)) = ops.get(at).copied() {
                        if next != last + 1 {
                            break;
                        }
                        last = next;
                        at += 1;
                    }
                    self.rungs_removed(place, old.get(i..=last).unwrap_or_default());
                }
                Op::Move(i, j) => {
                    let (mut last_i, mut last_j) = (i, j);
                    while let Some(Op::Move(next_i, next_j)) = ops.get(at).copied() {
                        if next_i != last_i + 1 || next_j != last_j + 1 {
                            break;
                        }
                        (last_i, last_j) = (next_i, next_j);
                        at += 1;
                    }
                    self.rungs_moved(
                        place,
                        old.get(i..=last_i).unwrap_or_default(),
                        new.get(j..=last_j).unwrap_or_default(),
                    );
                }
            }
        }
    }

    pub(super) fn rung_documentation(&mut self, place: Place<'_>, old: &Rung, new: &Rung) {
        if !self.options.documentation || (old.comment == new.comment && old.title == new.title) {
            return;
        }
        let word = self.word;
        let what = if old.comment != new.comment {
            "comment"
        } else {
            "title"
        };
        let (before, after) = if old.comment != new.comment {
            (&old.comment, &new.comment)
        } else {
            (&old.title, &new.title)
        };
        let verb = match (before, after) {
            (None, Some(_)) => "was added",
            (Some(_), None) => "was removed",
            _ => "changed",
        };
        let sentence = format!("The {what} on {} {} {verb}.", word.lower, new.number);
        let mut entry = change(
            ChangeKind::Changed,
            Subject::Rung,
            Category::Documentation,
            place.location().with_rung(new.number),
            sentence,
        );
        entry
            .terms
            .extend(before.iter().map(|text| format!("- {text}")));
        entry
            .terms
            .extend(after.iter().map(|text| format!("+ {text}")));
        entry.rungs = vec![RungPair {
            kind: ChangeKind::Changed,
            old: Some(RungSide {
                rung: old.clone(),
                marks: Vec::new(),
            }),
            new: Some(RungSide {
                rung: new.clone(),
                marks: Vec::new(),
            }),
        }];
        self.push(entry);
    }

    /// One rung edited into another. `compared` is the old rung as it is
    /// compared (confirmed renames applied); `old` is what the old file says.
    pub(super) fn rung_changed(
        &mut self,
        place: Place<'_>,
        old: &Rung,
        compared: &Rung,
        new: &Rung,
    ) {
        let detail = describe_pair(old, compared, new, self.options.context_lines);
        let mut clauses = detail.clauses;
        let category = if detail.layout_only {
            Category::Documentation
        } else {
            Category::Logic
        };
        if detail.layout_only {
            self.layout_only = true;
            if !self.options.documentation {
                return;
            }
            clauses.push(format!(
                "comments or spacing changed on {} {}; the code is the same",
                self.word.lower, new.number
            ));
        } else if clauses.is_empty() {
            clauses.push(format!("the {} changed", self.word.lower));
        }
        let mut entry = change(
            ChangeKind::Changed,
            Subject::Rung,
            category,
            place.location().with_rung(new.number),
            sentence::sentence(&clauses),
        );
        entry.safety = place.safety;
        entry.terms = detail.terms;
        entry.lines = detail.lines;
        entry.rungs = vec![detail.pair];
        self.push(entry);
    }

    pub(super) fn rungs_added(&mut self, place: Place<'_>, added: &[Rung]) {
        let Some(first) = added.first() else { return };
        let numbers: Vec<u32> = added.iter().map(|rung| rung.number).collect();
        let span = self.word.span(&numbers);
        let sentence = match added {
            [one] => match outputs(one) {
                Some(outputs) => format!("{span} was added with {outputs}."),
                None => format!("{span} was added."),
            },
            _ => format!("{span} were added."),
        };
        let mut entry = change(
            ChangeKind::Added,
            Subject::Rung,
            Category::Logic,
            place.location().with_rung(first.number),
            sentence,
        );
        entry.safety = place.safety;
        entry.terms = lines::limit_terms(
            added
                .iter()
                .map(|rung| format!("+ {}", rung.canonical_line()))
                .collect(),
        );
        entry.rungs = added.iter().map(added_pair).collect();
        entry.occurrences = added.len();
        self.push(entry);
    }

    pub(super) fn rungs_removed(&mut self, place: Place<'_>, removed: &[Rung]) {
        let Some(first) = removed.first() else { return };
        let numbers: Vec<u32> = removed.iter().map(|rung| rung.number).collect();
        let span = self.word.span(&numbers);
        let sentence = match removed {
            [one] => match outputs(one) {
                Some(outputs) => format!("{span} was removed; it had {outputs}."),
                None => format!("{span} was removed."),
            },
            _ => format!("{span} were removed."),
        };
        let mut entry = change(
            ChangeKind::Removed,
            Subject::Rung,
            Category::Logic,
            place.location().with_rung(first.number),
            sentence,
        );
        entry.safety = place.safety;
        entry.terms = lines::limit_terms(
            removed
                .iter()
                .map(|rung| format!("- {}", rung.canonical_line()))
                .collect(),
        );
        entry.rungs = removed.iter().map(removed_pair).collect();
        entry.occurrences = removed.len();
        self.push(entry);
    }

    pub(super) fn rungs_moved(&mut self, place: Place<'_>, from: &[Rung], to: &[Rung]) {
        let Some(first) = to.first() else { return };
        let old_numbers: Vec<u32> = from.iter().map(|rung| rung.number).collect();
        let new_numbers: Vec<u32> = to.iter().map(|rung| rung.number).collect();
        let word = self.word;
        let target = word.span(&new_numbers);
        // A rung can keep its number and still change places with the rungs
        // around it. "Moved to rung 3" would say nothing then.
        let sentence = if old_numbers == new_numbers {
            format!(
                "{} kept {} but changed places with the {}s around {}.",
                word.span(&old_numbers),
                plural(to.len(), "its number", "their numbers"),
                word.lower,
                plural(to.len(), "it", "them")
            )
        } else {
            format!(
                "{} moved to {}.",
                word.span(&old_numbers),
                lower_first(&target)
            )
        };
        let mut entry = change(
            ChangeKind::Moved,
            Subject::Rung,
            Category::Logic,
            place.location().with_rung(first.number),
            sentence,
        );
        entry.safety = place.safety;
        entry.terms = vec![format!(
            "> {} -> {}",
            number_span(&old_numbers),
            number_span(&new_numbers)
        )];
        entry.rungs = from
            .iter()
            .zip(to)
            .map(|(a, b)| RungPair {
                kind: ChangeKind::Moved,
                old: Some(RungSide {
                    rung: a.clone(),
                    marks: Vec::new(),
                }),
                new: Some(RungSide {
                    rung: b.clone(),
                    marks: Vec::new(),
                }),
            })
            .collect();
        entry.occurrences = to.len();
        self.push(entry);
        if self.options.documentation {
            for (a, b) in from.iter().zip(to) {
                self.rung_documentation(place, a, b);
            }
        }
    }

    // -- text routines ------------------------------------------------------

    pub(super) fn text(&mut self, place: Place<'_>, old: &[String], new: &[String]) {
        if old == new {
            return;
        }
        let mut used: Vec<Vec<usize>> = Vec::with_capacity(old.len());
        let compared: Vec<String> = old
            .iter()
            .map(|line| {
                let mut which = Vec::new();
                let out = self
                    .renames
                    .apply(line, &mut which)
                    .unwrap_or_else(|| line.clone());
                used.push(which);
                out
            })
            .collect();
        if !self.renames.is_empty() {
            // Lines that are the same once the rename is read through.
            for row in lines::rows(&compared, new) {
                let (true, Some(i)) = (row.same, row.old) else {
                    continue;
                };
                for &index in used.get(i).map(Vec::as_slice).unwrap_or_default() {
                    if let Some(hits) = self.hits.get_mut(index) {
                        hits.lines += 1;
                        hits.safety |= place.safety;
                    }
                }
            }
        }
        // Lines are compared as code: a comment or another indentation is
        // not a change to what the routine does.
        let hunks = lines::hunks_by(
            old,
            &lines::code(&compared),
            new,
            &lines::code(new),
            self.options.context_lines,
        );
        if lines::layout_differs(&compared, new) {
            let what = What {
                subject: Subject::Lines,
                category: Category::Documentation,
                location: place.location(),
                safety: place.safety,
            };
            let rest = if hunks.is_empty() {
                "; the code is the same"
            } else {
                ""
            };
            // Beside code changes the lines are already shown with those.
            let (before, after): (&[String], &[String]) = if hunks.is_empty() {
                (&compared, new)
            } else {
                (&[], &[])
            };
            self.layout(
                what,
                format!(
                    "Comments or spacing changed in routine {}{rest}.",
                    place.routine
                ),
                before,
                after,
                hunks.is_empty(),
            );
        }
        for hunk in hunks {
            self.push(line_change(place, hunk));
        }
    }
}

/// The outputs of a rung, for "Rung 12 was added with output OTE Motor".
pub(super) fn outputs(rung: &Rung) -> Option<String> {
    let node = rung.logic()?;
    let actions: Vec<String> = node
        .instructions()
        .into_iter()
        .filter(|instruction| !names::is_condition(instruction))
        .map(names::label)
        .collect();
    if actions.is_empty() {
        return None;
    }
    Some(format!(
        "{} {}",
        plural(actions.len(), "output", "outputs"),
        names::list(&actions)
    ))
}

pub(super) fn whole_marks(rung: &Rung, state: MarkState) -> Vec<NodeMark> {
    rung.logic()
        .map(|node| tree::mark_all(node, state))
        .unwrap_or_default()
}

pub(super) fn added_pair(rung: &Rung) -> RungPair {
    RungPair {
        kind: ChangeKind::Added,
        old: None,
        new: Some(RungSide {
            rung: rung.clone(),
            marks: whole_marks(rung, MarkState::Added),
        }),
    }
}

pub(super) fn removed_pair(rung: &Rung) -> RungPair {
    RungPair {
        kind: ChangeKind::Removed,
        old: Some(RungSide {
            rung: rung.clone(),
            marks: whole_marks(rung, MarkState::Removed),
        }),
        new: None,
    }
}

pub(super) fn line_change(place: Place<'_>, hunk: Hunk) -> Change {
    let first = hunk
        .added
        .first()
        .or(hunk.removed.first())
        .copied()
        .unwrap_or(1);
    let mut entry = change(
        if hunk.removed.is_empty() {
            ChangeKind::Added
        } else if hunk.added.is_empty() {
            ChangeKind::Removed
        } else {
            ChangeKind::Changed
        },
        Subject::Lines,
        Category::Logic,
        place.location().with_line(first),
        lines::hunk_sentence(&hunk),
    );
    entry.safety = place.safety;
    entry.occurrences = hunk.added.len().max(hunk.removed.len()).max(1);
    entry.terms = lines::limit_terms(hunk.terms);
    entry.lines = hunk.pairs;
    entry
}

/// What comparing one old rung with one new rung gives.
pub(crate) struct PairDetail {
    pub pair: RungPair,
    pub clauses: Vec<String>,
    pub terms: Vec<String>,
    pub lines: Vec<LinePair>,
    /// True when the two rungs are text that differs only in comments and spacing.
    pub layout_only: bool,
}

/// Compares an old rung with the new rung it was edited into. `compared` is
/// the old rung as it is compared; `old` is what is shown.
pub(crate) fn describe_pair(old: &Rung, compared: &Rung, new: &Rung, context: usize) -> PairDetail {
    let mut clauses = Vec::new();
    let mut terms = Vec::new();
    let mut lines_out = Vec::new();
    let (mut old_marks, mut new_marks) = (Vec::new(), Vec::new());
    let mut layout_only = false;
    if compared.label != new.label {
        clauses.push(format!(
            "the label changed from {} to {}",
            or_nothing(&compared.label),
            or_nothing(&new.label)
        ));
        terms.push(format!(
            "~ label {} -> {}",
            or_nothing(&compared.label),
            or_nothing(&new.label)
        ));
    }
    if compared.edit_state != new.edit_state {
        clauses.push(format!(
            "the online-edit state changed from {} to {}",
            or_nothing(&compared.edit_state),
            or_nothing(&new.edit_state)
        ));
        terms.push(format!(
            "~ edit state {} -> {}",
            or_nothing(&compared.edit_state),
            or_nothing(&new.edit_state)
        ));
    }
    match (&old.content, &compared.content, &new.content) {
        (_, RungContent::Ladder(a), RungContent::Ladder(b)) => {
            let alignment = tree::align(a, b);
            old_marks = alignment.old_marks;
            new_marks = alignment.new_marks;
            for event in &alignment.events {
                let described = sentence::describe(event);
                clauses.push(described.clause);
                terms.extend(described.terms);
            }
        }
        (
            RungContent::Text { lines: shown, .. },
            RungContent::Text { lines: a, .. },
            RungContent::Text { lines: b, .. },
        ) => {
            let hunks = lines::hunks_by(shown, &lines::code(a), b, &lines::code(b), context);
            layout_only = hunks.is_empty() && clauses.is_empty() && a != b;
            if layout_only {
                let (terms_found, pairs) = text_difference(a, b, context);
                terms.extend(terms_found);
                lines_out.extend(pairs);
            }
            if !hunks.is_empty() {
                let changed: usize = hunks
                    .iter()
                    .map(|hunk| hunk.added.len().max(hunk.removed.len()))
                    .sum();
                clauses.push(format!(
                    "{changed} {} of text changed",
                    plural(changed, "line", "lines")
                ));
            }
            for hunk in hunks {
                terms.extend(hunk.terms);
                lines_out.extend(hunk.pairs);
            }
        }
        (_, RungContent::Opaque(a), RungContent::Opaque(b)) => {
            if a != b {
                clauses.push(
                    "the content changed; it is not drawn and is compared as text".to_string(),
                );
                let (a, b) = (
                    rung_model::text::split_lines(&a.text),
                    rung_model::text::split_lines(&b.text),
                );
                for hunk in lines::hunks(&a, &a, &b, context) {
                    terms.extend(hunk.terms);
                    lines_out.extend(hunk.pairs);
                }
            }
        }
        (_, a, b) if protected(a) != protected(b) => clauses.push(
            if protected(b) {
                "the content is now protected and cannot be compared"
            } else {
                "the content is no longer protected; what it was cannot be compared"
            }
            .to_string(),
        ),
        (_, a, b) if unread(a) != unread(b) => clauses.push(
            if unread(b) {
                "the content could not be read in the newer file and cannot be compared"
            } else {
                "the content could not be read in the older file and cannot be compared"
            }
            .to_string(),
        ),
        _ => clauses.push("the content was replaced by content of another kind".to_string()),
    }
    PairDetail {
        pair: RungPair {
            kind: ChangeKind::Changed,
            old: Some(RungSide {
                rung: old.clone(),
                marks: old_marks,
            }),
            new: Some(RungSide {
                rung: new.clone(),
                marks: new_marks,
            }),
        },
        clauses,
        terms: lines::limit_terms(terms),
        lines: lines_out,
        layout_only,
    }
}

fn unread(content: &RungContent) -> bool {
    matches!(content, RungContent::Opaque(block) if block.reason == rung_model::OpaqueReason::Unrecognised)
}

fn protected(content: &RungContent) -> bool {
    matches!(content, RungContent::Opaque(block) if block.reason == rung_model::OpaqueReason::Protected)
}
