//! Power flow on a rung: "what turns this on" and "what does it drive".

use crate::index::{Index, RungRow, Site, Step};
use crate::types::{Condition, Driven, Output, OutputTag, TagCard, TagEntry, Writer};
use rung_model::{Access, Instruction, Node, NodePath, OperandValue, Role};

/// Deeper trees than this are not walked. Readers stop at
/// `rung_model::MAX_NODE_DEPTH` (64); the margin is for projects loaded from
/// JSON, which no reader has checked.
pub(crate) const MAX_WALK_DEPTH: usize = 200;

/// The first few writers a hover card lists.
const CARD_WRITERS: usize = 5;

/// The most conditions listed for one writer, and the most outputs listed
/// for one rung. Real rungs have a handful; the cap keeps one enormous rung
/// from producing an answer the square of its size. What is left out is
/// counted.
pub const MAX_LISTED: usize = 64;

/// The most instructions a rung may have for its power flow to be worked
/// out. Working out what feeds what takes time in proportion to the square
/// of the rung's size, so a rung beyond anything an editor could show gets
/// its uses indexed and nothing more, with a `rung-too-large` diagnostic.
pub const MAX_FLOW_STEPS: usize = 4096;

/// An instruction with its place in the rung.
pub(crate) struct Placed<'a> {
    pub instruction: &'a Instruction,
    /// Path of the instruction in the tree; for one on a sub-rung wired into
    /// a box pin, the path of the box.
    pub path: NodePath,
    /// Position reading branch legs bottom to top.
    pub y: u32,
}

/// Every instruction of a rung in drawing order (the position in the list
/// is `x`), each with its `y`. `None` when the tree is too deep to walk.
pub(crate) fn place(root: &Node) -> Option<Vec<Placed<'_>>> {
    let mut forward = Vec::new();
    let mut path = Vec::new();
    if !walk(root, false, &mut path, &mut forward, 0) {
        return None;
    }
    let mut backward = Vec::new();
    walk(root, true, &mut path, &mut backward, 0);
    // Pair the two readings by the instruction's address, which is only
    // compared, never followed.
    let mut order: Vec<(usize, u32)> = backward
        .iter()
        .enumerate()
        .map(|(y, (instruction, _))| (*instruction as *const Instruction as usize, y as u32))
        .collect();
    order.sort_unstable();
    Some(
        forward
            .into_iter()
            .map(|(instruction, path)| {
                let address = instruction as *const Instruction as usize;
                let y = order
                    .binary_search_by_key(&address, |(a, _)| *a)
                    .ok()
                    .and_then(|at| order.get(at))
                    .map_or(0, |(_, y)| *y);
                Placed {
                    instruction,
                    path,
                    y,
                }
            })
            .collect(),
    )
}

/// Collects instructions in power-flow order. With `reverse`, branch legs
/// and the sub-rungs feeding one box are read last to first. Returns false
/// when the tree is deeper than [`MAX_WALK_DEPTH`].
fn walk<'a>(
    node: &'a Node,
    reverse: bool,
    path: &mut NodePath,
    out: &mut Vec<(&'a Instruction, NodePath)>,
    depth: usize,
) -> bool {
    if depth > MAX_WALK_DEPTH {
        return false;
    }
    match node {
        Node::Series(children) => {
            for (index, child) in children.iter().enumerate() {
                path.push(index as u32);
                let ok = walk(child, reverse, path, out, depth + 1);
                path.pop();
                if !ok {
                    return false;
                }
            }
        }
        Node::Parallel(legs) => {
            let mut indexes: Vec<usize> = (0..legs.len()).collect();
            if reverse {
                indexes.reverse();
            }
            for index in indexes {
                let Some(leg) = legs.get(index) else { continue };
                path.push(index as u32);
                let ok = walk(leg, reverse, path, out, depth + 1);
                path.pop();
                if !ok {
                    return false;
                }
            }
        }
        Node::Instruction(instruction) => {
            // Sub-rungs wired into pins feed the box: they come before it,
            // side by side like branch legs.
            let mut feeds: Vec<&Node> = instruction
                .operands
                .iter()
                .filter_map(|operand| match &operand.value {
                    OperandValue::Power(node) => Some(node.as_ref()),
                    _ => None,
                })
                .collect();
            if reverse {
                feeds.reverse();
            }
            for feed in feeds {
                let before = out.len();
                // Instructions on a sub-rung take the box's path.
                let mut inner = path.clone();
                if !walk(feed, reverse, &mut inner, out, depth + 1) {
                    return false;
                }
                for placed in out.iter_mut().skip(before) {
                    placed.1.clone_from(path);
                }
            }
            out.push((instruction, path.clone()));
        }
    }
    true
}

fn condition_of(index: &Index, step: &Step, only: Option<usize>) -> Condition {
    let uses = step
        .uses
        .iter()
        .filter(|u| only.is_none_or(|entry| u.entry == entry));
    let mut operands = Vec::new();
    let mut tags: Vec<String> = Vec::new();
    for used in uses {
        operands.push(used.operand.clone());
        if let Some(entry) = index.entries.get(used.entry) {
            if !tags.contains(&entry.name) {
                tags.push(entry.name.clone());
            }
        }
    }
    Condition {
        instruction: step.mnemonic.clone(),
        context: step.text.clone(),
        negated: step.negated,
        operands,
        tags,
    }
}

fn output_of(index: &Index, step: &Step) -> Output {
    let writes = step
        .uses
        .iter()
        .filter(|u| matches!(u.access, Access::Write | Access::ReadWrite))
        .filter_map(|u| {
            index.entries.get(u.entry).map(|entry| OutputTag {
                operand: u.operand.clone(),
                tag: entry.name.clone(),
                access: u.access,
            })
        })
        .collect();
    Output {
        instruction: step.mnemonic.clone(),
        context: step.text.clone(),
        role: step.role,
        writes,
    }
}

impl Index {
    fn site(&self, site: Site) -> Option<(&RungRow, &Step)> {
        let row = self.rungs.get(site.rung as usize)?;
        Some((row, row.steps.get(site.step as usize)?))
    }

    pub(crate) fn writers_of(&self, entry_index: usize, limit: usize) -> Vec<Writer> {
        let Some(entry) = self.entries.get(entry_index) else {
            return Vec::new();
        };
        let sites = self.sites.get(entry_index);
        let mut out = Vec::new();
        for (number, reference) in entry.references.iter().enumerate() {
            if !reference.writes() {
                continue;
            }
            if out.len() >= limit {
                break;
            }
            let site = sites.and_then(|s| s.get(number)).copied().flatten();
            let mut conditions = Vec::new();
            let mut conditions_omitted = 0;
            let found = site.and_then(|site| self.site(site));
            let flow_skipped = found.is_some_and(|(row, _)| !row.analysed);
            if let Some((row, step)) = found.filter(|(row, _)| row.analysed) {
                for other in row
                    .steps
                    .iter()
                    .filter(|other| other.role == Role::Condition && other.feeds(step))
                {
                    if conditions.len() < MAX_LISTED {
                        conditions.push(condition_of(self, other, None));
                    } else {
                        conditions_omitted += 1;
                    }
                }
            }
            out.push(Writer {
                location: reference.location.clone(),
                instruction: reference.instruction.clone(),
                operand: reference.operand.clone(),
                access: reference.access,
                context: reference.context.clone(),
                conditions,
                conditions_omitted,
                flow_skipped,
            });
        }
        out
    }

    pub(crate) fn driven_by(&self, entry_index: usize) -> Vec<Driven> {
        let Some(entry) = self.entries.get(entry_index) else {
            return Vec::new();
        };
        let Some(sites) = self.sites.get(entry_index) else {
            return Vec::new();
        };
        // The tag's condition steps, grouped by rung. References are in
        // project order, so one rung's are next to each other.
        let mut groups: Vec<(u32, Vec<u32>)> = Vec::new();
        for (number, reference) in entry.references.iter().enumerate() {
            let Some(site) = sites.get(number).copied().flatten() else {
                continue;
            };
            if reference.role != Role::Condition || reference.access == Access::Write {
                continue;
            }
            match groups.last_mut() {
                Some((rung, steps)) if *rung == site.rung => {
                    // Two operands of one instruction are next to each other.
                    if steps.last() != Some(&site.step) {
                        steps.push(site.step);
                    }
                }
                _ => groups.push((site.rung, vec![site.step])),
            }
        }
        let mut out = Vec::new();
        for (rung, step_numbers) in groups {
            let Some(row) = self.rungs.get(rung as usize) else {
                continue;
            };
            let own: Vec<&Step> = step_numbers
                .iter()
                .filter_map(|n| row.steps.get(*n as usize))
                .collect();
            let conditions: Vec<Condition> = own
                .iter()
                .take(MAX_LISTED)
                .map(|step| condition_of(self, step, Some(entry_index)))
                .collect();
            // `own` is in x order. A step is downstream of one of them when
            // the smallest y among those with a smaller x is below its own.
            let mut lowest_y = Vec::with_capacity(own.len());
            let mut lowest = u32::MAX;
            for step in &own {
                lowest = lowest.min(step.y);
                lowest_y.push(lowest);
            }
            let fed = |step: &Step| {
                let before = own.partition_point(|c| c.x < step.x);
                before
                    .checked_sub(1)
                    .and_then(|last| lowest_y.get(last))
                    .is_some_and(|y| *y < step.y)
            };
            let mut outputs = Vec::new();
            let mut outputs_omitted = 0;
            let candidates = if row.analysed {
                row.steps.as_slice()
            } else {
                &[]
            };
            for step in candidates
                .iter()
                .filter(|step| step.role != Role::Condition && fed(step))
            {
                if outputs.len() < MAX_LISTED {
                    outputs.push(output_of(self, step));
                } else {
                    outputs_omitted += 1;
                }
            }
            out.push(Driven {
                location: row.location.clone(),
                conditions_omitted: own.len().saturating_sub(conditions.len()),
                conditions,
                outputs,
                outputs_omitted,
                flow_skipped: !row.analysed,
            });
        }
        out
    }

    /// "What turns this on": every place that writes the tag, each with the
    /// conditions in front of it on the rung.
    ///
    /// Writes to any member or bit of the tag are included, and so is an
    /// instruction that works on the whole structure (a `TON` is what sets
    /// its timer's `.DN`). Uses whose access is unknown are not: see
    /// [`TagEntry::references`] for those. With several tags of this name,
    /// this is about the one [`Index::lookup`] returns.
    pub fn turns_on(&self, tag: &str) -> Vec<Writer> {
        match self.find_all(tag, None).first() {
            Some(entry) => self.writers_of(*entry, usize::MAX),
            None => Vec::new(),
        }
    }

    /// "What does it drive": every ladder rung where the tag is a condition,
    /// with the instructions downstream of it.
    ///
    /// Ladder only. In structured text a tag in an `IF` guards statements
    /// too, but text is not analysed for that.
    pub fn drives(&self, tag: &str) -> Vec<Driven> {
        match self.find_all(tag, None).first() {
            Some(entry) => self.driven_by(*entry),
            None => Vec::new(),
        }
    }

    /// The facts for a hover card: type, description, what turns it on, how
    /// many uses.
    pub fn card(&self, tag: &str) -> Option<TagCard> {
        let entry_index = *self.find_all(tag, None).first()?;
        let entry: &TagEntry = self.entries.get(entry_index)?;
        let writer_count = entry.references.iter().filter(|r| r.writes()).count();
        Some(TagCard {
            name: entry.name.clone(),
            declaration: entry.declaration.clone(),
            uses: entry.references.len(),
            reads: entry.references.iter().filter(|r| r.reads()).count(),
            writes: writer_count,
            unknown: entry
                .references
                .iter()
                .filter(|r| r.access == Access::Unknown)
                .count(),
            turned_on_by: self.writers_of(entry_index, CARD_WRITERS),
            writer_count,
            drives: self.driven_by(entry_index).len(),
            bound_by_callers: entry.bindings.iter().filter(|b| b.writes()).count(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_model::Operand;

    fn i(name: &str) -> Node {
        Instruction::new(name).into()
    }

    fn feeds(placed: &[Placed<'_>], a: &str, b: &str) -> bool {
        let find = |name: &str| {
            placed
                .iter()
                .enumerate()
                .find(|(_, p)| p.instruction.mnemonic == name)
                .map(|(x, p)| (x as u32, p.y))
                .unwrap()
        };
        let (ax, ay) = find(a);
        let (bx, by) = find(b);
        ax < bx && ay < by
    }

    #[test]
    fn series_feeds_and_parallel_does_not() {
        // a [b c, d] e
        let rung = Node::series(vec![
            i("a"),
            Node::parallel(vec![Node::series(vec![i("b"), i("c")]), i("d")]),
            i("e"),
        ]);
        let placed = place(&rung).unwrap();
        let names: Vec<&str> = placed
            .iter()
            .map(|p| p.instruction.mnemonic.as_str())
            .collect();
        assert_eq!(names, ["a", "b", "c", "d", "e"]);
        for (from, to) in [
            ("a", "b"),
            ("a", "c"),
            ("a", "d"),
            ("a", "e"),
            ("b", "c"),
            ("b", "e"),
            ("d", "e"),
        ] {
            assert!(feeds(&placed, from, to), "{from} should feed {to}");
        }
        for (from, to) in [
            ("b", "d"),
            ("d", "b"),
            ("c", "d"),
            ("d", "c"),
            ("c", "b"),
            ("e", "a"),
            ("a", "a"),
        ] {
            assert!(!feeds(&placed, from, to), "{from} should not feed {to}");
        }
        assert_eq!(placed[2].path, vec![1, 0, 1]);
        assert_eq!(placed[4].path, vec![2]);
    }

    #[test]
    fn sub_rungs_feed_their_box_and_not_each_other() {
        let flip_flop = Instruction::new("Rs")
            .with_operand(Operand::power("s", i("set")))
            .with_operand(Operand::power("r", i("reset")));
        let rung = Node::series(vec![i("before"), flip_flop.into(), i("after")]);
        let placed = place(&rung).unwrap();
        assert!(feeds(&placed, "set", "Rs") && feeds(&placed, "reset", "Rs"));
        assert!(feeds(&placed, "set", "after") && feeds(&placed, "before", "set"));
        assert!(!feeds(&placed, "set", "reset") && !feeds(&placed, "reset", "set"));
        // Sub-rung instructions are addressed as their box.
        assert_eq!(placed[1].path, vec![1]);
        assert_eq!(placed[3].path, vec![1]);
    }

    #[test]
    fn a_tree_too_deep_is_refused_not_overflowed() {
        let mut node = i("x");
        for _ in 0..(MAX_WALK_DEPTH + 50) {
            node = Node::series(vec![node]);
        }
        assert!(place(&node).is_none());
        // Dropping a very deep tree recurses too; this one is shallow enough.
        let mut fine = i("x");
        for _ in 0..(MAX_WALK_DEPTH - 5) {
            fine = Node::parallel(vec![fine]);
        }
        assert_eq!(place(&fine).unwrap().len(), 1);
    }
}
