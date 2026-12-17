//! Rung alignment: inserted and deleted rungs, pairing, moves.

mod support;

use rung_diff::{Category, ChangeKind, DiffOptions, MarkState, Subject};
use rung_model::{Convention, Instruction, Node, Role};
use support::*;

fn rung(n: usize) -> Node {
    series(vec![xic(&format!("In{n}")), ote(&format!("Out{n}"))])
}

#[test]
fn the_same_project_is_identical() {
    let project = ladder_project((0..5).map(rung).collect());
    let result = compare(&project, &project.clone());
    assert!(result.identical);
    assert!(result.changes.is_empty());
    assert_eq!(result.unchanged_rungs, 5);
}

#[test]
fn an_inserted_rung_does_not_mark_later_rungs() {
    let old = ladder_project((0..20).map(rung).collect());
    let mut trees: Vec<Node> = (0..20).map(rung).collect();
    trees.insert(3, series(vec![xic("New_In"), ote("New_Out")]));
    let new = ladder_project(trees);
    let result = compare(&old, &new);

    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Added);
    assert_eq!(change.subject, Subject::Rung);
    assert_eq!(change.category, Category::Logic);
    assert_eq!(change.sentence, "Rung 3 was added with output OTE New_Out.");
    assert_eq!(change.terms, vec!["+ XIC(New_In) OTE(New_Out)"]);
    assert_eq!(change.location.to_string(), "Main / R / rung 3");
    assert_eq!(change.rungs.len(), 1);
    assert!(change.rungs[0].old.is_none());
    // Every rung after the new one has a new number and is still unchanged.
    assert_eq!(result.unchanged_rungs, 20);
}

#[test]
fn a_deleted_rung_does_not_mark_later_rungs() {
    let old = ladder_project((0..20).map(rung).collect());
    let mut trees: Vec<Node> = (0..20).map(rung).collect();
    trees.remove(7);
    let result = compare(&old, &ladder_project(trees));
    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Removed);
    assert_eq!(
        change.sentence,
        "Rung 7 was removed; it had output OTE Out7."
    );
    assert_eq!(change.terms, vec!["- XIC(In7) OTE(Out7)"]);
    let side = change.rungs[0].old.as_ref().expect("old side");
    assert!(side
        .marks
        .iter()
        .all(|mark| mark.state == MarkState::Removed));
    assert!(side.marks.iter().any(|mark| mark.path.is_empty()));
    assert_eq!(result.unchanged_rungs, 19);
}

#[test]
fn rungs_added_together_are_one_change() {
    let old = ladder_project((0..4).map(rung).collect());
    let mut trees: Vec<Node> = (0..4).map(rung).collect();
    trees.splice(2..2, (100..105).map(rung));
    let result = compare(&old, &ladder_project(trees));
    let change = only(&result);
    assert_eq!(change.sentence, "Rungs 2 to 6 were added.");
    assert_eq!(change.rungs.len(), 5);
    assert_eq!(change.occurrences, 5);
    assert_eq!(result.unchanged_rungs, 4);
}

#[test]
fn an_edited_rung_among_inserted_ones_is_paired_with_itself() {
    let old = ladder_project(vec![
        rung(0),
        series(vec![xic("A"), xic("B"), xic("C"), ote("M")]),
        rung(2),
    ]);
    let new = ladder_project(vec![
        rung(0),
        series(vec![xic("Fresh"), ote("Lamp")]),
        series(vec![xic("A"), xic("B"), xic("C"), xic("D"), ote("M")]),
        rung(2),
    ]);
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "Rung 1 was added with output OTE Lamp.",
            "XIC D was added in series, which adds a condition to the rung.",
        ]
    );
    let edited = &result.changes[1];
    assert_eq!(edited.kind, ChangeKind::Changed);
    assert_eq!(edited.location.rung, Some(2));
    assert_eq!(
        edited.rungs[0].old.as_ref().map(|side| side.rung.number),
        Some(1)
    );
    assert_eq!(result.unchanged_rungs, 2);
}

#[test]
fn an_unrelated_rung_in_the_same_place_is_removed_and_added() {
    let old = ladder_project(vec![rung(0), series(vec![xic("A"), xic("B"), ote("M")])]);
    let new = ladder_project(vec![
        rung(0),
        series(vec![boxed("JSR", Role::Action, &["Other", "0"])]),
    ]);
    let result = compare(&old, &new);
    let kinds: Vec<ChangeKind> = result.changes.iter().map(|change| change.kind).collect();
    assert_eq!(kinds, vec![ChangeKind::Removed, ChangeKind::Added]);
}

#[test]
fn a_moved_block_is_one_change_and_the_rest_is_unchanged() {
    let old = ladder_project((0..10).map(rung).collect());
    let mut order: Vec<usize> = (0..10).collect();
    let block: Vec<usize> = order.drain(1..4).collect();
    order.extend(block);
    let new = ladder_project(order.into_iter().map(rung).collect());
    let result = compare(&old, &new);
    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Moved);
    assert_eq!(change.kind.sign(), '>');
    assert_eq!(change.sentence, "Rungs 1 to 3 moved to rungs 7 to 9.");
    assert_eq!(change.terms, vec!["> 1-3 -> 7-9"]);
    assert_eq!(change.rungs.len(), 3);
    assert!(change
        .rungs
        .iter()
        .all(|pair| pair.kind == ChangeKind::Moved));
    assert_eq!(result.unchanged_rungs, 7);
}

#[test]
fn one_moved_rung() {
    let old = ladder_project((0..5).map(rung).collect());
    let new = ladder_project([1, 2, 3, 0, 4].into_iter().map(rung).collect());
    let result = compare(&old, &new);
    assert_eq!(only(&result).sentence, "Rung 0 moved to rung 3.");
}

#[test]
fn moves_can_be_switched_off() {
    let old = ladder_project((0..5).map(rung).collect());
    let new = ladder_project([1, 2, 3, 0, 4].into_iter().map(rung).collect());
    let options = DiffOptions {
        detect_moves: false,
        ..DiffOptions::default()
    };
    let result = rung_diff::diff(&old, &new, &options);
    let kinds: Vec<ChangeKind> = result.changes.iter().map(|change| change.kind).collect();
    assert_eq!(kinds, vec![ChangeKind::Removed, ChangeKind::Added]);
}

#[test]
fn repeated_identical_rungs_align() {
    // The same rung many times over is normal in PLC code.
    let same = || series(vec![xic("Always"), boxed("NOP", Role::Action, &[])]);
    let old = ladder_project((0..300).map(|_| same()).collect());
    let mut trees: Vec<Node> = (0..300).map(|_| same()).collect();
    trees.insert(150, rung(1));
    let result = compare(&old, &ladder_project(trees));
    assert_eq!(only(&result).kind, ChangeKind::Added);
    assert_eq!(result.unchanged_rungs, 300);
}

#[test]
fn a_v36_mnemonic_rename_is_not_a_change() {
    let mut v36 = Instruction::new("MOVE")
        .operand("Speed_SP")
        .operand("Speed_Ref");
    v36.canonical = Some("MOV".to_string());
    let old = ladder_project(vec![series(vec![
        xic("Go"),
        boxed("MOV", Role::Action, &["Speed_SP", "Speed_Ref"]),
    ])]);
    let new = ladder_project(vec![series(vec![xic("Go"), v36.into()])]);
    let result = compare(&old, &new);
    assert!(result.identical);
    assert!(result.changes.is_empty());
    assert_eq!(result.unchanged_rungs, 1);
}

#[test]
fn renumbering_alone_is_not_a_change() {
    let old = ladder_project((0..5).map(rung).collect());
    let mut new = old.clone();
    for (index, rung) in rungs_mut(&mut new).iter_mut().enumerate() {
        rung.number = index as u32 + 1;
    }
    let result = compare(&old, &new);
    assert!(result.identical && result.changes.is_empty());
}

fn rungs_mut(project: &mut rung_model::Project) -> &mut Vec<rung_model::Rung> {
    match &mut project.controller.programs[0].routines[0].body {
        rung_model::RoutineBody::Rungs(rungs) => rungs,
        _ => panic!("not a ladder routine"),
    }
}

#[test]
fn a_comment_change_is_documentation_and_does_not_make_the_files_differ() {
    let old = ladder_project((0..3).map(rung).collect());
    let mut new = old.clone();
    rungs_mut(&mut new)[1].comment = Some("Conveyor permissive".to_string());
    let result = compare(&old, &new);
    assert!(result.identical);
    assert!(!result.differs());
    let change = only(&result);
    assert_eq!(change.category, Category::Documentation);
    assert_eq!(change.sentence, "The comment on rung 1 was added.");
    assert_eq!(change.terms, vec!["+ Conveyor permissive"]);
    assert_eq!(result.unchanged_rungs, 3);

    let quiet = DiffOptions {
        documentation: false,
        ..DiffOptions::default()
    };
    assert!(rung_diff::diff(&old, &new, &quiet).changes.is_empty());
}

#[test]
fn iec_and_siemens_projects_say_network() {
    let mut old = ladder_project((1..4).map(rung).collect());
    old.source.convention = Convention::Siemens;
    let mut new = old.clone();
    rungs_mut(&mut new).push(rung_model::Rung::ladder(4, rung(9)));
    let result = compare(&old, &new);
    assert_eq!(
        only(&result).sentence,
        "Network 4 was added with output OTE Out9."
    );
}

#[test]
fn a_label_change_is_reported() {
    let old = ladder_project(vec![rung(0)]);
    let mut new = old.clone();
    rungs_mut(&mut new)[0].label = Some("Skip".to_string());
    let result = compare(&old, &new);
    let change = only(&result);
    assert_eq!(change.sentence, "The label changed from nothing to Skip.");
    assert_eq!(change.terms, vec!["~ label nothing -> Skip"]);
}

#[test]
fn text_and_opaque_networks_are_compared_as_lines() {
    use rung_model::{Language, OpaqueBlock, OpaqueReason, Routine, Rung, RungContent};
    let network = |text: &str| Rung {
        number: 1,
        content: RungContent::Text {
            language: Language::StructuredText,
            lines: text.lines().map(String::from).collect(),
        },
        ..Rung::default()
    };
    let graph = |text: &str| {
        Rung::opaque(
            2,
            OpaqueBlock::new("Graph", OpaqueReason::NotSeriesParallel, text),
        )
    };
    let old = project_with(vec![Routine::ladder(
        "FC1",
        vec![
            network("#a := 1;\n#b := 2;"),
            graph("n1 contact a\nn2 coil b <- n1"),
        ],
    )]);
    let new = project_with(vec![Routine::ladder(
        "FC1",
        vec![
            network("#a := 1;\n#b := 3;"),
            graph("n1 contact a\nn2 coil c <- n1"),
        ],
    )]);
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "1 line of text changed.",
            "The content changed; it is not drawn and is compared as text.",
        ]
    );
    assert_eq!(result.changes[0].terms, vec!["- #b := 2;", "+ #b := 3;"]);
    assert_eq!(result.changes[0].lines.len(), 2);
    assert!(result.changes[0].rungs[0]
        .old
        .as_ref()
        .is_some_and(|side| side.marks.is_empty()));
    assert_eq!(
        result.changes[1].terms,
        vec!["- n2 coil b <- n1", "+ n2 coil c <- n1"]
    );
    assert!(rung_diff::merge(&result.changes[1].rungs[0]).is_none());
}

/// Two rungs change places around one that stays. The rung between them did
/// not move and keeps its number, so it must not be the one reported, and
/// both rungs that did move are named.
#[test]
fn two_rungs_that_swap_are_both_reported_and_the_one_between_is_not() {
    let old = ladder_project((0..5).map(rung).collect());
    let mut trees: Vec<Node> = (0..5).map(rung).collect();
    trees.swap(2, 4);
    let result = compare(&old, &ladder_project(trees));
    let mut found = sentences(&result);
    found.sort_unstable();
    assert_eq!(
        found,
        ["Rung 2 moved to rung 4.", "Rung 4 moved to rung 2."]
    );
    assert_eq!(result.unchanged_rungs, 3);
}

/// However rungs are shuffled, a move never names the same number twice.
#[test]
fn a_move_never_reads_as_moved_to_its_own_number() {
    let orders: [[usize; 5]; 5] = [
        [4, 1, 2, 3, 0],
        [1, 0, 3, 2, 4],
        [4, 3, 2, 1, 0],
        [2, 1, 0, 4, 3],
        [0, 3, 2, 1, 4],
    ];
    let old = ladder_project((0..5).map(rung).collect());
    for order in orders {
        let result = compare(
            &old,
            &ladder_project(order.iter().map(|&n| rung(n)).collect()),
        );
        for change in &result.changes {
            assert_eq!(change.kind, ChangeKind::Moved, "{order:?}");
            let words: Vec<&str> = change.sentence.trim_end_matches('.').split(' ').collect();
            if let ["Rung", from, "moved", "to", "rung", to] = words.as_slice() {
                assert_ne!(from, to, "{order:?}: {}", change.sentence);
            }
        }
    }
}
