//! Comparing text line by line: structured text routines, text networks, the
//! text form of opaque blocks, and the canonical text of declarations.

use crate::sentence::plural;
use crate::seq;
use crate::types::{LinePair, NumberedLine};

/// One row of two texts laid side by side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Row {
    /// Index of the old line, if this row has one.
    pub old: Option<usize>,
    /// Index of the new line, if this row has one.
    pub new: Option<usize>,
    /// True when the row is no difference: both lines are there and compare
    /// equal, or the row is of lines that take no part (see [`rows_by`]).
    pub same: bool,
}

/// Lays two texts side by side. Equal lines share a row. Between them, the
/// k-th removed line sits beside the k-th added line.
pub(crate) fn rows<T: Eq + std::hash::Hash + Ord>(old: &[T], new: &[T]) -> Vec<Row> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    let gap = |i: usize, mi: usize, j: usize, mj: usize, out: &mut Vec<Row>| {
        let (removed, added) = (mi - i, mj - j);
        for k in 0..removed.max(added) {
            out.push(Row {
                old: (k < removed).then_some(i + k),
                new: (k < added).then_some(j + k),
                same: false,
            });
        }
    };
    for (mi, mj) in seq::matches(old, new) {
        gap(i, mi, j, mj, &mut out);
        out.push(Row {
            old: Some(mi),
            new: Some(mj),
            same: true,
        });
        i = mi + 1;
        j = mj + 1;
    }
    gap(i, old.len(), j, new.len(), &mut out);
    out
}

/// A run of changed lines with the unchanged lines around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hunk {
    /// The rows to show, context included.
    pub pairs: Vec<LinePair>,
    /// Old line numbers that were removed or changed.
    pub removed: Vec<u32>,
    /// New line numbers that were added or changed.
    pub added: Vec<u32>,
    /// New line numbers of lines that stand where a different old line stood.
    pub rewritten: Vec<u32>,
    /// New line numbers of lines with no old line beside them.
    pub inserted: Vec<u32>,
    /// Old line numbers of lines with no new line beside them.
    pub deleted: Vec<u32>,
    /// `- old line` and `+ new line`, for the exact terms.
    pub terms: Vec<String>,
}

fn number(index: usize) -> u32 {
    u32::try_from(index.saturating_add(1)).unwrap_or(u32::MAX)
}

fn numbered(lines: &[String], index: usize) -> Option<NumberedLine> {
    lines.get(index).map(|text| NumberedLine {
        number: number(index),
        text: text.clone(),
    })
}

/// The changed stretches of two texts, each with up to `context` unchanged
/// lines before and after. Stretches closer together than that are one hunk.
///
/// `old_shown` is what the old file says; `old_compared` is what is compared
/// with `new` (the old lines with confirmed renames applied). They have the
/// same length.
pub(crate) fn hunks(
    old_shown: &[String],
    old_compared: &[String],
    new: &[String],
    context: usize,
) -> Vec<Hunk> {
    hunks_by(old_shown, old_compared, new, new, context)
}

/// Lays two texts side by side on what they compare as. Lines that compare
/// as nothing (empty, or only a comment once [`code`] has read them) take
/// no part: they are put back between the rows around them, beside the same
/// line of the other text when there is one, and are never a difference.
fn rows_by(
    old_shown: &[String],
    old_compared: &[String],
    new_shown: &[String],
    new_compared: &[String],
) -> Vec<Row> {
    let counted = |lines: &[String]| -> Vec<usize> {
        (0..lines.len())
            .filter(|&at| !lines[at].trim().is_empty())
            .collect()
    };
    let (old_at, new_at) = (counted(old_compared), counted(new_compared));
    let keys = |lines: &[String], at: &[usize]| -> Vec<String> {
        at.iter().map(|&index| lines[index].clone()).collect()
    };
    let aligned = rows(&keys(old_compared, &old_at), &keys(new_compared, &new_at));
    let shown = |lines: &[String], from: usize, to: usize| -> Vec<String> {
        (from..to)
            .map(|at| {
                lines
                    .get(at)
                    .map(|line| line.trim().to_string())
                    .unwrap_or_default()
            })
            .collect()
    };
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    // The lines left out between `i` and `to_i`, and between `j` and `to_j`.
    let between = |i: usize, to_i: usize, j: usize, to_j: usize, out: &mut Vec<Row>| {
        for row in rows(&shown(old_shown, i, to_i), &shown(new_shown, j, to_j)) {
            out.push(Row {
                old: row.old.map(|at| at + i),
                new: row.new.map(|at| at + j),
                same: true,
            });
        }
    };
    for row in aligned {
        let (old, new) = (row.old.map(|at| old_at[at]), row.new.map(|at| new_at[at]));
        let (to_i, to_j) = (old.unwrap_or(i), new.unwrap_or(j));
        between(i, to_i, j, to_j, &mut out);
        out.push(Row {
            old,
            new,
            same: row.same,
        });
        (i, j) = (old.map_or(to_i, |at| at + 1), new.map_or(to_j, |at| at + 1));
    }
    between(i, old_compared.len(), j, new_compared.len(), &mut out);
    out
}

/// [`hunks`] with the new text compared through `new_compared` as well:
/// the lines are laid side by side on what is compared, and shown as
/// written. A line that compares as nothing (empty, or only a comment once
/// [`code`] has read it) is never a change by itself.
pub(crate) fn hunks_by(
    old_shown: &[String],
    old_compared: &[String],
    new: &[String],
    new_compared: &[String],
    context: usize,
) -> Vec<Hunk> {
    let rows = rows_by(old_shown, old_compared, new, new_compared);
    let mut out = Vec::new();
    let mut at = 0;
    while at < rows.len() {
        if rows[at].same {
            at += 1;
            continue;
        }
        // Extend over changed rows and over short unchanged stretches between them.
        let mut end = at + 1;
        let mut scan = end;
        while scan < rows.len() {
            if !rows[scan].same {
                end = scan + 1;
            } else if scan - end >= context.saturating_mul(2) {
                break;
            }
            scan += 1;
        }
        let first = at.saturating_sub(context);
        let last = end.saturating_add(context).min(rows.len());
        let mut hunk = Hunk {
            pairs: Vec::new(),
            removed: Vec::new(),
            added: Vec::new(),
            rewritten: Vec::new(),
            inserted: Vec::new(),
            deleted: Vec::new(),
            terms: Vec::new(),
        };
        for row in &rows[first..last] {
            let old = row.old.and_then(|index| numbered(old_shown, index));
            let new = row.new.and_then(|index| numbered(new, index));
            if !row.same {
                if let Some(line) = &old {
                    hunk.removed.push(line.number);
                    hunk.terms.push(format!("- {}", line.text.trim()));
                }
                if let Some(line) = &new {
                    hunk.added.push(line.number);
                    hunk.terms.push(format!("+ {}", line.text.trim()));
                }
                match (&old, &new) {
                    (Some(_), Some(line)) => hunk.rewritten.push(line.number),
                    (None, Some(line)) => hunk.inserted.push(line.number),
                    (Some(line), None) => hunk.deleted.push(line.number),
                    (None, None) => {}
                }
            }
            hunk.pairs.push(LinePair { old, new });
        }
        out.push(hunk);
        at = end;
    }
    out
}

/// The code of each line of a text routine or declaration: comments taken
/// out and spacing made uniform, so that two lines with the same code are
/// equal. A line that is empty or only a comment gives an empty string.
///
/// Comments are `// ...` to the end of the line and `(* ... *)` or
/// `/* ... */`, which may run over several lines. Text between quotes is
/// kept as written. Spaces stay only where they part two words.
pub(crate) fn code(lines: &[String]) -> Vec<String> {
    let is_word =
        |c: char| c.is_alphanumeric() || c == '_' || c == '#' || c == '$' || c == '%' || c == '.';
    // The closing mark of the block comment we are in, across lines.
    let mut closing: Option<[char; 2]> = None;
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let mut text = String::new();
        let mut spaced = false;
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if let Some([first, second]) = closing {
                if c == first && chars.peek() == Some(&second) {
                    chars.next();
                    closing = None;
                    spaced = true;
                }
                continue;
            }
            match (c, chars.peek().copied()) {
                ('/', Some('/')) => break,
                ('(', Some('*')) => {
                    chars.next();
                    closing = Some(['*', ')']);
                }
                ('/', Some('*')) => {
                    chars.next();
                    closing = Some(['*', '/']);
                }
                (quote @ ('\'' | '"'), _) => {
                    text.push(quote);
                    while let Some(inside) = chars.next() {
                        text.push(inside);
                        if inside == '$' {
                            text.extend(chars.next());
                        } else if inside == quote {
                            break;
                        }
                    }
                    spaced = false;
                }
                (space, _) if space.is_whitespace() => spaced = true,
                (other, _) => {
                    if spaced && text.chars().next_back().is_some_and(is_word) && is_word(other) {
                        text.push(' ');
                    }
                    spaced = false;
                    text.push(other);
                }
            }
        }
        out.push(text);
    }
    out
}

/// True when two texts differ in comments, blank lines or spacing: in
/// something [`code`] does not count. `old` has confirmed renames applied.
pub(crate) fn layout_differs(old: &[String], new: &[String]) -> bool {
    rows_by(old, &code(old), new, &code(new)).iter().any(|row| {
        row.same && row.old.and_then(|at| old.get(at)) != row.new.and_then(|at| new.get(at))
    })
}

/// At most this many exact terms are kept for one change; the rungs and
/// lines themselves are all in the change.
const TERM_LIMIT: usize = 12;

/// Shortens a long list of terms, saying how many were dropped.
pub(crate) fn limit_terms(mut terms: Vec<String>) -> Vec<String> {
    if terms.len() > TERM_LIMIT {
        let more = terms.len() - TERM_LIMIT;
        terms.truncate(TERM_LIMIT);
        terms.push(format!("... and {more} more"));
    }
    terms
}

/// "line 4", "lines 4 to 6", or "3 lines between 4 and 12" when they are
/// not next to each other.
fn span(numbers: &[u32]) -> Option<String> {
    let (first, last) = (*numbers.first()?, *numbers.last()?);
    let count = numbers.len();
    Some(if count == 1 {
        format!("line {first}")
    } else if last.saturating_sub(first) as usize + 1 == count {
        format!("lines {first} to {last}")
    } else {
        format!("{count} lines between {first} and {last}")
    })
}

/// The sentence for one hunk of a text routine. Changed and added lines are
/// named by their new numbers, removed lines by their old ones.
pub(crate) fn hunk_sentence(hunk: &Hunk) -> String {
    let was = |numbers: &[u32]| plural(numbers.len(), "was", "were");
    let mut clauses = Vec::new();
    if let Some(span) = span(&hunk.rewritten) {
        clauses.push(format!("{span} changed"));
    }
    if let Some(span) = span(&hunk.inserted) {
        clauses.push(format!("{span} {} added", was(&hunk.inserted)));
    }
    if let Some(span) = span(&hunk.deleted) {
        clauses.push(format!("{span} {} removed", was(&hunk.deleted)));
    }
    if clauses.is_empty() {
        clauses.push("the text changed".to_string());
    }
    crate::sentence::sentence(&clauses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| line.to_string()).collect()
    }

    #[test]
    fn one_changed_line_with_context() {
        let old = text(&["a", "b", "c", "d", "e", "f", "g"]);
        let new = text(&["a", "b", "c", "D", "e", "f", "g"]);
        let found = hunks(&old, &old, &new, 2);
        assert_eq!(found.len(), 1);
        let hunk = &found[0];
        assert_eq!(hunk.pairs.len(), 5);
        assert_eq!(
            (hunk.removed.clone(), hunk.added.clone()),
            (vec![4], vec![4])
        );
        assert_eq!(hunk.terms, vec!["- d", "+ D"]);
        assert_eq!(hunk_sentence(hunk), "Line 4 changed.");
        assert_eq!(hunk.pairs[0].old.as_ref().map(|l| l.number), Some(2));
    }

    #[test]
    fn an_inserted_line_moves_nothing_else() {
        let old = text(&["a", "b", "c"]);
        let new = text(&["a", "x", "y", "b", "c"]);
        let found = hunks(&old, &old, &new, 0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].added, vec![2, 3]);
        assert!(found[0].removed.is_empty());
        assert_eq!(hunk_sentence(&found[0]), "Lines 2 to 3 were added.");
    }

    #[test]
    fn far_apart_changes_are_separate_hunks_and_near_ones_join() {
        let old: Vec<String> = (0..40).map(|n| format!("line {n}")).collect();
        let mut new = old.clone();
        new[5] = "changed".into();
        new[8] = "changed too".into();
        new[30] = "far away".into();
        let found = hunks(&old, &old, &new, 3);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].added, vec![6, 9]);
        assert_eq!(found[1].added, vec![31]);
        assert_eq!(hunk_sentence(&found[0]), "2 lines between 6 and 9 changed.");
    }

    #[test]
    fn removed_lines_say_so() {
        let old = text(&["a", "b", "c"]);
        let new = text(&["a", "c"]);
        let found = hunks(&old, &old, &new, 1);
        assert_eq!(hunk_sentence(&found[0]), "Line 2 was removed.");
        assert_eq!(found[0].pairs.len(), 3);
    }

    #[test]
    fn a_hunk_with_a_change_and_an_addition_says_both() {
        let old = text(&["IF a THEN", "b := 1;", "END_IF;"]);
        let new = text(&["IF a AND e THEN", "b := 1;", "END_IF;", "f := 0;"]);
        let found = hunks(&old, &old, &new, 3);
        assert_eq!(found.len(), 1);
        assert_eq!(
            hunk_sentence(&found[0]),
            "Line 1 changed; line 4 was added."
        );
    }

    #[test]
    fn code_is_the_line_without_comments_and_spacing() {
        let read = |lines: &[&str]| code(&text(lines));
        assert_eq!(read(&["\t  a := b ;  // why"]), vec!["a:=b;"]);
        assert_eq!(
            read(&["IF  a  THEN", "END_IF;"]),
            vec!["IF a THEN", "END_IF;"]
        );
        assert_eq!(
            read(&["x := 1; (* one", "still a comment", "done *) y := 2;"]),
            vec!["x:=1;", "", "y:=2;"]
        );
        assert_eq!(read(&["s := 'a  //  b';"]), vec!["s:='a  //  b';"]);
        assert_eq!(
            read(&["s := 'it$'s (* here *)'; /* gone */"]),
            vec!["s:='it$'s (* here *)';"]
        );
        assert_eq!(read(&["a := b (* x *) + c;"]), vec!["a:=b+c;"]);
        assert_eq!(read(&["a := NOT(*x*)b;"]), vec!["a:=NOT b;"]);
        assert!(layout_differs(
            &text(&["a:=1;", "", "// note"]),
            &text(&["  a := 1 ;"])
        ));
        assert!(!layout_differs(&text(&["a:=1;"]), &text(&["a:=2;"])));
    }

    #[test]
    fn a_comment_line_is_never_a_change_by_itself() {
        let old = text(&["a := 1;", "b := 2;"]);
        let new = text(&["a := 1;", "// about b", "b := 2;"]);
        assert!(hunks_by(&old, &code(&old), &new, &code(&new), 3).is_empty());
        let new = text(&["a := 1;", "// about b", "b := 3;"]);
        let found = hunks_by(&old, &code(&old), &new, &code(&new), 3);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rewritten, vec![3]);
    }

    #[test]
    fn empty_texts() {
        assert!(hunks(&[], &[], &[], 3).is_empty());
        let new = text(&["a"]);
        assert_eq!(hunks(&[], &[], &new, 3).len(), 1);
    }

    #[test]
    fn long_term_lists_are_cut_with_a_count() {
        let terms: Vec<String> = (0..20).map(|n| format!("+ {n}")).collect();
        let cut = limit_terms(terms);
        assert_eq!(cut.len(), 13);
        assert_eq!(cut[12], "... and 8 more");
    }
}
