//! The first pass that finds renamed tags, and the changes that report them.

use super::*;

/// Routines present on both sides under the same owner and name. Routines
/// that share a place (two blocks of one name in a folder of exports) pair
/// in order, first with first, whichever file is called the old one.
pub(super) fn matched_routines<'a>(
    old: &'a Project,
    new: &'a Project,
) -> Vec<(&'a Routine, &'a Routine)> {
    let mut by_place: HashMap<(bool, &str, &str), std::collections::VecDeque<&Routine>> =
        HashMap::new();
    for entry in old.routines() {
        by_place
            .entry((entry.in_add_on, entry.owner, entry.routine.name.as_str()))
            .or_default()
            .push_back(entry.routine);
    }
    new.routines()
        .into_iter()
        .filter_map(|entry| {
            by_place
                .get_mut(&(entry.in_add_on, entry.owner, entry.routine.name.as_str()))
                .and_then(|waiting| waiting.pop_front())
                .map(|old_routine| (old_routine, entry.routine))
        })
        .collect()
}

pub(super) fn keys(rungs: &[&Rung]) -> Vec<String> {
    rungs.iter().map(|rung| rung.canonical_line()).collect()
}

pub(super) fn find_renames(old: &Project, new: &Project) -> Renames {
    let mut candidates = Candidates::default();
    for (a, b) in matched_routines(old, new) {
        match (&a.body, &b.body) {
            (RoutineBody::Rungs(old_rungs), RoutineBody::Rungs(new_rungs)) => {
                let old_refs: Vec<&Rung> = old_rungs.iter().collect();
                let new_refs: Vec<&Rung> = new_rungs.iter().collect();
                let (old_keys, new_keys) = (keys(&old_refs), keys(&new_refs));
                if old_keys == new_keys {
                    continue;
                }
                for op in rungs::align(&old_keys, &new_keys, &old_refs, &new_refs, false) {
                    if let Op::Pair(i, j) = op {
                        if let (Some(x), Some(y)) = (old_rungs.get(i), new_rungs.get(j)) {
                            candidates.note_rungs(x, y);
                        }
                    }
                }
            }
            (RoutineBody::Text(old_lines), RoutineBody::Text(new_lines)) => {
                for row in lines::rows(old_lines, new_lines) {
                    if let (false, Some(i), Some(j)) = (row.same, row.old, row.new) {
                        if let (Some(x), Some(y)) = (old_lines.get(i), new_lines.get(j)) {
                            candidates.note_lines(x, y);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    candidates.confirm(old, new)
}

/// Marks the instructions of a tree that mention a name.
pub(super) fn mark_mentions(node: &Node, name: &str, path: &mut Vec<u32>, out: &mut Vec<NodeMark>) {
    match node {
        Node::Series(children) | Node::Parallel(children) => {
            for (index, child) in children.iter().enumerate() {
                path.push(u32::try_from(index).unwrap_or(u32::MAX));
                mark_mentions(child, name, path, out);
                path.pop();
            }
        }
        Node::Instruction(_) => {
            let mentioned = node.instructions().iter().any(|instruction| {
                instruction
                    .instance
                    .as_deref()
                    .is_some_and(|text| rename::mentions(text, name))
                    || instruction
                        .operands
                        .iter()
                        .filter_map(|operand| operand.text())
                        .any(|text| rename::mentions(text, name))
            });
            if mentioned {
                out.push(NodeMark {
                    path: path.clone(),
                    state: MarkState::Changed,
                });
            }
        }
    }
}

/// True when the rung reads `name`: as an operand, an instance, what a box
/// calls, or a name in a line of text.
pub(super) fn reads(rung: &Rung, name: &str) -> bool {
    match &rung.content {
        RungContent::Ladder(node) => node.instructions().iter().any(|instruction| {
            rename::mentions(&instruction.mnemonic, name)
                || instruction
                    .instance
                    .as_deref()
                    .is_some_and(|text| rename::mentions(text, name))
                || instruction
                    .operands
                    .iter()
                    .filter_map(|operand| operand.text())
                    .any(|text| rename::mentions(text, name))
        }),
        RungContent::Text { lines, .. } => lines.iter().any(|line| rename::mentions(line, name)),
        RungContent::Opaque(_) => false,
    }
}

pub(super) fn mention_marks(rung: &Rung, name: &str) -> Vec<NodeMark> {
    let mut out = Vec::new();
    if let Some(node) = rung.logic() {
        mark_mentions(node, name, &mut Vec::new(), &mut out);
    }
    out
}

impl Walk<'_> {
    /// Notes a pair of rungs under each rename that reads in it.
    pub(super) fn rename_hit(&mut self, place: Place<'_>, which: &[usize], old: &Rung, new: &Rung) {
        for &index in which {
            let (Some(rename), Some(hits)) =
                (self.renames.list.get(index), self.hits.get_mut(index))
            else {
                continue;
            };
            hits.safety |= place.safety;
            hits.rungs.push(RungPair {
                kind: ChangeKind::Renamed,
                old: Some(RungSide {
                    rung: old.clone(),
                    marks: mention_marks(old, &rename.from),
                }),
                new: Some(RungSide {
                    rung: new.clone(),
                    marks: mention_marks(new, &rename.to),
                }),
            });
        }
    }

    pub(super) fn rename_changes(&mut self) -> Vec<Change> {
        let hits = std::mem::take(&mut self.hits);
        let mut out = Vec::new();
        for (rename, hit) in self.renames.list.iter().zip(hits) {
            let (subject, title, location) = match &rename.named {
                Named::Tag { declared: true } => (
                    Subject::Tag,
                    "Tag ",
                    Location::project().with_detail(rename.to.clone()),
                ),
                Named::Tag { declared: false } => (
                    Subject::Tag,
                    "",
                    Location::project().with_detail(rename.to.clone()),
                ),
                Named::Routine { owner } => (
                    Subject::Routine,
                    "Routine ",
                    Location::routine(owner, &rename.to),
                ),
                Named::Program { title } => (
                    Subject::Program,
                    *title,
                    Location::program(rename.to.clone()),
                ),
            };
            let title = if matches!(rename.named, Named::Program { .. }) {
                format!("{title} ")
            } else {
                title.to_string()
            };
            let mut places = Vec::new();
            if !hit.rungs.is_empty() {
                places.push(format!(
                    "{} {}",
                    hit.rungs.len(),
                    plural(
                        hit.rungs.len(),
                        self.word.lower,
                        &self.word.many.to_lowercase()
                    )
                ));
            }
            if hit.lines > 0 {
                places.push(format!(
                    "{} {} of text",
                    hit.lines,
                    plural(hit.lines, "line", "lines")
                ));
            }
            let sentence = match (&rename.named, places.is_empty()) {
                (_, true) => format!("{title}{} was renamed to {}.", rename.from, rename.to),
                (Named::Tag { .. }, false) => {
                    format!(
                        "{title}{} was renamed to {} in {}.",
                        rename.from,
                        rename.to,
                        places.join(" and ")
                    )
                }
                (_, false) => format!(
                    "{title}{} was renamed to {}, and in {} that {} it.",
                    rename.from,
                    rename.to,
                    places.join(" and "),
                    if hit.rungs.len() + hit.lines == 1 {
                        "names"
                    } else {
                        "name"
                    }
                ),
            };
            let mut entry = change(
                ChangeKind::Renamed,
                subject,
                Category::Logic,
                location,
                sentence,
            );
            entry.safety = hit.safety || rename.safety;
            entry.terms = vec![format!("{} -> {}", rename.from, rename.to)];
            entry.occurrences = (hit.rungs.len() + hit.lines).max(1);
            entry.rungs = hit.rungs;
            out.push(entry);
        }
        let words: Vec<Option<(String, String)>> = self
            .renames
            .list
            .iter()
            .map(|rename| {
                matches!(rename.named, Named::Tag { .. })
                    .then(|| changed_word(&rename.from, &rename.to))
                    .flatten()
            })
            .collect();
        fold_alike(out, &words)
    }
}

/// At least this many tags renamed by one change of word are one change.
const ALIKE: usize = 3;

/// The one word that differs between two names: `CV12` and `CV13` for
/// `CV12_Start` and `CV13_Start`. `None` when the whole name changed.
fn changed_word(from: &str, to: &str) -> Option<(String, String)> {
    let (a, b): (Vec<char>, Vec<char>) = (from.chars().collect(), to.chars().collect());
    let word = |c: &char| c.is_alphanumeric();
    let mut start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let most = a.len().min(b.len()) - start;
    let mut end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(most)
        .take_while(|(x, y)| x == y)
        .count();
    // Widen to whole words: letters and digits up to the next separator.
    while start > 0 && word(&a[start - 1]) {
        start -= 1;
    }
    while end > 0 && word(&a[a.len() - end]) {
        end -= 1;
    }
    let whole = start == 0 && end == 0;
    let part = |name: &[char]| name[start..name.len() - end].iter().collect::<String>();
    (!whole).then(|| (part(&a), part(&b)))
}

/// Folds tag renames that change the same word the same way into one
/// change: a copy of a program adapted for another machine renames every
/// tag of it, and that is one thing to review. `words[n]` is the changed
/// word of `changes[n]`.
fn fold_alike(changes: Vec<Change>, words: &[Option<(String, String)>]) -> Vec<Change> {
    let mut count: HashMap<&(String, String), usize> = HashMap::new();
    for word in words.iter().flatten() {
        *count.entry(word).or_default() += 1;
    }
    let mut folded: HashMap<&(String, String), usize> = HashMap::new();
    let mut out: Vec<Change> = Vec::new();
    for (entry, word) in changes.into_iter().zip(words) {
        let Some(word) = word.as_ref().filter(|word| count[word] >= ALIKE) else {
            out.push(entry);
            continue;
        };
        match folded.get(word).and_then(|&at| out.get_mut(at)) {
            Some(group) => {
                group.safety |= entry.safety;
                group.occurrences += entry.occurrences;
                group.terms.extend(entry.terms);
                group.rungs.extend(entry.rungs);
            }
            None => {
                folded.insert(word, out.len());
                let sentence = format!(
                    "{} tags were renamed the same way: {} became {}.",
                    count[word], word.0, word.1
                );
                out.push(Change {
                    sentence,
                    location: Location::project(),
                    ..entry
                });
            }
        }
    }
    out
}
