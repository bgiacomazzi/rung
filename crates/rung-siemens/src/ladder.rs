//! From a LAD network's wires to a series/parallel tree.
//!
//! The network is treated as a directed graph. The left rail is the source
//! and everything that ends a rung (a coil, the last box, a call) runs into
//! one common sink. Each instruction with one power input is an edge. The OR
//! join (`O`) is a vertex that its inputs run into. The graph is then reduced
//! the classic way until one edge is left:
//!
//! * series: a vertex with one edge in and one edge out is removed and its
//!   two edges become one;
//! * parallel: edges between the same two vertices become one edge holding a
//!   [`Node::Parallel`], legs in pin order at an OR join and in wire order at
//!   a fan-out.
//!
//! A box with several power inputs (an `Rs` flip-flop with `s1` and `r`)
//! takes each input as a sub-rung of its own, reduced the same way.
//!
//! When the graph does not reduce to one edge the network is not a
//! series/parallel circuit. Nothing is duplicated or rearranged to force a
//! tree: the caller keeps such a network as an opaque block.

use crate::flgnet::{instruction, pin_order, FlgNet, NetError, PowerInput, Source, Wiring};
use rung_model::{InstructionSet, Node, MAX_NODE_DEPTH};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Networks with more parts than this are not drawn. Real networks have a
/// few dozen; the limit keeps a hostile file from buying a long reduction.
pub(crate) const MAX_PARTS: usize = 1500;

const RAIL: usize = 0;
const SINK: usize = 1;

/// One edge of the graph being reduced.
#[derive(Debug, Clone)]
struct Edge {
    from: usize,
    to: usize,
    /// What is on this edge, left to right.
    items: Vec<Node>,
    /// Position of the edge's first element among the sinks of the wire it
    /// starts on: the top-to-bottom order of a fan-out.
    start: usize,
    /// Input number at the OR join the edge ends in, if it ends in one.
    end: Option<usize>,
    alive: bool,
    /// How deep the deepest of `items` nests; 0 for a bare wire.
    depth: usize,
}

/// The depth of something about to be put on an edge, or the refusal when
/// the finished tree would nest deeper than the model allows. An edge's items
/// end up inside the one series that is the rung, so they get one level less.
fn allowed(depth: usize) -> Result<usize, NetError> {
    if depth < MAX_NODE_DEPTH {
        Ok(depth)
    } else {
        Err(NetError::Unrecognised(format!(
            "branches are nested deeper than {MAX_NODE_DEPTH} levels"
        )))
    }
}

/// Builds the rung tree of a LAD network.
pub(crate) fn build(
    net: &FlgNet,
    wiring: &Wiring,
    table: &InstructionSet,
) -> Result<Node, NetError> {
    if net.parts.len() > MAX_PARTS {
        return Err(NetError::Unrecognised(format!(
            "the network has {} instructions, more than the {MAX_PARTS} this reader draws",
            net.parts.len()
        )));
    }
    check_no_loop(net, wiring)?;

    let mut graph = Graph::new(net, wiring, table);
    let mut boxes: Vec<usize> = Vec::new();
    for index in 0..net.parts.len() {
        match graph.wiring.power_in.get(index).map(Vec::len).unwrap_or(0) {
            0 => {
                return Err(NetError::Malformed(format!(
                    "`{}` is not connected to power",
                    graph.part_name(index)
                )))
            }
            1 if !graph.is_or_join(index) => graph.add_series_instruction(index)?,
            _ if graph.is_or_join(index) => graph.add_or_join(index)?,
            _ => boxes.push(index),
        }
    }
    graph.convert_boxes(boxes)?;

    let rung = reduce(graph.edges, RAIL, SINK)?;
    let tree = Node::Series(rung.items);
    debug_assert_eq!(
        tree.depth(),
        1 + rung.depth,
        "the depth kept while reducing is the depth of the tree"
    );
    Ok(tree)
}

/// A loop in the power wiring is a damaged file, not a circuit.
fn check_no_loop(net: &FlgNet, wiring: &Wiring) -> Result<(), NetError> {
    let count = net.parts.len();
    let mut pending: Vec<usize> = vec![0; count];
    for (index, inputs) in wiring.power_in.iter().enumerate() {
        let from_parts = inputs
            .iter()
            .filter(|(_, source)| matches!(source, Source::Out(..)))
            .count();
        if let Some(slot) = pending.get_mut(index) {
            *slot = from_parts;
        }
    }
    let mut ready: Vec<usize> = (0..count)
        .filter(|index| pending.get(*index) == Some(&0))
        .collect();
    let mut done = 0usize;
    while let Some(part) = ready.pop() {
        done += 1;
        for (source, sinks) in &wiring.sinks {
            let Source::Out(from, _) = source else {
                continue;
            };
            if *from != part {
                continue;
            }
            for (to, _) in sinks {
                if let Some(slot) = pending.get_mut(*to) {
                    *slot = slot.saturating_sub(1);
                    if *slot == 0 {
                        ready.push(*to);
                    }
                }
            }
        }
    }
    if done == count {
        Ok(())
    } else {
        Err(NetError::Malformed("the wires form a loop".into()))
    }
}

struct Graph<'a> {
    net: &'a FlgNet,
    wiring: &'a Wiring,
    table: &'a InstructionSet,
    edges: Vec<Edge>,
    vertices: HashMap<Source, usize>,
    next_vertex: usize,
}

impl<'a> Graph<'a> {
    fn new(net: &'a FlgNet, wiring: &'a Wiring, table: &'a InstructionSet) -> Self {
        let mut graph = Graph {
            net,
            wiring,
            table,
            edges: Vec::new(),
            vertices: HashMap::new(),
            next_vertex: SINK + 1,
        };
        graph.vertices.insert(Source::Rail, RAIL);
        // Every output of an OR join is the join itself.
        for (index, part) in net.parts.iter().enumerate() {
            if part.is_or_join() {
                let vertex = graph.fresh();
                for pin in wiring.power_outputs(index) {
                    graph
                        .vertices
                        .insert(Source::Out(index, pin.to_string()), vertex);
                }
                graph
                    .vertices
                    .insert(Source::Out(index, String::new()), vertex);
            }
        }
        graph
    }

    fn fresh(&mut self) -> usize {
        let vertex = self.next_vertex;
        self.next_vertex += 1;
        vertex
    }

    fn part_name(&self, index: usize) -> &str {
        self.net
            .parts
            .get(index)
            .map(|part| part.name.as_str())
            .unwrap_or("?")
    }

    fn is_or_join(&self, index: usize) -> bool {
        self.net
            .parts
            .get(index)
            .is_some_and(|part| part.is_or_join())
    }

    fn vertex(&mut self, source: &Source) -> usize {
        if let Some(vertex) = self.vertices.get(source) {
            return *vertex;
        }
        let vertex = self.fresh();
        self.vertices.insert(source.clone(), vertex);
        vertex
    }

    /// Where an instruction's power goes: the sink when none of its outputs
    /// feeds anything, the one output wire otherwise.
    fn output_vertex(&mut self, index: usize) -> Result<usize, NetError> {
        let outputs = self.wiring.power_outputs(index);
        match outputs.as_slice() {
            [] => Ok(SINK),
            [pin] => {
                let source = Source::Out(index, pin.to_string());
                Ok(self.vertex(&source))
            }
            _ => Err(NetError::NotSeriesParallel(format!(
                "`{}` feeds power onwards from more than one output",
                self.part_name(index)
            ))),
        }
    }

    fn add_series_instruction(&mut self, index: usize) -> Result<(), NetError> {
        let Some((pin, source)) = self
            .wiring
            .power_in
            .get(index)
            .and_then(|inputs| inputs.first())
            .cloned()
        else {
            return Ok(());
        };
        let from = self.vertex(&source);
        let to = self.output_vertex(index)?;
        let node = instruction(
            self.net,
            self.wiring,
            index,
            PowerInput::InSeries,
            self.table,
        )
        .into();
        let start = self.wiring.sink_position(&source, index, &pin);
        self.edges.push(Edge {
            from,
            to,
            items: vec![node],
            start,
            end: None,
            alive: true,
            depth: 1,
        });
        Ok(())
    }

    fn add_or_join(&mut self, index: usize) -> Result<(), NetError> {
        let has_operands = self
            .wiring
            .operands_in
            .get(index)
            .is_some_and(|pins| !pins.is_empty())
            || self
                .wiring
                .operands_out
                .get(index)
                .is_some_and(|pins| !pins.is_empty());
        if has_operands {
            return Err(NetError::Unrecognised(
                "an OR join with an operand on a pin".into(),
            ));
        }
        if self.wiring.power_outputs(index).is_empty() {
            return Err(NetError::Malformed(
                "an OR join whose output goes nowhere".into(),
            ));
        }
        let to = self.vertex(&Source::Out(index, String::new()));
        let mut inputs = self.wiring.power_in.get(index).cloned().unwrap_or_default();
        inputs.sort_by(|a, b| pin_order(&a.0, &b.0));
        for (number, (pin, source)) in inputs.into_iter().enumerate() {
            let from = self.vertex(&source);
            let start = self.wiring.sink_position(&source, index, &pin);
            self.edges.push(Edge {
                from,
                to,
                items: Vec::new(),
                start,
                end: Some(number),
                alive: true,
                depth: 0,
            });
        }
        Ok(())
    }

    /// Turns each box with several power inputs into one edge from the rail,
    /// boxes that feed other boxes first.
    fn convert_boxes(&mut self, mut pending: Vec<usize>) -> Result<(), NetError> {
        while !pending.is_empty() {
            let mut waiting = Vec::new();
            for index in pending.iter().copied() {
                if !self.convert_box(index)? {
                    waiting.push(index);
                }
            }
            if waiting.len() == pending.len() {
                return Err(NetError::NotSeriesParallel(format!(
                    "the inputs of `{}` cannot be drawn as separate rungs",
                    waiting
                        .first()
                        .map(|index| self.part_name(*index))
                        .unwrap_or("?")
                )));
            }
            pending = waiting;
        }
        Ok(())
    }

    /// Returns `false` when the box depends on another box not converted yet.
    fn convert_box(&mut self, index: usize) -> Result<bool, NetError> {
        let name = self.part_name(index).to_string();
        let shared = || {
            NetError::NotSeriesParallel(format!(
                "an input of `{name}` shares its logic with something else"
            ))
        };
        let mut inputs = self.wiring.power_in.get(index).cloned().unwrap_or_default();
        inputs.sort_by(|a, b| pin_order(&a.0, &b.0));

        let mut incoming: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut outgoing: HashMap<usize, Vec<usize>> = HashMap::new();
        for (id, edge) in self.edges.iter().enumerate().filter(|(_, edge)| edge.alive) {
            incoming.entry(edge.to).or_default().push(id);
            outgoing.entry(edge.from).or_default().push(id);
        }

        let mut claimed: HashSet<usize> = HashSet::new();
        let mut sub_rungs: Vec<(String, Node)> = Vec::new();
        let mut start = usize::MAX;
        let mut deepest_sub_rung = 1;
        for (pin, source) in &inputs {
            if *source == Source::Rail {
                start = start.min(self.wiring.sink_position(source, index, pin));
                sub_rungs.push((pin.clone(), Node::wire()));
                continue;
            }
            if self.wiring.sinks.get(source).map(Vec::len) != Some(1) {
                return Err(shared());
            }
            let end = self.vertex(source);
            // Everything upstream of this pin.
            let mut seen: HashSet<usize> = HashSet::from([end]);
            let mut stack = vec![end];
            let mut closure: Vec<usize> = Vec::new();
            while let Some(vertex) = stack.pop() {
                if vertex == RAIL {
                    continue;
                }
                let Some(edges_in) = incoming.get(&vertex) else {
                    return Ok(false);
                };
                for id in edges_in {
                    closure.push(*id);
                    if let Some(edge) = self.edges.get(*id) {
                        if seen.insert(edge.from) {
                            stack.push(edge.from);
                        }
                    }
                }
            }
            // It must feed this pin and nothing else.
            for vertex in seen.iter().filter(|vertex| **vertex != RAIL) {
                for id in outgoing.get(vertex).map(Vec::as_slice).unwrap_or(&[]) {
                    if !closure.contains(id) {
                        return Err(shared());
                    }
                }
            }
            closure.sort_unstable();
            closure.dedup();
            let mut part_edges = Vec::with_capacity(closure.len());
            for id in &closure {
                if !claimed.insert(*id) {
                    return Err(shared());
                }
                if let Some(edge) = self.edges.get(*id) {
                    if edge.from == RAIL {
                        start = start.min(edge.start);
                    }
                    part_edges.push(edge.clone());
                }
            }
            let sub_rung = reduce(part_edges, RAIL, end)?;
            deepest_sub_rung = deepest_sub_rung.max(1 + sub_rung.depth);
            sub_rungs.push((pin.clone(), Node::Series(sub_rung.items)));
        }

        let depth = allowed(1 + deepest_sub_rung)?;
        let to = self.output_vertex(index)?;
        for id in claimed {
            if let Some(edge) = self.edges.get_mut(id) {
                edge.alive = false;
            }
        }
        let node = instruction(
            self.net,
            self.wiring,
            index,
            PowerInput::SubRungs(sub_rungs),
            self.table,
        )
        .into();
        self.edges.push(Edge {
            from: RAIL,
            to,
            items: vec![node],
            start,
            end: None,
            alive: true,
            depth,
        });
        Ok(true)
    }
}

/// Reduces a graph to the one edge between `source` and `sink`. Nesting is
/// held to the model's limit as it is built, not after.
fn reduce(mut edges: Vec<Edge>, source: usize, sink: usize) -> Result<Edge, NetError> {
    edges.retain(|edge| edge.alive);
    if edges.is_empty() {
        return if source == sink {
            Ok(Edge {
                from: source,
                to: sink,
                items: Vec::new(),
                start: 0,
                end: None,
                alive: true,
                depth: 0,
            })
        } else {
            Err(NetError::Malformed(
                "part of the network is not connected to the rail".into(),
            ))
        };
    }
    loop {
        if reduce_series(&mut edges, source, sink) {
            continue;
        }
        if !reduce_parallel(&mut edges)? {
            break;
        }
    }
    let mut left = edges.into_iter().filter(|edge| edge.alive);
    match (left.next(), left.next()) {
        (Some(edge), None) if edge.from == source && edge.to == sink => Ok(edge),
        _ => Err(NetError::NotSeriesParallel(
            "the branches do not nest as series and parallel paths".into(),
        )),
    }
}

/// One pass of series reductions. Returns whether anything changed.
fn reduce_series(edges: &mut [Edge], source: usize, sink: usize) -> bool {
    let mut incoming: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut outgoing: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (id, edge) in edges.iter().enumerate().filter(|(_, edge)| edge.alive) {
        incoming.entry(edge.to).or_default().push(id);
        outgoing.entry(edge.from).or_default().push(id);
    }
    let mut touched = vec![false; edges.len()];
    let mut changed = false;
    for (vertex, edges_in) in &incoming {
        if *vertex == source || *vertex == sink {
            continue;
        }
        let (Some([first]), Some([second])) = (
            Some(edges_in.as_slice()),
            outgoing.get(vertex).map(Vec::as_slice),
        ) else {
            continue;
        };
        let (first, second) = (*first, *second);
        if first == second
            || touched.get(first) != Some(&false)
            || touched.get(second) != Some(&false)
        {
            continue;
        }
        let Some(tail) = edges.get_mut(second).map(|edge| {
            edge.alive = false;
            (
                std::mem::take(&mut edge.items),
                edge.to,
                edge.end,
                edge.depth,
            )
        }) else {
            continue;
        };
        if let Some(head) = edges.get_mut(first) {
            head.items.extend(tail.0);
            head.to = tail.1;
            head.end = tail.2;
            head.depth = head.depth.max(tail.3);
        }
        if let Some(flag) = touched.get_mut(first) {
            *flag = true;
        }
        if let Some(flag) = touched.get_mut(second) {
            *flag = true;
        }
        changed = true;
    }
    changed
}

/// Merges every group of edges that share both ends. Returns whether
/// anything changed.
fn reduce_parallel(edges: &mut [Edge]) -> Result<bool, NetError> {
    let mut groups: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (id, edge) in edges.iter().enumerate().filter(|(_, edge)| edge.alive) {
        groups.entry((edge.from, edge.to)).or_default().push(id);
    }
    let mut changed = false;
    for mut ids in groups.into_values().filter(|ids| ids.len() > 1) {
        let key = |id: &usize| edges.get(*id).map(|edge| (edge.end, edge.start));
        let at_join = ids
            .iter()
            .all(|id| key(id).is_some_and(|(end, _)| end.is_some()));
        if at_join {
            ids.sort_by_key(|id| key(id));
        } else {
            ids.sort_by_key(|id| key(id).map(|(_, start)| start));
        }
        let mut legs = Vec::with_capacity(ids.len());
        let mut deepest_leg = 0;
        let mut start = usize::MAX;
        let mut end: Option<usize> = None;
        for id in &ids {
            let Some(edge) = edges.get_mut(*id) else {
                continue;
            };
            edge.alive = false;
            start = start.min(edge.start);
            end = match (end, edge.end) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (None, other) => other,
                (kept, None) => kept,
            };
            let mut items = std::mem::take(&mut edge.items);
            let alone = items.len() == 1;
            deepest_leg = deepest_leg.max(if alone { edge.depth } else { 1 + edge.depth });
            legs.push(if alone {
                items.pop().unwrap_or_default()
            } else {
                Node::Series(items)
            });
        }
        let depth = allowed(1 + deepest_leg)?;
        let Some(first) = ids.first().and_then(|id| edges.get_mut(*id)) else {
            continue;
        };
        first.alive = true;
        first.items = vec![Node::Parallel(legs)];
        first.depth = depth;
        first.start = start;
        first.end = if at_join { end } else { None };
        changed = true;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flgnet::{classify, parse};
    use crate::testnet::flgnet_xml;
    use rung_model::canonical::node_text;
    use rung_safe::xml::{self, XmlLimits};

    fn build_xml(xml_text: &str) -> Result<Node, NetError> {
        let doc = xml::parse(xml_text, &XmlLimits::default()).unwrap();
        let net = parse(doc.root_element())?;
        let wiring = classify(&net)?;
        build(&net, &wiring, &crate::instructions::table())
    }

    fn tree(spec: &str) -> String {
        node_text(&build_xml(&flgnet_xml(spec, 0, false)).unwrap())
    }

    fn error(spec: &str) -> NetError {
        build_xml(&flgnet_xml(spec, 0, false)).unwrap_err()
    }

    const SEAL_IN: &str = "
        acc a #Start
        acc b #Run
        acc c #Fault
        acc d #Run
        part c1 Contact
        part c2 Contact
        part o O tv=Card:2
        part c3 Contact neg=operand
        part k Coil
        wire rail c1.in c2.in
        wire a c1.operand
        wire c1.out o.in1
        wire b c2.operand
        wire c2.out o.in2
        wire o.out c3.in
        wire c c3.operand
        wire c3.out k.in
        wire d k.operand";

    #[test]
    fn a_plain_chain() {
        assert_eq!(
            tree("acc a #a\nacc b #b\npart c Contact\npart k Coil\nwire rail c.in\nwire a c.operand\nwire c.out k.in\nwire b k.operand"),
            "Contact(#a) Coil(#b)"
        );
    }

    #[test]
    fn an_or_join_closes_a_parallel_branch() {
        assert_eq!(
            tree(SEAL_IN),
            "[Contact(#Start),Contact(#Run)] Contact(!#Fault) Coil(#Run)"
        );
    }

    #[test]
    fn the_same_network_reads_the_same_whatever_its_numbering_and_order() {
        let first = build_xml(&flgnet_xml(SEAL_IN, 0, false)).unwrap();
        assert_eq!(first, build_xml(&flgnet_xml(SEAL_IN, 400, false)).unwrap());
        // Parts and wires listed backwards: the legs keep their pin order.
        let reversed = build_xml(&flgnet_xml(SEAL_IN, 7, true)).unwrap();
        assert_eq!(
            node_text(&reversed),
            "[Contact(#Start),Contact(#Run)] Contact(!#Fault) Coil(#Run)"
        );
    }

    #[test]
    fn a_fan_out_becomes_parallel_tails_in_wire_order() {
        let spec = |sinks: &str| {
            format!(
                "acc a #a\nacc b #b\nacc x #x\nacc y #y
                 part c Contact\npart d Contact\npart k1 Coil\npart k2 Coil
                 wire rail c.in\nwire a c.operand\nwire c.out {sinks}
                 wire b d.operand\nwire d.out k2.in\nwire x k1.operand\nwire y k2.operand"
            )
        };
        assert_eq!(
            tree(&spec("k1.in d.in")),
            "Contact(#a) [Coil(#x),Contact(#b) Coil(#y)]"
        );
        assert_eq!(
            tree(&spec("d.in k1.in")),
            "Contact(#a) [Contact(#b) Coil(#y),Coil(#x)]"
        );
    }

    #[test]
    fn nested_joins_stay_nested_and_a_bare_leg_is_a_wire() {
        assert_eq!(
            tree(
                "acc a #a\nacc b #b\nacc c #c\nacc q #q
                 part c1 Contact\npart c2 Contact\npart c3 Contact\npart o1 O\npart o2 O\npart k Coil
                 wire rail c1.in c2.in c3.in
                 wire a c1.operand\nwire b c2.operand\nwire c c3.operand
                 wire c1.out o1.in1\nwire c2.out o1.in2
                 wire o1.out o2.in1\nwire c3.out o2.in2
                 wire o2.out k.in\nwire q k.operand"
            ),
            "[[Contact(#a),Contact(#b)],Contact(#c)] Coil(#q)"
        );
        assert_eq!(
            tree(
                "acc a #a\nacc q #q\npart c1 Contact\npart o O\npart k Coil
                 wire rail c1.in o.in2\nwire a c1.operand\nwire c1.out o.in1\nwire o.out k.in\nwire q k.operand"
            ),
            "[Contact(#a),] Coil(#q)"
        );
    }

    #[test]
    fn two_rungs_in_one_network_are_two_legs() {
        assert_eq!(
            tree(
                "acc a #a\nacc b #b\nacc x #x\nacc y #y
                 part c1 Contact\npart c2 Contact\npart k1 Coil\npart k2 Coil
                 wire rail c1.in c2.in\nwire a c1.operand\nwire b c2.operand
                 wire c1.out k1.in\nwire c2.out k2.in\nwire x k1.operand\nwire y k2.operand"
            ),
            "[Contact(#a) Coil(#x),Contact(#b) Coil(#y)]"
        );
    }

    #[test]
    fn boxes_sit_in_series_on_en_and_eno() {
        assert_eq!(
            tree(
                "acc a #a\nacc s 5\nacc d #d\nacc t T#5s\nacc q #q
                 part c Contact\npart m Move tv=Card:1 eno=off\npart t1 TON inst=T1 ver=1.0 tv=time_type:Time\npart k Coil
                 wire rail c.in\nwire a c.operand\nwire c.out m.en\nwire s m.in\nwire m.out1 d
                 wire m.eno t1.IN\nwire t t1.PT\nwire t1.ET open\nwire t1.Q k.in\nwire q k.operand"
            ),
            "Contact(#a) Move{Card=1,DisabledENO=true}(in:=5,out1=>#d) TON@`#T1`{time_type=Time,version=1.0}(PT:=T#5s,ET=>) Coil(#q)"
        );
    }

    #[test]
    fn a_box_with_several_power_inputs_takes_sub_rungs() {
        assert_eq!(
            tree(
                "acc a #set\nacc b #reset\nacc q #latched\nacc m #edge
                 part c1 Contact\npart c2 PContact\npart rs Rs
                 wire rail c1.in c2.pre\nwire a c1.operand\nwire b c2.operand\nwire m c2.bit
                 wire c1.out rs.s1\nwire c2.out rs.r\nwire q rs.operand"
            ),
            "Rs(#latched,r:=<PContact(#reset,bit:=#edge)>,s1:=<Contact(#set)>)"
        );
        // An input wired straight to the rail is a plain wire.
        assert_eq!(
            tree("acc q #q\npart rs Rs\nwire rail rs.s1 rs.r\nwire q rs.operand"),
            "Rs(#q,r:=<>,s1:=<>)"
        );
        // A box feeding a box.
        assert_eq!(
            tree(
                "acc q #q\nacc p #p\npart r1 Rs\npart r2 Rs
                 wire rail r1.s1 r1.r r2.r\nwire r1.q r2.s1\nwire q r1.operand\nwire p r2.operand"
            ),
            "Rs(#p,r:=<>,s1:=<Rs(#q,r:=<>,s1:=<>)>)"
        );
    }

    #[test]
    fn calls_list_parameters_in_declared_order() {
        assert_eq!(
            tree(
                "acc a #a\nacc b #b\nacc c #c
                 call f FC_Scale FC zeta:Input alpha:InOut out:Output
                 wire rail f.en\nwire a f.zeta\nwire b f.alpha\nwire f.out c"
            ),
            "FC_Scale{call=FC}(zeta:=#a,alpha<=>#b,out=>#c)"
        );
    }

    #[test]
    fn what_is_not_series_parallel_is_refused_not_rearranged() {
        // A bridge: c1 feeds both the join and a coil of its own.
        let bridge = error(
            "acc a #a\nacc b #b\nacc x #x\nacc y #y
             part c1 Contact\npart c2 Contact\npart o O\npart k1 Coil\npart k2 Coil
             wire rail c1.in c2.in\nwire a c1.operand\nwire b c2.operand
             wire c1.out o.in1 k2.in\nwire c2.out o.in2\nwire o.out k1.in
             wire x k1.operand\nwire y k2.operand",
        );
        assert!(
            matches!(bridge, NetError::NotSeriesParallel(_)),
            "{bridge:?}"
        );
        // A box that sends power on from two outputs.
        let two_outputs = error(
            "acc x #x\nacc y #y\npart b CTU\npart k1 Coil\npart k2 Coil
             wire rail b.CU\nwire b.Q k1.in\nwire b.ENO k2.in\nwire x k1.operand\nwire y k2.operand",
        );
        assert!(
            matches!(two_outputs, NetError::NotSeriesParallel(_)),
            "{two_outputs:?}"
        );
        // A box input whose logic also drives something else.
        let shared = error(
            "acc a #a\nacc q #q\nacc x #x\npart c Contact\npart rs Rs\npart k Coil
             wire rail c.in rs.r\nwire a c.operand\nwire c.out rs.s1 k.in\nwire q rs.operand\nwire x k.operand",
        );
        assert!(
            matches!(shared, NetError::NotSeriesParallel(_)),
            "{shared:?}"
        );
    }

    #[test]
    fn damaged_networks_are_errors() {
        let looped =
            error("part c1 Contact\npart c2 Contact\nwire c1.out c2.in\nwire c2.out c1.in");
        assert!(matches!(looped, NetError::Malformed(_)), "{looped:?}");
        let floating = error("acc a #a\npart c Contact\nwire a c.operand");
        assert!(matches!(floating, NetError::Malformed(_)), "{floating:?}");
        let unused_join = error("part c Contact\npart o O\nwire rail c.in\nwire c.out o.in1");
        assert!(
            matches!(unused_join, NetError::Malformed(_)),
            "{unused_join:?}"
        );
        for spec in [
            "part c Contact\nwire rail c.in\nwire rail c.in",
            "part c Contact\nwire rail",
            "part c Contact\nwire rail nowhere.in",
            "acc a #a\npart c Contact\nwire a rail",
            "acc a #a\nacc b #b\nwire a b",
        ] {
            let xml_text = flgnet_xml(spec, 0, false);
            let doc = xml::parse(&xml_text, &XmlLimits::default()).unwrap();
            let outcome = parse(doc.root_element()).and_then(|net| classify(&net).map(|_| ()));
            assert!(
                matches!(outcome, Err(NetError::Malformed(_))),
                "{spec}: {outcome:?}"
            );
        }
        let open_branch = flgnet_xml(
            "part c Contact\nwire rail c.in\nwire c.out branch",
            0,
            false,
        );
        let doc = xml::parse(&open_branch, &XmlLimits::default()).unwrap();
        let outcome = parse(doc.root_element()).and_then(|net| classify(&net).map(|_| ()));
        assert!(
            matches!(outcome, Err(NetError::Unrecognised(_))),
            "{outcome:?}"
        );
    }

    #[test]
    fn nesting_and_size_are_bounded() {
        // A join inside a join, 70 times over.
        let mut spec = String::from("acc q #q\npart k Coil\npart c0 Contact\nwire rail c0.in\n");
        let mut previous = "c0.out".to_string();
        for level in 1..=70 {
            spec.push_str(&format!(
                "part c{level} Contact\npart o{level} O\nwire rail c{level}.in\nwire {previous} o{level}.in1\nwire c{level}.out o{level}.in2\n"
            ));
            previous = format!("o{level}.out");
        }
        spec.push_str(&format!("wire {previous} k.in\nwire q k.operand"));
        let deep = error(&spec);
        assert!(matches!(deep, NetError::Unrecognised(_)), "{deep:?}");

        let mut big = String::from("wire rail");
        let mut parts = String::new();
        for index in 0..=MAX_PARTS {
            parts.push_str(&format!("part c{index} Contact\n"));
            big.push_str(&format!(" c{index}.in"));
        }
        let too_big = error(&format!("{parts}{big}"));
        assert!(matches!(too_big, NetError::Unrecognised(_)), "{too_big:?}");
    }

    /// Joins nested `levels` deep: each one takes the join before it and one
    /// more contact from the rail.
    fn nested_joins(levels: usize) -> String {
        let mut spec = String::from("acc q #q\npart k Coil\npart c0 Contact\nwire rail c0.in\n");
        let mut previous = "c0.out".to_string();
        for level in 1..=levels {
            spec.push_str(&format!(
                "part c{level} Contact\npart o{level} O\nwire rail c{level}.in\nwire {previous} o{level}.in1\nwire c{level}.out o{level}.in2\n"
            ));
            previous = format!("o{level}.out");
        }
        spec.push_str(&format!("wire {previous} k.in\nwire q k.operand"));
        spec
    }

    #[test]
    fn the_depth_kept_while_reducing_is_the_depth_of_the_tree() {
        // The deepest tree the model takes is still read, one level more is not.
        let deepest = build_xml(&flgnet_xml(&nested_joins(MAX_NODE_DEPTH - 2), 0, false)).unwrap();
        assert_eq!(deepest.depth(), MAX_NODE_DEPTH);
        let deeper = error(&nested_joins(MAX_NODE_DEPTH - 1));
        assert!(matches!(deeper, NetError::Unrecognised(_)), "{deeper:?}");
    }

    #[test]
    fn a_tree_too_deep_is_refused_while_it_is_built_not_after() {
        // The reduction itself refuses, so no tree hundreds of levels deep is
        // ever put together to be measured.
        let xml_text = flgnet_xml(&nested_joins(700), 0, false);
        let doc = xml::parse(&xml_text, &XmlLimits::default()).unwrap();
        let net = parse(doc.root_element()).unwrap();
        let wiring = classify(&net).unwrap();
        let table = crate::instructions::table();
        let mut graph = Graph::new(&net, &wiring, &table);
        for index in 0..net.parts.len() {
            if graph.is_or_join(index) {
                graph.add_or_join(index).unwrap();
            } else {
                graph.add_series_instruction(index).unwrap();
            }
        }
        let outcome = reduce(graph.edges, RAIL, SINK).map(|_| ());
        assert!(
            matches!(outcome, Err(NetError::Unrecognised(_))),
            "{outcome:?}"
        );
    }

    #[test]
    fn a_long_chain_reduces() {
        let mut spec = String::from("part c0 Contact\nwire rail c0.in\n");
        for index in 1..600 {
            spec.push_str(&format!(
                "part c{index} Contact\nwire c{}.out c{index}.in\n",
                index - 1
            ));
        }
        let node = build_xml(&flgnet_xml(&spec, 0, false)).unwrap();
        assert_eq!(node.children().len(), 600);
    }
}
