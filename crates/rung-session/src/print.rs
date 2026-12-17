//! A routine, or every routine of a file, as a document to print.
//!
//! Rungs are drawn as the routine view draws them, and text is listed with
//! its line numbers. With cross-references asked for, each rung is followed
//! by a table of the tags on it: what each is, and where else it is written
//! and read. A text routine gets one such table after its lines.

use crate::document::{badge, name_and_folder, words, Document};
use crate::facts::Clock;
use crate::paper::{self, Paper, MADE_BY_MODEL};
use rung_model::{Location, RoutineBody, RoutineRef, Rung, RungContent};
use rung_pdf::{Block, Column, ListLine, Span, Style, Table};
use rung_xref::{Reference, TagEntry};
use std::collections::{HashMap, HashSet};

/// The most rungs or lines one cell of a cross-reference lists.
const MAX_PLACES: usize = 30;

/// Where logic sits: owner, routine, and the rung for logic drawn as rungs.
pub(crate) type Spot<'a> = (&'a str, &'a str, Option<u32>);

fn spot(location: &Location) -> Spot<'_> {
    (
        location.program.as_deref().unwrap_or_default(),
        location.routine.as_deref().unwrap_or_default(),
        location.rung,
    )
}

/// One place a tag is used: a rung or a line of a routine, or the routine
/// where the use has neither.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Place<'a> {
    spot: Spot<'a>,
    line: Option<u32>,
}

/// The places of some uses of a tag, each once, in the order of the uses.
/// Made once for a tag, so that writing them out beside every rung the tag
/// is on takes no longer for a tag used ten thousand times.
#[derive(Default)]
pub(crate) struct Places<'a> {
    all: Vec<Place<'a>>,
    /// How many of them are at each spot.
    at: HashMap<Spot<'a>, usize>,
}

impl<'a> Places<'a> {
    pub(crate) fn of(references: &[&'a Reference]) -> Self {
        let mut places = Places::default();
        let mut seen = HashSet::new();
        for reference in references {
            let spot = spot(&reference.location);
            // A rung that uses the tag twice is one place.
            let place = Place {
                spot,
                line: reference.location.line.filter(|_| spot.2.is_none()),
            };
            if seen.insert(place) {
                places.all.push(place);
                *places.at.entry(spot).or_default() += 1;
            }
        }
        places
    }

    /// The places as `Routine: rung 3, 7; Other: line 2`, with at most
    /// `most` rungs and lines written out. Seen from `here`, the places at
    /// that spot are left out and a routine of the same owner is written
    /// without the owner.
    pub(crate) fn written(&self, here: Option<Spot<'_>>, rung_word: &str, most: usize) -> String {
        let elsewhere = self.all.iter().filter(|place| here != Some(place.spot));
        let mut groups: Vec<(String, &str, Vec<u32>)> = Vec::new();
        let mut group_of: HashMap<(String, &str), usize> = HashMap::new();
        let mut listed = 0usize;
        for place in elsewhere.take(most) {
            let at = place.spot;
            let (unit, number) = match (at.2, place.line) {
                (Some(rung), _) => (rung_word, rung),
                (None, Some(line)) => ("line", line),
                (None, None) => ("", 0),
            };
            let routine = match (
                here.is_some_and(|here| here.0 == at.0),
                at.0 == at.1 || at.1.is_empty(),
            ) {
                (true, false) => at.1.to_string(),
                (_, true) => at.0.to_string(),
                (false, false) => format!("{} \u{203a} {}", at.0, at.1),
            };
            let group = *group_of
                .entry((routine.clone(), unit))
                .or_insert(groups.len());
            if group == groups.len() {
                groups.push((routine, unit, Vec::new()));
            }
            groups[group].2.push(number);
            listed += 1;
        }
        let mut out: Vec<String> = groups
            .iter()
            .map(|(routine, unit, numbers)| {
                let numbers: Vec<String> = numbers.iter().map(u32::to_string).collect();
                if unit.is_empty() {
                    routine.clone()
                } else {
                    format!("{routine}: {unit} {}", numbers.join(", "))
                }
            })
            .collect();
        let here_too = here
            .and_then(|here| self.at.get(&here))
            .copied()
            .unwrap_or(0);
        let more = self.all.len() - here_too - listed;
        if more > 0 {
            out.push(format!("+{more} more"));
        }
        out.join("; ")
    }
}

/// Where a tag is written, where it is read, and where it is used in a
/// way that is neither.
struct TagPlaces<'a> {
    entry: &'a TagEntry,
    written: Places<'a>,
    read: Places<'a>,
    other: Places<'a>,
}

/// The tags used at each spot of a file, in the order the index keeps
/// them, each with its places.
struct Uses<'a> {
    tags: Vec<TagPlaces<'a>>,
    /// The tags at each spot, by their position in `tags`.
    at: HashMap<Spot<'a>, Vec<usize>>,
}

impl<'a> Uses<'a> {
    fn of(document: &'a Document) -> Self {
        let mut uses = Uses {
            tags: Vec::new(),
            at: HashMap::new(),
        };
        for entry in document.index().tags() {
            let other: Vec<&Reference> = entry
                .references
                .iter()
                .filter(|reference| !reference.reads() && !reference.writes())
                .collect();
            let position = uses.tags.len();
            uses.tags.push(TagPlaces {
                entry,
                written: Places::of(&entry.writers()),
                read: Places::of(&entry.readers()),
                other: Places::of(&other),
            });
            for reference in &entry.references {
                let tags = uses.at.entry(spot(&reference.location)).or_default();
                if tags.last() != Some(&position) {
                    tags.push(position);
                }
            }
        }
        uses
    }
}

/// What one printed document is told to carry.
#[derive(Clone, Copy)]
struct Printing<'a> {
    document: &'a Document,
    /// The tags by spot, when cross-references are asked for.
    uses: Option<&'a Uses<'a>>,
}

impl Printing<'_> {
    /// The table of the tags used at `here`: what each is and where else
    /// it is used.
    fn uses_table(&self, here: Spot<'_>) -> Option<Block> {
        let uses = self.uses?;
        let tags = uses.at.get(&here)?;
        let rung_word = words(self.document.convention()).rung.to_lowercase();
        let places = |places: &Places<'_>| places.written(Some(here), &rung_word, MAX_PLACES);
        let mut any_other = false;
        let mut rows = Vec::new();
        for tag in tags.iter().map(|position| &uses.tags[*position]) {
            let declaration = tag.entry.declaration.as_ref();
            let mut name = vec![Span::mono(tag.entry.name.as_str())];
            let role = declaration.and_then(|declared| {
                self.document
                    .declared_role(declared.scope.program.as_deref(), &declared.name)
            });
            name.extend(role.into_iter().flat_map(|role| {
                [
                    Span::new(Style::Chip, role.label),
                    Span::new(Style::Badge, MADE_BY_MODEL),
                ]
            }));
            let data_type = declaration.map(|declared| Span::plain(declared.data_type.as_str()));
            let description = declaration
                .and_then(|declared| declared.description.as_deref())
                .map(Span::plain);
            let other = places(&tag.other);
            any_other |= !other.is_empty();
            rows.push(vec![
                name,
                data_type.into_iter().collect(),
                description.into_iter().collect(),
                vec![Span::plain(places(&tag.written))],
                vec![Span::plain(places(&tag.read))],
                vec![Span::plain(other)],
            ]);
        }
        let mut columns = vec![
            Column::new("Tag", 2.2),
            Column::new("Data type", 1.1),
            Column::new("Description", 2.0),
            Column::new("Also written in", 2.3),
            Column::new("Also read in", 2.3),
        ];
        if any_other {
            columns.push(Column::new("Other uses", 1.8));
        } else {
            rows.iter_mut().for_each(|row| row.truncate(columns.len()));
        }
        Some(Block::Table(Table { columns, rows }))
    }

    /// The lines of a listing, numbered from one.
    fn listing(lines: &mut dyn Iterator<Item = &str>) -> Block {
        let numbered = (1..).zip(lines).map(|(number, line)| ListLine {
            number: Some(number),
            mark: None,
            text: line.to_string(),
        });
        Block::Listing(numbered.collect())
    }

    /// One rung: its drawing or its text, then its cross-references, or
    /// without them the tags a model points out on it.
    fn rung(&self, item: RoutineRef<'_>, rung: &Rung) -> Vec<Block> {
        let convention = self.document.convention();
        let marks = self.document.rung_roles(item.owner, rung);
        let mut blocks = Vec::new();
        let mut text = |notice: String, lines: &mut dyn Iterator<Item = &str>| {
            blocks.extend(
                crate::svg::heading_lines(rung, convention)
                    .into_iter()
                    .map(|line| Block::Caption(vec![Span::bold(line)])),
            );
            blocks.extend(
                rung.comment
                    .as_deref()
                    .filter(|comment| !comment.trim().is_empty())
                    .map(|comment| Block::Caption(vec![Span::plain(comment)])),
            );
            blocks.push(Block::Caption(vec![Span::dim(notice)]));
            blocks.push(Self::listing(lines));
        };
        match &rung.content {
            RungContent::Ladder(_) => {
                // A rung that is not drawn is never left out: the page says
                // why and gives the rung as text.
                let drawn = match paper::undrawn(rung) {
                    Some(notice) => Err(notice),
                    None => paper::drawing(&crate::svg::rung(rung, convention), &marks)
                        .ok_or(paper::NOT_DRAWN),
                };
                match drawn {
                    Ok(drawing) => blocks.push(drawing),
                    Err(notice) => {
                        blocks.push(Block::Caption(vec![Span::dim(notice)]));
                        blocks.push(Block::Listing(vec![paper::text_form(rung, None)]));
                    }
                }
            }
            RungContent::Text { language, lines } => {
                text(language.to_string(), &mut lines.iter().map(String::as_str))
            }
            RungContent::Opaque(block) => {
                text(crate::svg::opaque_notice(block), &mut block.text.lines())
            }
        }
        match self.uses_table((item.owner, item.routine.name.as_str(), Some(rung.number))) {
            Some(table) => blocks.push(table),
            None if marks.is_empty() => {}
            None => blocks.push(Block::Line(paper::role_spans(&marks, 0))),
        }
        blocks.push(Block::Gap);
        blocks
    }

    /// One routine under its heading.
    fn routine(&self, item: RoutineRef<'_>) -> Vec<Block> {
        let routine = item.routine;
        let name = if routine.name == item.owner {
            routine.name.clone()
        } else {
            format!("{} \u{203a} {}", item.owner, routine.name)
        };
        let mut under = vec![Span::dim(badge(
            &routine.language,
            self.document.convention(),
        ))];
        under.extend(
            routine
                .description
                .as_deref()
                .filter(|text| !text.trim().is_empty())
                .map(Span::plain),
        );
        let mut blocks = vec![Block::Heading(name), Block::Caption(under)];
        let whole = (item.owner, routine.name.as_str(), None);
        match &routine.body {
            RoutineBody::Empty => blocks.push(Block::Gap),
            RoutineBody::Rungs(rungs) => {
                blocks.extend(rungs.iter().flat_map(|rung| self.rung(item, rung)))
            }
            RoutineBody::Text(lines) => {
                blocks.push(Self::listing(&mut lines.iter().map(String::as_str)));
                blocks.extend(self.uses_table(whole));
            }
            RoutineBody::Opaque(block) => {
                blocks.push(Block::Caption(vec![Span::dim(crate::svg::opaque_notice(
                    block,
                ))]));
                blocks.push(Self::listing(&mut block.text.lines()));
                blocks.extend(self.uses_table(whole));
            }
        }
        blocks
    }
}

/// Which routines a printed document carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// One routine, by its number.
    One(u32),
    /// Every routine of the file, in the file's order.
    All,
}

/// A routine or a whole file as a document, with the cross-references of
/// every rung when `uses` is set.
pub fn document(
    document: &Document,
    which: Which,
    uses: bool,
    paper: Paper,
    clock: &Clock,
) -> Result<rung_pdf::Document, String> {
    let all = document.project.routines();
    let routines: &[RoutineRef<'_>] = match which {
        Which::All => &all,
        Which::One(number) => all
            .get(number as usize)
            .map(std::slice::from_ref)
            .ok_or_else(|| "That routine is not in this file.".to_string())?,
    };
    let (file_name, _) = name_and_folder(&document.path);
    let title = match (which, routines.first()) {
        (Which::One(_), Some(item)) => item.routine.name.clone(),
        _ => file_name.clone(),
    };
    let index = uses.then(|| Uses::of(document));
    let printing = Printing {
        document,
        uses: index.as_ref(),
    };
    let mut blocks = vec![
        Block::Title(title.clone()),
        paper::facts_table(&[("", &document.facts(clock))]),
    ];
    blocks.extend(paper::reading_line(document).map(|line| Block::Line(vec![Span::dim(line)])));
    blocks.extend(routines.iter().flat_map(|item| printing.routine(*item)));
    Ok(rung_pdf::Document {
        paper: paper.sheet(),
        title: if title == file_name {
            title
        } else {
            format!("{title} \u{b7} {file_name}")
        },
        creator: paper::made_with(),
        footer: paper::footer(clock),
        running: file_name,
        blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(program: &str, routine: &str, rung: u32) -> Reference {
        let location = Location {
            program: Some(program.into()),
            routine: Some(routine.into()),
            rung: Some(rung),
            ..Location::default()
        };
        Reference {
            location,
            ..Reference::default()
        }
    }

    #[test]
    fn a_rung_that_uses_a_tag_twice_is_one_place_listed_or_not() {
        let uses: Vec<Reference> = [1, 1, 2, 2, 3, 3, 3, 4]
            .into_iter()
            .map(|rung| used("Main", "Start", rung))
            .chain([used("Main", "Stop", 1), used("Aux", "Aux", 9)])
            .collect();
        let uses: Vec<&Reference> = uses.iter().collect();
        let places = Places::of(&uses);
        assert_eq!(
            places.written(None, "rung", usize::MAX),
            "Main \u{203a} Start: rung 1, 2, 3, 4; Main \u{203a} Stop: rung 1; Aux: rung 9"
        );
        assert_eq!(
            places.written(None, "rung", 2),
            "Main \u{203a} Start: rung 1, 2; +4 more"
        );
        // Seen from a rung, that rung is left out and its own program is not named.
        assert_eq!(
            places.written(Some(("Main", "Start", Some(2))), "rung", 3),
            "Start: rung 1, 3, 4; +2 more"
        );
        assert_eq!(
            places.written(Some(("Aux", "Aux", Some(9))), "rung", 0),
            "+5 more"
        );
    }
}
