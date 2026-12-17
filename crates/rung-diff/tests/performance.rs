//! Thousands of rungs. These run in the ordinary (unoptimised) test build,
//! so the limits are loose; they are here to catch a comparison that has
//! gone quadratic, not to measure speed.

mod support;

use rung_diff::{ChangeKind, DiffOptions, Subject};
use rung_model::{Node, Project, Routine, Tag};
use std::time::{Duration, Instant};
use support::*;

const LIMIT: Duration = Duration::from_secs(10);

/// A rung like many in a real program: a few conditions, a branch, an output.
fn rung(n: usize) -> Node {
    series(vec![
        xic(&format!("Zone{}.Permit", n % 97)),
        parallel(vec![xic(&format!("Start{n}")), xic(&format!("Run{n}"))]),
        xio(&format!("Fault{}", n % 13)),
        ote(&format!("Run{n}")),
    ])
}

fn timed(old: &Project, new: &Project) -> (rung_diff::ProjectDiff, Duration) {
    let started = Instant::now();
    let result = rung_diff::diff(old, new, &DiffOptions::default());
    (result, started.elapsed())
}

#[test]
fn five_thousand_rungs_with_scattered_edits() {
    let count = 5_000;
    let old = ladder_project((0..count).map(rung).collect());
    let mut trees: Vec<Node> = Vec::new();
    let (mut edited, mut inserted, mut removed) = (0, 0, 0);
    for n in 0..count {
        match n % 250 {
            // An extra condition.
            10 => {
                trees.push(series(vec![xic("Line_Enabled"), rung(n)]));
                edited += 1;
            }
            // A new rung in front.
            90 => {
                trees.push(series(vec![
                    xic(&format!("New{n}")),
                    ote(&format!("Lamp{n}")),
                ]));
                trees.push(rung(n));
                inserted += 1;
            }
            // A rung taken out.
            170 => removed += 1,
            _ => trees.push(rung(n)),
        }
    }
    let new = ladder_project(trees);
    let (result, took) = timed(&old, &new);
    check(&old, &new, &result);

    let of = |kind: ChangeKind| {
        result
            .changes
            .iter()
            .filter(|change| change.kind == kind)
            .count()
    };
    assert_eq!(of(ChangeKind::Changed), edited);
    assert_eq!(of(ChangeKind::Added), inserted);
    assert_eq!(of(ChangeKind::Removed), removed);
    assert_eq!(result.changes.len(), edited + inserted + removed);
    assert_eq!(result.unchanged_rungs, count - edited - removed);
    assert!(result
        .changes
        .iter()
        .filter(|c| c.kind == ChangeKind::Changed)
        .all(|change| {
            change.sentence
                == "XIC Line_Enabled was added in series, which adds a condition to the rung."
        }));
    assert!(took < LIMIT, "5,000 rungs took {took:?}");
    println!("5,000 rungs, {} changes: {took:?}", result.changes.len());
}

#[test]
fn twenty_thousand_rungs_over_many_routines_with_one_insertion() {
    let routines = |extra: bool| -> Vec<Routine> {
        (0..40)
            .map(|r| {
                let mut trees: Vec<Node> = (0..500).map(|n| rung(r * 500 + n)).collect();
                if extra && r == 17 {
                    trees.insert(250, series(vec![xic("Inserted"), ote("Here")]));
                }
                Routine::ladder(format!("R{r:02}"), rungs(trees))
            })
            .collect()
    };
    let old = project_with(routines(false));
    let new = project_with(routines(true));
    let (result, took) = timed(&old, &new);
    let change = only(&result);
    assert_eq!(change.sentence, "Rung 250 was added with output OTE Here.");
    assert_eq!(change.location.to_string(), "Main / R17 / rung 250");
    assert_eq!(result.unchanged_rungs, 20_000);
    assert!(took < LIMIT, "20,000 rungs took {took:?}");
    println!("20,000 rungs, one insertion: {took:?}");
}

#[test]
fn a_rename_across_four_thousand_rungs() {
    let trees = |name: &str| -> Vec<Node> {
        (0..4_000)
            .map(|n| {
                series(vec![
                    xic(&format!("{name}.Ready")),
                    xic(&format!("Gate{n}")),
                    ote(&format!("Out{n}")),
                ])
            })
            .collect()
    };
    let mut old = ladder_project(trees("Conveyor1"));
    old.controller
        .tags
        .push(Tag::new("Conveyor1", "UDT_Conveyor"));
    let mut new = ladder_project(trees("Infeed1"));
    new.controller
        .tags
        .push(Tag::new("Infeed1", "UDT_Conveyor"));
    let (result, took) = timed(&old, &new);
    let change = only(&result);
    assert_eq!(
        change.sentence,
        "Tag Conveyor1 was renamed to Infeed1 in 4000 rungs."
    );
    assert_eq!(
        (change.kind, change.subject),
        (ChangeKind::Renamed, Subject::Tag)
    );
    assert!(took < LIMIT, "a rename over 4,000 rungs took {took:?}");
    println!("rename over 4,000 rungs: {took:?}");
}

#[test]
fn the_worst_case_for_alignment_two_rungs_alternating() {
    let a = || series(vec![xic("A"), ote("X")]);
    let b = || series(vec![xic("B"), ote("Y")]);
    let old = ladder_project(
        (0..4_000)
            .map(|n| if n % 2 == 0 { a() } else { b() })
            .collect(),
    );
    let new = ladder_project(
        (0..4_000)
            .map(|n| if n % 2 == 0 { b() } else { a() })
            .collect(),
    );
    let (result, took) = timed(&old, &new);
    // Shifted by one: one rung gone from the front, one new at the end,
    // which is the first rung moved to the end.
    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Moved);
    assert_eq!(result.unchanged_rungs, 3_999);
    assert!(took < LIMIT, "alternating rungs took {took:?}");
    println!("4,000 alternating rungs: {took:?}");
}

#[test]
fn two_files_with_nothing_in_common() {
    let old = ladder_project((0..3_000).map(rung).collect());
    let new = ladder_project(
        (0..3_000)
            .map(|n| {
                series(vec![boxed(
                    "JSR",
                    rung_model::Role::Action,
                    &[&format!("Sub{n}"), "0"],
                )])
            })
            .collect(),
    );
    let (result, took) = timed(&old, &new);
    assert!(result.differs());
    assert_eq!(result.unchanged_rungs, 0);
    assert!(took < LIMIT, "nothing in common took {took:?}");
    println!("3,000 against 3,000 with nothing in common: {took:?}");
}

#[test]
fn a_long_structured_text_routine() {
    let source: String = (0..20_000)
        .map(|n| format!("Value[{n}] := Input[{n}] * Scale;\n"))
        .collect();
    let edited = source.replace(
        "Value[12345] := Input[12345] * Scale;\n",
        "Value[12345] := 0;\n(* forced *)\n",
    );
    let (result, took) = timed(&text_project(&source), &text_project(&edited));
    let sentences: Vec<&str> = result
        .changes
        .iter()
        .map(|change| change.sentence.as_str())
        .collect();
    assert_eq!(
        sentences,
        [
            "Comments or spacing changed in routine ST.",
            "Line 12346 changed."
        ]
    );
    assert!(took < LIMIT, "20,000 lines took {took:?}");
    println!("20,000 lines of text: {took:?}");
}
