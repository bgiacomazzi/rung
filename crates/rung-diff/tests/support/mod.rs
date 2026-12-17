//! Small builders for test projects. The diff works on the model only, so
//! every test project is built in code.
#![allow(dead_code)]

use rung_diff::{Change, DiffOptions, ProjectDiff};
use rung_model::{
    Convention, Instruction, Node, Program, Project, Role, Routine, Rung, SourceFormat, Symbol,
};

pub(crate) fn xic(tag: &str) -> Node {
    Instruction::new("XIC")
        .operand(tag)
        .with_role(Role::Condition)
        .with_symbol(Symbol::NO_CONTACT)
        .into()
}

pub(crate) fn xio(tag: &str) -> Node {
    Instruction::new("XIO")
        .operand(tag)
        .with_role(Role::Condition)
        .with_symbol(Symbol::NC_CONTACT)
        .into()
}

pub(crate) fn ote(tag: &str) -> Node {
    Instruction::new("OTE")
        .operand(tag)
        .with_role(Role::Action)
        .with_symbol(Symbol::COIL)
        .into()
}

pub(crate) fn otl(tag: &str) -> Node {
    Instruction::new("OTL")
        .operand(tag)
        .with_role(Role::Action)
        .with_symbol(Symbol::SET_COIL)
        .into()
}

pub(crate) fn ton(timer: &str, preset: &str) -> Node {
    Instruction::new("TON")
        .operand(timer)
        .operand(preset)
        .operand("0")
        .with_role(Role::Action)
        .into()
}

/// A box with positional operands.
pub(crate) fn boxed(mnemonic: &str, role: Role, operands: &[&str]) -> Node {
    let mut instruction = Instruction::new(mnemonic).with_role(role);
    for operand in operands {
        instruction = instruction.operand(*operand);
    }
    instruction.into()
}

pub(crate) fn series(nodes: Vec<Node>) -> Node {
    Node::series(nodes)
}

pub(crate) fn parallel(legs: Vec<Node>) -> Node {
    Node::parallel(legs)
}

/// Rungs numbered from 0, as Logix shows them.
pub(crate) fn rungs(trees: Vec<Node>) -> Vec<Rung> {
    trees
        .into_iter()
        .enumerate()
        .map(|(number, tree)| Rung::ladder(number as u32, tree))
        .collect()
}

/// A Rockwell-style project with one program `Main`.
pub(crate) fn project_with(routines: Vec<Routine>) -> Project {
    let mut project = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "test");
    project.controller.name = "Line1".to_string();
    let mut program = Program::new("Main");
    program.routines = routines;
    project.controller.programs.push(program);
    project
}

/// A project with one ladder routine `Main/R`.
pub(crate) fn ladder_project(trees: Vec<Node>) -> Project {
    project_with(vec![Routine::ladder("R", rungs(trees))])
}

/// A project with one structured text routine `Main/ST`.
pub(crate) fn text_project(source: &str) -> Project {
    project_with(vec![Routine::structured_text("ST", source)])
}

pub(crate) fn compare(old: &Project, new: &Project) -> ProjectDiff {
    let result = rung_diff::diff(old, new, &DiffOptions::default());
    check(old, new, &result);
    result
}

/// Things that must hold for every comparison.
pub(crate) fn check(old: &Project, new: &Project, result: &ProjectDiff) {
    assert_eq!(result.identical, old.fingerprint() == new.fingerprint());
    assert_eq!(result.differs(), !result.identical);
    for (index, change) in result.changes.iter().enumerate() {
        assert_eq!(change.id, format!("c{}", index + 1));
        assert!(
            change.sentence.ends_with('.'),
            "no full stop: {:?}",
            change.sentence
        );
        assert!(!change.sentence.contains('\n'));
        assert!(change.occurrences >= 1);
        for pair in &change.rungs {
            for (side, wanted) in [(&pair.old, "old"), (&pair.new, "new")] {
                let Some(side) = side else { continue };
                let Some(tree) = side.rung.logic() else {
                    assert!(side.marks.is_empty());
                    continue;
                };
                for mark in &side.marks {
                    assert!(
                        tree.get(&mark.path).is_some(),
                        "{wanted} mark points nowhere: {:?}",
                        mark.path
                    );
                }
            }
            if let Some(merged) = rung_diff::merge(pair) {
                let tree = merged.rung.logic().expect("a merged rung is ladder");
                for mark in &merged.marks {
                    assert!(tree.get(&mark.path).is_some(), "merged mark points nowhere");
                }
                for entry in &merged.changed_from {
                    assert!(tree.get(&entry.path).is_some());
                }
            }
        }
    }
    if !result.identical {
        assert!(
            result
                .changes
                .iter()
                .any(|c| c.category != rung_diff::Category::Documentation),
            "files differ but no change says why"
        );
    }
}

pub(crate) fn sentences(result: &ProjectDiff) -> Vec<&str> {
    result
        .changes
        .iter()
        .map(|change| change.sentence.as_str())
        .collect()
}

pub(crate) fn only(result: &ProjectDiff) -> &Change {
    assert_eq!(
        result.changes.len(),
        1,
        "expected one change, got {:#?}",
        sentences(result)
    );
    &result.changes[0]
}
