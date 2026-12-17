//! Comparing two rungs from the inside: which instructions were kept, added,
//! removed or changed.
//!
//! The aim is a result that is stable and obvious to look at, not the
//! smallest possible edit. The method:
//!
//! 1. Look at both trees in their tidy form: a series inside a series is one
//!    series, a parallel with one leg is that leg.
//! 2. Walk top-down. The children of two series (or the legs of two
//!    parallels) are aligned on the text of their subtrees with the same
//!    routine that aligns rungs.
//! 3. What is left between two aligned children is paired up in order: the
//!    same instruction with different operands is "changed"; one instruction
//!    in the place of another is "replaced"; two branches of the same kind
//!    are compared from the inside; anything else is removed and added.
//! 4. One special case, the commonest edit on a plant floor: a new branch
//!    around existing logic. When what was there before is exactly one leg of
//!    a new parallel, only the other legs are marked as added (and the same
//!    the other way round when a branch is taken out).
//!
//! Every node ends in exactly one state. The same alignment gives the marks
//! for the side-by-side drawing, the merged tree for the in-place drawing,
//! and the events the sentences are written from.

use crate::names;
use crate::seq;
use crate::types::{ChangedFrom, MarkState, NodeMark};
use rung_model::{canonical, Instruction, Node, NodePath, Role};

/// Above this many (old x new) children between two aligned ones, pairing is
/// skipped and they are reported as removed and added.
const GAP_LIMIT: usize = 4_096;

/// Two branches are compared from the inside when at least this share of
/// their mnemonics and operands is common.
const BRANCH_SIMILARITY: f32 = 0.3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Series,
    Parallel,
    Leaf,
}

/// A node of the tidy form of a rung, pointing back into the real tree.
struct View<'a> {
    kind: Kind,
    /// Path, in the real tree, of the outermost node this view stands for.
    path: NodePath,
    /// That outermost node.
    node: &'a Node,
    leaf: Option<&'a Instruction>,
    children: Vec<View<'a>>,
    /// Canonical text of the tidy subtree; equal keys mean equal logic.
    key: String,
}

fn child_path(path: &[u32], index: usize) -> NodePath {
    let mut out = path.to_vec();
    out.push(u32::try_from(index).unwrap_or(u32::MAX));
    out
}

fn view(node: &Node, path: NodePath) -> View<'_> {
    match node {
        Node::Instruction(instruction) => View {
            kind: Kind::Leaf,
            path,
            node,
            leaf: Some(instruction),
            children: Vec::new(),
            key: canonical::node_text(node),
        },
        Node::Parallel(legs) => {
            if let [only] = legs.as_slice() {
                let mut inner = view(only, child_path(&path, 0));
                inner.path = path;
                inner.node = node;
                return inner;
            }
            let children: Vec<View<'_>> = legs
                .iter()
                .enumerate()
                .map(|(index, leg)| view(leg, child_path(&path, index)))
                .collect();
            let keys: Vec<&str> = children.iter().map(|child| child.key.as_str()).collect();
            let key = format!("[{}]", keys.join(","));
            View {
                kind: Kind::Parallel,
                path,
                node,
                leaf: None,
                children,
                key,
            }
        }
        Node::Series(children) => {
            let mut flat = Vec::new();
            flatten(children, &path, &mut flat);
            if flat.len() == 1 {
                if let Some(mut only) = flat.pop() {
                    only.path = path;
                    only.node = node;
                    return only;
                }
            }
            let keys: Vec<&str> = flat.iter().map(|child| child.key.as_str()).collect();
            let key = keys.join(" ");
            View {
                kind: Kind::Series,
                path,
                node,
                leaf: None,
                children: flat,
                key,
            }
        }
    }
}

fn flatten<'a>(children: &'a [Node], path: &[u32], out: &mut Vec<View<'a>>) {
    for (index, child) in children.iter().enumerate() {
        let inner = view(child, child_path(path, index));
        if inner.kind == Kind::Series {
            out.extend(inner.children);
        } else {
            out.push(inner);
        }
    }
}

/// A view as the items of a series: its children when it is one, itself otherwise.
fn items<'v, 'a>(view: &'v View<'a>) -> &'v [View<'a>] {
    if view.kind == Kind::Series {
        &view.children
    } else {
        std::slice::from_ref(view)
    }
}

/// One entry of the aligned form of two rungs.
enum Aligned<'v, 'a> {
    /// The same on both sides. In a branch that was wrapped around existing
    /// logic only the side that has the branch is given.
    Kept {
        old: Option<&'v View<'a>>,
        new: Option<&'v View<'a>>,
    },
    /// The same instruction with different operands or modifiers.
    Changed {
        old: &'v View<'a>,
        new: &'v View<'a>,
    },
    /// One instruction in the place of another.
    Replaced {
        old: &'v View<'a>,
        new: &'v View<'a>,
    },
    /// Only in the new rung.
    Added(&'v View<'a>),
    /// Only in the old rung.
    Removed(&'v View<'a>),
    /// A series or parallel whose children are aligned in turn. The group
    /// may exist on one side only: a branch wrapped around existing logic,
    /// or taken away from around it.
    Group {
        parallel: bool,
        children: Vec<Aligned<'v, 'a>>,
    },
}

fn align_children<'v, 'a>(
    parallel: bool,
    olds: &'v [View<'a>],
    news: &'v [View<'a>],
) -> Vec<Aligned<'v, 'a>> {
    let old_keys: Vec<&str> = olds.iter().map(|v| v.key.as_str()).collect();
    let new_keys: Vec<&str> = news.iter().map(|v| v.key.as_str()).collect();
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (mi, mj) in seq::matches(&old_keys, &new_keys) {
        align_gap(parallel, &olds[i..mi], &news[j..mj], &mut out);
        out.push(Aligned::Kept {
            old: Some(&olds[mi]),
            new: Some(&news[mj]),
        });
        i = mi + 1;
        j = mj + 1;
    }
    align_gap(parallel, &olds[i..], &news[j..], &mut out);
    out
}

fn align_gap<'v, 'a>(
    parallel: bool,
    olds: &'v [View<'a>],
    news: &'v [View<'a>],
    out: &mut Vec<Aligned<'v, 'a>>,
) {
    if olds.is_empty() || news.is_empty() || olds.len().saturating_mul(news.len()) > GAP_LIMIT {
        out.extend(olds.iter().map(Aligned::Removed));
        out.extend(news.iter().map(Aligned::Added));
        return;
    }
    if !parallel {
        if let Some(wrap) = find_wrap(olds, news) {
            let (branch_at, leg_at, run_start, run_len) =
                (wrap.branch, wrap.leg, wrap.start, wrap.len);
            if wrap.new_has_branch {
                align_gap(parallel, &olds[..run_start], &news[..branch_at], out);
                let children = news[branch_at]
                    .children
                    .iter()
                    .enumerate()
                    .map(|(index, leg)| {
                        if index == leg_at {
                            Aligned::Kept {
                                old: None,
                                new: Some(leg),
                            }
                        } else {
                            Aligned::Added(leg)
                        }
                    })
                    .collect();
                out.push(Aligned::Group {
                    parallel: true,
                    children,
                });
                align_gap(
                    parallel,
                    &olds[run_start + run_len..],
                    &news[branch_at + 1..],
                    out,
                );
            } else {
                align_gap(parallel, &olds[..branch_at], &news[..run_start], out);
                let children = olds[branch_at]
                    .children
                    .iter()
                    .enumerate()
                    .map(|(index, leg)| {
                        if index == leg_at {
                            Aligned::Kept {
                                old: Some(leg),
                                new: None,
                            }
                        } else {
                            Aligned::Removed(leg)
                        }
                    })
                    .collect();
                out.push(Aligned::Group {
                    parallel: true,
                    children,
                });
                align_gap(
                    parallel,
                    &olds[branch_at + 1..],
                    &news[run_start + run_len..],
                    out,
                );
            }
            return;
        }
    }
    pair_gap(parallel, olds, news, out);
}

/// A parallel on one side, one of whose legs is exactly a run of children on
/// the other side.
struct Wrap {
    new_has_branch: bool,
    /// Index of the parallel among its side's children.
    branch: usize,
    /// Which of its legs is the existing logic.
    leg: usize,
    /// Where the run starts among the other side's children, and its length.
    start: usize,
    len: usize,
}

fn find_wrap(olds: &[View<'_>], news: &[View<'_>]) -> Option<Wrap> {
    let search =
        |branches: &[View<'_>], others: &[View<'_>]| -> Option<(usize, usize, usize, usize)> {
            for (branch_at, branch) in branches.iter().enumerate() {
                if branch.kind != Kind::Parallel {
                    continue;
                }
                for (leg_at, leg) in branch.children.iter().enumerate() {
                    let run = items(leg);
                    if run.is_empty() || run.len() > others.len() {
                        continue;
                    }
                    for start in 0..=others.len() - run.len() {
                        let same = run
                            .iter()
                            .zip(&others[start..])
                            .all(|(a, b)| a.key == b.key);
                        if same {
                            return Some((branch_at, leg_at, start, run.len()));
                        }
                    }
                }
            }
            None
        };
    let wrap =
        |new_has_branch: bool, (branch, leg, start, len): (usize, usize, usize, usize)| Wrap {
            new_has_branch,
            branch,
            leg,
            start,
            len,
        };
    match (search(news, olds), search(olds, news)) {
        (Some(added), None) => Some(wrap(true, added)),
        (None, Some(removed)) => Some(wrap(false, removed)),
        (None, None) => None,
        // A branch on each side with a leg that is found on the other. The
        // one that is taken is chosen by content, so comparing the files the
        // other way round takes the same one.
        (Some(added), Some(removed)) => match news[added.0].key.cmp(&olds[removed.0].key) {
            std::cmp::Ordering::Greater => Some(wrap(true, added)),
            std::cmp::Ordering::Less => Some(wrap(false, removed)),
            std::cmp::Ordering::Equal => None,
        },
    }
}

/// Pairs what is left between two aligned children, in order, by how alike
/// they are.
fn pair_gap<'v, 'a>(
    parallel: bool,
    olds: &'v [View<'a>],
    news: &'v [View<'a>],
    out: &mut Vec<Aligned<'v, 'a>>,
) {
    let (rows, cols) = (olds.len(), news.len());
    let mut scores = vec![0f32; rows * cols];
    for (i, old) in olds.iter().enumerate() {
        for (j, new) in news.iter().enumerate() {
            scores[i * cols + j] = pair_score(parallel, old, new);
        }
    }
    // best[i][j]: the best total over olds[i..] and news[j..].
    let width = cols + 1;
    let mut best = vec![0f32; (rows + 1) * width];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            let mut value = best[(i + 1) * width + j].max(best[i * width + j + 1]);
            let score = scores[i * cols + j];
            if score > 0.0 {
                value = value.max(score + best[(i + 1) * width + j + 1]);
            }
            best[i * width + j] = value;
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < rows && j < cols {
        let score = scores[i * cols + j];
        let here = best[i * width + j];
        if score > 0.0 && here == score + best[(i + 1) * width + j + 1] {
            out.push(pair(parallel, &olds[i], &news[j]));
            i += 1;
            j += 1;
        } else if here == best[(i + 1) * width + j]
            && !(here == best[i * width + j + 1] && sorts_after(&olds[i..], &news[j..]))
        {
            out.push(Aligned::Removed(&olds[i]));
            i += 1;
        } else {
            out.push(Aligned::Added(&news[j]));
            j += 1;
        }
    }
    out.extend(olds[i..].iter().map(Aligned::Removed));
    out.extend(news[j..].iter().map(Aligned::Added));
}

/// True when the content of `olds` sorts after that of `news`. Where leaving
/// out a child of either side is as good, the side is chosen by this, so
/// comparing the files the other way round leaves out the same child.
fn sorts_after(olds: &[View<'_>], news: &[View<'_>]) -> bool {
    olds.iter()
        .map(|view| &view.key)
        .gt(news.iter().map(|view| &view.key))
}

/// How well two children pair up; zero when they should not be paired.
fn pair_score(parallel: bool, old: &View<'_>, new: &View<'_>) -> f32 {
    match (old.leaf, new.leaf) {
        (Some(a), Some(b)) => leaf_score(a, b),
        _ => {
            let same_kind = old.kind == Kind::Parallel && new.kind == Kind::Parallel;
            // Two legs of a parallel are both series, even when one of them
            // is a single instruction.
            let both_legs = parallel && old.kind != Kind::Parallel && new.kind != Kind::Parallel;
            if !(same_kind || both_legs) {
                return 0.0;
            }
            let shared = similarity(old.node, new.node);
            if shared >= BRANCH_SIMILARITY {
                shared
            } else {
                0.0
            }
        }
    }
}

fn leaf_score(old: &Instruction, new: &Instruction) -> f32 {
    let texts = |i: &Instruction| -> Vec<String> {
        let mut out: Vec<String> = i
            .operands
            .iter()
            .map(|o| names::value_text(&o.value))
            .collect();
        out.extend(i.instance.clone());
        out.retain(|text| !text.is_empty() && text != "?");
        out
    };
    let (a, mut b) = (texts(old), texts(new));
    let most = a.len().max(b.len()).max(1);
    // Each text counts once: the score is the same read from either side.
    let mut shared = 0;
    for text in &a {
        if let Some(at) = b.iter().position(|other| other == text) {
            b.swap_remove(at);
            shared += 1;
        }
    }
    let overlap = shared as f32 / most as f32;
    if names::key(old) == names::key(new) {
        return 2.0 + overlap;
    }
    if shared > 0 {
        return 1.0 + overlap;
    }
    let condition = |i: &Instruction| i.role == Role::Condition;
    if condition(old) == condition(new) {
        return 0.5;
    }
    0.0
}

/// Share of mnemonics and operand texts two subtrees have in common, 0 to 1.
fn similarity(old: &Node, new: &Node) -> f32 {
    let tokens = |node: &Node| -> Vec<String> {
        let mut out = Vec::new();
        for instruction in node.instructions() {
            out.push(names::key(instruction));
            out.extend(instruction.instance.clone());
            out.extend(
                instruction
                    .operands
                    .iter()
                    .map(|o| names::value_text(&o.value)),
            );
        }
        out
    };
    let (a, mut b) = (tokens(old), tokens(new));
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    let mut shared = 0;
    for token in &a {
        if let Some(at) = b.iter().position(|other| other == token) {
            b.swap_remove(at);
            shared += 1;
        }
    }
    (2 * shared) as f32 / total as f32
}

fn pair<'v, 'a>(parallel: bool, old: &'v View<'a>, new: &'v View<'a>) -> Aligned<'v, 'a> {
    if old.key == new.key {
        return Aligned::Kept {
            old: Some(old),
            new: Some(new),
        };
    }
    match (old.leaf, new.leaf) {
        (Some(a), Some(b)) if names::key(a) == names::key(b) => Aligned::Changed { old, new },
        (Some(_), Some(_)) => Aligned::Replaced { old, new },
        _ if old.kind == Kind::Parallel && new.kind == Kind::Parallel => Aligned::Group {
            parallel: true,
            children: align_children(true, &old.children, &new.children),
        },
        _ => {
            debug_assert!(parallel);
            Aligned::Group {
                parallel: false,
                children: align_children(false, items(old), items(new)),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Marks for the side-by-side drawing
// ---------------------------------------------------------------------------

/// Marks a node and everything inside it, so a drawing can look up any node
/// it draws and find its state.
fn mark_subtree(node: &Node, path: &[u32], state: MarkState, out: &mut Vec<NodeMark>) {
    out.push(NodeMark {
        path: path.to_vec(),
        state,
    });
    for (index, child) in node.children().iter().enumerate() {
        mark_subtree(child, &child_path(path, index), state, out);
    }
}

fn collect_marks(aligned: &[Aligned<'_, '_>], old: &mut Vec<NodeMark>, new: &mut Vec<NodeMark>) {
    for entry in aligned {
        match entry {
            Aligned::Kept { .. } => {}
            Aligned::Changed { old: a, new: b } => {
                mark_subtree(a.node, &a.path, MarkState::Changed, old);
                mark_subtree(b.node, &b.path, MarkState::Changed, new);
            }
            Aligned::Replaced { old: a, new: b } => {
                mark_subtree(a.node, &a.path, MarkState::Removed, old);
                mark_subtree(b.node, &b.path, MarkState::Added, new);
            }
            Aligned::Added(b) => mark_subtree(b.node, &b.path, MarkState::Added, new),
            Aligned::Removed(a) => mark_subtree(a.node, &a.path, MarkState::Removed, old),
            Aligned::Group { children, .. } => collect_marks(children, old, new),
        }
    }
}

// ---------------------------------------------------------------------------
// The merged tree for the in-place drawing
// ---------------------------------------------------------------------------

/// The merged tree of two rungs with its marks.
pub(crate) struct Merged {
    pub tree: Node,
    pub marks: Vec<NodeMark>,
    pub changed_from: Vec<ChangedFrom>,
}

fn merge_children(
    aligned: &[Aligned<'_, '_>],
    parallel: bool,
    path: &[u32],
    merged: &mut Merged,
) -> Vec<Node> {
    let mut nodes: Vec<Node> = Vec::new();
    for entry in aligned {
        let here = child_path(path, nodes.len());
        match entry {
            Aligned::Kept { old, new } => {
                if let Some(kept) = new.or(*old) {
                    nodes.push(kept.node.clone());
                }
            }
            Aligned::Changed { old, new } => {
                mark_subtree(new.node, &here, MarkState::Changed, &mut merged.marks);
                if let Some(instruction) = old.leaf {
                    merged.changed_from.push(ChangedFrom {
                        path: here,
                        old: instruction.clone(),
                    });
                }
                nodes.push(new.node.clone());
            }
            Aligned::Replaced { old, new } if parallel => {
                mark_subtree(old.node, &here, MarkState::Removed, &mut merged.marks);
                nodes.push(old.node.clone());
                let next = child_path(path, nodes.len());
                mark_subtree(new.node, &next, MarkState::Added, &mut merged.marks);
                nodes.push(new.node.clone());
            }
            Aligned::Replaced { old, new } => {
                // In a series the two share one place: old above new.
                mark_subtree(
                    old.node,
                    &child_path(&here, 0),
                    MarkState::Removed,
                    &mut merged.marks,
                );
                mark_subtree(
                    new.node,
                    &child_path(&here, 1),
                    MarkState::Added,
                    &mut merged.marks,
                );
                nodes.push(Node::Parallel(vec![old.node.clone(), new.node.clone()]));
            }
            Aligned::Added(new) => {
                mark_subtree(new.node, &here, MarkState::Added, &mut merged.marks);
                nodes.push(new.node.clone());
            }
            Aligned::Removed(old) => {
                mark_subtree(old.node, &here, MarkState::Removed, &mut merged.marks);
                nodes.push(old.node.clone());
            }
            Aligned::Group {
                parallel: inner,
                children,
                ..
            } => {
                let kids = merge_children(children, *inner, &here, merged);
                nodes.push(if *inner {
                    Node::Parallel(kids)
                } else {
                    Node::Series(kids)
                });
            }
        }
    }
    nodes
}

// ---------------------------------------------------------------------------
// Events for the sentences
// ---------------------------------------------------------------------------

/// One thing that happened inside a rung, in the terms a sentence needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    /// Added on the wire, in series with what was there. `branch` is true
    /// when what was added is itself a parallel branch; `in_leg` when the
    /// series it joined is one leg of a parallel, not the whole rung.
    ///
    /// `shorted` is true when that branch has an empty leg, so power passes
    /// it whatever its other legs hold.
    Added {
        instructions: Vec<Instruction>,
        branch: bool,
        in_leg: bool,
        shorted: bool,
    },
    /// Removed from a series.
    Removed {
        instructions: Vec<Instruction>,
        branch: bool,
        in_leg: bool,
        shorted: bool,
    },
    /// Legs added in parallel with existing logic. `around` holds the legs
    /// that were already there, one list each; an empty list is an empty leg.
    BranchAdded {
        added: Vec<Instruction>,
        around: Vec<Vec<Instruction>>,
    },
    /// Legs in parallel with remaining logic taken away. `around` holds the
    /// legs that remain; `legs` is how many were removed.
    BranchRemoved {
        removed: Vec<Instruction>,
        legs: usize,
        around: Vec<Vec<Instruction>>,
    },
    /// The same instruction with different operands or modifiers.
    Changed { old: Instruction, new: Instruction },
    /// One instruction in the place of another.
    Replaced { old: Instruction, new: Instruction },
}

fn collect_events(aligned: &[Aligned<'_, '_>], parallel: bool, in_leg: bool, out: &mut Vec<Event>) {
    // In a parallel, the legs an added or removed leg sits beside.
    let mut beside: Vec<Vec<Instruction>> = Vec::new();
    if parallel {
        for entry in aligned {
            match entry {
                Aligned::Kept { old, new } => {
                    if let Some(kept) = new.or(*old) {
                        beside.push(names::instructions(kept.node));
                    }
                }
                Aligned::Changed { new, .. } | Aligned::Replaced { new, .. } => {
                    beside.push(names::instructions(new.node));
                }
                Aligned::Group { children, .. } => beside.push(surviving(children)),
                Aligned::Added(_) | Aligned::Removed(_) => {}
            }
        }
    }
    let in_branch = parallel && beside.iter().any(|leg| !leg.is_empty());
    // Legs added or removed together are one event.
    let mut added_legs: Vec<Instruction> = Vec::new();
    let mut removed_legs: Vec<Instruction> = Vec::new();
    let (mut any_added, mut any_removed) = (0usize, 0usize);
    for entry in aligned {
        match entry {
            Aligned::Kept { .. } => {}
            Aligned::Changed { old, new } => {
                if let (Some(a), Some(b)) = (old.leaf, new.leaf) {
                    out.push(Event::Changed {
                        old: a.clone(),
                        new: b.clone(),
                    });
                }
            }
            Aligned::Replaced { old, new } => {
                if let (Some(a), Some(b)) = (old.leaf, new.leaf) {
                    out.push(Event::Replaced {
                        old: a.clone(),
                        new: b.clone(),
                    });
                }
            }
            Aligned::Added(new) if in_branch => {
                any_added += 1;
                added_legs.extend(names::instructions(new.node));
            }
            Aligned::Removed(old) if in_branch => {
                any_removed += 1;
                removed_legs.extend(names::instructions(old.node));
            }
            Aligned::Added(new) => out.push(Event::Added {
                instructions: names::instructions(new.node),
                branch: new.kind == Kind::Parallel,
                in_leg,
                shorted: names::has_empty_leg(new.node),
            }),
            Aligned::Removed(old) => out.push(Event::Removed {
                instructions: names::instructions(old.node),
                branch: old.kind == Kind::Parallel,
                in_leg,
                shorted: names::has_empty_leg(old.node),
            }),
            Aligned::Group {
                parallel: inner,
                children,
                ..
            } => {
                collect_events(children, *inner, in_leg || !*inner, out);
            }
        }
    }
    if any_removed > 0 {
        out.push(Event::BranchRemoved {
            removed: removed_legs,
            legs: any_removed,
            around: beside.clone(),
        });
    }
    if any_added > 0 {
        out.push(Event::BranchAdded {
            added: added_legs,
            around: beside,
        });
    }
}

/// The instructions of the new side of some aligned entries (of the old side
/// where the new side has nothing).
fn surviving(aligned: &[Aligned<'_, '_>]) -> Vec<Instruction> {
    let mut out = Vec::new();
    for entry in aligned {
        match entry {
            Aligned::Kept { old, new } => {
                if let Some(kept) = new.or(*old) {
                    out.extend(names::instructions(kept.node));
                }
            }
            Aligned::Changed { new, .. } | Aligned::Replaced { new, .. } | Aligned::Added(new) => {
                out.extend(names::instructions(new.node));
            }
            Aligned::Removed(_) => {}
            Aligned::Group { children, .. } => out.extend(surviving(children)),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// What comparing two rung trees gives.
pub(crate) struct Alignment {
    /// Marks on the old tree: `Removed` and `Changed`.
    pub old_marks: Vec<NodeMark>,
    /// Marks on the new tree: `Added` and `Changed`.
    pub new_marks: Vec<NodeMark>,
    /// What happened, for the sentence.
    pub events: Vec<Event>,
}

fn with_aligned<R>(old: &Node, new: &Node, then: impl FnOnce(&[Aligned<'_, '_>]) -> R) -> R {
    let old_view = view(old, Vec::new());
    let new_view = view(new, Vec::new());
    let aligned = align_children(false, items(&old_view), items(&new_view));
    then(&aligned)
}

/// Compares two rung trees.
pub(crate) fn align(old: &Node, new: &Node) -> Alignment {
    with_aligned(old, new, |aligned| {
        let mut out = Alignment {
            old_marks: Vec::new(),
            new_marks: Vec::new(),
            events: Vec::new(),
        };
        collect_marks(aligned, &mut out.old_marks, &mut out.new_marks);
        collect_events(aligned, false, false, &mut out.events);
        out
    })
}

/// Builds the in-place tree of two rung trees.
pub(crate) fn merge(old: &Node, new: &Node) -> Merged {
    with_aligned(old, new, |aligned| {
        let mut merged = Merged {
            tree: Node::wire(),
            marks: Vec::new(),
            changed_from: Vec::new(),
        };
        let children = merge_children(aligned, false, &[], &mut merged);
        merged.tree = Node::Series(children);
        merged
    })
}

/// Marks every node of a tree with one state: a rung that is wholly new or gone.
pub(crate) fn mark_all(node: &Node, state: MarkState) -> Vec<NodeMark> {
    let mut out = Vec::new();
    mark_subtree(node, &[], state, &mut out);
    out
}
