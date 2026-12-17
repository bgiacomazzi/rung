//! What the change report and a printed routine share: the paper, the
//! footer, the table of file facts, a drawing, and the way a tag a model
//! points out is marked.

use crate::document::Document;
use crate::facts::{Clock, Facts};
use crate::view::RoleMark;
use rung_model::Rung;
use rung_pdf::{Block, Column, Drawing, ListLine, Mark, Span, Style, Table};
use serde::Deserialize;

/// The version of Rung that makes a document.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The badge on everything that rests on the tag-role model.
pub const MADE_BY_MODEL: &str = "AI";

/// What a document says of a rung whose drawing could not be put on
/// paper. The rung's text form follows it.
pub const NOT_DRAWN: &str = "This rung could not be drawn. Its text form:";

/// The paper a person prints on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Paper {
    /// A4.
    #[default]
    A4,
    /// US Letter.
    Letter,
}

impl Paper {
    /// The paper as the PDF writer names it.
    pub fn sheet(self) -> rung_pdf::Paper {
        match self {
            Paper::A4 => rung_pdf::Paper::A4,
            Paper::Letter => rung_pdf::Paper::Letter,
        }
    }
}

/// `Rung 0.1.0`.
pub fn made_with() -> String {
    format!("Rung {VERSION}")
}

/// The left of every page's footer: the program and when the document was made.
pub fn footer(clock: &Clock) -> String {
    format!("{} \u{b7} {}", made_with(), clock.now_shown())
}

/// The facts of one file or of two side by side, a column a file. A fact
/// only some of the files have leaves the others' cells empty; a kind of
/// date a file has twice gets a row each.
pub fn facts_table(files: &[(&str, &Facts)]) -> Block {
    let mut labels: Vec<String> = Vec::new();
    for (_, facts) in files {
        let mut seen: Vec<String> = Vec::new();
        for fact in &facts.rows {
            let label = fact.labelled();
            let nth = seen.iter().filter(|known| **known == label).count();
            // The second date of a kind in one file needs a row of its own.
            if labels.iter().filter(|known| **known == label).count() <= nth {
                let after = labels
                    .iter()
                    .rposition(|known| *known == label)
                    .map_or(labels.len(), |at| at + 1);
                labels.insert(after, label.clone());
            }
            seen.push(label);
        }
    }
    let mut rows = Vec::new();
    for (index, label) in labels.iter().enumerate() {
        let nth = labels[..index]
            .iter()
            .filter(|known| *known == label)
            .count();
        let mut row = vec![vec![Span::dim(label.as_str())]];
        for (_, facts) in files {
            let value = facts
                .rows
                .iter()
                .filter(|fact| fact.labelled() == *label)
                .nth(nth);
            row.push(
                value
                    .map(|fact| vec![Span::plain(fact.value.as_str())])
                    .unwrap_or_default(),
            );
        }
        rows.push(row);
    }
    let mut columns = vec![Column::new("", 1.0)];
    columns.extend(
        files
            .iter()
            .map(|(title, _)| Column::new(*title, 4.0 / files.len() as f32)),
    );
    Block::Table(Table { columns, rows })
}

/// A tag a model points out, as a line carries it: the tag, its kind, and
/// the badge that says a model said so.
pub fn role_spans(marks: &[RoleMark], more: u32) -> Vec<Span> {
    let mut spans = Vec::new();
    for mark in marks {
        spans.push(Span::mono(mark.tag.as_str()));
        spans.push(Span::new(Style::Chip, mark.label));
        spans.push(Span::new(Style::Badge, MADE_BY_MODEL));
    }
    if more > 0 {
        spans.push(Span::dim(format!("{more} more")));
    }
    spans
}

/// A drawing by `rung-render` as a block, with the tags in `marks`
/// underlined. `None` for a drawing that cannot be put on paper; the
/// caller then gives the rung's text form ([`undrawn`]).
pub fn drawing(svg: &str, marks: &[RoleMark]) -> Option<Block> {
    let marked = |tag: &str| marks.iter().any(|mark| mark.tag.eq_ignore_ascii_case(tag));
    Drawing::from_svg(svg, &marked).map(Block::Drawing)
}

/// Why a ladder rung goes on paper as text and not as a drawing, when it
/// does: it has more on it than is drawn.
pub fn undrawn(rung: &Rung) -> Option<&'static str> {
    rung_render::undrawn(rung).filter(|notice| *notice == rung_render::TOO_LARGE)
}

/// The text form of a rung as a line of a listing, under the rung's number.
pub fn text_form(rung: &Rung, mark: Option<Mark>) -> ListLine {
    ListLine {
        number: Some(rung.number),
        mark,
        text: rung.canonical_line(),
    }
}

/// `Reading tags: 1200 of 5142`, while a file's tags are still being
/// labelled: what is marked in a document made now is what is known so far.
pub fn reading_line(document: &Document) -> Option<String> {
    let progress = document.role_progress();
    let begun = progress.total > 0 || progress.done > 0;
    (begun && !progress.ready)
        .then(|| format!("Reading tags: {} of {}", progress.done, progress.total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Fact;

    fn fact(label: &str, value: &str, origin: Option<&'static str>) -> Fact {
        Fact {
            label: label.into(),
            value: value.into(),
            origin,
            source: None,
        }
    }

    fn cells(block: &Block) -> Vec<Vec<String>> {
        let Block::Table(table) = block else {
            panic!("not a table")
        };
        table
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| {
                        cell.iter()
                            .map(|span| span.text.as_str())
                            .collect::<String>()
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn two_files_line_up_fact_by_fact() {
        let old = Facts {
            headline: None,
            rows: vec![
                fact("File", "a.L5X", None),
                fact("Exported", "1", Some("in the file")),
                fact("Last modified", "2", Some("on disk")),
            ],
        };
        let new = Facts {
            headline: None,
            rows: vec![
                fact("File", "b.ACD", None),
                fact("Software", "v33", None),
                fact("Saved", "3", Some("in the file")),
                fact("Saved", "4", Some("in the file")),
                fact("Last modified", "5", Some("on disk")),
            ],
        };
        let table = facts_table(&[("Before", &old), ("After", &new)]);
        assert_eq!(
            cells(&table),
            vec![
                vec!["File", "a.L5X", "b.ACD"],
                vec!["Exported (in the file)", "1", ""],
                vec!["Last modified (on disk)", "2", "5"],
                vec!["Software", "", "v33"],
                vec!["Saved (in the file)", "", "3"],
                vec!["Saved (in the file)", "", "4"],
            ]
        );
    }
}
