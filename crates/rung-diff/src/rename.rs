//! Finding a tag that was renamed everywhere, so it is reported once.
//!
//! The method:
//!
//! 1. Wherever an old rung is paired with a new rung of the same shape and
//!    only operands differ, note which name stands where another stood.
//! 2. Keep `A -> B` only when it is consistent: `A` always became `B`, `B`
//!    always came from `A`, the new logic never mentions `A` and the old
//!    logic never mentions `B`; and when the tag tables agree (`A` declared
//!    only in the old file, `B` only in the new one, same data type). A name
//!    with no declaration on either side (a partial export has no tag table)
//!    is accepted only when it was seen in at least two places.
//! 3. The comparison is then run with `A` read as `B` on the old side. Rungs
//!    that now match are "rename only" and are folded into one change.
//!
//! A name here is an identifier: letters, digits and `_`. Members after a dot
//! (`Motor.Run`) are not names of their own, so renaming a member of a data
//! type is not treated as a tag rename. Names that need quoting (a Siemens
//! tag with spaces) are not detected.

use rung_model::{Instruction, Node, OperandValue, Project, Rung, RungContent, Tag};
use std::collections::{BTreeMap, HashMap, HashSet};

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c >= '\u{a0}'
}

/// One identifier-like stretch of a text.
struct Token<'a> {
    text: &'a str,
    start: usize,
    /// True when it can be a tag name: not a member after a dot, not the
    /// digits of a number, not the value of a typed literal (`16#FF`, `T#5s`).
    name: bool,
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut before: Option<char> = None; // the character before the token
    let mut before_that: Option<char> = None;
    let mut previous: Option<char> = None;
    let mut earlier: Option<char> = None;
    let mut push = |from: usize, to: usize, before: Option<char>, before_that: Option<char>| {
        let token = &text[from..to];
        let member = before == Some('.');
        let literal = before == Some('#') && before_that.is_some_and(is_name_char);
        let number = token.chars().next().is_some_and(|c| c.is_ascii_digit());
        out.push(Token {
            text: token,
            start: from,
            name: !(member || literal || number),
        });
    };
    for (index, c) in text.char_indices() {
        if is_name_char(c) {
            if start.is_none() {
                start = Some(index);
                before = previous;
                before_that = earlier;
            }
        } else if let Some(from) = start.take() {
            push(from, index, before, before_that);
        }
        earlier = previous;
        previous = Some(c);
    }
    if let Some(from) = start {
        push(from, text.len(), before, before_that);
    }
    out
}

/// The names a text mentions.
fn names_in(text: &str, out: &mut HashSet<String>) {
    for token in tokens(text) {
        if token.name {
            out.insert(token.text.to_string());
        }
    }
}

/// If `old` and `new` are the same text except for one name, that pair.
fn substitution(old: &str, new: &str) -> Option<(String, String)> {
    let (a, b) = (tokens(old), tokens(new));
    if a.len() != b.len() {
        return None;
    }
    let mut found: Option<(String, String)> = None;
    let (mut a_end, mut b_end) = (0, 0);
    for (x, y) in a.iter().zip(&b) {
        // What lies between the tokens must be the same on both sides.
        if old.get(a_end..x.start) != new.get(b_end..y.start) {
            return None;
        }
        a_end = x.start + x.text.len();
        b_end = y.start + y.text.len();
        if x.text == y.text {
            continue;
        }
        if !(x.name && y.name) {
            return None;
        }
        match &found {
            None => found = Some((x.text.to_string(), y.text.to_string())),
            Some((from, to)) if from == x.text && to == y.text => {}
            Some(_) => return None,
        }
    }
    if old.get(a_end..) != new.get(b_end..) {
        return None;
    }
    found
}

/// The names that differ between two instructions standing in the same place.
fn note_instructions(x: &Instruction, y: &Instruction, here: &mut HashSet<(String, String)>) {
    if let (Some(p), Some(q)) = (&x.instance, &y.instance) {
        here.extend(substitution(p, q));
    }
    for (p, q) in x.operands.iter().zip(&y.operands) {
        if let (Some(p), Some(q)) = (p.text(), q.text()) {
            if p != q {
                here.extend(substitution(p, q));
            }
        }
    }
}

/// Votes for "this name became that name", gathered while comparing.
#[derive(Default)]
pub(crate) struct Candidates {
    /// (old name, new name) -> number of rungs or lines it was seen in.
    seen: BTreeMap<(String, String), usize>,
}

impl Candidates {
    /// Looks at an old rung paired with a new one.
    ///
    /// When the two rungs have the same instructions in the same order, each
    /// is compared with the one in its place. When they do not (the rung was
    /// also edited), the in-rung alignment says which instructions are the
    /// same one with different operands, and only those are compared.
    pub(crate) fn note_rungs(&mut self, old: &Rung, new: &Rung) {
        let (Some(old_tree), Some(new_tree)) = (old.logic(), new.logic()) else {
            return;
        };
        let (a, b) = (old_tree.instructions(), new_tree.instructions());
        let same_shape = a.len() == b.len()
            && a.iter().zip(&b).all(|(x, y)| {
                x.canonical_mnemonic() == y.canonical_mnemonic()
                    && x.operands.len() == y.operands.len()
            });
        let mut here: HashSet<(String, String)> = HashSet::new();
        if same_shape {
            for (x, y) in a.iter().zip(&b) {
                note_instructions(x, y, &mut here);
            }
        } else {
            for event in crate::tree::align(old_tree, new_tree).events {
                if let crate::tree::Event::Changed { old: x, new: y } = event {
                    if x.operands.len() == y.operands.len() {
                        note_instructions(&x, &y, &mut here);
                    }
                }
            }
        }
        for pair in here {
            *self.seen.entry(pair).or_insert(0) += 1;
        }
    }

    /// Looks at an old text line that sits where a new one does.
    pub(crate) fn note_lines(&mut self, old: &str, new: &str) {
        if let Some(pair) = substitution(old, new) {
            *self.seen.entry(pair).or_insert(0) += 1;
        }
    }

    /// Keeps the renames that hold everywhere.
    pub(crate) fn confirm(self, old: &Project, new: &Project) -> Renames {
        if self.seen.is_empty() {
            return Renames::default();
        }
        let mut from_count: HashMap<&str, usize> = HashMap::new();
        let mut to_count: HashMap<&str, usize> = HashMap::new();
        for (from, to) in self.seen.keys() {
            *from_count.entry(from).or_insert(0) += 1;
            *to_count.entry(to).or_insert(0) += 1;
        }
        let old_names = names_in_project(old);
        let new_names = names_in_project(new);
        let old_tags = declared(old);
        let new_tags = declared(new);
        let mut renames = Renames::default();
        for ((from, to), places) in &self.seen {
            let one_to_one =
                from_count.get(from.as_str()) == Some(&1) && to_count.get(to.as_str()) == Some(&1);
            let gone = !new_names.contains(from) && !old_names.contains(to);
            if !(one_to_one && gone) {
                continue;
            }
            let any_declaration = old_tags.contains_key(from)
                || new_tags.contains_key(from)
                || old_tags.contains_key(to)
                || new_tags.contains_key(to);
            let declared = if any_declaration {
                let agree = match (old_tags.get(from), new_tags.get(to)) {
                    (Some(a), Some(b)) => {
                        !new_tags.contains_key(from)
                            && !old_tags.contains_key(to)
                            && a.intersection(b).next().is_some()
                    }
                    _ => false,
                };
                if !agree {
                    continue;
                }
                true
            } else {
                if *places < 2 {
                    continue;
                }
                false
            };
            renames.by_old.insert(from.clone(), renames.list.len());
            renames.list.push(Rename {
                from: from.clone(),
                to: to.clone(),
                named: Named::Tag { declared },
                safety: false,
            });
        }
        renames
    }
}

/// Declared names with their data types, over every scope.
pub(crate) fn declared(project: &Project) -> HashMap<String, HashSet<String>> {
    let mut out: HashMap<String, HashSet<String>> = HashMap::new();
    let mut add = |tags: &[Tag]| {
        for tag in tags {
            out.entry(tag.name.clone())
                .or_default()
                .insert(tag.data_type.clone());
        }
    };
    add(&project.controller.tags);
    for program in &project.controller.programs {
        add(&program.tags);
    }
    for add_on in &project.controller.add_ons {
        add(&add_on.parameters);
        add(&add_on.local_tags);
    }
    out
}

/// Every name the logic of a project mentions.
pub(crate) fn names_in_project(project: &Project) -> HashSet<String> {
    let mut out = HashSet::new();
    for entry in project.routines() {
        for rung in entry.routine.rungs() {
            match &rung.content {
                RungContent::Ladder(node) => names_in_node(node, &mut out),
                RungContent::Text { lines, .. } => {
                    lines.iter().for_each(|line| names_in(line, &mut out))
                }
                RungContent::Opaque(_) => {}
            }
        }
        for line in entry.routine.lines() {
            names_in(line, &mut out);
        }
    }
    out
}

fn names_in_node(node: &Node, out: &mut HashSet<String>) {
    for instruction in node.instructions() {
        if let Some(instance) = &instruction.instance {
            names_in(instance, out);
        }
        for operand in &instruction.operands {
            if let Some(text) = operand.text() {
                names_in(text, out);
            }
        }
    }
}

/// What carries a name that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Named {
    /// A tag. `declared` is true when the tag tables of both files confirm it.
    Tag { declared: bool },
    /// A routine of the program `owner` (its new name).
    Routine { owner: String },
    /// A program or block; `title` is its kind as a sentence starts with it
    /// (`Program`, `Function block`).
    Program { title: &'static str },
}

/// One confirmed rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rename {
    pub from: String,
    pub to: String,
    pub named: Named,
    /// True when a safety program or routine carries the name.
    pub safety: bool,
}

/// The confirmed renames, ready to be applied to the old side.
#[derive(Default)]
pub(crate) struct Renames {
    pub list: Vec<Rename>,
    by_old: HashMap<String, usize>,
}

impl Renames {
    /// These renames with the renamed programs and routines put first. A
    /// program or routine is read through under its new name everywhere
    /// (`true`) or only reported (`false`); a tag rename that names the same
    /// thing gives way. An old name that became two new names (a routine
    /// of one name renamed in two programs), or a new name that two old
    /// names became, does not say which is meant and is only reported.
    pub(crate) fn with_containers(self, containers: Vec<(Rename, bool)>) -> Renames {
        let mut new_names: HashMap<&str, HashSet<&str>> = HashMap::new();
        let mut old_names: HashMap<&str, HashSet<&str>> = HashMap::new();
        for (rename, _) in &containers {
            new_names
                .entry(&rename.from)
                .or_default()
                .insert(&rename.to);
            old_names
                .entry(&rename.to)
                .or_default()
                .insert(&rename.from);
        }
        let one_to_one: Vec<bool> = containers
            .iter()
            .map(|(rename, _)| {
                new_names[rename.from.as_str()].len() == 1
                    && old_names[rename.to.as_str()].len() == 1
            })
            .collect();
        let mut out = Renames::default();
        for ((rename, read_through), one_to_one) in containers.into_iter().zip(one_to_one) {
            if read_through && one_to_one && !out.by_old.contains_key(&rename.from) {
                out.by_old.insert(rename.from.clone(), out.list.len());
            }
            out.list.push(rename);
        }
        let taken: HashSet<String> = out
            .list
            .iter()
            .flat_map(|rename| [rename.from.clone(), rename.to.clone()])
            .collect();
        for rename in self.list {
            if !taken.contains(&rename.from) && !taken.contains(&rename.to) {
                out.by_old.insert(rename.from.clone(), out.list.len());
                out.list.push(rename);
            }
        }
        out
    }

    /// Every one of `names` read as `to`, for comparing texts with those
    /// names left out of account.
    pub(crate) fn mask<'a>(names: impl Iterator<Item = &'a String>, to: &str) -> Renames {
        let mut out = Renames::default();
        for name in names {
            out.by_old.insert(name.clone(), out.list.len());
            out.list.push(Rename {
                from: name.clone(),
                to: to.to_string(),
                named: Named::Tag { declared: false },
                safety: false,
            });
        }
        out
    }

    /// One rename, for reading a text through it.
    pub(crate) fn one(from: &str, to: &str) -> Renames {
        let rename = Rename {
            from: from.to_string(),
            to: to.to_string(),
            named: Named::Tag { declared: false },
            safety: false,
        };
        Renames {
            by_old: HashMap::from([(rename.from.clone(), 0)]),
            list: vec![rename],
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The new name of an old tag name, if it was renamed.
    pub(crate) fn new_name(&self, old: &str) -> Option<&str> {
        self.by_old
            .get(old)
            .and_then(|&index| self.list.get(index))
            .map(|rename| rename.to.as_str())
    }

    /// `text` with every renamed name replaced, and which renames applied.
    /// `None` when the text mentions none of them.
    pub(crate) fn apply(&self, text: &str, used: &mut Vec<usize>) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let mut out = String::new();
        let mut copied = 0;
        for token in tokens(text) {
            if !token.name {
                continue;
            }
            let Some(&index) = self.by_old.get(token.text) else {
                continue;
            };
            let Some(rename) = self.list.get(index) else {
                continue;
            };
            out.push_str(text.get(copied..token.start).unwrap_or_default());
            out.push_str(&rename.to);
            copied = token.start + token.text.len();
            if !used.contains(&index) {
                used.push(index);
            }
        }
        if copied == 0 && out.is_empty() {
            return None;
        }
        out.push_str(text.get(copied..).unwrap_or_default());
        Some(out)
    }

    /// The rung with every renamed name replaced, and which renames applied.
    /// `None` when the rung mentions none of them.
    pub(crate) fn apply_to_rung(&self, rung: &Rung, used: &mut Vec<usize>) -> Option<Rung> {
        if self.is_empty() {
            return None;
        }
        match &rung.content {
            RungContent::Ladder(node) => {
                let mut tree = node.clone();
                if !self.apply_to_node(&mut tree, used) {
                    return None;
                }
                Some(Rung {
                    content: RungContent::Ladder(tree),
                    ..rung.clone()
                })
            }
            RungContent::Text { language, lines } => {
                let mut any = false;
                let lines: Vec<String> = lines
                    .iter()
                    .map(|line| match self.apply(line, used) {
                        Some(changed) => {
                            any = true;
                            changed
                        }
                        None => line.clone(),
                    })
                    .collect();
                any.then(|| Rung {
                    content: RungContent::Text {
                        language: language.clone(),
                        lines,
                    },
                    ..rung.clone()
                })
            }
            RungContent::Opaque(_) => None,
        }
    }

    fn apply_to_node(&self, node: &mut Node, used: &mut Vec<usize>) -> bool {
        let mut any = false;
        match node {
            Node::Series(children) | Node::Parallel(children) => {
                for child in children {
                    any |= self.apply_to_node(child, used);
                }
            }
            Node::Instruction(instruction) => {
                // A call box is named after what it calls: a renamed function block.
                if let Some(changed) = self.apply(&instruction.mnemonic, used) {
                    instruction.mnemonic = changed;
                    any = true;
                }
                if let Some(changed) = instruction
                    .instance
                    .as_deref()
                    .and_then(|text| self.apply(text, used))
                {
                    instruction.instance = Some(changed);
                    any = true;
                }
                for operand in &mut instruction.operands {
                    match &mut operand.value {
                        OperandValue::Text(text) => {
                            if let Some(changed) = self.apply(text, used) {
                                *text = changed;
                                any = true;
                            }
                        }
                        OperandValue::Power(inner) => any |= self.apply_to_node(inner, used),
                        OperandValue::Empty => {}
                    }
                }
            }
        }
        any
    }
}

/// True when the text mentions `name` as a name.
pub(crate) fn mentions(text: &str, name: &str) -> bool {
    tokens(text)
        .iter()
        .any(|token| token.name && token.text == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_name_in_the_same_place() {
        assert_eq!(
            substitution("Motor1", "Motor_1"),
            Some(("Motor1".into(), "Motor_1".into()))
        );
        assert_eq!(
            substitution("Motor1.Run", "Motor_1.Run"),
            Some(("Motor1".into(), "Motor_1".into()))
        );
        assert_eq!(
            substitution("Tags[idx].DN", "Tags[i].DN"),
            Some(("idx".into(), "i".into()))
        );
        assert_eq!(
            substitution("a > b + a", "x > b + x"),
            Some(("a".into(), "x".into()))
        );
        assert_eq!(
            substitution("#Start", "#Go"),
            Some(("Start".into(), "Go".into()))
        );
    }

    #[test]
    fn values_members_and_shapes_are_not_renames() {
        assert_eq!(substitution("2000", "5000"), None);
        assert_eq!(substitution("Motor.Run", "Motor.Start"), None);
        assert_eq!(substitution("16#FF", "16#FE"), None);
        assert_eq!(substitution("T#5s", "T#10s"), None);
        assert_eq!(substitution("a + b", "a - c"), None);
        assert_eq!(substitution("a", "a.b"), None);
        assert_eq!(substitution("a b", "x y"), None);
        assert_eq!(substitution("same", "same"), None);
    }

    fn renames(pairs: &[(&str, &str)]) -> Renames {
        let mut out = Renames::default();
        for (from, to) in pairs {
            out.by_old.insert(from.to_string(), out.list.len());
            out.list.push(Rename {
                from: from.to_string(),
                to: to.to_string(),
                named: Named::Tag { declared: true },
                safety: false,
            });
        }
        out
    }

    #[test]
    fn applying_replaces_whole_names_only() {
        let renames = renames(&[("Motor1", "Pump1")]);
        let mut used = Vec::new();
        assert_eq!(
            renames.apply("Motor1.Run", &mut used).as_deref(),
            Some("Pump1.Run")
        );
        assert_eq!(
            renames
                .apply("Motor1 AND NOT Motor1.Flt", &mut used)
                .as_deref(),
            Some("Pump1 AND NOT Pump1.Flt")
        );
        assert_eq!(used, vec![0]);
        assert_eq!(renames.apply("Motor10", &mut used), None);
        assert_eq!(renames.apply("Line.Motor1", &mut used), None);
        assert_eq!(renames.apply("", &mut used), None);
    }

    #[test]
    fn odd_text_does_not_break_the_tokeniser() {
        for text in ["", ".", "#", "é.é", "a..b", "\u{0}\u{1}", "💥x💥", "#.#.#"] {
            let _ = tokens(text);
            let _ = substitution(text, "x");
            let _ = renames(&[("x", "y")]).apply(text, &mut Vec::new());
        }
    }
}
