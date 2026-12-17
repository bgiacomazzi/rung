//! The tables of a file as sheets: the tags a model points out, and every
//! tag, each with a sheet of the file's facts beside it in a workbook.

use crate::document::{name_and_folder, words, Document};
use crate::facts::Clock;
use crate::paper::{self, MADE_BY_MODEL};
use crate::print::Places;
use rung_sheet::{Cell, Column, Sheet, Workbook};
use rung_xref::{Reference, TagEntry};
use std::collections::BTreeSet;

impl Document {
    /// Every use of a tag, as `Program › Routine: rung 3, 7`.
    fn used_in(&self, entry: &TagEntry) -> String {
        let all: Vec<&Reference> = entry.references.iter().collect();
        Places::of(&all).written(
            None,
            &words(self.convention()).rung.to_lowercase(),
            usize::MAX,
        )
    }

    /// The tags written by the instructions a tag is a condition of.
    fn acts_on(&self, reference: &str) -> String {
        let driven = self.index().drives(reference);
        let tags: BTreeSet<&str> = driven
            .iter()
            .flat_map(|rung| &rung.outputs)
            .flat_map(|output| &output.writes)
            .map(|written| written.tag.as_str())
            .collect();
        tags.into_iter().collect::<Vec<_>>().join(", ")
    }

    /// The tags a model points out, a row each.
    pub fn protection_sheet(&self) -> Sheet {
        let rows = self
            .pointed_out()
            .into_iter()
            .map(|(program, name, kind)| {
                let used_in = self
                    .declared_entry(program.as_deref(), &name)
                    .map(|entry| self.used_in(entry))
                    .unwrap_or_default();
                let row = self.role_row(program, name, kind);
                let acts_on = self.acts_on(&row.reference);
                vec![
                    Cell::text(row.name),
                    Cell::text(row.label),
                    Cell::text(row.data_type),
                    Cell::text(row.scope),
                    Cell::text(row.description),
                    Cell::count(row.uses as usize),
                    Cell::text(used_in),
                    Cell::text(acts_on),
                ]
            })
            .collect();
        Sheet {
            name: "Protection".to_string(),
            columns: vec![
                Column::new("Tag", 34.0),
                Column::new(format!("Kind ({MADE_BY_MODEL})"), 18.0),
                Column::new("Data type", 16.0),
                Column::new("Declared in", 22.0),
                Column::new("Description", 48.0),
                Column::new("Uses", 8.0),
                Column::new("Used in", 60.0),
                Column::new("Acts on", 40.0),
            ],
            rows,
        }
    }

    /// Every tag the file declares or its logic names, a row each.
    pub fn tags_sheet(&self) -> Sheet {
        let rows = self
            .index()
            .tags()
            .into_iter()
            .map(|entry| {
                let declaration = entry.declaration.as_ref();
                let role = declaration.and_then(|declared| {
                    self.declared_role(declared.scope.program.as_deref(), &declared.name)
                });
                vec![
                    Cell::text(entry.name.as_str()),
                    Cell::text(
                        declaration
                            .map(|declared| declared.data_type.as_str())
                            .unwrap_or_default(),
                    ),
                    Cell::text(self.scope_words(entry)),
                    Cell::text(
                        declaration
                            .and_then(|declared| declared.description.as_deref())
                            .unwrap_or_default(),
                    ),
                    Cell::count(entry.references.len()),
                    Cell::text(role.map(|role| role.label).unwrap_or_default()),
                ]
            })
            .collect();
        Sheet {
            name: "Tags".to_string(),
            columns: vec![
                Column::new("Tag", 34.0),
                Column::new("Data type", 16.0),
                Column::new("Declared in", 22.0),
                Column::new("Description", 48.0),
                Column::new("Uses", 8.0),
                Column::new(format!("Kind ({MADE_BY_MODEL})"), 18.0),
            ],
            rows,
        }
    }

    /// The facts of the file and of the workbook itself, a row each.
    fn file_sheet(&self, clock: &Clock) -> Sheet {
        let mut rows: Vec<Vec<Cell>> = self
            .facts(clock)
            .rows
            .iter()
            .map(|fact| {
                vec![
                    Cell::text(fact.labelled()),
                    Cell::text(fact.value.as_str()),
                    Cell::text(fact.source.as_deref().unwrap_or_default()),
                ]
            })
            .collect();
        let roles = self.roles_view();
        if !roles.model.is_empty() {
            rows.push(vec![
                Cell::text(format!("Model ({MADE_BY_MODEL})")),
                Cell::text(roles.model),
            ]);
        }
        rows.extend(paper::reading_line(self).map(|line| vec![Cell::text(line)]));
        rows.push(vec![
            Cell::text("Made with"),
            Cell::text(paper::made_with()),
        ]);
        rows.push(vec![Cell::text("Made"), Cell::text(clock.now_shown())]);
        Sheet {
            name: "File".to_string(),
            columns: vec![
                Column::new("Fact", 30.0),
                Column::new("Value", 44.0),
                Column::new("Source", 36.0),
            ],
            rows,
        }
    }

    /// A table of this file as a workbook: the table, then the file's facts.
    pub fn workbook(&self, table: Sheet, clock: &Clock) -> Workbook {
        let (file_name, _) = name_and_folder(&self.path);
        Workbook {
            title: format!("{} \u{b7} {file_name}", table.name),
            creator: paper::made_with(),
            created: clock.now(),
            sheets: vec![table, self.file_sheet(clock)],
        }
    }
}
