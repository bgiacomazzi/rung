//! Programs and routines that were renamed, and routines that moved to
//! another program.
//!
//! A program that is gone and a program that is new are one program under
//! two names when most of their content is the same once each one's own
//! name is read as "this program": a function block names itself in its
//! declaration, a Siemens block's one routine carries the block's name. The
//! same goes for the routines of a program. A routine that is gone from one
//! program and new in another, under one name and with most of its content
//! the same, has moved.
//!
//! What comes out is the old project laid out as the new one (each renamed
//! or moved thing under its new name, in its new place), so that the rest of
//! the comparison can pair everything by name, and the list of what was
//! renamed and moved, to be reported once each.

use crate::rename::{self, Named, Rename, Renames};
use rung_model::{Program, Project, Routine, RoutineBody, RungContent, Tag};
use std::collections::{HashMap, HashSet};

/// Two things are one thing renamed at or above this share of common lines.
const SAME_THING: f32 = 0.6;
/// Below this many lines, only equal content counts.
const SMALL: usize = 3;
/// Above this many (gone x new) candidates, only equal content is looked for.
const PAIR_LIMIT: usize = 4_000;
/// Stands for a thing's own name in its content.
const OWN_NAME: &str = "\u{1}self";

/// A routine that moved from one program to another.
pub(crate) struct Move {
    pub routine: String,
    /// The program it was in, under that program's new name.
    pub from: String,
    pub to: String,
    pub safety: bool,
}

/// The old project laid out as the new one, and what was renamed and moved.
pub(crate) struct Structure {
    pub old: Project,
    /// Each rename, and whether the old name can be read as the new one
    /// everywhere in the logic.
    pub renames: Vec<(Rename, bool)>,
    pub moves: Vec<Move>,
}

/// Stands for a name only one of the two files has.
const ONE_SIDED: &str = "\u{1}name";

/// The lines of some content, sorted, with its own name masked and so every
/// name in `one_sided`: a copy adapted for another machine has its tags
/// renamed along with it, and is still the same content.
fn masked(lines: impl Iterator<Item = String>, own: &str, one_sided: &Renames) -> Vec<String> {
    let own = Renames::one(own, OWN_NAME);
    let read =
        |renames: &Renames, line: String| renames.apply(&line, &mut Vec::new()).unwrap_or(line);
    let mut out: Vec<String> = lines
        .map(|line| read(one_sided, read(&own, line)))
        .collect();
    out.sort_unstable();
    out
}

fn program_lines(program: &Program, one_sided: &Renames) -> Vec<String> {
    masked(
        crate::declare::program_content(program).into_iter(),
        &program.name,
        one_sided,
    )
}

fn routine_lines(routine: &Routine, one_sided: &Renames) -> Vec<String> {
    masked(
        routine.canonical_text().lines().map(str::to_string),
        &routine.name,
        one_sided,
    )
}

/// How many lines two sorted lists share.
fn common(a: &[String], b: &[String]) -> usize {
    let (mut i, mut j, mut count) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                count += 1;
                i += 1;
                j += 1;
            }
        }
    }
    count
}

/// True when two contents are one thing: most lines in common, or all of
/// them when there are only a few.
fn alike(a: &[String], b: &[String]) -> Option<f32> {
    let longer = a.len().max(b.len());
    if longer == 0 {
        return None;
    }
    let share = common(a, b) as f32 / longer as f32;
    let needed = if a.len().min(b.len()) < SMALL {
        1.0
    } else {
        SAME_THING
    };
    (share >= needed).then_some(share)
}

/// Pairs gone things with new things by content: (index in `gone`, index in
/// `fresh`). The most alike pair first; a tie goes by name, the same way
/// whichever file is called the old one.
fn pair_up(gone: &[(&str, Vec<String>)], fresh: &[(&str, Vec<String>)]) -> Vec<(usize, usize)> {
    let mut scored: Vec<(f32, &str, &str, usize, usize)> = Vec::new();
    if gone.len().saturating_mul(fresh.len()) <= PAIR_LIMIT {
        for (g, (gone_name, gone_lines)) in gone.iter().enumerate() {
            for (f, (fresh_name, fresh_lines)) in fresh.iter().enumerate() {
                if let Some(share) = alike(gone_lines, fresh_lines) {
                    scored.push((
                        share,
                        (*gone_name).min(fresh_name),
                        (*gone_name).max(fresh_name),
                        g,
                        f,
                    ));
                }
            }
        }
    } else {
        let mut by_content: HashMap<&[String], Vec<usize>> = HashMap::new();
        for (g, (_, lines)) in gone.iter().enumerate() {
            by_content.entry(lines.as_slice()).or_default().push(g);
        }
        for (f, (fresh_name, lines)) in fresh.iter().enumerate() {
            for &g in by_content
                .get(lines.as_slice())
                .into_iter()
                .flatten()
                .filter(|_| !lines.is_empty())
            {
                let gone_name = gone[g].0;
                scored.push((
                    1.0,
                    gone_name.min(fresh_name),
                    gone_name.max(fresh_name),
                    g,
                    f,
                ));
            }
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)).then(a.2.cmp(b.2)));
    let (mut used_gone, mut used_fresh) = (HashSet::new(), HashSet::new());
    let mut out = Vec::new();
    for (_, _, _, g, f) in scored {
        if !used_gone.contains(&g) && !used_fresh.contains(&f) {
            used_gone.insert(g);
            used_fresh.insert(f);
            out.push((g, f));
        }
    }
    out.sort_unstable();
    out
}

/// Each thing's name beside its lines.
fn named<'a, T>(
    things: &[&'a T],
    name: impl Fn(&'a T) -> &'a String,
    lines: Vec<Vec<String>>,
) -> Vec<(&'a str, Vec<String>)> {
    things
        .iter()
        .map(|thing| name(thing).as_str())
        .zip(lines)
        .collect()
}

fn names<'a>(items: impl Iterator<Item = &'a str>) -> HashSet<&'a str> {
    items.collect()
}

/// The things only this side has a name for, to look for under another
/// name on the other side. A name that several things of this side share
/// (two blocks of one name in a folder of exports) is left out: a rename is
/// read by name, and that name does not say which of them is meant.
fn only_here<'a, T>(
    things: &'a [T],
    name: impl Fn(&'a T) -> &'a str,
    there: &HashSet<&str>,
) -> Vec<&'a T> {
    let mut times: HashMap<&str, usize> = HashMap::new();
    for thing in things {
        *times.entry(name(thing)).or_default() += 1;
    }
    things
        .iter()
        .filter(|thing| !there.contains(name(thing)) && times[name(thing)] == 1)
        .collect()
}

/// What the logic and the tables of the two files say about names, to judge
/// whether an old name can be read as the new one everywhere.
struct Uses {
    old_tags: HashSet<String>,
    new_tags: HashSet<String>,
    old_logic: HashSet<String>,
    new_logic: HashSet<String>,
    /// The names only the old file has, and only the new one, as masks.
    only_old: Renames,
    only_new: Renames,
}

impl Uses {
    fn of(old: &Project, new: &Project) -> Self {
        let old_tags: HashSet<String> = rename::declared(old).into_keys().collect();
        let new_tags: HashSet<String> = rename::declared(new).into_keys().collect();
        let (old_logic, new_logic) = (rename::names_in_project(old), rename::names_in_project(new));
        let only = |tags: &HashSet<String>,
                    logic: &HashSet<String>,
                    other_tags: &HashSet<String>,
                    other_logic: &HashSet<String>| {
            Renames::mask(
                tags.iter()
                    .chain(logic)
                    .filter(|name| !other_tags.contains(*name) && !other_logic.contains(*name)),
                ONE_SIDED,
            )
        };
        Self {
            only_old: only(&old_tags, &old_logic, &new_tags, &new_logic),
            only_new: only(&new_tags, &new_logic, &old_tags, &old_logic),
            old_tags,
            new_tags,
            old_logic,
            new_logic,
        }
    }

    /// True when `from` can only mean the renamed thing: no tag has either
    /// name, the new logic no longer says `from` and the old never said `to`.
    fn reads_through(&self, from: &str, to: &str) -> bool {
        let is_tag = |name: &str| self.old_tags.contains(name) || self.new_tags.contains(name);
        !is_tag(from)
            && !is_tag(to)
            && !self.new_logic.contains(from)
            && !self.old_logic.contains(to)
    }
}

fn rename_programs(
    old: &mut Project,
    new: &Project,
    uses: &Uses,
    renames: &mut Vec<(Rename, bool)>,
) {
    let new_names = names(
        new.controller
            .programs
            .iter()
            .map(|program| program.name.as_str()),
    );
    let old_names = names(
        old.controller
            .programs
            .iter()
            .map(|program| program.name.as_str()),
    );
    let gone = only_here(
        &old.controller.programs,
        |program| program.name.as_str(),
        &new_names,
    );
    let fresh = only_here(
        &new.controller.programs,
        |program| program.name.as_str(),
        &old_names,
    );
    if gone.is_empty() || fresh.is_empty() {
        return;
    }
    let lines = |programs: &[&Program], one_sided: &Renames| -> Vec<Vec<String>> {
        programs
            .iter()
            .map(|program| program_lines(program, one_sided))
            .collect()
    };
    let mut found: HashMap<String, String> = HashMap::new();
    for (g, f) in pair_up(
        &named(&gone, |program| &program.name, lines(&gone, &uses.only_old)),
        &named(
            &fresh,
            |program| &program.name,
            lines(&fresh, &uses.only_new),
        ),
    ) {
        let (before, after) = (gone[g], fresh[f]);
        if before.kind != after.kind {
            continue;
        }
        let (title, _) = crate::walk::program_word(&after.kind);
        let rename = Rename {
            from: before.name.clone(),
            to: after.name.clone(),
            named: Named::Program { title },
            safety: before.safety || after.safety,
        };
        renames.push((rename, uses.reads_through(&before.name, &after.name)));
        found.insert(before.name.clone(), after.name.clone());
    }
    let renamed = |name: &mut String| {
        if let Some(to) = found.get(name.as_str()) {
            name.clone_from(to);
        }
    };
    for program in &mut old.controller.programs {
        let from = program.name.clone();
        renamed(&mut program.name);
        program.children.iter_mut().for_each(renamed);
        if program.name != from {
            let to = program.name.clone();
            own_name(program, &from, &to);
        }
    }
    for task in &mut old.controller.tasks {
        task.programs.iter_mut().for_each(renamed);
    }
}

/// Reads a renamed program's own name as the new one inside the program:
/// a block's one routine carries the block's name, a function assigns its
/// result to a variable of its own name.
fn own_name(program: &mut Program, from: &str, to: &str) {
    let renames = Renames::one(from, to);
    let read = |text: &mut String| {
        if let Some(changed) = renames.apply(text, &mut Vec::new()) {
            *text = changed;
        }
    };
    let named = |name: &mut String| {
        if name == from {
            *name = to.to_string();
        }
    };
    program.main_routine.iter_mut().for_each(named);
    program.fault_routine.iter_mut().for_each(named);
    program.tags.iter_mut().for_each(|tag| named(&mut tag.name));
    program.declaration.iter_mut().for_each(read);
    for routine in &mut program.routines {
        named(&mut routine.name);
        routine.declaration.iter_mut().for_each(read);
        match &mut routine.body {
            RoutineBody::Text(lines) => lines.iter_mut().for_each(read),
            RoutineBody::Rungs(rungs) => {
                for rung in rungs {
                    if let Some(changed) = renames.apply_to_rung(rung, &mut Vec::new()) {
                        *rung = changed;
                    }
                }
            }
            RoutineBody::Opaque(_) | RoutineBody::Empty => {}
        }
    }
}

fn rename_routines(
    old: &mut Program,
    new: &Program,
    uses: &Uses,
    renames: &mut Vec<(Rename, bool)>,
) {
    let new_names = names(new.routines.iter().map(|routine| routine.name.as_str()));
    let old_names = names(old.routines.iter().map(|routine| routine.name.as_str()));
    let gone = only_here(&old.routines, |routine| routine.name.as_str(), &new_names);
    let fresh = only_here(&new.routines, |routine| routine.name.as_str(), &old_names);
    if gone.is_empty() || fresh.is_empty() {
        return;
    }
    let lines = |routines: &[&Routine], one_sided: &Renames| -> Vec<Vec<String>> {
        routines
            .iter()
            .map(|routine| routine_lines(routine, one_sided))
            .collect()
    };
    let mut found: HashMap<String, String> = HashMap::new();
    for (g, f) in pair_up(
        &named(&gone, |routine| &routine.name, lines(&gone, &uses.only_old)),
        &named(
            &fresh,
            |routine| &routine.name,
            lines(&fresh, &uses.only_new),
        ),
    ) {
        let (before, after) = (gone[g], fresh[f]);
        let rename = Rename {
            from: before.name.clone(),
            to: after.name.clone(),
            named: Named::Routine {
                owner: new.name.clone(),
            },
            safety: old.safety || new.safety || before.safety || after.safety,
        };
        renames.push((rename, uses.reads_through(&before.name, &after.name)));
        found.insert(before.name.clone(), after.name.clone());
    }
    let renamed = |name: &mut String| {
        if let Some(to) = found.get(name.as_str()) {
            name.clone_from(to);
        }
    };
    old.routines
        .iter_mut()
        .for_each(|routine| renamed(&mut routine.name));
    old.main_routine.iter_mut().for_each(renamed);
    old.fault_routine.iter_mut().for_each(renamed);
}

/// Routines gone from one program and new in another under the same name.
fn move_routines(old: &mut Project, new: &Project, uses: &Uses, moves: &mut Vec<Move>) {
    let new_programs: HashMap<&str, &Program> = new
        .controller
        .programs
        .iter()
        .map(|program| (program.name.as_str(), program))
        .collect();
    let old_programs: HashMap<&str, &Program> = old
        .controller
        .programs
        .iter()
        .map(|program| (program.name.as_str(), program))
        .collect();
    // Routine name -> the programs it is gone from, and the programs it is new in.
    let mut gone: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut fresh: HashMap<&str, Vec<&str>> = HashMap::new();
    for program in &old.controller.programs {
        let there = new_programs.get(program.name.as_str());
        for routine in &program.routines {
            if there.is_some_and(|there| there.routine(&routine.name).is_none()) {
                gone.entry(routine.name.as_str())
                    .or_default()
                    .push(program.name.as_str());
            }
        }
    }
    for program in &new.controller.programs {
        let there = old_programs.get(program.name.as_str());
        for routine in &program.routines {
            if there.is_some_and(|there| there.routine(&routine.name).is_none()) {
                fresh
                    .entry(routine.name.as_str())
                    .or_default()
                    .push(program.name.as_str());
            }
        }
    }
    let mut found = Vec::new();
    for (name, from) in &gone {
        let (&[from], Some(&[to])) = (from.as_slice(), fresh.get(name).map(Vec::as_slice)) else {
            continue;
        };
        let (Some(before), Some(after)) = (
            old_programs[from].routine(name),
            new_programs[to].routine(name),
        ) else {
            continue;
        };
        if alike(
            &routine_lines(before, &uses.only_old),
            &routine_lines(after, &uses.only_new),
        )
        .is_some()
        {
            found.push(Move {
                routine: (*name).to_string(),
                from: from.to_string(),
                to: to.to_string(),
                safety: before.safety
                    || after.safety
                    || old_programs[from].safety
                    || new_programs[to].safety,
            });
        }
    }
    found.sort_by(|a, b| (&a.to, &a.routine).cmp(&(&b.to, &b.routine)));
    for moved in &found {
        let programs = &mut old.controller.programs;
        let Some(at) = programs
            .iter()
            .position(|program| program.name == moved.from)
        else {
            continue;
        };
        let Some(index) = programs[at]
            .routines
            .iter()
            .position(|routine| routine.name == moved.routine)
        else {
            continue;
        };
        let routine = programs[at].routines.remove(index);
        if let Some(target) = programs.iter_mut().find(|program| program.name == moved.to) {
            target.routines.push(routine);
        }
    }
    moves.extend(found);
}

fn as_strs(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

/// Lays the old project out as the new one.
pub(crate) fn align(old: &Project, new: &Project) -> Structure {
    let mut structure = Structure {
        old: old.clone(),
        renames: Vec::new(),
        moves: Vec::new(),
    };
    let uses = Uses::of(old, new);
    rename_programs(&mut structure.old, new, &uses, &mut structure.renames);
    // Programs pair by name as the comparison pairs them: those that share
    // a name in order, first with first.
    let name = |program: &Program| program.name.clone();
    let old_names: Vec<String> = structure.old.controller.programs.iter().map(name).collect();
    let new_names: Vec<String> = new.controller.programs.iter().map(name).collect();
    let paired = crate::walk::by_name(&as_strs(&old_names), &as_strs(&new_names));
    for (after, before) in new.controller.programs.iter().zip(paired.old_of_new) {
        if let Some(program) = before.and_then(|at| structure.old.controller.programs.get_mut(at)) {
            rename_routines(program, after, &uses, &mut structure.renames);
        }
    }
    move_routines(&mut structure.old, new, &uses, &mut structure.moves);
    structure
}

/// The old project with every renamed name read as its new one in the
/// places the rung-by-rung comparison does not read through itself:
/// declarations kept as text, settings, data types of tags (a renamed
/// function block is the type of its instances), aliases, the names of
/// Add-On Instruction parameters, and blocks that are compared as text.
pub(crate) fn read_through(old: &mut Project, renames: &Renames) {
    if renames.is_empty() {
        return;
    }
    let apply = |text: &mut String| {
        if let Some(read) = renames.apply(text, &mut Vec::new()) {
            *text = read;
        }
    };
    let apply_option = |text: &mut Option<String>| text.iter_mut().for_each(apply);
    let apply_config = |config: &mut rung_model::Config| config.values_mut().for_each(apply);
    fn each_tag(tags: &mut [Tag], visit: &dyn Fn(&mut Tag)) {
        for tag in tags {
            visit(tag);
            each_tag(&mut tag.members, visit);
        }
    }
    let tag = |tag: &mut Tag| {
        apply(&mut tag.data_type);
        apply_option(&mut tag.alias_for);
        apply_config(&mut tag.config);
    };
    let routine = |routine: &mut Routine| {
        apply_option(&mut routine.declaration);
        apply_config(&mut routine.config);
        match &mut routine.body {
            RoutineBody::Opaque(block) => apply(&mut block.text),
            RoutineBody::Rungs(rungs) => {
                for rung in rungs {
                    if let RungContent::Opaque(block) = &mut rung.content {
                        apply(&mut block.text);
                    }
                }
            }
            RoutineBody::Text(_) | RoutineBody::Empty => {}
        }
    };
    let controller = &mut old.controller;
    apply_config(&mut controller.config);
    each_tag(&mut controller.tags, &tag);
    for program in &mut controller.programs {
        apply_option(&mut program.declaration);
        apply_config(&mut program.config);
        each_tag(&mut program.tags, &tag);
        program.routines.iter_mut().for_each(routine);
    }
    for add_on in &mut controller.add_ons {
        // A parameter is a tag of the instruction: renamed with the rest.
        for parameter in add_on.parameters.iter_mut().chain(&mut add_on.local_tags) {
            apply(&mut parameter.name);
        }
        each_tag(&mut add_on.parameters, &tag);
        each_tag(&mut add_on.local_tags, &tag);
        add_on.routines.iter_mut().for_each(routine);
    }
    for data_type in &mut controller.data_types {
        apply_option(&mut data_type.declaration);
        each_tag(&mut data_type.members, &tag);
    }
    for task in &mut controller.tasks {
        apply_config(&mut task.config);
    }
}
