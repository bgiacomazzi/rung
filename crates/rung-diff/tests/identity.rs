//! Whether two files are one program, which is the older, and how renamed,
//! moved and closed things read.

mod support;

use rung_diff::identity::Relation;
use rung_diff::{Category, ChangeKind, DiffOptions, ProjectDiff, Subject};
use rung_model::{
    AddOn, Convention, DateKind, FileDate, Language, Node, OpaqueBlock, OpaqueReason, Program,
    Project, Role, Routine, SourceFormat, Tag,
};
use support::*;

/// `count` rungs that name `unit` in every tag.
fn unit_rungs(unit: &str, count: usize) -> Vec<Node> {
    (0..count)
        .map(|n| {
            series(vec![
                xic(&format!("{unit}_Permit{n}")),
                ote(&format!("{unit}_Step{n}")),
            ])
        })
        .collect()
}

fn diff(old: &Project, new: &Project) -> ProjectDiff {
    rung_diff::diff(old, new, &DiffOptions::default())
}

fn relation(old: &Project, new: &Project) -> Relation {
    let (forward, backward) = (diff(old, new), diff(new, old));
    let kind = forward.verdict.as_ref().expect("a verdict").kind;
    assert_eq!(
        backward.verdict.expect("a verdict").kind,
        kind,
        "the verdict depends on the order"
    );
    kind
}

fn stamped(mut project: Project, kind: DateKind, written: &str) -> Project {
    project
        .source
        .dates
        .push(FileDate::new(kind, "test", written));
    project
}

#[test]
fn two_versions_of_one_program() {
    let old = ladder_project(unit_rungs("CV12", 20));
    let mut edited = unit_rungs("CV12", 20);
    edited[7] = series(vec![
        xic("CV12_Permit7"),
        xic("Guard_Closed"),
        ote("CV12_Step7"),
    ]);
    let new = ladder_project(edited);
    let result = diff(&old, &new);
    let verdict = result.verdict.as_ref().unwrap();
    assert_eq!(verdict.kind, Relation::Same);
    assert_eq!(
        verdict.sentence(),
        "Two versions of one program: both are named Line1; 19 of 20 rungs and lines are in both."
    );
    assert!(result.comparable() && !result.refused());
    assert_eq!(relation(&old, &new), Relation::Same);
}

#[test]
fn a_copy_adapted_for_another_machine_is_related_and_its_renames_are_one_change() {
    let mut old = ladder_project(unit_rungs("CV12", 20));
    let mut new = ladder_project(unit_rungs("CV13", 20));
    new.controller.name = "Line2".to_string();
    for n in 0..20 {
        for (project, unit) in [(&mut old, "CV12"), (&mut new, "CV13")] {
            project
                .controller
                .tags
                .push(Tag::new(format!("{unit}_Permit{n}"), "BOOL"));
            project
                .controller
                .tags
                .push(Tag::new(format!("{unit}_Step{n}"), "BOOL"));
        }
    }
    let result = diff(&old, &new);
    assert_eq!(
        relation(&old, &new),
        Relation::Related,
        "{:#?} {:#?}",
        result.verdict,
        sentences(&result)
    );
    assert!(result.comparable());
    let renames: Vec<&str> = result
        .changes
        .iter()
        .filter(|change| change.kind == ChangeKind::Renamed)
        .map(|change| change.sentence.as_str())
        .collect();
    assert_eq!(
        renames,
        ["40 tags were renamed the same way: CV12 became CV13."]
    );
    assert!(
        result
            .changes
            .iter()
            .all(|change| change.subject != Subject::Rung),
        "{:#?}",
        sentences(&result)
    );
}

#[test]
fn two_different_programs_are_named_as_such() {
    let old = ladder_project(unit_rungs("Mixer", 20));
    let mut new = ladder_project(
        (0..20)
            .map(|n| series(vec![xio(&format!("Fault{n}")), otl(&format!("Alarm{n}"))]))
            .collect(),
    );
    new.controller.name = "Boiler".to_string();
    assert_eq!(relation(&old, &new), Relation::Unrelated);
    let result = diff(&old, &new);
    assert!(!result.comparable() && !result.refused());
    assert_eq!(
        result.identity_lines(),
        ["Two different programs: named Line1 and Boiler; no rungs and lines in common."]
    );
    // The changes are there for whoever asks.
    assert!(!result.changes.is_empty());
}

#[test]
fn files_for_two_kinds_of_controller_are_not_compared() {
    let old = ladder_project(unit_rungs("CV12", 5));
    let mut new = ladder_project(unit_rungs("CV12", 5));
    new.source.format = SourceFormat::SiemensSimaticMl;
    new.source.convention = Convention::Siemens;
    assert_eq!(relation(&old, &new), Relation::OtherVendor);
    let result = diff(&old, &new);
    assert!(result.refused() && !result.comparable() && result.differs());
    assert!(result.changes.is_empty());
    assert_eq!(result.identity_lines(), ["These files are for two kinds of controller (Rockwell and Siemens). They are not compared."]);
    assert_eq!(result.mixed_formats_note(), None);
}

#[test]
fn a_file_against_itself_and_two_empty_files_are_one_program() {
    let project = ladder_project(unit_rungs("CV12", 2));
    assert_eq!(relation(&project, &project), Relation::Same);
    assert_eq!(
        relation(&Project::default(), &Project::default()),
        Relation::Same
    );
}

/// A project named as every new project is, with a rung for each tag.
fn new_project(tags: &[&str]) -> Project {
    let mut project = ladder_project(
        tags.iter()
            .map(|tag| {
                series(vec![
                    xic(&format!("{tag}_Button")),
                    ote(&format!("{tag}_Lamp")),
                ])
            })
            .collect(),
    );
    project.controller.name = "Untitled1".to_string();
    project
}

#[test]
fn a_file_with_a_rung_or_two_is_too_little_to_say() {
    let (old, new) = (new_project(&["Door"]), new_project(&["Pump"]));
    assert_eq!(relation(&old, &new), Relation::TooLittle);
    let result = diff(&old, &new);
    assert_eq!(
        result.verdict.as_ref().unwrap().sentence(),
        "Too little in these files to say whether they are one program: both are named Untitled1; no rungs and lines in common."
    );
    // The few changes are listed without being asked for.
    assert!(result.comparable() && !result.refused() && !result.changes.is_empty());

    // An empty project against a full one says as little.
    let mut empty = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "test");
    empty.controller.name = "Line1".to_string();
    assert_eq!(
        relation(&empty, &ladder_project(unit_rungs("CV12", 20))),
        Relation::TooLittle
    );
}

#[test]
fn small_files_go_by_two_names_one_mark_of_origin_or_nothing_in_common() {
    let (old, mut new) = (new_project(&["Door"]), new_project(&["Pump"]));
    let same_origin = |project: &Project| {
        stamped(
            project.clone(),
            DateKind::Created,
            "Mon Nov 30 15:19:40 2026",
        )
    };
    assert_eq!(
        relation(&same_origin(&old), &same_origin(&new)),
        Relation::Same
    );
    new.controller.name = "Boiler".to_string();
    assert_eq!(relation(&old, &new), Relation::Unrelated);

    // The name every new project has, a few rungs each and none in common.
    let (old, new) = (
        new_project(&["Door", "Gate", "Horn"]),
        new_project(&["Pump", "Valve", "Fan"]),
    );
    assert_eq!(relation(&old, &new), Relation::Unrelated);
    assert_eq!(
        diff(&old, &new).verdict.unwrap().sentence(),
        "Two different programs: both are named Untitled1; no rungs and lines in common."
    );
    // The same against a file many times the size.
    let mut large = ladder_project(unit_rungs("CV12", 40));
    large.controller.name = "Untitled1".to_string();
    assert_eq!(relation(&old, &large), Relation::Unrelated);
    assert_eq!(
        relation(&new_project(&["Door", "Gate"]), &large),
        Relation::TooLittle
    );

    // One name and the little there is in both files: one program.
    let mut grown = ladder_project(unit_rungs("CV12", 40));
    grown.controller.programs[0].routines[0] = Routine::ladder(
        "R",
        rungs(
            unit_rungs("CV12", 40)
                .into_iter()
                .chain(unit_rungs("Door", 1))
                .collect(),
        ),
    );
    let mut small = ladder_project(unit_rungs("Door", 1));
    for project in [&mut grown, &mut small] {
        project.controller.name = "Untitled1".to_string();
    }
    assert_eq!(relation(&small, &grown), Relation::Same);
}

/// A folder of exports can hold several blocks of one name. Each is
/// compared with the one in the same place, whichever file is called old.
#[test]
fn programs_that_share_a_name_pair_the_same_way_in_both_directions() {
    let block = |number: Option<&str>, tag: &str| {
        let mut program = Program::new("Main");
        program.routines = vec![Routine::ladder(
            "Main",
            rungs(vec![series(vec![xic(tag), ote("Run")])]),
        )];
        if let Some(number) = number {
            program
                .config
                .insert("Number".to_string(), number.to_string());
        }
        program
    };
    let mut exports = Project::new(
        SourceFormat::SiemensSimaticMl,
        Convention::Siemens,
        "exports",
    );
    exports.controller.programs = vec![
        block(Some("1"), "A"),
        block(None, "B"),
        block(Some("1"), "C"),
    ];
    let mut project = Project::new(SourceFormat::SiemensSource, Convention::Siemens, "project");
    project.controller.programs = vec![block(Some("1"), "D")];

    let (forward, backward) = (diff(&exports, &project), diff(&project, &exports));
    let counts = |result: &ProjectDiff, mirror: bool| {
        let mut out = std::collections::BTreeMap::new();
        for change in &result.changes {
            let kind = match change.kind {
                ChangeKind::Added if mirror => ChangeKind::Removed,
                ChangeKind::Removed if mirror => ChangeKind::Added,
                kind => kind,
            };
            *out.entry(format!(
                "{kind:?} {:?} {:?}",
                change.subject, change.category
            ))
            .or_insert(0) += 1;
        }
        out
    };
    assert_eq!(
        counts(&forward, false),
        counts(&backward, true),
        "{:#?} {:#?}",
        sentences(&forward),
        sentences(&backward)
    );
    // The block compared with the project's is the first: both state
    // their number, so no setting is reported as changed.
    assert!(
        forward
            .changes
            .iter()
            .all(|change| change.category != Category::Configuration),
        "{:#?}",
        sentences(&forward)
    );
}

/// Two blocks of one name are never one renamed block: the name does not
/// say which of them is meant, and one name cannot become two.
#[test]
fn a_name_that_two_programs_share_is_not_renamed() {
    let block = |name: &str| {
        let mut program = Program::new(name);
        program.declaration = Some("VAR\n  Ready : BOOL;\nEND_VAR".to_string());
        program
    };
    let mut old = ladder_project(unit_rungs("CV12", 4));
    old.controller
        .programs
        .extend([block("Station"), block("Station")]);
    let mut new = ladder_project(unit_rungs("CV12", 4));
    new.controller
        .programs
        .extend([block("Left"), block("Right")]);
    for (a, b) in [(&old, &new), (&new, &old)] {
        let result = diff(a, b);
        let kinds: Vec<ChangeKind> = result.changes.iter().map(|change| change.kind).collect();
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| **kind == ChangeKind::Added)
                .count(),
            2,
            "{:#?}",
            sentences(&result)
        );
        assert_eq!(
            kinds
                .iter()
                .filter(|kind| **kind == ChangeKind::Removed)
                .count(),
            2,
            "{:#?}",
            sentences(&result)
        );
        assert!(
            !kinds.contains(&ChangeKind::Renamed),
            "{:#?}",
            sentences(&result)
        );
    }
}

/// A rung that names a renamed tag and changed besides is not "the same
/// under new names": it does not make two programs related.
#[test]
fn rungs_that_changed_besides_a_rename_are_not_the_same_under_new_names() {
    let mut old = ladder_project(
        (0..8)
            .map(|n| {
                series(vec![
                    xic("StartRoutine"),
                    xic(&format!("Zone{n}")),
                    ote(&format!("Horn{n}")),
                ])
            })
            .collect(),
    );
    old.controller.tags.push(Tag::new("StartRoutine", "BOOL"));
    let mut trees: Vec<Node> = (0..8)
        .map(|n| {
            series(vec![
                xic("AlwaysOff"),
                xio(&format!("Zone{n}")),
                ote(&format!("Horn{n}")),
            ])
        })
        .collect();
    trees.extend(
        (0..40).map(|n| series(vec![xio(&format!("Level{n}")), otl(&format!("Drain{n}"))])),
    );
    let mut new = ladder_project(trees);
    new.controller.tags.push(Tag::new("AlwaysOff", "BOOL"));
    let result = diff(&old, &new);
    assert!(
        sentences(&result).contains(&"Tag StartRoutine was renamed to AlwaysOff in 8 rungs."),
        "{:#?}",
        sentences(&result)
    );
    assert_eq!(result.verdict.as_ref().unwrap().measured.renamed.shared, 0);
    assert_eq!(relation(&old, &new), Relation::Unrelated);
}

#[test]
fn one_moment_written_in_two_zones_is_one_moment_either_way_round() {
    let project = ladder_project(unit_rungs("CV12", 3));
    let utc = stamped(project.clone(), DateKind::Modified, "2026-11-17T19:03:22Z");
    let ahead = stamped(
        project.clone(),
        DateKind::Modified,
        "2026-11-17T20:03:22+01:00",
    );
    for (old, new) in [(&utc, &ahead), (&ahead, &utc)] {
        let order = diff(old, new).order.unwrap();
        assert_eq!(order.old_is_older, Some(true), "{}", order.line);
        assert!(
            order
                .line
                .starts_with("Both files were modified at the same moment"),
            "{}",
            order.line
        );
    }
    // A kind of date that is one moment in both files does not decide when another kind differs.
    let first = stamped(utc, DateKind::Exported, "2026-11-17T19:10:00Z");
    let second = stamped(ahead, DateKind::Exported, "2026-11-17T21:30:00+01:00");
    assert_eq!(
        diff(&first, &second).order.unwrap().old_is_older,
        Some(true)
    );
    assert_eq!(
        diff(&second, &first).order.unwrap().old_is_older,
        Some(false)
    );
    assert!(diff(&second, &first)
        .order
        .unwrap()
        .line
        .contains("exported"));
    // The mark of origin is a moment too.
    let made =
        |project: &Project, written: &str| stamped(project.clone(), DateKind::Created, written);
    let (a, b) = (
        made(&project, "2020-01-05T08:00:00Z"),
        made(&project, "2020-01-05T03:00:00-05:00"),
    );
    assert_eq!(
        diff(&a, &b).verdict.unwrap().measured.same_origin,
        Some(true)
    );
}

#[test]
fn the_older_file_is_the_one_its_own_stamps_say() {
    let project = ladder_project(unit_rungs("CV12", 3));
    let early = stamped(
        project.clone(),
        DateKind::Modified,
        "Mon Nov 30 15:19:40 2026",
    );
    let late = stamped(
        project.clone(),
        DateKind::Modified,
        "Tue Dec 01 09:42:10 2026",
    );

    let order = diff(&early, &late).order.unwrap();
    assert_eq!(order.old_is_older, Some(true));
    assert_eq!(
        order.line,
        "The older file was modified 2026-11-30 15:19, the newer modified 2026-12-01 09:42."
    );

    let swapped = diff(&late, &early).order.unwrap();
    assert_eq!(swapped.old_is_older, Some(false));
    assert_eq!(swapped.line, "The file shown as older is the newer: modified 2026-12-01 09:42, against modified 2026-11-30 15:19.");

    let silent = diff(&project, &late).order.unwrap();
    assert_eq!(silent.old_is_older, None);
    assert_eq!(silent.line, "The files do not say which is the older.");
}

#[test]
fn two_exports_of_one_saved_state_go_by_when_each_was_exported() {
    let project = stamped(
        ladder_project(unit_rungs("CV12", 3)),
        DateKind::Modified,
        "Mon Nov 30 15:19:40 2026",
    );
    let first = stamped(
        project.clone(),
        DateKind::Exported,
        "Mon Nov 30 15:20:00 2026",
    );
    let second = stamped(project, DateKind::Exported, "Mon Nov 30 17:00:00 2026");
    let order = diff(&second, &first).order.unwrap();
    assert_eq!(order.old_is_older, Some(false));
    assert!(
        order
            .line
            .contains("exported 2026-11-30 17:00, against exported 2026-11-30 15:20"),
        "{}",
        order.line
    );
    // The same stamps on both sides: neither is the older.
    assert_eq!(
        diff(&first, &first).order.unwrap().line,
        "Both files were modified 2026-11-30 15:19."
    );
}

#[test]
fn a_newer_file_saved_by_older_software_is_remarked_on() {
    let versioned = |version: &str, modified: &str| {
        let mut project = stamped(
            ladder_project(unit_rungs("CV12", 3)),
            DateKind::Modified,
            modified,
        );
        project.source.software = Some("Logix Designer".to_string());
        project.source.software_version = Some(version.to_string());
        project
    };
    let (old, new) = (
        versioned("36.00", "Mon Nov 30 15:19:40 2026"),
        versioned("33.01", "Tue Dec 01 09:42:10 2026"),
    );
    assert_eq!(
        diff(&old, &new).order.unwrap().versions.as_deref(),
        Some("The newer file was saved by an older Logix Designer (33.01 after 36.00).")
    );
    assert_eq!(
        diff(&new, &old).order.unwrap().versions.as_deref(),
        Some("The newer file was saved by an older Logix Designer (33.01 after 36.00).")
    );
    let upgraded = versioned("37.00", "Tue Dec 01 09:42:10 2026");
    assert_eq!(
        diff(&old, &upgraded).order.unwrap().versions.as_deref(),
        Some("Saved by two versions of Logix Designer: 36.00 and 37.00.")
    );
}

fn two_programs(first: Vec<Routine>, second: Vec<Routine>) -> Project {
    let mut project = project_with(first);
    let mut other = Program::new("Packing");
    other.routines = second;
    project.controller.programs.push(other);
    project
}

#[test]
fn a_renamed_routine_is_one_change() {
    let old = project_with(vec![Routine::ladder(
        "Conveyor",
        rungs(unit_rungs("CV12", 12)),
    )]);
    let new = project_with(vec![Routine::ladder(
        "Infeed",
        rungs(unit_rungs("CV12", 12)),
    )]);
    let result = diff(&old, &new);
    let change = only(&result);
    assert_eq!(
        (change.kind, change.subject),
        (ChangeKind::Renamed, Subject::Routine)
    );
    assert_eq!(change.sentence, "Routine Conveyor was renamed to Infeed.");
}

#[test]
fn a_routine_moved_to_another_program_is_one_change() {
    let stay = || Routine::ladder("Stay", rungs(unit_rungs("Stay", 4)));
    let moved = || Routine::ladder("Conveyor", rungs(unit_rungs("CV12", 12)));
    let old = two_programs(vec![stay(), moved()], vec![]);
    let new = two_programs(vec![stay()], vec![moved()]);
    let result = diff(&old, &new);
    let change = only(&result);
    assert_eq!(
        (change.kind, change.subject),
        (ChangeKind::Moved, Subject::Routine)
    );
    assert_eq!(
        change.sentence,
        "Routine Conveyor moved from Main to Packing."
    );
    assert_eq!(
        only(&diff(&new, &old)).sentence,
        "Routine Conveyor moved from Packing to Main."
    );
}

#[test]
fn a_routine_removed_and_another_added_are_two_changes() {
    let old = project_with(vec![Routine::ladder(
        "Conveyor",
        rungs(unit_rungs("CV12", 12)),
    )]);
    let new = project_with(vec![Routine::ladder(
        "Alarms",
        rungs(
            (0..12)
                .map(|n| series(vec![xio(&format!("Fault{n}")), otl(&format!("Alarm{n}"))]))
                .collect(),
        ),
    )]);
    let result = diff(&old, &new);
    let kinds: Vec<ChangeKind> = result.changes.iter().map(|change| change.kind).collect();
    assert_eq!(
        kinds,
        [ChangeKind::Added, ChangeKind::Removed],
        "{:#?}",
        sentences(&result)
    );
}

#[test]
fn comments_and_spacing_of_text_are_documentation() {
    let old = text_project("IF Start THEN\n    Run := TRUE;\nEND_IF;\n");
    let new =
        text_project("// start the drive\nIF Start THEN\n\tRun := TRUE; (* latch *)\nEND_IF;\n");
    let result = diff(&old, &new);
    let change = only(&result);
    assert_eq!(change.category, Category::Documentation);
    assert_eq!(
        change.sentence,
        "Comments or spacing changed in routine ST; the code is the same."
    );
    assert!(result.identical && !result.differs());

    // A comment beside a real change does not hide the change.
    let edited = text_project("// start the drive\nIF Start THEN\n    Run := FALSE;\nEND_IF;\n");
    let result = diff(&old, &edited);
    assert_eq!(
        sentences(&result),
        [
            "Comments or spacing changed in routine ST.",
            "Line 3 changed."
        ]
    );
    assert!(result.differs());
}

#[test]
fn content_that_was_closed_is_said_to_be_protected_never_removed() {
    let open = project_with(vec![Routine::ladder(
        "Recipe",
        rungs(unit_rungs("CV12", 6)),
    )]);
    let block = OpaqueBlock::new("ladder", OpaqueReason::Protected, "");
    let closed = project_with(vec![Routine::opaque("Recipe", Language::Ladder, block)]);
    let result = diff(&open, &closed);
    assert_eq!(
        only(&result).sentence,
        "Routine Recipe is now protected; its content cannot be compared."
    );
    assert_eq!(
        only(&diff(&closed, &open)).sentence,
        "Routine Recipe is no longer protected; what it held before cannot be compared."
    );
    assert!(result
        .changes
        .iter()
        .all(|change| change.kind == ChangeKind::Changed));
}

#[test]
fn an_edit_to_a_definition_says_how_widely_it_is_used() {
    let project = |preset: &str| {
        let calls = (0..4)
            .map(|n| {
                series(vec![
                    xic(&format!("Go{n}")),
                    boxed("Valve", Role::Action, &[&format!("Valve{n}")]),
                ])
            })
            .collect();
        let mut project = ladder_project(calls);
        let mut add_on = AddOn {
            name: "Valve".to_string(),
            ..AddOn::default()
        };
        add_on.routines.push(Routine::ladder(
            "Logic",
            rungs(vec![series(vec![xic("Open"), ton("Travel", preset)])]),
        ));
        project.controller.add_ons.push(add_on);
        project
    };
    let result = diff(&project("2000"), &project("5000"));
    let change = only(&result);
    assert!(
        change.sentence.ends_with(" Valve is used in 4 places."),
        "{}",
        change.sentence
    );
}

#[test]
fn both_directions_pair_the_same_rungs() {
    // Alike rungs with several equally good pairings.
    let rung = |a: &str, b: &str| series(vec![xic(a), xic(b), ote("Out")]);
    let old = ladder_project(vec![
        rung("A", "B"),
        rung("A", "C"),
        rung("D", "B"),
        rung("E", "F"),
    ]);
    let new = ladder_project(vec![
        rung("A", "X"),
        rung("D", "C"),
        rung("A", "B"),
        rung("Y", "B"),
        rung("E", "Z"),
    ]);
    let (forward, backward) = (diff(&old, &new), diff(&new, &old));
    let mirrored = |kind: ChangeKind| match kind {
        ChangeKind::Added => ChangeKind::Removed,
        ChangeKind::Removed => ChangeKind::Added,
        other => other,
    };
    let mut there: Vec<(ChangeKind, Subject)> = forward
        .changes
        .iter()
        .map(|change| (change.kind, change.subject))
        .collect();
    let mut back: Vec<(ChangeKind, Subject)> = backward
        .changes
        .iter()
        .map(|change| (mirrored(change.kind), change.subject))
        .collect();
    there.sort_by_key(|entry| format!("{entry:?}"));
    back.sort_by_key(|entry| format!("{entry:?}"));
    assert_eq!(there, back);
    assert_eq!(forward.unchanged_rungs, backward.unchanged_rungs);
}
