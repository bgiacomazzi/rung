//! Add-On Instructions, programs and routines.

use super::*;

pub(crate) fn program_word(kind: &ProgramKind) -> (&'static str, &'static str) {
    match kind {
        ProgramKind::Program => ("Program", "program"),
        ProgramKind::FunctionBlock => ("Function block", "function block"),
        ProgramKind::Function => ("Function", "function"),
        ProgramKind::OrganizationBlock => ("Organization block", "organization block"),
        ProgramKind::DataBlock => ("Data block", "data block"),
        ProgramKind::EquipmentPhase => ("Equipment phase", "equipment phase"),
        ProgramKind::Sequence => ("Sequence", "sequence"),
        ProgramKind::Interface => ("Interface", "interface"),
        ProgramKind::Other(_) => ("Block", "block"),
    }
}

pub(super) fn size_of(routine: &Routine) -> String {
    match &routine.body {
        RoutineBody::Rungs(rungs) => {
            format!(
                " ({} {})",
                rungs.len(),
                plural(rungs.len(), "rung", "rungs")
            )
        }
        RoutineBody::Text(lines) => {
            format!(
                " ({} {})",
                lines.len(),
                plural(lines.len(), "line", "lines")
            )
        }
        RoutineBody::Empty | RoutineBody::Opaque(_) => String::new(),
    }
}

/// The content of a routine as exact terms, each line behind `sign`.
pub(super) fn routine_terms(routine: &Routine, sign: char) -> Vec<String> {
    let mut terms: Vec<String> = routine
        .rungs()
        .iter()
        .map(|rung| format!("{sign} {}", rung.canonical_line()))
        .collect();
    terms.extend(
        routine
            .lines()
            .iter()
            .map(|line| format!("{sign} {}", line.trim())),
    );
    lines::limit_terms(terms)
}

/// A program's own line and the names of its routines, as exact terms.
pub(super) fn program_terms(program: &Program) -> Vec<String> {
    let mut lines = declare::program_settings(program, true);
    lines.extend(
        program
            .routines
            .iter()
            .map(|routine| format!("routine {}", routine.name)),
    );
    lines
}

impl Walk<'_> {
    pub(super) fn add_ons(&mut self, old: &[AddOn], new: &[AddOn]) {
        if old == new {
            self.unchanged_rungs += rung_count(new.iter().flat_map(|add_on| &add_on.routines));
            return;
        }
        let old_names: Vec<&str> = old.iter().map(|add_on| add_on.name.as_str()).collect();
        let new_names: Vec<&str> = new.iter().map(|add_on| add_on.name.as_str()).collect();
        let matched = by_name(&old_names, &new_names);
        for (add_on, partner) in new.iter().zip(&matched.old_of_new) {
            let location = Location::program(add_on.name.clone());
            let Some(before) = partner.and_then(|at| old.get(at)) else {
                let sentence = format!("Add-On Instruction {} was added.", add_on.name);
                self.existence(
                    ChangeKind::Added,
                    What {
                        subject: Subject::AddOn,
                        category: Category::Logic,
                        location,
                        safety: add_on.safety,
                    },
                    sentence,
                    &declare::add_on(add_on),
                );
                continue;
            };
            let safety = before.safety || add_on.safety;
            let (a, b) = (declare::add_on(before), declare::add_on(add_on));
            if a != b {
                let name = &add_on.name;
                let mut clauses =
                    member_clauses("parameter", &before.parameters, &add_on.parameters);
                clauses.extend(member_clauses(
                    "local tag",
                    &before.local_tags,
                    &add_on.local_tags,
                ));
                let sentence = if !clauses.is_empty() {
                    format!(
                        "Add-On Instruction {name} changed: {}",
                        lower_first(&sentence::sentence(&clauses))
                    )
                } else if before.revision != add_on.revision {
                    format!(
                        "The revision of Add-On Instruction {name} changed from {} to {}.",
                        or_nothing(&before.revision),
                        or_nothing(&add_on.revision)
                    )
                } else {
                    format!("The definition of Add-On Instruction {name} changed.")
                };
                self.declared(
                    What {
                        subject: Subject::AddOn,
                        category: Category::Declaration,
                        location: location.clone(),
                        safety,
                    },
                    sentence,
                    &a,
                    &b,
                );
            }
            self.documentation(
                Subject::AddOn,
                location,
                format!("The description of Add-On Instruction {}", add_on.name),
                &before.description,
                &add_on.description,
            );
            self.routines(&add_on.name, safety, &before.routines, &add_on.routines);
        }
        for add_on in matched.only_old.iter().filter_map(|&at| old.get(at)) {
            let sentence = format!("Add-On Instruction {} was removed.", add_on.name);
            self.existence(
                ChangeKind::Removed,
                What {
                    subject: Subject::AddOn,
                    category: Category::Logic,
                    location: Location::program(add_on.name.clone()),
                    safety: add_on.safety,
                },
                sentence,
                &declare::add_on(add_on),
            );
        }
    }

    pub(super) fn programs(&mut self, old: &[Program], new: &[Program]) {
        if old == new {
            self.unchanged_rungs += rung_count(new.iter().flat_map(|program| &program.routines));
            return;
        }
        let old_names: Vec<&str> = old.iter().map(|program| program.name.as_str()).collect();
        let new_names: Vec<&str> = new.iter().map(|program| program.name.as_str()).collect();
        let matched = by_name(&old_names, &new_names);
        for (program, partner) in new.iter().zip(&matched.old_of_new) {
            let location = Location::program(program.name.clone());
            let (title, _) = program_word(&program.kind);
            if let Some(before) = partner.and_then(|at| old.get(at)) {
                self.program(before, program);
                continue;
            }
            let count = program.routines.len();
            let sentence = format!(
                "{title} {} was added with {count} {}.",
                program.name,
                plural(count, "routine", "routines")
            );
            self.existence(
                ChangeKind::Added,
                What {
                    subject: Subject::Program,
                    category: Category::Logic,
                    location,
                    safety: program.safety,
                },
                sentence,
                &program_terms(program),
            );
        }
        for program in matched.only_old.iter().filter_map(|&at| old.get(at)) {
            let (title, _) = program_word(&program.kind);
            let sentence = format!("{title} {} was removed.", program.name);
            self.existence(
                ChangeKind::Removed,
                What {
                    subject: Subject::Program,
                    category: Category::Logic,
                    location: Location::program(program.name.clone()),
                    safety: program.safety,
                },
                sentence,
                &program_terms(program),
            );
        }
    }

    pub(super) fn program(&mut self, old: &Program, new: &Program) {
        if old == new {
            self.unchanged_rungs += rung_count(&new.routines);
            return;
        }
        let location = Location::program(new.name.clone());
        let safety = old.safety || new.safety;
        let (title, word) = program_word(&new.kind);
        let name = &new.name;
        let (a, b) = (
            declare::program_settings(old, true),
            declare::program_settings(new, true),
        );
        if a != b {
            let sentence = if old.disabled != new.disabled {
                format!(
                    "{title} {name} was {}.",
                    if new.disabled { "disabled" } else { "enabled" }
                )
            } else if old.main_routine != new.main_routine {
                format!(
                    "The main routine of {word} {name} changed from {} to {}.",
                    or_nothing(&old.main_routine),
                    or_nothing(&new.main_routine)
                )
            } else if old.safety != new.safety {
                format!(
                    "{title} {name} {} a safety {word}.",
                    if new.safety { "is now" } else { "is no longer" }
                )
            } else {
                format!("The settings of {word} {name} changed.")
            };
            self.declared(
                What {
                    subject: Subject::Program,
                    category: Category::Configuration,
                    location: location.clone(),
                    safety,
                },
                sentence,
                &a,
                &b,
            );
        }
        self.declaration(
            What {
                subject: Subject::Program,
                category: Category::Declaration,
                location: location.clone(),
                safety,
            },
            &format!("The declaration of {word} {name}"),
            &old.declaration,
            &new.declaration,
        );
        self.documentation(
            Subject::Program,
            location,
            format!("The description of {word} {name}"),
            &old.description,
            &new.description,
        );
        self.tags(&old.tags, &new.tags, Some(name), safety);
        self.routines(name, safety, &old.routines, &new.routines);
    }

    // -- routines -----------------------------------------------------------

    pub(super) fn routines(
        &mut self,
        owner: &str,
        owner_safety: bool,
        old: &[Routine],
        new: &[Routine],
    ) {
        let old_names: Vec<&str> = old.iter().map(|routine| routine.name.as_str()).collect();
        let new_names: Vec<&str> = new.iter().map(|routine| routine.name.as_str()).collect();
        let matched = by_name(&old_names, &new_names);
        for (routine, partner) in new.iter().zip(&matched.old_of_new) {
            let place = Place {
                owner,
                routine: &routine.name,
                safety: owner_safety || routine.safety,
            };
            if let Some(before) = partner.and_then(|at| old.get(at)) {
                self.routine(place, before, routine);
                continue;
            }
            let sentence = format!(
                "Routine {}{} was added to {owner}.",
                routine.name,
                size_of(routine)
            );
            let mut entry = change(
                ChangeKind::Added,
                Subject::Routine,
                Category::Logic,
                place.location(),
                sentence,
            );
            entry.safety = place.safety;
            entry.terms = routine_terms(routine, '+');
            entry.rungs = routine.rungs().iter().map(added_pair).collect();
            entry.lines = routine
                .lines()
                .iter()
                .enumerate()
                .map(|(index, text)| LinePair {
                    old: None,
                    new: Some(numbered(index, text)),
                })
                .collect();
            entry.occurrences = entry.rungs.len().max(1);
            self.push(entry);
        }
        for routine in matched.only_old.iter().filter_map(|&at| old.get(at)) {
            let place = Place {
                owner,
                routine: &routine.name,
                safety: owner_safety || routine.safety,
            };
            let sentence = format!(
                "Routine {}{} was removed from {owner}.",
                routine.name,
                size_of(routine)
            );
            let mut entry = change(
                ChangeKind::Removed,
                Subject::Routine,
                Category::Logic,
                place.location(),
                sentence,
            );
            entry.safety = place.safety;
            entry.terms = routine_terms(routine, '-');
            entry.rungs = routine.rungs().iter().map(removed_pair).collect();
            entry.lines = routine
                .lines()
                .iter()
                .enumerate()
                .map(|(index, text)| LinePair {
                    old: Some(numbered(index, text)),
                    new: None,
                })
                .collect();
            entry.occurrences = entry.rungs.len().max(1);
            self.push(entry);
        }
    }

    pub(super) fn routine(&mut self, place: Place<'_>, old: &Routine, new: &Routine) {
        if old == new {
            self.unchanged_rungs += new.rungs().len();
            return;
        }
        let name = place.routine;
        let (a, b) = (
            declare::routine_settings(old),
            declare::routine_settings(new),
        );
        if a != b {
            let (sentence, category) = if old.language != new.language {
                (
                    format!(
                        "Routine {name} changed from {} to {}.",
                        lower_first(&old.language.to_string()),
                        lower_first(&new.language.to_string())
                    ),
                    Category::Logic,
                )
            } else if old.safety != new.safety {
                (
                    format!(
                        "Routine {name} {} a safety routine.",
                        if new.safety { "is now" } else { "is no longer" }
                    ),
                    Category::Configuration,
                )
            } else if old.pending_edits != new.pending_edits {
                (
                    format!(
                        "Routine {name} {} online edits that are not assembled.",
                        if new.pending_edits {
                            "now has"
                        } else {
                            "no longer has"
                        }
                    ),
                    Category::Logic,
                )
            } else {
                (
                    format!("The settings of routine {name} changed."),
                    Category::Configuration,
                )
            };
            self.declared(
                What {
                    subject: Subject::Routine,
                    category,
                    location: place.location(),
                    safety: place.safety,
                },
                sentence,
                &a,
                &b,
            );
        }
        self.declaration(
            What {
                subject: Subject::Routine,
                category: Category::Declaration,
                location: place.location(),
                safety: place.safety,
            },
            &format!("The declaration of routine {name}"),
            &old.declaration,
            &new.declaration,
        );
        self.documentation(
            Subject::Routine,
            place.location(),
            format!("The description of routine {name}"),
            &old.description,
            &new.description,
        );

        match (&old.body, &new.body) {
            (RoutineBody::Empty, RoutineBody::Empty) => {}
            (RoutineBody::Rungs(a), RoutineBody::Rungs(b)) => self.rungs(place, a, b),
            (RoutineBody::Rungs(a), RoutineBody::Empty) => self.rungs(place, a, &[]),
            (RoutineBody::Empty, RoutineBody::Rungs(b)) => self.rungs(place, &[], b),
            (RoutineBody::Text(a), RoutineBody::Text(b)) => self.text(place, a, b),
            (RoutineBody::Text(a), RoutineBody::Empty) => self.text(place, a, &[]),
            (RoutineBody::Empty, RoutineBody::Text(b)) => self.text(place, &[], b),
            (RoutineBody::Opaque(a), RoutineBody::Opaque(b)) => {
                if a == b {
                    return;
                }
                let protected = old.is_protected() || new.is_protected();
                let sentence = if protected {
                    format!("Protected routine {name} changed; its content stays closed.")
                } else {
                    format!(
                        "{} routine {name} changed; it is not drawn and is compared as text.",
                        new.language
                    )
                };
                let mut entry = change(
                    ChangeKind::Changed,
                    Subject::Routine,
                    Category::Logic,
                    place.location(),
                    sentence,
                );
                entry.safety = place.safety;
                if !protected {
                    let (a, b) = (
                        rung_model::text::split_lines(&a.text),
                        rung_model::text::split_lines(&b.text),
                    );
                    let (terms, pairs) = text_difference(&a, &b, self.options.context_lines);
                    entry.terms = terms;
                    entry.lines = pairs;
                }
                self.push(entry);
            }
            _ => {
                let sentence = match (old.is_protected(), new.is_protected()) {
                    (false, true) => format!("Routine {name} is now protected; its content cannot be compared."),
                    (true, false) => format!("Routine {name} is no longer protected; what it held before cannot be compared."),
                    _ if unread(&new.body) => format!("Routine {name} could not be read in the newer file; its content cannot be compared."),
                    _ if unread(&old.body) => format!("Routine {name} could not be read in the older file; its content cannot be compared."),
                    _ => format!("The body of routine {name} was replaced by one of another kind."),
                };
                let mut entry = change(
                    ChangeKind::Changed,
                    Subject::Routine,
                    Category::Logic,
                    place.location(),
                    sentence,
                );
                entry.safety = place.safety;
                self.push(entry);
            }
        }
    }
}

/// True for content the reader met and would not guess at.
fn unread(body: &RoutineBody) -> bool {
    matches!(body, RoutineBody::Opaque(block) if block.reason == rung_model::OpaqueReason::Unrecognised)
}
