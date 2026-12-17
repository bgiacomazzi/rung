//! The nesting limits of the model, and the one check that holds a whole
//! project to them.
//!
//! Two things in the model nest: ladder ([`Node`]) and declared members
//! ([`Tag::members`]). Canonical text, comparison, drawing and dropping a
//! value all walk them by recursion, so how deep they go must be bounded by
//! something other than the file. The bounds are [`MAX_NODE_DEPTH`] and
//! [`MAX_TAG_DEPTH`]. Readers keep to them while they build; whoever hands a
//! project on from a reader, or from a file in the model's own form, calls
//! [`Project::check_depth`] first. A project that has passed it can be
//! walked by recursion anywhere.
//!
//! Nothing in this module recurses: the checks are safe on a value of any depth.

use crate::{Node, OperandValue, Project, RungContent, Tag, MAX_NODE_DEPTH};
use std::fmt;

/// The deepest nesting of [`Tag::members`] a project may hold: a tag with no
/// members is 1 deep, one whose members have none is 2 deep.
///
/// Real declarations are a few levels deep (TIA Portal stops at 8 nested
/// structures). The readers that build members cut at their own, lower
/// limits and say so in a diagnostic.
pub const MAX_TAG_DEPTH: usize = 64;

/// What in a project is nested deeper than the model allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TooDeep {
    /// The ladder of a rung is nested deeper than [`MAX_NODE_DEPTH`].
    Ladder,
    /// The members of a tag, a parameter or a data type are nested deeper
    /// than [`MAX_TAG_DEPTH`].
    Members,
}

impl fmt::Display for TooDeep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TooDeep::Ladder => write!(f, "a rung is nested more than {MAX_NODE_DEPTH} levels deep"),
            TooDeep::Members => write!(
                f,
                "the members of a declaration are nested more than {MAX_TAG_DEPTH} levels deep"
            ),
        }
    }
}

impl std::error::Error for TooDeep {}

impl Node {
    /// True when [`depth`](Self::depth) is at most `limit`. Unlike `depth`
    /// this does not recurse, so it can be asked of a tree of any depth.
    pub fn within_depth(&self, limit: usize) -> bool {
        let mut pending: Vec<(&Node, usize)> = vec![(self, 1)];
        while let Some((node, depth)) = pending.pop() {
            if depth > limit {
                return false;
            }
            match node {
                Node::Series(children) | Node::Parallel(children) => {
                    pending.extend(children.iter().map(|child| (child, depth + 1)));
                }
                Node::Instruction(instruction) => {
                    for operand in &instruction.operands {
                        if let OperandValue::Power(inner) = &operand.value {
                            pending.push((inner, depth + 1));
                        }
                    }
                }
            }
        }
        true
    }
}

impl Tag {
    /// True when the tag's members are nested at most `limit` deep, the tag
    /// itself counted as the first level. Does not recurse.
    pub fn within_depth(&self, limit: usize) -> bool {
        let mut pending: Vec<(&Tag, usize)> = vec![(self, 1)];
        while let Some((tag, depth)) = pending.pop() {
            if depth > limit {
                return false;
            }
            pending.extend(tag.members.iter().map(|member| (member, depth + 1)));
        }
        true
    }
}

impl Project {
    /// Holds the project to [`MAX_NODE_DEPTH`] and [`MAX_TAG_DEPTH`]:
    /// every rung of every routine, and every tag, parameter and data type
    /// member. Does not recurse.
    pub fn check_depth(&self) -> Result<(), TooDeep> {
        let controller = &self.controller;
        let tags = controller
            .tags
            .iter()
            .chain(controller.programs.iter().flat_map(|program| &program.tags))
            .chain(
                controller
                    .add_ons
                    .iter()
                    .flat_map(|add_on| add_on.parameters.iter().chain(&add_on.local_tags)),
            );
        if !tags.into_iter().all(|tag| tag.within_depth(MAX_TAG_DEPTH)) {
            return Err(TooDeep::Members);
        }
        // A data type is a level of its own above its members, as a tag is.
        let members = controller
            .data_types
            .iter()
            .flat_map(|data_type| &data_type.members);
        if !members
            .into_iter()
            .all(|member| member.within_depth(MAX_TAG_DEPTH - 1))
        {
            return Err(TooDeep::Members);
        }
        for item in self.routines() {
            for rung in item.routine.rungs() {
                if let RungContent::Ladder(node) = &rung.content {
                    if !node.within_depth(MAX_NODE_DEPTH) {
                        return Err(TooDeep::Ladder);
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Convention, DataType, Instruction, Operand, Program, Routine, Rung, SourceFormat};

    /// A tag `depth` levels deep, built and taken apart without recursion.
    fn nested_tag(depth: usize) -> Tag {
        let mut tag = Tag::new("leaf", "BOOL");
        for _ in 1..depth {
            let mut outer = Tag::new("s", "Struct");
            outer.members.push(tag);
            tag = outer;
        }
        tag
    }

    /// Takes a value apart level by level, so that dropping it does not recurse.
    fn dismantle(mut tag: Tag) {
        while let Some(inner) = tag.members.pop() {
            tag = inner;
        }
    }

    fn nested_node(depth: usize) -> Node {
        let mut node = Node::Instruction(Instruction::new("NOP"));
        for _ in 1..depth {
            node = Node::Parallel(vec![node]);
        }
        node
    }

    fn project_with(tag: Option<Tag>, node: Option<Node>) -> Project {
        let mut project = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "test");
        let mut program = Program::new("Main");
        program.tags.extend(tag);
        program
            .routines
            .extend(node.map(|node| Routine::ladder("R", vec![Rung::ladder(0, node)])));
        project.controller.programs.push(program);
        project
    }

    #[test]
    fn a_tag_is_measured_the_way_it_nests() {
        assert!(Tag::new("a", "BOOL").within_depth(1));
        assert!(nested_tag(3).within_depth(3));
        assert!(!nested_tag(3).within_depth(2));
        assert!(nested_tag(MAX_TAG_DEPTH).within_depth(MAX_TAG_DEPTH));
        assert!(!nested_tag(MAX_TAG_DEPTH + 1).within_depth(MAX_TAG_DEPTH));
    }

    #[test]
    fn a_node_is_measured_as_its_depth_says() {
        for depth in [1, 2, 7, MAX_NODE_DEPTH] {
            let node = nested_node(depth);
            assert_eq!(node.depth(), depth);
            assert!(node.within_depth(depth));
            assert!(!node.within_depth(depth - 1));
        }
        // A sub-rung wired into a pin is a level, as in `depth`.
        let wired = Node::Instruction(Instruction::new("TON").with_operand(Operand {
            value: OperandValue::Power(Box::new(nested_node(3))),
            ..Operand::default()
        }));
        assert_eq!(wired.depth(), 4);
        assert!(wired.within_depth(4) && !wired.within_depth(3));
    }

    #[test]
    fn a_project_within_the_limits_passes() {
        let project = project_with(
            Some(nested_tag(MAX_TAG_DEPTH)),
            Some(nested_node(MAX_NODE_DEPTH)),
        );
        assert_eq!(project.check_depth(), Ok(()));
        // What has passed can be walked by recursion: canonical text does.
        assert_eq!(project.fingerprint().to_string().len(), 64);
    }

    #[test]
    fn every_place_a_tag_can_sit_is_checked() {
        let deep = || nested_tag(MAX_TAG_DEPTH + 1);
        let mut in_program = project_with(Some(deep()), None);
        assert_eq!(in_program.check_depth(), Err(TooDeep::Members));
        in_program.controller.programs[0].tags.clear();
        assert_eq!(in_program.check_depth(), Ok(()));

        let mut controller = project_with(None, None);
        controller.controller.tags.push(deep());
        assert_eq!(controller.check_depth(), Err(TooDeep::Members));

        for local in [false, true] {
            let mut add_on = project_with(None, None);
            let mut definition = crate::AddOn::default();
            if local {
                definition.local_tags.push(deep());
            } else {
                definition.parameters.push(deep());
            }
            add_on.controller.add_ons.push(definition);
            assert_eq!(add_on.check_depth(), Err(TooDeep::Members), "local {local}");
        }

        // A data type counts as the level above its members.
        let mut data_type = project_with(None, None);
        data_type.controller.data_types.push(DataType {
            members: vec![nested_tag(MAX_TAG_DEPTH - 1)],
            ..DataType::default()
        });
        assert_eq!(data_type.check_depth(), Ok(()));
        data_type.controller.data_types[0].members = vec![nested_tag(MAX_TAG_DEPTH)];
        assert_eq!(data_type.check_depth(), Err(TooDeep::Members));
    }

    #[test]
    fn ladder_is_checked_in_programs_and_add_ons() {
        let deep = || nested_node(MAX_NODE_DEPTH + 1);
        assert_eq!(
            project_with(None, Some(deep())).check_depth(),
            Err(TooDeep::Ladder)
        );
        let mut add_on = project_with(None, None);
        add_on.controller.add_ons.push(crate::AddOn {
            routines: vec![Routine::ladder("Logic", vec![Rung::ladder(0, deep())])],
            ..crate::AddOn::default()
        });
        assert_eq!(add_on.check_depth(), Err(TooDeep::Ladder));
    }

    #[test]
    fn the_check_itself_does_not_recurse() {
        // Far deeper than a recursive walk could follow on any stack.
        let depth = 2_000_000;
        let tag = nested_tag(depth);
        assert!(!tag.within_depth(MAX_TAG_DEPTH));
        assert!(tag.within_depth(depth));
        dismantle(tag);

        let mut node = nested_node(depth);
        assert!(!node.within_depth(MAX_NODE_DEPTH));
        assert!(node.within_depth(depth));
        while let Node::Parallel(mut legs) = node {
            node = legs.pop().unwrap_or_default();
        }
    }
}
