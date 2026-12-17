//! A tag renamed everywhere is one change.

mod support;

use rung_diff::{Category, ChangeKind, DiffOptions, MarkState, Subject};
use rung_model::{Node, Project, Role, Routine, Tag};
use support::*;

/// Forty rungs, of which `uses` mention the motor tag.
fn plant(motor: &str, uses: usize) -> Vec<Node> {
    (0..40)
        .map(|n| {
            if n < uses {
                series(vec![
                    xic(&format!("Permit{n}")),
                    xic(&format!("{motor}.Ready")),
                    ote(&format!("Step{n}")),
                ])
            } else {
                series(vec![xic(&format!("In{n}")), ote(&format!("Out{n}"))])
            }
        })
        .collect()
}

fn with_tag(mut project: Project, name: &str, data_type: &str) -> Project {
    project.controller.tags.push(Tag::new(name, data_type));
    project
}

#[test]
fn a_consistent_rename_is_reported_once() {
    let old = with_tag(ladder_project(plant("Motor1", 37)), "Motor1", "UDT_Motor");
    let new = with_tag(ladder_project(plant("Pump1", 37)), "Pump1", "UDT_Motor");
    let result = compare(&old, &new);

    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Renamed);
    assert_eq!(change.kind.sign(), '~');
    assert_eq!(change.subject, Subject::Tag);
    assert_eq!(change.category, Category::Logic);
    assert_eq!(
        change.sentence,
        "Tag Motor1 was renamed to Pump1 in 37 rungs."
    );
    assert_eq!(change.terms, vec!["Motor1 -> Pump1"]);
    assert_eq!(change.occurrences, 37);
    assert_eq!(change.rungs.len(), 37);
    // Each rung it touches is listed with the instruction that names the tag.
    let pair = &change.rungs[0];
    assert_eq!(pair.kind, ChangeKind::Renamed);
    let old_side = pair.old.as_ref().expect("old side");
    let new_side = pair.new.as_ref().expect("new side");
    assert_eq!(old_side.marks.len(), 1);
    assert_eq!(
        (old_side.marks[0].path.clone(), old_side.marks[0].state),
        (vec![1], MarkState::Changed)
    );
    assert_eq!(new_side.marks[0].path, vec![1]);
    // The three rungs that do not use the tag are plain unchanged; the tag
    // declarations are part of the rename, not two more changes.
    assert_eq!(result.unchanged_rungs, 3);
    assert!(result.differs());
}

#[test]
fn a_rename_and_a_real_edit_in_the_same_rung_are_told_apart() {
    let old = with_tag(ladder_project(plant("Motor1", 5)), "Motor1", "UDT_Motor");
    let mut trees = plant("Pump1", 5);
    trees[2] = series(vec![
        xic("Permit2"),
        xic("Pump1.Ready"),
        xio("Fault"),
        ote("Step2"),
    ]);
    let new = with_tag(ladder_project(trees), "Pump1", "UDT_Motor");
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "Tag Motor1 was renamed to Pump1 in 5 rungs.",
            "XIO Fault was added in series, which adds a condition to the rung.",
        ]
    );
    // The edited rung shows only the real edit; its old side is still what the old file says.
    let edited = &result.changes[1];
    let old_side = edited.rungs[0].old.as_ref().expect("old side");
    assert_eq!(
        old_side.rung.canonical_line(),
        "XIC(Permit2) XIC(Motor1.Ready) OTE(Step2)"
    );
    assert!(old_side.marks.is_empty());
    assert_eq!(edited.terms, vec!["+ XIO Fault"]);
}

#[test]
fn a_rename_is_found_when_every_use_sits_in_a_rung_that_was_also_edited() {
    // The tag is used in one rung only, and that rung also gained a bypass
    // branch, so no old rung has the same shape as its new one.
    let rung = |speed: &str, first: Node| {
        series(vec![
            first,
            parallel(vec![
                boxed("MOV", Role::Action, &[speed, "Speed_Ref"]),
                series(vec![
                    boxed("GRT", Role::Condition, &[speed, "Speed_Max"]),
                    ote("Speed_High"),
                ]),
            ]),
        ])
    };
    let mut old_trees = plant("Motor1", 3);
    old_trees.push(rung("Speed_SP", xic("Running")));
    let mut new_trees = plant("Motor1", 3);
    new_trees.push(rung(
        "Speed_Setpoint",
        parallel(vec![xic("Running"), xic("Maint_Bypass")]),
    ));
    let old = with_tag(ladder_project(old_trees), "Speed_SP", "REAL");
    let new = with_tag(ladder_project(new_trees), "Speed_Setpoint", "REAL");
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "Tag Speed_SP was renamed to Speed_Setpoint in 1 rung.",
            "XIC Maint_Bypass was added in parallel with XIC Running, which is a bypass: power can now pass without XIC Running.",
        ]
    );
    // The edit is reported without the renamed operands as changes of their own.
    assert_eq!(result.changes[1].terms, vec!["+ XIC Maint_Bypass"]);
}

#[test]
fn a_tag_still_used_under_its_old_name_was_not_renamed() {
    let old = with_tag(ladder_project(plant("Motor1", 5)), "Motor1", "UDT_Motor");
    let mut trees = plant("Pump1", 5);
    trees[4] = series(vec![xic("Permit4"), xic("Motor1.Ready"), ote("Step4")]);
    let mut new = with_tag(ladder_project(trees), "Pump1", "UDT_Motor");
    new.controller.tags.push(Tag::new("Motor1", "UDT_Motor"));
    let result = compare(&old, &new);
    assert!(result
        .changes
        .iter()
        .all(|change| change.kind != ChangeKind::Renamed));
    // Four rungs changed their operand, and the new tag is an added declaration.
    let rung_changes = result
        .changes
        .iter()
        .filter(|change| change.subject == Subject::Rung)
        .count();
    assert_eq!(rung_changes, 4);
    assert!(sentences(&result).contains(&"Tag Pump1 (UDT_Motor) was added."));
}

#[test]
fn the_tag_tables_must_agree() {
    // The new name is declared with another type: not the same tag under a new name.
    let old = with_tag(ladder_project(plant("Motor1", 3)), "Motor1", "UDT_Motor");
    let new = with_tag(ladder_project(plant("Pump1", 3)), "Pump1", "UDT_Pump");
    let result = compare(&old, &new);
    assert!(result
        .changes
        .iter()
        .all(|change| change.kind != ChangeKind::Renamed));

    // The "new" name already existed in the old file: a swap to another tag.
    let mut old = with_tag(ladder_project(plant("Motor1", 3)), "Motor1", "UDT_Motor");
    old.controller.tags.push(Tag::new("Pump1", "UDT_Motor"));
    let mut new = old.clone();
    new.controller.programs = ladder_project(plant("Pump1", 3)).controller.programs;
    let result = compare(&old, &new);
    assert!(result
        .changes
        .iter()
        .all(|change| change.kind != ChangeKind::Renamed));
    assert_eq!(result.changes.len(), 3);
}

#[test]
fn without_tag_tables_two_places_are_needed() {
    // A partial export has no declarations.
    let result = compare(
        &ladder_project(plant("Motor1", 2)),
        &ladder_project(plant("Pump1", 2)),
    );
    assert_eq!(
        only(&result).sentence,
        "Motor1 was renamed to Pump1 in 2 rungs."
    );

    let result = compare(
        &ladder_project(plant("Motor1", 1)),
        &ladder_project(plant("Pump1", 1)),
    );
    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Changed);
    assert_eq!(
        change.sentence,
        "The condition changed: XIC now reads Pump1.Ready instead of Motor1.Ready."
    );
}

#[test]
fn rename_detection_can_be_switched_off() {
    let old = with_tag(ladder_project(plant("Motor1", 4)), "Motor1", "UDT_Motor");
    let new = with_tag(ladder_project(plant("Pump1", 4)), "Pump1", "UDT_Motor");
    let options = DiffOptions {
        detect_renames: false,
        ..DiffOptions::default()
    };
    let result = rung_diff::diff(&old, &new, &options);
    check(&old, &new, &result);
    assert!(result
        .changes
        .iter()
        .all(|change| change.kind != ChangeKind::Renamed));
    assert_eq!(
        result
            .changes
            .iter()
            .filter(|change| change.subject == Subject::Rung)
            .count(),
        4
    );
    assert_eq!(
        result
            .changes
            .iter()
            .filter(|change| change.subject == Subject::Tag)
            .count(),
        2
    );
}

#[test]
fn two_renames_at_once() {
    let trees = |a: &str, b: &str| -> Vec<Node> {
        (0..6)
            .map(|n| {
                series(vec![
                    xic(&format!("{a}.Ready")),
                    xic(&format!("Gate{n}")),
                    ote(&format!("{b}[{n}]")),
                ])
            })
            .collect()
    };
    let mut old = with_tag(
        ladder_project(trees("Motor1", "Steps")),
        "Motor1",
        "UDT_Motor",
    );
    old.controller.tags.push(Tag::new("Steps", "BOOL"));
    let mut new = with_tag(
        ladder_project(trees("Pump1", "Phases")),
        "Pump1",
        "UDT_Motor",
    );
    new.controller.tags.push(Tag::new("Phases", "BOOL"));
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "Tag Motor1 was renamed to Pump1 in 6 rungs.",
            "Tag Steps was renamed to Phases in 6 rungs."
        ]
    );
    assert_eq!(result.unchanged_rungs, 0);
}

#[test]
fn a_rename_reaches_structured_text() {
    let ladder = |motor: &str| Routine::ladder("R", rungs(plant(motor, 3)));
    let text = |motor: &str| {
        Routine::structured_text(
            "ST",
            &format!("IF {motor}.Ready THEN\n  Count := Count + 1;\nEND_IF;\n{motor}.Run := Go;\n"),
        )
    };
    let old = with_tag(
        project_with(vec![ladder("Motor1"), text("Motor1")]),
        "Motor1",
        "UDT_Motor",
    );
    let new = with_tag(
        project_with(vec![ladder("Pump1"), text("Pump1")]),
        "Pump1",
        "UDT_Motor",
    );
    let result = compare(&old, &new);
    let change = only(&result);
    assert_eq!(
        change.sentence,
        "Tag Motor1 was renamed to Pump1 in 3 rungs and 2 lines of text."
    );
    assert_eq!(change.occurrences, 5);
}

#[test]
fn a_rename_seen_only_in_structured_text() {
    let text = |motor: &str| {
        format!("IF {motor}.Ready THEN\n  Count := Count + 1;\nEND_IF;\n{motor}.Run := Go;\n")
    };
    let old = with_tag(text_project(&text("Motor1")), "Motor1", "UDT_Motor");
    let new = with_tag(text_project(&text("Pump1")), "Pump1", "UDT_Motor");
    let result = compare(&old, &new);
    assert_eq!(
        only(&result).sentence,
        "Tag Motor1 was renamed to Pump1 in 2 lines of text."
    );
}

#[test]
fn a_changed_value_is_never_a_rename() {
    let trees = |preset: &str| -> Vec<Node> {
        (0..4)
            .map(|n| series(vec![xic(&format!("In{n}")), ton(&format!("T{n}"), preset)]))
            .collect()
    };
    let result = compare(
        &ladder_project(trees("2000")),
        &ladder_project(trees("5000")),
    );
    assert_eq!(result.changes.len(), 4);
    assert!(result
        .changes
        .iter()
        .all(|change| change.kind == ChangeKind::Changed));
    assert_eq!(
        result.changes[0].sentence,
        "The preset of TON T0 changed from 2000 ms to 5000 ms."
    );
}

#[test]
fn a_renamed_member_is_not_a_tag_rename() {
    let trees = |member: &str| -> Vec<Node> {
        (0..3)
            .map(|n| {
                series(vec![
                    xic(&format!("Motor.{member}")),
                    ote(&format!("Out{n}")),
                ])
            })
            .collect()
    };
    let result = compare(
        &ladder_project(trees("Ready")),
        &ladder_project(trees("Rdy")),
    );
    assert!(result
        .changes
        .iter()
        .all(|change| change.kind == ChangeKind::Changed));
    assert_eq!(result.changes.len(), 3);
}

#[test]
fn a_renamed_routine_and_a_renamed_program() {
    let body = || {
        rungs(vec![
            series(vec![xic("A"), ote("B")]),
            series(vec![xic("C"), ote("D")]),
        ])
    };
    let old = project_with(vec![
        Routine::ladder("Conveyor", body()),
        Routine::ladder("Other", rungs(vec![series(vec![xic("E"), ote("F")])])),
    ]);
    let new = project_with(vec![
        Routine::ladder("Conveyor_1", body()),
        Routine::ladder("Other", rungs(vec![series(vec![xic("E"), ote("F")])])),
    ]);
    let result = compare(&old, &new);
    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Renamed);
    assert_eq!(change.subject, Subject::Routine);
    assert_eq!(
        change.sentence,
        "Routine Conveyor was renamed to Conveyor_1."
    );
    assert_eq!(change.terms, vec!["Conveyor -> Conveyor_1"]);
    assert_eq!(result.unchanged_rungs, 3);

    let mut renamed = old.clone();
    renamed.controller.programs[0].name = "Line_A".to_string();
    let result = compare(&old, &renamed);
    let change = only(&result);
    assert_eq!(change.subject, Subject::Program);
    assert_eq!(change.sentence, "Program Main was renamed to Line_A.");
    assert_eq!(result.unchanged_rungs, 3);
}
