//! Steps 3 to 5 of the ladder conversion: from the elements of one network
//! and the wires between them to a series/parallel tree.
//!
//! The idea: every element on the power path (contact, coil, block, jump,
//! return) is an *edge*; the *nodes* are the wire nets between them. All
//! left rails are one net, the source. Everything nothing else consumes, or
//! that feeds a right rail, ends on one net, the sink. Outputs that are wired
//! to the same input pin are tied together and so are the same net. The
//! graph is then reduced with the two rules in [`super::reduce`].
//!
//! Tying outputs together is only right when every consumer of a net is fed
//! by *all* of the net's producers. If `A` feeds `X` while `A` and `B` both
//! feed `Y`, the net of `A` and `B` would wrongly make `B` feed `X` too. So
//! each pin is checked: its producers must be the whole net. A network that
//! fails the check is not a series/parallel circuit and is never guessed at.
//!
//! A block may have more than one input fed by power (a set and a reset
//! input, each with its own contacts). The first one (`EN` when wired) is the
//! block's place on the rung. Each other one is a small circuit of its own
//! from the left rail to that pin; it is reduced separately and stored on the
//! pin. No element may belong to two such circuits.

use super::index::{Element, InPin, Index, Kind, OutPin, Wire};
use super::nets::{output_of, Solver, SOURCE};
use super::reduce::Stuck;
use rung_model::{Node, OpaqueReason, MAX_NODE_DEPTH};
use std::collections::{HashMap, HashSet};

/// Most outputs of one box that is read as ladder. The largest function
/// blocks of the standard libraries have a few dozen.
const MAX_BLOCK_OUTPUTS: usize = 1024;

/// Why a network is kept as an opaque block instead of a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    pub reason: OpaqueReason,
    /// Diagnostic code.
    pub code: &'static str,
    /// One plain sentence, without the network's name.
    pub message: String,
}

pub(super) fn not_series_parallel(message: &str) -> Failure {
    Failure {
        reason: OpaqueReason::NotSeriesParallel,
        code: "not-series-parallel",
        message: message.to_string(),
    }
}

fn unsupported(message: &str) -> Failure {
    Failure {
        reason: OpaqueReason::Unsupported,
        code: "ladder-unsupported",
        message: message.to_string(),
    }
}

pub(super) fn unrecognised(message: impl Into<String>) -> Failure {
    Failure {
        reason: OpaqueReason::Unrecognised,
        code: "ladder-unrecognised",
        message: message.into(),
    }
}

impl From<Stuck> for Failure {
    fn from(stuck: Stuck) -> Self {
        match stuck {
            Stuck::Bridged => not_series_parallel(
                "An element in this network is bridged by a plain wire, which cannot be written as series and parallel branches.",
            ),
            Stuck::NotSeriesParallel => not_series_parallel(
                "The wiring of this network is not a combination of series and parallel branches (for example a bridge between two branches).",
            ),
            Stuck::TooDeep => Failure {
                reason: OpaqueReason::Unsupported,
                code: "ladder-too-deep",
                message: format!("The branches of this network nest more than {MAX_NODE_DEPTH} levels deep."),
            },
        }
    }
}

/// What is wired to one input pin of a block.
#[derive(Debug)]
pub(super) enum PinUse {
    Unconnected,
    /// A variable or literal.
    Text(String),
    /// The pin that puts the block on the rung.
    Main,
    /// Another pin fed by contacts; the number indexes `Part::sides`.
    Side(usize),
}

/// One element on the power path.
#[derive(Debug)]
pub(super) struct Part {
    /// Index into `Index::elements`.
    pub element: usize,
    /// Terminals wired to the power input, each listed once.
    pub main: Vec<usize>,
    /// Terminals wired to each further power input of a block.
    pub sides: Vec<Vec<usize>>,
    /// Blocks: one entry per input pin.
    pub pins: Vec<PinUse>,
    /// Blocks: text wired to each in-out pin.
    pub in_outs: Vec<Option<String>>,
    /// Blocks: variables wired to outputs, as (pin name, expression).
    pub assigned: Vec<(String, String)>,
    /// Blocks: the output that carries power onward, when one does.
    pub power_out: Option<String>,
    pub has_output: bool,
    /// Finished sub-rungs, one per entry of `sides`.
    pub side_nodes: Vec<Option<Node>>,
}

/// A wire that names an output of a box must mean one pin, and every
/// variable wired to an output is written once: a box with two outputs of
/// one name, or with more outputs than any real one has, is not read as
/// ladder.
fn check_outputs(outputs: &[OutPin<'_>]) -> Result<(), Failure> {
    if outputs.len() > MAX_BLOCK_OUTPUTS {
        return Err(unsupported(
            "A box in this network has more outputs than Rung reads as ladder.",
        ));
    }
    let mut names = HashSet::with_capacity(outputs.len());
    if !outputs.iter().all(|pin| names.insert(pin.name)) {
        return Err(unrecognised(
            "A box in this network has two outputs of the same name.",
        ));
    }
    Ok(())
}

enum Producer {
    Rail,
    Power(usize),
    Variable(usize),
}

pub(super) struct Circuit<'a, 'd, 'i> {
    pub index: &'a Index<'d, 'i>,
    /// Element index to part index.
    part_of: HashMap<usize, usize>,
    /// Variables of this network and whether something uses them.
    variables: HashMap<usize, bool>,
    pub parts: Vec<Part>,
}

/// Builds the tree of one network. `members` are the network's contacts,
/// coils, blocks, variables, jumps and returns as indexes into
/// `index.elements`, in file order. `feeds_right_rail` says whether an
/// element is wired to a right power rail.
pub(crate) fn build(
    index: &Index<'_, '_>,
    members: &[usize],
    feeds_right_rail: &dyn Fn(usize) -> bool,
) -> Result<Node, Failure> {
    let mut circuit = Circuit {
        index,
        part_of: HashMap::new(),
        variables: HashMap::new(),
        parts: Vec::new(),
    };
    circuit.sort_members(members)?;
    circuit.read_wires()?;
    circuit.check_variables()?;
    if circuit.parts.is_empty() {
        return Ok(Node::wire());
    }
    let nets = circuit.tie_nets(feeds_right_rail)?;
    let tree = Solver::new(&mut circuit, nets).solve()?;
    let node = circuit.build_node(tree);
    Ok(match node {
        Node::Series(_) => node,
        other => Node::Series(vec![other]),
    })
}

impl<'a, 'd, 'i> Circuit<'a, 'd, 'i> {
    fn element(&self, index: usize) -> Result<&'a Element<'d, 'i>, Failure> {
        self.index
            .elements
            .get(index)
            .ok_or_else(|| unrecognised("An element of this network is missing."))
    }

    /// Splits the members into parts (on the power path) and variables.
    fn sort_members(&mut self, members: &[usize]) -> Result<(), Failure> {
        for member in members {
            let element = self.element(*member)?;
            if let Some(problem) = &element.unreadable {
                return Err(unrecognised(format!(
                    "The element \"{}\" in this network could not be read: {problem}.",
                    element.tag
                )));
            }
            if element.is_power() {
                if let Kind::Block { outputs, .. } = &element.kind {
                    check_outputs(outputs)?;
                }
                self.part_of.insert(*member, self.parts.len());
                self.parts.push(Part {
                    element: *member,
                    main: Vec::new(),
                    sides: Vec::new(),
                    pins: Vec::new(),
                    in_outs: Vec::new(),
                    assigned: Vec::new(),
                    power_out: None,
                    has_output: element.has_power_output(),
                    side_nodes: Vec::new(),
                });
            } else if matches!(
                element.kind,
                Kind::InVariable { .. } | Kind::OutVariable { .. } | Kind::InOutVariable { .. }
            ) {
                if !element.modifiers.is_plain() {
                    return Err(unsupported(
                        "A variable in this network is negated or has an edge or storage modifier, which Rung does not draw yet.",
                    ));
                }
                self.variables.insert(*member, false);
            } else {
                return Err(unrecognised(format!(
                    "This network contains an element called \"{}\", which Rung does not read as ladder.",
                    element.tag
                )));
            }
        }
        Ok(())
    }

    fn producer(&self, wire: &Wire<'_>) -> Result<Producer, Failure> {
        let Some(producer) = self.index.producer(wire) else {
            return Err(unrecognised(
                "A wire in this network comes from an element that is not in the file.",
            ));
        };
        if let Some(part) = self.part_of.get(&producer) {
            return Ok(Producer::Power(*part));
        }
        if self.variables.contains_key(&producer) {
            return Ok(Producer::Variable(producer));
        }
        match self.element(producer)?.kind {
            Kind::LeftRail => Ok(Producer::Rail),
            _ => Err(unrecognised(
                "A wire in this network comes from an element outside the network or from one that has no output.",
            )),
        }
    }

    /// Which output of the block `part` a wire starts from: the one it
    /// names, or by the standard's rule the first output that is not `ENO`.
    fn output_name(&self, part: usize, formal: Option<&str>) -> Result<Option<String>, Failure> {
        let element = match self.parts.get(part) {
            Some(part) => self.element(part.element)?,
            None => return Ok(None),
        };
        let Kind::Block {
            outputs, in_outs, ..
        } = &element.kind
        else {
            return Ok(None);
        };
        match formal {
            Some(name) if !name.is_empty() => {
                if outputs.iter().any(|pin| pin.name == name)
                    || in_outs.iter().any(|pin| pin.name == name)
                {
                    Ok(Some(name.to_string()))
                } else {
                    Err(unrecognised(
                        "A wire in this network names a box output that the box does not have.",
                    ))
                }
            }
            _ => match outputs.iter().find(|pin| pin.name != "ENO") {
                Some(pin) => Ok(Some(pin.name.to_string())),
                None => Err(unrecognised(
                    "A wire in this network leaves a box that has no output.",
                )),
            },
        }
    }

    /// Turns the wires of a power input into terminals, and notes which
    /// output of each producing block carries the power.
    fn power_terminals(&mut self, wires: &[Wire<'_>]) -> Result<Vec<usize>, Failure> {
        let mut terminals = Vec::new();
        let mut listed = HashSet::new();
        for wire in wires {
            let terminal = match self.producer(wire)? {
                Producer::Rail => SOURCE,
                Producer::Power(part) => {
                    if !self.parts.get(part).is_some_and(|p| p.has_output) {
                        return Err(unrecognised(
                            "A wire in this network comes from a jump or return, which has no output.",
                        ));
                    }
                    if let Some(name) = self.output_name(part, wire.formal)? {
                        self.set_power_out(part, name)?;
                    }
                    output_of(part)
                }
                Producer::Variable(_) => {
                    return Err(unsupported(
                        "A contact, coil, jump or return in this network is fed from a variable instead of from the rung.",
                    ))
                }
            };
            if listed.insert(terminal) {
                terminals.push(terminal);
            }
        }
        Ok(terminals)
    }

    fn set_power_out(&mut self, part: usize, name: String) -> Result<(), Failure> {
        let Some(part) = self.parts.get_mut(part) else {
            return Ok(());
        };
        match &part.power_out {
            Some(existing) if *existing != name => Err(unsupported(
                "More than one output of a box in this network drives further ladder elements, which Rung does not draw yet.",
            )),
            _ => {
                part.power_out = Some(name);
                Ok(())
            }
        }
    }

    /// The text wired to a pin by a single variable element.
    fn variable_text(&mut self, wires: &[Wire<'_>]) -> Result<String, Failure> {
        let [wire] = wires else {
            return Err(unsupported(
                "Several variables are wired to one box input in this network.",
            ));
        };
        let Producer::Variable(variable) = self.producer(wire)? else {
            return Err(unsupported(
                "A box input in this network mixes variables and rung wiring.",
            ));
        };
        let expression = match &self.element(variable)?.kind {
            Kind::InVariable { expression } | Kind::InOutVariable { expression } => {
                expression.clone()
            }
            _ => {
                return Err(unrecognised(
                    "An output variable is wired to a box input in this network.",
                ))
            }
        };
        self.variables.insert(variable, true);
        Ok(expression)
    }

    /// True when every wire of the pin comes from a variable; false when
    /// every wire comes from the rung; an error when they are mixed.
    fn fed_by_variables(&self, wires: &[Wire<'_>]) -> Result<bool, Failure> {
        let mut variables = 0;
        for wire in wires {
            if matches!(self.producer(wire)?, Producer::Variable(_)) {
                variables += 1;
            }
        }
        if variables == 0 {
            Ok(false)
        } else if variables == wires.len() {
            Ok(true)
        } else {
            Err(unsupported(
                "A box input in this network mixes variables and rung wiring.",
            ))
        }
    }

    fn read_wires(&mut self) -> Result<(), Failure> {
        for part in 0..self.parts.len() {
            let Some(element_index) = self.parts.get(part).map(|p| p.element) else {
                continue;
            };
            let element = self.element(element_index)?;
            match &element.kind {
                Kind::Block {
                    inputs, in_outs, ..
                } => self.read_block(part, inputs, in_outs)?,
                _ => {
                    if element.input_expression.is_some() {
                        return Err(unsupported(
                            "A contact, coil, jump or return in this network is fed from an expression instead of from the rung.",
                        ));
                    }
                    if element.wires.is_empty() {
                        return Err(unrecognised(format!(
                            "The element \"{}\" in this network is not wired on its input side.",
                            element.tag
                        )));
                    }
                    let terminals = self.power_terminals(&element.wires)?;
                    if let Some(part) = self.parts.get_mut(part) {
                        part.main = terminals;
                    }
                }
            }
        }
        // In file order, so that several variables on one output keep it.
        let mut variables: Vec<usize> = self.variables.keys().copied().collect();
        variables.sort_unstable();
        for variable in variables {
            let element = self.element(variable)?;
            let expression = match &element.kind {
                Kind::OutVariable { expression } | Kind::InOutVariable { expression } => expression,
                _ => continue,
            };
            if element.wires.is_empty() {
                continue;
            }
            let [wire] = element.wires.as_slice() else {
                return Err(unsupported(
                    "An output variable in this network is wired to several outputs.",
                ));
            };
            let Producer::Power(part) = self.producer(wire)? else {
                return Err(unsupported(
                    "An output variable in this network is not wired to a box output.",
                ));
            };
            let Some(name) = self.output_name(part, wire.formal)? else {
                return Err(unsupported(
                    "An output variable in this network is wired to a contact or coil instead of a box output.",
                ));
            };
            if let Some(part) = self.parts.get_mut(part) {
                part.assigned.push((name, expression.clone()));
            }
            self.variables.insert(variable, true);
        }
        Ok(())
    }

    fn read_block(
        &mut self,
        part: usize,
        inputs: &[InPin<'_>],
        in_outs: &[InPin<'_>],
    ) -> Result<(), Failure> {
        let mut pins = Vec::with_capacity(inputs.len());
        let mut power: Vec<(usize, Vec<usize>)> = Vec::new();
        for (position, pin) in inputs.iter().enumerate() {
            if let Some(expression) = &pin.expression {
                if !pin.wires.is_empty() {
                    return Err(unrecognised(
                        "A box input in this network has both a wire and an expression.",
                    ));
                }
                pins.push(PinUse::Text(expression.clone()));
            } else if pin.wires.is_empty() {
                pins.push(PinUse::Unconnected);
            } else if self.fed_by_variables(&pin.wires)? {
                pins.push(PinUse::Text(self.variable_text(&pin.wires)?));
            } else {
                power.push((position, self.power_terminals(&pin.wires)?));
                pins.push(PinUse::Main);
            }
        }
        // The pin that places the block on the rung: EN when it is wired to
        // the rung, otherwise the first input that is.
        let main = power
            .iter()
            .position(|(pin, _)| inputs.get(*pin).is_some_and(|p| p.name == "EN"))
            .or(if power.is_empty() { None } else { Some(0) });
        let Some(main) = main else {
            return Err(unsupported(
                "A box in this network is not on the rung's power path (it is wired like a function block diagram), which Rung does not draw yet.",
            ));
        };
        let mut main_terminals = Vec::new();
        let mut sides = Vec::new();
        for (order, (pin, terminals)) in power.into_iter().enumerate() {
            if order == main {
                main_terminals = terminals;
            } else {
                if let Some(slot) = pins.get_mut(pin) {
                    *slot = PinUse::Side(sides.len());
                }
                sides.push(terminals);
            }
        }
        let mut texts = Vec::with_capacity(in_outs.len());
        for pin in in_outs {
            if let Some(expression) = &pin.expression {
                texts.push(Some(expression.clone()));
            } else if pin.wires.is_empty() {
                texts.push(None);
            } else if self.fed_by_variables(&pin.wires)? {
                texts.push(Some(self.variable_text(&pin.wires)?));
            } else {
                return Err(unsupported(
                    "An in-out pin of a box in this network is wired to the rung.",
                ));
            }
        }
        if let Some(part) = self.parts.get_mut(part) {
            part.main = main_terminals;
            part.side_nodes = sides.iter().map(|_| None).collect();
            part.sides = sides;
            part.pins = pins;
            part.in_outs = texts;
        }
        Ok(())
    }

    fn check_variables(&self) -> Result<(), Failure> {
        if self.variables.values().all(|used| *used) {
            Ok(())
        } else {
            Err(unrecognised(
                "A variable element in this network is not wired to any box.",
            ))
        }
    }
}
