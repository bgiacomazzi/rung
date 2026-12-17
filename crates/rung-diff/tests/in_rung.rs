//! Inside a changed rung: marks, the merged tree, sentences and exact terms.

mod support;

use rung_diff::{Change, ChangeKind, MarkState, NodeMark};
use rung_model::{Edge, Instruction, Latch, Node, Operand, Role, Rung};
use support::*;

/// Compares two one-rung projects and returns the one change.
fn change(old: Node, new: Node) -> Change {
    let result = compare(&ladder_project(vec![old]), &ladder_project(vec![new]));
    let change = only(&result).clone();
    assert_eq!(change.kind, ChangeKind::Changed);
    assert_eq!(change.rungs.len(), 1);
    change
}

fn marks(side: &Option<rung_diff::RungSide>) -> Vec<(Vec<u32>, MarkState)> {
    side.as_ref()
        .map(|s| s.marks.iter().map(|m| (m.path.clone(), m.state)).collect())
        .unwrap_or_default()
}

fn merged(change: &Change) -> (String, Vec<(Vec<u32>, MarkState)>) {
    let merged = rung_diff::merge(&change.rungs[0]).expect("ladder merges");
    (
        merged.rung.canonical_line(),
        merged
            .marks
            .iter()
            .map(|m| (m.path.clone(), m.state))
            .collect(),
    )
}

fn base() -> Node {
    series(vec![xic("Start"), xic("Guard_Closed"), ote("Motor")])
}

#[test]
fn a_contact_added_in_parallel_is_a_bypass_and_says_so() {
    let new = series(vec![
        xic("Start"),
        parallel(vec![xic("Guard_Closed"), xic("Bypass_Key")]),
        ote("Motor"),
    ]);
    let change = change(base(), new);
    assert_eq!(
        change.sentence,
        "XIC Bypass_Key was added in parallel with XIC Guard_Closed, which is a bypass: power can \
         now pass without XIC Guard_Closed."
    );
    assert_eq!(change.terms, vec!["+ XIC Bypass_Key"]);
    // Only the new leg is marked: the contact that was there is kept.
    assert!(marks(&change.rungs[0].old).is_empty());
    assert_eq!(
        marks(&change.rungs[0].new),
        vec![(vec![1, 1], MarkState::Added)]
    );
    assert_eq!(
        merged(&change),
        (
            "XIC(Start) [XIC(Guard_Closed),XIC(Bypass_Key)] OTE(Motor)".to_string(),
            vec![(vec![1, 1], MarkState::Added)]
        )
    );
}

#[test]
fn a_branch_around_two_contacts_keeps_both() {
    let new = series(vec![
        parallel(vec![
            series(vec![xic("Start"), xic("Guard_Closed")]),
            xic("Jog"),
        ]),
        ote("Motor"),
    ]);
    let change = change(base(), new);
    assert_eq!(
        change.sentence,
        "XIC Jog was added in parallel with XIC Start and XIC Guard_Closed, which is a bypass: \
         power can now pass without XIC Start and XIC Guard_Closed."
    );
    assert_eq!(
        marks(&change.rungs[0].new),
        vec![(vec![0, 1], MarkState::Added)]
    );
}

#[test]
fn a_third_leg_on_an_existing_branch_is_a_bypass_too() {
    let old = series(vec![parallel(vec![xic("A"), xic("B")]), ote("M")]);
    let new = series(vec![parallel(vec![xic("A"), xic("B"), xic("C")]), ote("M")]);
    let change = change(old, new);
    assert_eq!(
        change.sentence,
        "XIC C was added in parallel with XIC A and XIC B, which is a bypass: power can now pass \
         without XIC A and XIC B."
    );
    assert_eq!(
        marks(&change.rungs[0].new),
        vec![(vec![0, 2], MarkState::Added)]
    );
}

#[test]
fn an_empty_branch_is_a_jumper() {
    let new = series(vec![
        xic("Start"),
        parallel(vec![xic("Guard_Closed"), Node::wire()]),
        ote("Motor"),
    ]);
    let change = change(base(), new);
    assert_eq!(
        change.sentence,
        "An empty branch was added around XIC Guard_Closed, which is a bypass: XIC Guard_Closed \
         no longer has any effect."
    );
    assert_eq!(change.terms, vec!["+ empty branch around XIC Guard_Closed"]);
    assert_eq!(
        marks(&change.rungs[0].new),
        vec![(vec![1, 1], MarkState::Added)]
    );
}

#[test]
fn taking_a_bypass_out_says_so() {
    let old = series(vec![
        xic("Start"),
        parallel(vec![xic("Guard_Closed"), xic("Bypass_Key")]),
        ote("Motor"),
    ]);
    let change = change(old, base());
    assert_eq!(
        change.sentence,
        "XIC Bypass_Key was removed from the branch in parallel with XIC Guard_Closed, which \
         removes a bypass: power must now pass through XIC Guard_Closed."
    );
    assert_eq!(change.terms, vec!["- XIC Bypass_Key"]);
    assert_eq!(
        marks(&change.rungs[0].old),
        vec![(vec![1, 1], MarkState::Removed)]
    );
    assert!(marks(&change.rungs[0].new).is_empty());
    assert_eq!(merged(&change).1, vec![(vec![1, 1], MarkState::Removed)]);
}

#[test]
fn an_output_added_beside_another_is_not_called_a_bypass() {
    let new = series(vec![
        xic("Start"),
        xic("Guard_Closed"),
        parallel(vec![ote("Motor"), ote("Lamp")]),
    ]);
    let change = change(base(), new);
    assert_eq!(
        change.sentence,
        "OTE Lamp was added on a parallel branch beside OTE Motor."
    );
}

#[test]
fn a_contact_removed_from_a_series_removes_a_condition() {
    let change = change(base(), series(vec![xic("Start"), ote("Motor")]));
    assert_eq!(
        change.sentence,
        "XIC Guard_Closed was removed from the series, which removes a condition from the rung."
    );
    assert_eq!(change.terms, vec!["- XIC Guard_Closed"]);
    assert_eq!(
        marks(&change.rungs[0].old),
        vec![(vec![1], MarkState::Removed)]
    );
    assert_eq!(
        merged(&change),
        (
            "XIC(Start) XIC(Guard_Closed) OTE(Motor)".to_string(),
            vec![(vec![1], MarkState::Removed)]
        )
    );
}

#[test]
fn a_contact_added_in_series_adds_a_condition() {
    let new = series(vec![
        xic("Start"),
        xic("Guard_Closed"),
        xio("Fault"),
        ote("Motor"),
    ]);
    let change = change(base(), new);
    assert_eq!(
        change.sentence,
        "XIO Fault was added in series, which adds a condition to the rung."
    );
    assert_eq!(
        marks(&change.rungs[0].new),
        vec![(vec![2], MarkState::Added)]
    );
}

#[test]
fn a_contact_added_inside_a_leg_adds_a_condition_to_that_branch() {
    let old = series(vec![
        parallel(vec![xic("A"), series(vec![xic("B"), xic("C")])]),
        ote("M"),
    ]);
    let new = series(vec![
        parallel(vec![
            series(vec![xic("A"), xic("D")]),
            series(vec![xic("B"), xic("C")]),
        ]),
        ote("M"),
    ]);
    let change = change(old, new);
    assert_eq!(
        change.sentence,
        "XIC D was added in series, which adds a condition to that branch."
    );
    assert_eq!(
        marks(&change.rungs[0].new),
        vec![(vec![0, 0, 1], MarkState::Added)]
    );
}

#[test]
fn a_timer_is_added_with_its_preset() {
    let new = series(vec![
        xic("Start"),
        xic("Guard_Closed"),
        ton("Run_Tmr", "5000"),
        ote("Motor"),
    ]);
    let change = change(base(), new);
    assert_eq!(
        change.sentence,
        "Timer TON Run_Tmr with a preset of 5000 ms was added."
    );
    assert_eq!(change.terms, vec!["+ TON Run_Tmr, 5000, 0"]);

    let beside = series(vec![
        xic("Start"),
        xic("Guard_Closed"),
        parallel(vec![ote("Motor"), ton("Run_Tmr", "5000")]),
    ]);
    let change = self::change(base(), beside);
    assert_eq!(
        change.sentence,
        "Timer TON Run_Tmr with a preset of 5000 ms was added on a parallel branch beside OTE Motor."
    );
}

#[test]
fn a_preset_kept_in_the_tag_is_not_made_up() {
    let new = series(vec![
        xic("Start"),
        xic("Guard_Closed"),
        ton("Run_Tmr", "?"),
        ote("Motor"),
    ]);
    let change = change(base(), new);
    assert_eq!(change.sentence, "Timer TON Run_Tmr was added.");
}

#[test]
fn an_iec_timer_names_its_preset_pin() {
    let timer = |preset: &str| -> Node {
        Instruction::new("TON")
            .with_instance("RunTimer")
            .with_role(Role::Action)
            .with_operand(Operand::input("PT", preset))
            .with_operand(Operand::output("Q", "AtSpeed"))
            .into()
    };
    let contact: Node = Instruction::contact("Motor", false, Edge::None).into();
    let old = series(vec![contact.clone(), timer("T#5s")]);
    let new = series(vec![contact, timer("T#10s")]);
    let change = change(old, new);
    assert_eq!(
        change.sentence,
        "The preset of TON RunTimer changed from T#5s to T#10s."
    );
    assert_eq!(change.terms, vec!["~ TON RunTimer preset T#5s -> T#10s"]);
}

#[test]
fn one_instruction_in_the_place_of_another_is_replaced() {
    let old = series(vec![xic("TT2011_HiHi"), ote("R201_Steam_Trip")]);
    let new = series(vec![xic("TT2011_HiHi"), ton("R201_HiHi_Dly", "2000")]);
    let change = change(old, new);
    assert_eq!(
        change.sentence,
        "OTE R201_Steam_Trip was replaced by TON R201_HiHi_Dly with a preset of 2000 ms."
    );
    assert_eq!(
        change.terms,
        vec!["- OTE R201_Steam_Trip", "+ TON R201_HiHi_Dly, 2000, 0"]
    );
    assert_eq!(
        marks(&change.rungs[0].old),
        vec![(vec![1], MarkState::Removed)]
    );
    assert_eq!(
        marks(&change.rungs[0].new),
        vec![(vec![1], MarkState::Added)]
    );
    // In place, the two share one spot: old above new.
    assert_eq!(
        merged(&change),
        (
            "XIC(TT2011_HiHi) [OTE(R201_Steam_Trip),TON(R201_HiHi_Dly,2000,0)]".to_string(),
            vec![
                (vec![1, 0], MarkState::Removed),
                (vec![1, 1], MarkState::Added)
            ]
        )
    );
}

#[test]
fn swapping_the_contact_type_inverts_the_condition() {
    let new = series(vec![xio("Start"), xic("Guard_Closed"), ote("Motor")]);
    let change = change(base(), new);
    assert_eq!(
        change.sentence,
        "XIC Start was replaced by XIO Start, which inverts the condition."
    );
    assert_eq!(change.terms, vec!["- XIC Start", "+ XIO Start"]);
}

#[test]
fn the_output_changed() {
    let new = series(vec![xic("Start"), xic("Guard_Closed"), ote("Motor2")]);
    let change = change(base(), new);
    assert_eq!(
        change.sentence,
        "The output changed: OTE now writes Motor2 instead of Motor."
    );
    assert_eq!(change.terms, vec!["~ OTE Motor -> Motor2"]);
    assert_eq!(
        marks(&change.rungs[0].old),
        vec![(vec![2], MarkState::Changed)]
    );
    assert_eq!(
        marks(&change.rungs[0].new),
        vec![(vec![2], MarkState::Changed)]
    );
    let merged = rung_diff::merge(&change.rungs[0]).expect("merges");
    assert_eq!(
        merged.rung.canonical_line(),
        "XIC(Start) XIC(Guard_Closed) OTE(Motor2)"
    );
    assert_eq!(
        merged.marks,
        vec![NodeMark {
            path: vec![2],
            state: MarkState::Changed
        }]
    );
    assert_eq!(merged.changed_from.len(), 1);
    assert_eq!(merged.changed_from[0].path, vec![2]);
    assert_eq!(merged.changed_from[0].old.operands[0].text(), Some("Motor"));
}

#[test]
fn the_kind_of_output_changed() {
    let new = series(vec![xic("Start"), xic("Guard_Closed"), otl("Motor")]);
    let change = change(base(), new);
    assert_eq!(change.sentence, "The output Motor changed from OTE to OTL.");
}

#[test]
fn a_condition_reading_another_tag() {
    // Start is still used elsewhere, so this is not a rename.
    let old = ladder_project(vec![base(), series(vec![xic("Start"), ote("Lamp")])]);
    let new = ladder_project(vec![
        series(vec![xic("Start_Remote"), xic("Guard_Closed"), ote("Motor")]),
        series(vec![xic("Start"), ote("Lamp")]),
    ]);
    let result = compare(&old, &new);
    let change = only(&result);
    assert_eq!(
        change.sentence,
        "The condition changed: XIC now reads Start_Remote instead of Start."
    );
    assert_eq!(result.unchanged_rungs, 1);
}

#[test]
fn a_preset_value_changed() {
    let old = series(vec![xic("A"), ton("T1", "2000")]);
    let new = series(vec![xic("A"), ton("T1", "5000")]);
    let change = change(old, new);
    assert_eq!(
        change.sentence,
        "The preset of TON T1 changed from 2000 ms to 5000 ms."
    );
    assert_eq!(change.terms, vec!["~ TON T1 preset 2000 -> 5000"]);
}

#[test]
fn a_limit_changed() {
    let lim = |high: &str| boxed("LIM", Role::Condition, &["10", "Speed", high]);
    let change = change(
        series(vec![lim("90"), ote("OK")]),
        series(vec![lim("95"), ote("OK")]),
    );
    assert_eq!(
        change.sentence,
        "The high limit of LIM Speed changed from 90 to 95."
    );
    assert_eq!(change.terms, vec!["~ LIM Speed high limit 90 -> 95"]);
}

#[test]
fn a_compare_value_changed() {
    let grt = |limit: &str| boxed("GRT", Role::Condition, &["Temp", limit]);
    let change = change(
        series(vec![grt("80"), ote("Hot")]),
        series(vec![grt("85"), ote("Hot")]),
    );
    assert_eq!(
        change.sentence,
        "The source B of GRT Temp changed from 80 to 85."
    );
}

#[test]
fn an_unknown_box_gets_the_generic_sentence() {
    let call = |a: &str, b: &str| boxed("Valve_AOI", Role::Block, &["V101", a, b]);
    let one = change(
        series(vec![xic("Go"), call("1", "2")]),
        series(vec![xic("Go"), call("1", "3")]),
    );
    assert_eq!(
        one.sentence,
        "Operand 3 of Valve_AOI V101 changed from 2 to 3."
    );
    assert_eq!(one.terms, vec!["~ Valve_AOI V101 operand 3 2 -> 3"]);

    let two = change(
        series(vec![xic("Go"), call("1", "2")]),
        series(vec![xic("Go"), call("7", "8")]),
    );
    assert_eq!(two.sentence, "2 operands of Valve_AOI V101 changed.");
    assert_eq!(
        two.terms,
        vec![
            "~ Valve_AOI V101 operand 2 1 -> 7",
            "~ Valve_AOI V101 operand 3 2 -> 8"
        ]
    );

    let wider = boxed("Valve_AOI", Role::Block, &["V101", "1", "2", "extra"]);
    let three = change(
        series(vec![xic("Go"), call("1", "2")]),
        series(vec![xic("Go"), wider]),
    );
    assert_eq!(
        three.sentence,
        "Valve_AOI V101, 1, 2 changed to Valve_AOI V101, 1, 2, extra."
    );
}

#[test]
fn iec_modifiers_are_named() {
    let coil =
        |latch: Latch| -> Node { Instruction::coil("Motor", false, latch, Edge::None).into() };
    let contact: Node = Instruction::contact("Start", false, Edge::None).into();
    let change = change(
        series(vec![contact.clone(), coil(Latch::None)]),
        series(vec![contact, coil(Latch::Set)]),
    );
    assert_eq!(
        change.sentence,
        "The setting latch of set coil Motor changed from nothing to set."
    );
    assert_eq!(
        change.terms,
        vec!["~ coil Motor setting latch nothing -> set"]
    );
}

#[test]
fn several_changes_in_one_rung_are_one_change_with_all_terms() {
    let new = series(vec![
        xio("Start"),
        xic("Guard_Closed"),
        xic("Q"),
        ote("Motor2"),
    ]);
    let change = change(base(), new);
    assert_eq!(
        change.sentence,
        "XIC Start was replaced by XIO Start, which inverts the condition; XIC Q was added in \
         series, which adds a condition to the rung; the output changed: OTE now writes Motor2 \
         instead of Motor."
    );
    assert_eq!(
        change.terms,
        vec![
            "- XIC Start",
            "+ XIO Start",
            "+ XIC Q",
            "~ OTE Motor -> Motor2"
        ]
    );
}

#[test]
fn every_node_of_an_added_branch_is_marked() {
    let new = series(vec![
        xic("Start"),
        xic("Guard_Closed"),
        parallel(vec![series(vec![xic("X"), xic("Y")]), xic("Z")]),
        ote("Motor"),
    ]);
    let change = change(base(), new);
    assert_eq!(change.sentence, "A branch with XIC X, XIC Y and XIC Z was added in series, which adds a condition to the rung.");
    let states = marks(&change.rungs[0].new);
    let paths: Vec<Vec<u32>> = states.iter().map(|(path, _)| path.clone()).collect();
    assert_eq!(
        paths,
        vec![
            vec![2],
            vec![2, 0],
            vec![2, 0, 0],
            vec![2, 0, 1],
            vec![2, 1]
        ]
    );
    assert!(states.iter().all(|(_, state)| *state == MarkState::Added));
}

#[test]
fn untidy_trees_compare_like_tidy_ones() {
    // A series inside a series and a one-leg parallel draw the same logic.
    let untidy = series(vec![
        series(vec![xic("Start")]),
        parallel(vec![xic("Guard_Closed")]),
        series(vec![ote("Motor")]),
    ]);
    let new = series(vec![
        xic("Start"),
        xic("Guard_Closed"),
        xic("Extra"),
        ote("Motor"),
    ]);
    let pair = rung_diff::align_rungs(&Rung::ladder(0, untidy), &Rung::ladder(0, new));
    assert!(marks(&pair.old).is_empty());
    assert_eq!(marks(&pair.new), vec![(vec![2], MarkState::Added)]);
}

#[test]
fn marks_on_an_untidy_tree_point_at_real_nodes() {
    let untidy = series(vec![
        series(vec![xic("Start"), series(vec![xic("Guard_Closed")])]),
        ote("Motor"),
    ]);
    let pair = rung_diff::align_rungs(
        &Rung::ladder(0, untidy.clone()),
        &Rung::ladder(0, series(vec![xic("Start"), ote("Motor")])),
    );
    let old_marks = marks(&pair.old);
    // The removed contact sits at [0, 1] (a one-item series) and [0, 1, 0].
    assert_eq!(
        old_marks,
        vec![
            (vec![0, 1], MarkState::Removed),
            (vec![0, 1, 0], MarkState::Removed)
        ]
    );
    for (path, _) in &old_marks {
        assert!(untidy.get(path).is_some());
    }
}

#[test]
fn a_sub_rung_on_a_pin_belongs_to_its_box() {
    let flip_flop = |set: &str| -> Node {
        Instruction::new("Rs")
            .with_operand(Operand::power("s1", xic(set)))
            .with_operand(Operand::input("r", "Reset"))
            .with_operand(Operand::output("q", "Run"))
            .into()
    };
    let change = change(
        series(vec![xic("En"), flip_flop("A")]),
        series(vec![xic("En"), flip_flop("B")]),
    );
    assert_eq!(
        change.sentence,
        "The pin s1 of Rs Reset changed from <XIC(A)> to <XIC(B)>."
    );
    assert_eq!(
        marks(&change.rungs[0].new),
        vec![(vec![1], MarkState::Changed)]
    );
}

#[test]
fn merging_whole_rungs() {
    let result = compare(
        &ladder_project(vec![base()]),
        &ladder_project(vec![base(), series(vec![xic("X"), ote("Y")])]),
    );
    let pair = &only(&result).rungs[0];
    let merged = rung_diff::merge(pair).expect("an added ladder rung merges");
    assert_eq!(merged.rung.canonical_line(), "XIC(X) OTE(Y)");
    assert!(merged
        .marks
        .iter()
        .all(|mark| mark.state == MarkState::Added));
    assert_eq!(merged.marks.len(), 3);
    assert!(rung_diff::merge(&rung_diff::RungPair {
        kind: ChangeKind::Changed,
        old: None,
        new: None
    })
    .is_none());
}

#[test]
fn an_empty_rung_and_a_full_one() {
    let pair = rung_diff::align_rungs(&Rung::ladder(0, Node::wire()), &Rung::ladder(0, base()));
    assert_eq!(marks(&pair.new).len(), 3);
    let pair = rung_diff::align_rungs(&Rung::ladder(0, base()), &Rung::ladder(0, Node::wire()));
    assert_eq!(marks(&pair.old).len(), 3);
    let pair = rung_diff::align_rungs(
        &Rung::ladder(0, Node::wire()),
        &Rung::ladder(0, Node::wire()),
    );
    assert!(marks(&pair.old).is_empty() && marks(&pair.new).is_empty());
}

/// A branch with three legs, one of them a nested branch. Taking one leg out
/// leaves two ways through, so "must now pass through" all of them would be
/// wrong: each remaining leg is named as a unit.
#[test]
fn a_leg_removed_from_a_three_leg_branch_names_the_paths_that_remain() {
    let leg_b = series(vec![xic("B"), parallel(vec![xic("C"), xic("D")])]);
    let old = series(vec![
        xic("A"),
        parallel(vec![leg_b.clone(), xic("E"), xio("F")]),
        ote("G"),
    ]);
    let new = series(vec![xic("A"), parallel(vec![leg_b, xio("F")]), ote("G")]);
    let change = change(old, new);
    assert_eq!(
        change.sentence,
        "XIC E was removed from the branch, which removes one of its 3 parallel paths: power can \
         still pass through the leg with XIC B, XIC C and XIC D or through XIO F."
    );
    assert!(!change.sentence.contains("must now pass"));
    assert_eq!(change.terms, vec!["- XIC E"]);
}

/// `[XIC(X1) ,]OTE(Y1)`: the second leg is a plain wire, so X1 never
/// mattered. Removing the branch removes no condition, and the sentence
/// must not say it does.
#[test]
fn removing_a_branch_that_had_an_empty_leg_removes_no_condition() {
    let old = series(vec![parallel(vec![xic("X1"), Node::wire()]), ote("Y1")]);
    let new = series(vec![ote("Y1")]);
    let gone = change(old.clone(), new.clone());
    assert_eq!(
        gone.sentence,
        "The branch with XIC X1 was removed from the series; one of its legs was empty, so it was \
         already bypassed and no condition is removed from the rung."
    );
    assert!(!gone.sentence.contains("which removes a condition"));
    let back = change(new, old);
    assert_eq!(
        back.sentence,
        "A branch with XIC X1 was added in series; one of its legs is empty, so it adds no \
         condition to the rung."
    );
}
