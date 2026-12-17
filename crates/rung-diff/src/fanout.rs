//! How widely a definition is used: an edit to an Add-On Instruction or a
//! function block changes every place that calls it.

use crate::types::{Category, Change, ChangeKind};
use rung_model::{Project, RoutineBody, RungContent, Tag};
use std::collections::{HashMap, HashSet};

fn count_types<'a>(tags: &'a [Tag], typed: &mut HashMap<&'a str, usize>) {
    for tag in tags {
        *typed.entry(tag.data_type.as_str()).or_default() += 1;
        count_types(&tag.members, typed);
    }
}

/// For each definition of `project` used in more than one place: in how many.
/// A place is a call drawn in ladder, or a tag of the definition's type
/// where the calls are not drawn; the definition's own content is not
/// counted.
fn uses(project: &Project) -> HashMap<&str, usize> {
    let controller = &project.controller;
    let definitions: HashSet<&str> = controller
        .add_ons
        .iter()
        .map(|add_on| add_on.name.as_str())
        .chain(
            controller
                .programs
                .iter()
                .map(|program| program.name.as_str()),
        )
        .collect();
    let (mut calls, mut typed): (HashMap<&str, usize>, HashMap<&str, usize>) =
        (HashMap::new(), HashMap::new());
    count_types(&controller.tags, &mut typed);
    for program in &controller.programs {
        count_types(&program.tags, &mut typed);
    }
    for routine in project.routines() {
        let RoutineBody::Rungs(rungs) = &routine.routine.body else {
            continue;
        };
        for rung in rungs {
            let RungContent::Ladder(node) = &rung.content else {
                continue;
            };
            for instruction in node.instructions() {
                if let Some(&name) = definitions
                    .get(instruction.mnemonic.as_str())
                    .filter(|name| **name != routine.owner)
                {
                    *calls.entry(name).or_default() += 1;
                }
            }
        }
    }
    definitions
        .into_iter()
        .filter_map(|name| {
            let count = calls
                .get(name)
                .copied()
                .unwrap_or(0)
                .max(typed.get(name).copied().unwrap_or(0));
            (count > 1).then_some((name, count))
        })
        .collect()
}

/// Says, on the first change inside each definition that is used elsewhere,
/// in how many places it is used.
pub(crate) fn state(new: &Project, changes: &mut [Change]) {
    let uses = uses(new);
    let mut said: HashSet<&str> = HashSet::new();
    let edit = |change: &&mut Change| {
        change.category != Category::Documentation
            && !matches!(change.kind, ChangeKind::Renamed | ChangeKind::Moved)
    };
    for change in changes.iter_mut().filter(edit) {
        let Some((&name, &count)) = change
            .location
            .program
            .as_deref()
            .and_then(|name| uses.get_key_value(name))
        else {
            continue;
        };
        if said.insert(name) {
            change
                .sentence
                .push_str(&format!(" {name} is used in {count} places."));
        }
    }
}
