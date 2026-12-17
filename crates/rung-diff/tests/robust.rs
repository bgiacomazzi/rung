//! Odd and hostile models. The diff must give an answer, never panic, and
//! never report two different files as the same.

mod support;

use rung_diff::{Category, ChangeKind, DiffOptions, ProjectDiff};
use rung_model::{
    AddOn, DataType, Instruction, Language, Module, Node, OpaqueBlock, OpaqueReason, Operand,
    Program, Project, Routine, RoutineBody, Rung, RungContent, Tag, TagUsage, Task, MAX_NODE_DEPTH,
};
use support::*;

fn run(old: &Project, new: &Project) -> ProjectDiff {
    let result = rung_diff::diff(old, new, &DiffOptions::default());
    assert_eq!(result.identical, old.fingerprint() == new.fingerprint());
    if !result.identical {
        assert!(result
            .changes
            .iter()
            .any(|change| change.category != Category::Documentation));
    }
    // Every pair can be merged without trouble, and marks point at real nodes.
    for change in &result.changes {
        for pair in &change.rungs {
            if let Some(merged) = rung_diff::merge(pair) {
                let tree = merged.rung.logic().expect("ladder");
                assert!(merged
                    .marks
                    .iter()
                    .all(|mark| tree.get(&mark.path).is_some()));
            }
            for side in [&pair.old, &pair.new].into_iter().flatten() {
                if let Some(tree) = side.rung.logic() {
                    assert!(side.marks.iter().all(|mark| tree.get(&mark.path).is_some()));
                }
            }
        }
    }
    result
}

#[test]
fn empty_projects() {
    let empty = Project::default();
    let result = run(&empty, &empty);
    assert!(result.identical && result.changes.is_empty());
    assert_eq!(result.unchanged_rungs, 0);

    let full = ladder_project(vec![series(vec![xic("A"), ote("B")])]);
    assert_eq!(run(&empty, &full).changes.len(), 1); // the program; a file with no name was not renamed
    assert!(run(&full, &empty).differs());
}

#[test]
fn names_from_a_hostile_file() {
    let nasty = [
        "",
        " ",
        "\u{1b}[2J\u{1b}[31m",
        "a\nb",
        "\0",
        "../../etc/passwd",
        "x".repeat(10_000).as_str(),
        "<script>",
        "` \\ `",
        "💥",
    ]
    .map(String::from);
    for name in &nasty {
        let mut old = Project::default();
        let mut new = Project::default();
        let tree = |tag: &str| {
            series(vec![
                xic(tag),
                boxed(name, rung_model::Role::Block, &[name, tag]),
                ote(name),
            ])
        };
        let mut program = Program::new(name.clone());
        program.routines.push(Routine::ladder(
            name.clone(),
            rungs(vec![tree("a"), tree("b")]),
        ));
        program
            .routines
            .push(Routine::structured_text(name.clone(), name));
        program.tags.push(Tag::new(name.clone(), name.clone()));
        old.controller.programs.push(program.clone());
        program.routines[0] =
            Routine::ladder(name.clone(), rungs(vec![tree("a"), tree(name), tree("c")]));
        program.routines[1] =
            Routine::structured_text(name.clone(), &format!("{name}\n{name}{name}"));
        program
            .tags
            .push(Tag::new(format!("{name}2"), name.clone()));
        new.controller.programs.push(program);
        new.controller.name = name.clone();
        new.controller.tags.push(Tag::new(name.clone(), ""));
        new.controller.data_types.push(DataType {
            name: name.clone(),
            ..DataType::default()
        });
        new.controller.add_ons.push(AddOn {
            name: name.clone(),
            ..AddOn::default()
        });
        new.controller.tasks.push(Task {
            name: name.clone(),
            programs: vec![name.clone()],
            ..Task::default()
        });
        new.controller.modules.push(Module {
            name: name.clone(),
            ..Module::default()
        });
        assert!(run(&old, &new).differs());
        assert!(run(&new, &old).differs());
    }
}

#[test]
fn duplicate_names_everywhere() {
    let routine =
        |tag: &str| Routine::ladder("Same", rungs(vec![series(vec![xic(tag), ote("Out")])]));
    let mut old = project_with(vec![routine("a"), routine("b"), routine("c")]);
    let mut new = project_with(vec![routine("a"), routine("x"), routine("c"), routine("d")]);
    old.controller
        .programs
        .push(old.controller.programs[0].clone());
    new.controller
        .programs
        .push(new.controller.programs[0].clone());
    old.controller.tags = vec![Tag::new("T", "BOOL"), Tag::new("T", "INT")];
    new.controller.tags = vec![
        Tag::new("T", "INT"),
        Tag::new("T", "BOOL"),
        Tag::new("T", "REAL"),
    ];
    let result = run(&old, &new);
    assert!(result.differs());
    assert_eq!(result.unchanged_rungs, 4);
}

fn nested(depth: usize, leaf: &str) -> Node {
    let mut node = xic(leaf);
    for level in 0..depth {
        node = if level % 2 == 0 {
            parallel(vec![node, xic("side")])
        } else {
            series(vec![xic("pre"), node])
        };
    }
    node
}

#[test]
fn the_deepest_tree_the_model_allows() {
    let old_tree = nested(MAX_NODE_DEPTH - 2, "a");
    let new_tree = nested(MAX_NODE_DEPTH - 2, "b");
    assert!(old_tree.depth() <= MAX_NODE_DEPTH);
    let result = run(
        &ladder_project(vec![old_tree, xic("keep")]),
        &ladder_project(vec![new_tree, xic("keep")]),
    );
    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Changed);
    assert_eq!(
        change.sentence,
        "The condition changed: XIC now reads b instead of a."
    );
    // One mark on each side, at the bottom of the nest.
    let side = change.rungs[0].new.as_ref().expect("new side");
    assert_eq!(side.marks.len(), 1);
    assert_eq!(side.marks[0].path.len(), MAX_NODE_DEPTH - 2);
}

#[test]
fn a_very_wide_rung_rewritten_from_end_to_end() {
    let wide = |prefix: &str| series((0..3000).map(|n| xic(&format!("{prefix}{n}"))).collect());
    let started = std::time::Instant::now();
    let result = run(
        &ladder_project(vec![wide("a"), xic("keep")]),
        &ladder_project(vec![wide("b"), xic("keep")]),
    );
    assert!(result.differs());
    assert!(
        started.elapsed().as_secs() < 20,
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn a_very_wide_rung_with_one_edit() {
    let wide = |odd: &str| {
        series(
            (0..3000)
                .map(|n| {
                    if n == 1500 {
                        xic(odd)
                    } else {
                        xic(&format!("t{n}"))
                    }
                })
                .collect(),
        )
    };
    let result = run(
        &ladder_project(vec![wide("a"), xic("keep"), xic("a")]),
        &ladder_project(vec![wide("b"), xic("keep"), xic("a")]),
    );
    let change = only(&result);
    assert_eq!(
        change.sentence,
        "The condition changed: XIC now reads b instead of a."
    );
    assert_eq!(
        change.rungs[0].new.as_ref().map(|side| side.marks.len()),
        Some(1)
    );
}

#[test]
fn every_kind_of_body_against_every_other() {
    let bodies = || -> Vec<RoutineBody> {
        vec![
            RoutineBody::Empty,
            RoutineBody::Rungs(vec![]),
            RoutineBody::Rungs(rungs(vec![series(vec![xic("a"), ote("b")])])),
            RoutineBody::Text(vec![]),
            RoutineBody::Text(vec!["a := b;".into(), String::new(), "c := d;".into()]),
            RoutineBody::Opaque(OpaqueBlock::new(
                "FBD",
                OpaqueReason::Unsupported,
                "sheet 1",
            )),
            RoutineBody::Opaque(OpaqueBlock::new("Enc", OpaqueReason::Protected, "")),
        ]
    };
    for old_body in bodies() {
        for new_body in bodies() {
            let routine = |body: RoutineBody| Routine {
                name: "R".into(),
                body,
                ..Routine::default()
            };
            run(
                &project_with(vec![routine(old_body.clone())]),
                &project_with(vec![routine(new_body)]),
            );
        }
    }
}

#[test]
fn every_kind_of_rung_against_every_other() {
    let contents = || -> Vec<RungContent> {
        vec![
            RungContent::Ladder(Node::wire()),
            RungContent::Ladder(series(vec![xic("a"), xic("b"), ote("c")])),
            RungContent::Ladder(xic("a")),
            RungContent::Ladder(parallel(vec![])),
            RungContent::Ladder(parallel(vec![Node::wire(), Node::wire()])),
            RungContent::Text {
                language: Language::StructuredText,
                lines: vec!["a".into(), "b".into(), "c".into()],
            },
            RungContent::Text {
                language: Language::InstructionList,
                lines: vec![],
            },
            RungContent::Opaque(OpaqueBlock::new(
                "Graph",
                OpaqueReason::NotSeriesParallel,
                "a\nb\nc",
            )),
        ]
    };
    for old_content in contents() {
        for new_content in contents() {
            let rung = |content: RungContent| Rung {
                number: 1,
                content,
                edit_state: None,
                ..Rung::default()
            };
            let old = project_with(vec![Routine::ladder("R", vec![rung(old_content.clone())])]);
            let new = project_with(vec![Routine::ladder("R", vec![rung(new_content.clone())])]);
            run(&old, &new);
            // And directly, as a pair that was never aligned by the diff.
            let pair = rung_diff::align_rungs(&rung(old_content.clone()), &rung(new_content));
            let _ = rung_diff::merge(&pair);
        }
    }
}

#[test]
fn odd_instructions() {
    let odd = |text: &str| -> Node {
        Instruction::new("")
            .with_instance(text)
            .with_attr(text, text)
            .with_operand(Operand::positional(""))
            .with_operand(Operand::input(text, text).with_negated(true))
            .with_operand(Operand::power(
                text,
                parallel(vec![xic(text), Node::wire()]),
            ))
            .with_operand(Operand::in_out("", "?"))
            .into()
    };
    let old = ladder_project(vec![series(vec![odd("a"), odd("b")]), odd("c")]);
    let new = ladder_project(vec![series(vec![odd("a"), odd("x"), odd("b")]), odd("d")]);
    assert!(run(&old, &new).differs());
    assert!(run(&new, &old).differs());
}

#[test]
fn reordered_parameters_are_reported() {
    let parameter = |name: &str| Tag::new(name, "BOOL").with_usage(TagUsage::Input);
    let mut old = ladder_project(vec![]);
    old.controller.programs[0].tags =
        vec![parameter("A"), parameter("B"), Tag::new("Local", "INT")];
    let mut new = old.clone();
    new.controller.programs[0].tags =
        vec![parameter("B"), parameter("A"), Tag::new("Local", "INT")];
    let result = run(&old, &new);
    let change = only(&result);
    assert_eq!(
        change.sentence,
        "The order of the input and output parameters in Main changed."
    );
    assert_eq!(change.terms, vec!["- A, B", "+ B, A"]);
}

#[test]
fn the_result_survives_json() {
    let old = ladder_project(vec![
        series(vec![xic("A"), ote("B")]),
        series(vec![xic("C"), ton("T", "100")]),
    ]);
    let new = ladder_project(vec![
        series(vec![parallel(vec![xic("A"), xic("Z")]), ote("B")]),
        series(vec![xic("C"), ton("T", "200")]),
    ]);
    let result = run(&old, &new);
    let json = serde_json::to_string(&result).expect("serialises");
    let back: ProjectDiff = serde_json::from_str(&json).expect("deserialises");
    assert_eq!(back, result);
    assert!(json.contains("\"kind\":\"changed\""));
    assert!(json.contains("\"sentence\""));
    let merged = rung_diff::merge(&result.changes[0].rungs[0]).expect("merges");
    let json = serde_json::to_string(&merged).expect("serialises");
    assert_eq!(
        serde_json::from_str::<rung_diff::MergedRung>(&json).expect("deserialises"),
        merged
    );
}

#[test]
fn the_same_input_gives_the_same_output() {
    let old = ladder_project(
        (0..50)
            .map(|n| series(vec![xic(&format!("M{}", n % 7)), ote(&format!("Q{n}"))]))
            .collect(),
    );
    let new = ladder_project(
        (0..50)
            .rev()
            .map(|n| series(vec![xic(&format!("N{}", n % 5)), ote(&format!("Q{n}"))]))
            .collect(),
    );
    let first = run(&old, &new);
    for _ in 0..5 {
        assert_eq!(run(&old, &new), first);
    }
}

/// A project that nests far deeper than any call stack holds, built and
/// let go of without recursion.
fn compared_with_a_plain_project(deep: Project) -> ProjectDiff {
    let plain = ladder_project(vec![xic("keep")]);
    let forward = rung_diff::diff(&deep, &plain, &DiffOptions::default());
    let backward = rung_diff::diff(&plain, &deep, &DiffOptions::default());
    assert_eq!(forward.changes, backward.changes);
    // Letting go of it would recurse as deep as it nests.
    std::mem::forget(deep);
    forward
}

#[test]
fn tag_members_nested_without_end_are_not_walked() {
    let mut tag = Tag::new("leaf", "BOOL");
    for _ in 0..200_000 {
        let mut outer = Tag::new("outer", "Nest");
        outer.members.push(tag);
        tag = outer;
    }
    let mut deep = ladder_project(vec![xic("keep")]);
    deep.controller.tags.push(tag);
    let result = compared_with_a_plain_project(deep);
    assert!(!result.identical);
    assert_eq!(
        sentences(&result),
        vec!["Not compared: one of the files nests deeper than 64 levels."]
    );
}

#[test]
fn a_rung_nested_without_end_is_not_walked() {
    let nest = |levels: usize| {
        let mut node = xic("a");
        for _ in 0..levels {
            node = Node::Parallel(vec![node]);
        }
        Rung::ladder(0, node)
    };
    // Past the limit a pair has no marks and no in-place view.
    let over = nest(MAX_NODE_DEPTH + 1);
    let pair = rung_diff::align_rungs(&over, &nest(MAX_NODE_DEPTH + 2));
    assert!(pair.old.as_ref().is_some_and(|side| side.marks.is_empty()));
    assert!(rung_diff::merge(&pair).is_none());
    let rung = nest(200_000);
    let mut deep = ladder_project(vec![xic("keep")]);
    deep.controller.programs[0]
        .routines
        .push(Routine::ladder("Deep", vec![rung]));
    let result = compared_with_a_plain_project(deep);
    assert_eq!(
        sentences(&result),
        vec!["Not compared: one of the files nests deeper than 64 levels."]
    );
}
