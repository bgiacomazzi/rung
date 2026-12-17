//! Steps 4 and 5 of the ladder conversion for one network: tie element
//! outputs into wire nets, check that the nets tell the truth about the
//! wiring, and reduce each circuit to a tree.

use super::circuit::{not_series_parallel, unrecognised, Circuit, Failure};
use super::reduce::{self, Shape, Stuck, Tree};
use rung_model::MAX_NODE_DEPTH;
use std::collections::{HashMap, HashSet};

/// The terminal every left power rail is.
pub(super) const SOURCE: usize = 0;
/// The terminal where the network ends.
pub(super) const SINK: usize = 1;
/// The terminal number of a part's output.
pub(super) fn output_of(part: usize) -> usize {
    part + 2
}

/// Disjoint sets of terminals: union by size with path halving, so a
/// hostile wiring order cannot make lookups slow.
struct Sets {
    parent: Vec<usize>,
    size: Vec<usize>,
}

impl Sets {
    fn new(terminals: usize) -> Self {
        Sets {
            parent: (0..terminals).collect(),
            size: vec![1; terminals],
        }
    }

    fn find(&mut self, terminal: usize) -> usize {
        let mut at = terminal;
        loop {
            let Some(parent) = self.parent.get(at).copied() else {
                return at;
            };
            if parent == at {
                return at;
            }
            let grandparent = self.parent.get(parent).copied().unwrap_or(parent);
            if let Some(slot) = self.parent.get_mut(at) {
                *slot = grandparent;
            }
            at = grandparent;
        }
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        let size_of = |sets: &Sets, root: usize| sets.size.get(root).copied().unwrap_or(1);
        let (root, child) = if size_of(self, a) >= size_of(self, b) {
            (a, b)
        } else {
            (b, a)
        };
        let total = size_of(self, a).saturating_add(size_of(self, b));
        if let Some(slot) = self.parent.get_mut(child) {
            *slot = root;
        }
        if let Some(slot) = self.size.get_mut(root) {
            *slot = total;
        }
    }
}

/// The net each terminal belongs to, once all ties are made.
pub(super) struct Nets {
    net_of: Vec<usize>,
}

impl Nets {
    fn of(&self, terminal: usize) -> usize {
        self.net_of.get(terminal).copied().unwrap_or(terminal)
    }
}

impl Circuit<'_, '_, '_> {
    /// Step 4: ties outputs that share a pin into nets, sends loose ends to
    /// the sink, and checks that every pin is fed by its whole net.
    pub(super) fn tie_nets(
        &self,
        feeds_right_rail: &dyn Fn(usize) -> bool,
    ) -> Result<Nets, Failure> {
        let terminals = self.parts.len() + 2;
        let mut sets = Sets::new(terminals);
        let mut consumed = vec![false; self.parts.len()];
        let pins = || {
            self.parts
                .iter()
                .flat_map(|part| std::iter::once(&part.main).chain(part.sides.iter()))
        };
        for pin in pins() {
            for terminal in pin {
                if let Some(first) = pin.first() {
                    sets.union(*first, *terminal);
                }
                if let Some(slot) = terminal
                    .checked_sub(2)
                    .and_then(|part| consumed.get_mut(part))
                {
                    *slot = true;
                }
            }
        }
        for (number, part) in self.parts.iter().enumerate() {
            let loose = !consumed.get(number).copied().unwrap_or(false);
            if part.has_output && (loose || feeds_right_rail(part.element)) {
                sets.union(output_of(number), SINK);
            }
        }
        let nets = Nets {
            net_of: (0..terminals).map(|terminal| sets.find(terminal)).collect(),
        };

        // How many producers each net has: the rail counts as one.
        let mut producers: HashMap<usize, usize> = HashMap::new();
        *producers.entry(nets.of(SOURCE)).or_default() += 1;
        for (number, part) in self.parts.iter().enumerate() {
            if part.has_output {
                *producers.entry(nets.of(output_of(number))).or_default() += 1;
            }
        }
        let sink = nets.of(SINK);
        for pin in pins() {
            let Some(first) = pin.first() else {
                return Err(unrecognised(
                    "A box input in this network is wired to nothing.",
                ));
            };
            let net = nets.of(*first);
            if net == sink {
                return Err(not_series_parallel(
                    "An element in this network both ends the rung and feeds further elements.",
                ));
            }
            // `pin` lists each producer once, so equal counts mean equal sets.
            if producers.get(&net).copied().unwrap_or(0) != pin.len() {
                return Err(not_series_parallel(
                    "Branches in this network share an element without sharing all of their wiring (a cross-link), which cannot be written as series and parallel branches.",
                ));
            }
        }
        Ok(nets)
    }
}

/// Step 5 for a whole network: one circuit ending on the sink, plus one for
/// each extra power input of a block.
pub(super) struct Solver<'c, 'a, 'd, 'i> {
    circuit: &'c mut Circuit<'a, 'd, 'i>,
    nets: Nets,
    /// For each net, the parts whose output ends on it.
    ending_on: HashMap<usize, Vec<usize>>,
    /// The net each part starts on and the net it ends on.
    ends: Vec<(usize, usize)>,
    /// Parts already placed in a circuit. No part may be in two.
    claimed: Vec<bool>,
}

impl<'c, 'a, 'd, 'i> Solver<'c, 'a, 'd, 'i> {
    pub(super) fn new(circuit: &'c mut Circuit<'a, 'd, 'i>, nets: Nets) -> Self {
        let mut ending_on: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut ends = Vec::with_capacity(circuit.parts.len());
        for (number, part) in circuit.parts.iter().enumerate() {
            let from = part
                .main
                .first()
                .map(|terminal| nets.of(*terminal))
                .unwrap_or(SOURCE);
            let to = if part.has_output {
                nets.of(output_of(number))
            } else {
                nets.of(SINK)
            };
            ending_on.entry(to).or_default().push(number);
            ends.push((from, to));
        }
        let claimed = vec![false; circuit.parts.len()];
        Solver {
            circuit,
            nets,
            ending_on,
            ends,
            claimed,
        }
    }

    /// The tree of the whole network.
    pub(super) fn solve(mut self) -> Result<Tree, Failure> {
        let sink = self.nets.of(SINK);
        let tree = self.solve_towards(sink, 1)?;
        if self.claimed.iter().all(|claimed| *claimed) {
            Ok(tree)
        } else {
            Err(not_series_parallel(
                "Part of this network is wired in a loop or does not lead to the end of the rung.",
            ))
        }
    }

    /// The tree of everything between the source and the net `target`.
    /// `level` counts how many block pins deep this circuit sits.
    fn solve_towards(&mut self, target: usize, level: usize) -> Result<Tree, Failure> {
        if level >= MAX_NODE_DEPTH {
            return Err(Stuck::TooDeep.into());
        }
        let source = self.nets.of(SOURCE);
        // Walk back from the target over every part that leads to it.
        let mut members: Vec<usize> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::from([target]);
        let mut pending = vec![target];
        while let Some(net) = pending.pop() {
            if net == source {
                continue;
            }
            for part in self.ending_on.get(&net).map(Vec::as_slice).unwrap_or(&[]) {
                match self.claimed.get_mut(*part) {
                    Some(claimed) if !*claimed => *claimed = true,
                    _ => {
                        return Err(not_series_parallel(
                            "An element in this network feeds both the rung and a separate box input, which cannot be written as series and parallel branches.",
                        ))
                    }
                }
                members.push(*part);
                if let Some((from, _)) = self.ends.get(*part) {
                    if seen.insert(*from) {
                        pending.push(*from);
                    }
                }
            }
        }
        members.sort_unstable();

        let mut edges = Vec::with_capacity(members.len());
        for part in members {
            let depth = self.solve_side_inputs(part, level)?;
            let Some((from, to)) = self.ends.get(part).copied() else {
                continue;
            };
            edges.push((
                from,
                to,
                Tree {
                    shape: Shape::Leaf(part),
                    depth,
                    key: self.circuit.drawing_key(part),
                },
            ));
        }
        Ok(reduce::reduce(edges, source, target)?)
    }

    /// Builds the sub-rung on each extra power input of a block and stores
    /// it on the part. Returns the depth of the finished instruction as
    /// `rung_model::Node::depth` counts it.
    fn solve_side_inputs(&mut self, part: usize, level: usize) -> Result<usize, Failure> {
        let side_count = self
            .circuit
            .parts
            .get(part)
            .map(|p| p.sides.len())
            .unwrap_or(0);
        let mut depth = 1;
        for side in 0..side_count {
            let first = self
                .circuit
                .parts
                .get(part)
                .and_then(|p| p.sides.get(side))
                .and_then(|pin| pin.first());
            let Some(first) = first.copied() else {
                continue;
            };
            let tree = self.solve_towards(self.nets.of(first), level + 1)?;
            depth = depth.max(1 + tree.depth);
            let node = self.circuit.build_node(tree);
            if let Some(slot) = self
                .circuit
                .parts
                .get_mut(part)
                .and_then(|p| p.side_nodes.get_mut(side))
            {
                *slot = Some(node);
            }
        }
        Ok(depth)
    }
}
