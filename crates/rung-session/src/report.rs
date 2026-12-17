//! The change report: a comparison as a document a person can attach to a
//! change form.
//!
//! It says what the compare view says, in the same words and the same
//! order: both files with their facts, the counts, and then every change
//! with its sentence, its place, the tags a model points out on it, and the
//! rungs before and after as the view draws them.

use crate::compare::Comparison;
use crate::facts::Clock;
use crate::paper::{self, Paper, MADE_BY_MODEL};
use crate::view::{ChangeDetail, ChangeRoles, ChangeRow, CompareRoles, LineRow, RoleMark};
use rung_diff::RungPair;
use rung_pdf::{Block, ListLine, Mark, Span, Style};
use rung_render::words::plural;
use rung_render::DiffLayout;

/// The mark of a change, from the sign the list gives it: an addition, a
/// removal, or anything else, which is a change.
fn mark_of(sign: &str) -> Mark {
    match sign {
        "+" => Mark::Added,
        "-" => Mark::Removed,
        _ => Mark::Changed,
    }
}

/// A sign as it is printed: a real minus reads better than a hyphen.
fn printed_sign(sign: &str) -> &str {
    if sign == "-" {
        "\u{2212}"
    } else {
        sign
    }
}

fn list_line(line: &LineRow) -> ListLine {
    let mark = match line.sign {
        '+' => Some(Mark::Added),
        '-' => Some(Mark::Removed),
        _ => None,
    };
    ListLine {
        number: Some(line.number),
        mark,
        text: line.text.clone(),
    }
}

/// What the report says before the first change: what the two files are
/// to each other and which is the older, the counts, a caution when there
/// is one, what was left out, and how many changes touch protective logic.
fn summary(
    comparison: &Comparison,
    view: &crate::view::CompareView,
    roles: &CompareRoles,
    held_back: Option<&str>,
) -> Vec<Block> {
    let listed = held_back.is_none();
    let mut blocks: Vec<Block> = view
        .identity
        .iter()
        .map(|line| Block::Line(vec![Span::plain(line.as_str())]))
        .collect();
    blocks.extend(held_back.map(|line| Block::Line(vec![Span::plain(line)])));
    if listed && !view.summary.is_empty() {
        blocks.push(Block::Line(vec![Span::bold(view.summary.as_str())]));
    }
    blocks.extend(
        view.note
            .iter()
            .map(|note| Block::Line(vec![Span::plain(note.as_str())])),
    );
    // What was left out is said of a comparison that was made and is shown.
    if listed && !comparison.diff.refused() && !view.left_out.is_empty() {
        blocks.push(Block::Line(vec![Span::dim(format!(
            "Left out: {}",
            view.left_out.join(", ")
        ))]));
    }
    if listed && !roles.changes.is_empty() {
        let touched = format!(
            "{} of {} protective logic.",
            roles.changes.len(),
            plural(view.changes.len(), "change touches", "changes touch")
        );
        blocks.push(Block::Line(vec![
            Span::new(Style::Badge, MADE_BY_MODEL),
            Span::bold(touched),
        ]));
    }
    let reading = [&comparison.old, &comparison.new]
        .into_iter()
        .find_map(|document| paper::reading_line(document));
    blocks.extend(reading.map(|line| Block::Line(vec![Span::dim(line)])));
    blocks
}

/// One change: its sentence, its place and the tags pointed out on it,
/// which stay with what is drawn or listed under them.
/// One changed rung: its drawing, or, when a side has more on it than is
/// drawn or the drawing cannot be put on paper, why and both sides as text.
fn rung_pair(svg: &str, pair: &RungPair, marks: &[RoleMark]) -> Vec<Block> {
    let sides = || [&pair.old, &pair.new].into_iter().flatten();
    let drawn = match sides().find_map(|side| paper::undrawn(&side.rung)) {
        Some(notice) => Err(notice),
        None => paper::drawing(svg, marks).ok_or(paper::NOT_DRAWN),
    };
    match drawn {
        Ok(drawing) => vec![drawing],
        Err(notice) => {
            let old = pair
                .old
                .iter()
                .map(|side| paper::text_form(&side.rung, Some(Mark::Removed)));
            let new = pair
                .new
                .iter()
                .map(|side| paper::text_form(&side.rung, Some(Mark::Added)));
            vec![
                Block::Caption(vec![Span::dim(notice)]),
                Block::Listing(old.chain(new).collect()),
            ]
        }
    }
}

/// `pairs` are the rungs of the change, as many of them as `detail` draws.
fn change(
    row: &ChangeRow,
    detail: &ChangeDetail,
    pairs: &[RungPair],
    roles: Option<&ChangeRoles>,
) -> Vec<Block> {
    let mut title = vec![
        Span::dim(format!("{}.", row.index + 1)),
        Span::new(Style::Marked(mark_of(&row.sign)), printed_sign(&row.sign)),
        Span::bold(row.sentence.as_str()),
    ];
    if row.safety {
        title.push(Span::new(Style::Chip, "safety"));
    }
    let mut blocks = vec![Block::Caption(title)];
    // The exact terms of a change in text are the lines listed under it.
    let terms = row.terms.iter().filter(|_| detail.lines.is_empty());
    let place: Vec<&str> = std::iter::once(row.place.as_str())
        .chain(terms.map(String::as_str))
        .filter(|part| !part.is_empty())
        .collect();
    if !place.is_empty() {
        blocks.push(Block::Caption(vec![Span::dim(place.join(" \u{b7} "))]));
    }
    let marks = roles
        .map(|roles| roles.marks.as_slice())
        .unwrap_or_default();
    blocks.extend(roles.map(|roles| Block::Caption(paper::role_spans(&roles.marks, roles.more))));

    blocks.extend(
        detail
            .svg
            .iter()
            .zip(pairs)
            .flat_map(|(svg, pair)| rung_pair(svg, pair, marks)),
    );
    if detail.more_drawings > 0 {
        let more = plural(
            detail.more_drawings as usize,
            "more place is",
            "more places are",
        );
        blocks.push(Block::Line(vec![Span::dim(format!("{more} not drawn."))]));
    }
    if !detail.lines.is_empty() {
        blocks.push(Block::Listing(detail.lines.iter().map(list_line).collect()));
    }
    if detail.more_lines > 0 {
        blocks.push(Block::Line(vec![Span::dim(format!(
            "{} more lines are not shown.",
            detail.more_lines
        ))]));
    }
    blocks
}

/// The change report of a comparison, with changed rungs laid out as
/// `layout` says. Two different programs are named as such; their changes
/// are listed when `anyway` is set, as the compare view lists them when
/// asked.
pub fn document(
    comparison: &Comparison,
    layout: DiffLayout,
    anyway: bool,
    paper: Paper,
    clock: &Clock,
) -> Result<rung_pdf::Document, String> {
    let view = comparison.view(anyway);
    let roles = comparison.roles();
    let held_back = comparison.diff.held_back_line(anyway);
    let changes: &[ChangeRow] = if held_back.is_some() {
        &[]
    } else {
        &view.changes
    };
    let (old, new) = (comparison.old.facts(clock), comparison.new.facts(clock));
    let mut blocks = vec![
        Block::Title("Change report".to_string()),
        paper::facts_table(&[("Before", &old), ("After", &new)]),
        Block::Gap,
    ];
    blocks.extend(summary(comparison, &view, &roles, held_back.as_deref()));
    for row in changes {
        let detail = comparison.change(row.index, layout)?;
        let marked = roles
            .changes
            .iter()
            .find(|change| change.index == row.index);
        blocks.push(Block::Gap);
        let pairs = comparison
            .diff
            .changes
            .get(row.index as usize)
            .map(|change| change.rungs.as_slice())
            .unwrap_or_default();
        blocks.extend(change(row, &detail, pairs, marked));
    }
    Ok(rung_pdf::Document {
        paper: paper.sheet(),
        title: format!(
            "Change report: {} / {}",
            view.old.file_name, view.new.file_name
        ),
        creator: paper::made_with(),
        footer: paper::footer(clock),
        running: format!("{} / {}", view.old.file_name, view.new.file_name),
        blocks,
    })
}
