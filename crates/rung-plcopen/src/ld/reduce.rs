//! Step 5 of the ladder conversion: reduce a two-terminal graph whose edges
//! are ladder elements to one series/parallel tree.
//!
//! Two rules are applied until neither fits:
//!
//! * **Parallel**: two edges between the same two nodes become one edge
//!   holding a parallel branch.
//! * **Series**: a node (other than the two terminals) with exactly one edge
//!   in and one edge out disappears, and its two edges become one edge
//!   holding a series.
//!
//! A graph is series/parallel exactly when this ends with a single edge from
//! the source to the sink. Anything else (a bridge, a loop, a part that leads
//! nowhere) is reported as [`Stuck`], and the caller keeps the network as an
//! opaque block.
//!
//! The work is near linear in the number of edges: every step removes an
//! edge, nodes are revisited only when one of their edges changed, and lists
//! are joined smaller into larger.

use rung_model::MAX_NODE_DEPTH;
use std::collections::{BTreeSet, HashMap, VecDeque};

/// A tree under construction. `depth` is what `rung_model::Node::depth` will
/// say about the finished node; `key` orders parallel legs top to bottom.
#[derive(Debug)]
pub(crate) struct Tree {
    pub shape: Shape,
    pub depth: usize,
    pub key: (i64, usize),
}

#[derive(Debug)]
pub(crate) enum Shape {
    /// One ladder element, by the caller's own numbering.
    Leaf(usize),
    Series(VecDeque<Tree>),
    Parallel(Vec<Tree>),
}

impl Tree {
    /// A plain wire.
    pub(crate) fn wire() -> Self {
        Tree {
            shape: Shape::Series(VecDeque::new()),
            depth: 1,
            key: (0, 0),
        }
    }
}

/// Why a graph could not be reduced.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stuck {
    /// An element starts and ends on the same node: it is bridged by a wire.
    Bridged,
    /// The rules ran out before one edge was left.
    NotSeriesParallel,
    /// The tree would nest deeper than the model allows.
    TooDeep,
}

fn series(a: Tree, b: Tree) -> Tree {
    let key = a.key;
    let (mut left, left_depth) = open_series(a);
    let (mut right, right_depth) = open_series(b);
    let items = if left.len() >= right.len() {
        left.extend(right);
        left
    } else {
        while let Some(item) = left.pop_back() {
            right.push_front(item);
        }
        right
    };
    Tree {
        shape: Shape::Series(items),
        depth: 1 + left_depth.max(right_depth),
        key,
    }
}

/// The children of a series (or the tree itself as the only child) and the
/// deepest child.
fn open_series(tree: Tree) -> (VecDeque<Tree>, usize) {
    match tree.shape {
        Shape::Series(items) => (items, tree.depth.saturating_sub(1)),
        shape => {
            let depth = tree.depth;
            (
                VecDeque::from([Tree {
                    shape,
                    depth,
                    key: tree.key,
                }]),
                depth,
            )
        }
    }
}

fn parallel(a: Tree, b: Tree) -> Tree {
    let key = a.key.min(b.key);
    let (mut first, first_depth) = open_parallel(a);
    let (mut second, second_depth) = open_parallel(b);
    if first.len() < second.len() {
        std::mem::swap(&mut first, &mut second);
    }
    first.append(&mut second);
    Tree {
        shape: Shape::Parallel(first),
        depth: 1 + first_depth.max(second_depth),
        key,
    }
}

fn open_parallel(tree: Tree) -> (Vec<Tree>, usize) {
    match tree.shape {
        // An edge holding a parallel branch was built between these same two
        // nodes, so its legs and the new leg share both rails: one branch.
        Shape::Parallel(legs) => (legs, tree.depth.saturating_sub(1)),
        shape => {
            let depth = tree.depth;
            (
                vec![Tree {
                    shape,
                    depth,
                    key: tree.key,
                }],
                depth,
            )
        }
    }
}

struct Graph {
    edges: Vec<Option<(usize, usize, Tree)>>,
    by_ends: HashMap<(usize, usize), usize>,
    into: HashMap<usize, BTreeSet<usize>>,
    out_of: HashMap<usize, BTreeSet<usize>>,
    revisit: Vec<usize>,
}

impl Graph {
    fn add(&mut self, from: usize, to: usize, tree: Tree) -> Result<(), Stuck> {
        if from == to {
            return Err(Stuck::Bridged);
        }
        if let Some(existing) = self.by_ends.get(&(from, to)).copied() {
            let Some(slot) = self.edges.get_mut(existing) else {
                return Err(Stuck::NotSeriesParallel);
            };
            let Some((_, _, old)) = slot.take() else {
                return Err(Stuck::NotSeriesParallel);
            };
            let merged = parallel(old, tree);
            if merged.depth >= MAX_NODE_DEPTH {
                return Err(Stuck::TooDeep);
            }
            *slot = Some((from, to, merged));
        } else {
            if tree.depth >= MAX_NODE_DEPTH {
                return Err(Stuck::TooDeep);
            }
            let id = self.edges.len();
            self.edges.push(Some((from, to, tree)));
            self.by_ends.insert((from, to), id);
            self.out_of.entry(from).or_default().insert(id);
            self.into.entry(to).or_default().insert(id);
        }
        self.revisit.push(from);
        self.revisit.push(to);
        Ok(())
    }

    /// The only edge in `set`, when there is exactly one.
    fn only(set: Option<&BTreeSet<usize>>) -> Option<usize> {
        let set = set?;
        if set.len() == 1 {
            set.iter().next().copied()
        } else {
            None
        }
    }

    fn take(&mut self, id: usize) -> Option<(usize, usize, Tree)> {
        let (from, to, tree) = self.edges.get_mut(id)?.take()?;
        self.by_ends.remove(&(from, to));
        if let Some(set) = self.out_of.get_mut(&from) {
            set.remove(&id);
        }
        if let Some(set) = self.into.get_mut(&to) {
            set.remove(&id);
        }
        Some((from, to, tree))
    }
}

/// Reduces `edges` (from node, to node, element) to one tree from `source`
/// to `sink`. No edges at all is a plain wire when the two terminals are the
/// same node.
pub(crate) fn reduce(
    edges: Vec<(usize, usize, Tree)>,
    source: usize,
    sink: usize,
) -> Result<Tree, Stuck> {
    if edges.is_empty() {
        return if source == sink {
            Ok(Tree::wire())
        } else {
            Err(Stuck::NotSeriesParallel)
        };
    }
    if source == sink {
        return Err(Stuck::Bridged);
    }
    let mut graph = Graph {
        edges: Vec::with_capacity(edges.len()),
        by_ends: HashMap::new(),
        into: HashMap::new(),
        out_of: HashMap::new(),
        revisit: Vec::new(),
    };
    for (from, to, tree) in edges {
        graph.add(from, to, tree)?;
    }
    while let Some(node) = graph.revisit.pop() {
        if node == source || node == sink {
            continue;
        }
        let (Some(incoming), Some(outgoing)) = (
            Graph::only(graph.into.get(&node)),
            Graph::only(graph.out_of.get(&node)),
        ) else {
            continue;
        };
        let (Some((from, _, first)), Some((_, to, second))) =
            (graph.take(incoming), graph.take(outgoing))
        else {
            return Err(Stuck::NotSeriesParallel);
        };
        // Two edges in a row that end where they began are a loop, not an
        // element bridged by a wire.
        graph
            .add(from, to, series(first, second))
            .map_err(|stuck| match stuck {
                Stuck::Bridged => Stuck::NotSeriesParallel,
                other => other,
            })?;
    }
    if graph.by_ends.len() != 1 {
        return Err(Stuck::NotSeriesParallel);
    }
    let last = graph
        .by_ends
        .get(&(source, sink))
        .copied()
        .ok_or(Stuck::NotSeriesParallel)?;
    match graph.take(last) {
        Some((_, _, tree)) => Ok(tree),
        None => Err(Stuck::NotSeriesParallel),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(n: usize) -> Tree {
        Tree {
            shape: Shape::Leaf(n),
            depth: 1,
            key: (0, n),
        }
    }

    /// The tree as text: `(a b)` series, `[a|b]` parallel with legs by key.
    fn show(tree: &Tree) -> String {
        match &tree.shape {
            Shape::Leaf(n) => n.to_string(),
            Shape::Series(items) => {
                format!("({})", items.iter().map(show).collect::<Vec<_>>().join(" "))
            }
            Shape::Parallel(legs) => {
                let mut legs: Vec<&Tree> = legs.iter().collect();
                legs.sort_by_key(|leg| leg.key);
                format!(
                    "[{}]",
                    legs.iter().map(|l| show(l)).collect::<Vec<_>>().join("|")
                )
            }
        }
    }

    fn run(edges: &[(usize, usize, usize)], source: usize, sink: usize) -> Result<String, Stuck> {
        let edges = edges.iter().map(|(f, t, n)| (*f, *t, leaf(*n))).collect();
        reduce(edges, source, sink).map(|tree| show(&tree))
    }

    #[test]
    fn a_chain_is_a_flat_series() {
        assert_eq!(
            run(&[(0, 2, 1), (2, 3, 2), (3, 4, 3), (4, 1, 4)], 0, 1),
            Ok("(1 2 3 4)".into())
        );
        // The same chain given backwards.
        assert_eq!(
            run(&[(4, 1, 4), (3, 4, 3), (2, 3, 2), (0, 2, 1)], 0, 1),
            Ok("(1 2 3 4)".into())
        );
    }

    #[test]
    fn a_seal_in_is_parallel_then_series() {
        assert_eq!(
            run(&[(0, 2, 1), (0, 2, 2), (2, 3, 3), (3, 1, 4)], 0, 1),
            Ok("([1|2] 3 4)".into())
        );
    }

    #[test]
    fn three_legs_make_one_branch() {
        assert_eq!(
            run(&[(0, 1, 3), (0, 1, 1), (0, 1, 2)], 0, 1),
            Ok("[1|2|3]".into())
        );
    }

    #[test]
    fn nested_branches_keep_their_nesting() {
        // 1 in series with ( 2 parallel to (3 then [4|5]) ).
        let edges = [(0, 2, 1), (2, 1, 2), (2, 3, 3), (3, 1, 4), (3, 1, 5)];
        assert_eq!(run(&edges, 0, 1), Ok("(1 [2|(3 [4|5])])".into()));
    }

    #[test]
    fn a_bridge_is_not_series_parallel() {
        // Wheatstone bridge: 5 joins the middles of two legs.
        let edges = [(0, 2, 1), (0, 3, 2), (2, 1, 3), (3, 1, 4), (2, 3, 5)];
        assert_eq!(run(&edges, 0, 1), Err(Stuck::NotSeriesParallel));
    }

    #[test]
    fn a_dead_end_and_a_loop_are_refused() {
        assert_eq!(
            run(&[(0, 1, 1), (0, 2, 2)], 0, 1),
            Err(Stuck::NotSeriesParallel)
        );
        assert_eq!(
            run(&[(0, 1, 1), (2, 3, 2), (3, 2, 3)], 0, 1),
            Err(Stuck::NotSeriesParallel)
        );
        assert_eq!(
            run(&[(0, 2, 1), (2, 2, 2), (2, 1, 3)], 0, 1),
            Err(Stuck::Bridged)
        );
        assert_eq!(run(&[(0, 1, 1)], 0, 0), Err(Stuck::Bridged));
    }

    #[test]
    fn no_edges_is_a_wire_only_between_the_same_node() {
        assert_eq!(run(&[], 0, 0), Ok("()".into()));
        assert_eq!(run(&[], 0, 1), Err(Stuck::NotSeriesParallel));
    }

    #[test]
    fn deep_nesting_is_refused_not_built() {
        // series(parallel(series(parallel(...)))) nested 200 times.
        let mut edges = Vec::new();
        let mut next_leaf = 0;
        let mut from = 0;
        for mid in 2..202 {
            // from -> mid by a leaf, then two legs from mid: one straight to
            // the sink, one continuing the pattern.
            edges.push((from, mid, next_leaf));
            edges.push((mid, 1, next_leaf + 1));
            next_leaf += 2;
            from = mid;
        }
        edges.push((from, 1, next_leaf));
        assert_eq!(run(&edges, 0, 1), Err(Stuck::TooDeep));
    }

    #[test]
    fn a_long_chain_is_quick() {
        let n = 50_000;
        let mut edges: Vec<(usize, usize, Tree)> = Vec::new();
        for i in 0..n {
            let from = if i == 0 { 0 } else { i + 1 };
            let to = if i == n - 1 { 1 } else { i + 2 };
            edges.push((from, to, leaf(i)));
        }
        let tree = reduce(edges, 0, 1).unwrap();
        assert_eq!(tree.depth, 2);
        match tree.shape {
            Shape::Series(items) => {
                assert_eq!(items.len(), n);
                assert!(items
                    .iter()
                    .enumerate()
                    .all(|(i, t)| matches!(t.shape, Shape::Leaf(l) if l == i)));
            }
            _ => panic!("expected a series"),
        }
    }
}
