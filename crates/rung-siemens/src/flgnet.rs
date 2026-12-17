//! `FlgNet`: the parts and wires of one LAD or FBD network.
//!
//! A network is a graph. `Parts` holds operands (`Access`), instructions
//! (`Part`) and block calls (`Call`); `Wires` holds the connections. Each
//! wire is one electrical node whose first child is its single source and
//! whose other children are its sinks.
//!
//! This module reads that graph and sorts every connection into power flow
//! (rail or output pin into an input pin) or operand (an `Access` into a pin,
//! or a pin into an `Access`). It needs no table of pins per instruction.

use crate::access::{self, Rendered};
use crate::instructions::{OPERAND_PIN, OR_JOIN};
use crate::xmlutil::{child, elements, local, text_of, XNode};
use rung_model::{Access, Direction, Instruction, InstructionSet, Operand, OperandKind, Symbol};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Why a network could not be turned into what was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NetError {
    /// The network breaks the format's own rules (a wire to nothing, a loop).
    Malformed(String),
    /// The network holds something this reader will not guess at.
    Unrecognised(String),
    /// The network is valid but is not a series/parallel circuit.
    NotSeriesParallel(String),
}

impl NetError {
    pub(crate) fn message(&self) -> &str {
        match self {
            NetError::Malformed(m) | NetError::Unrecognised(m) | NetError::NotSeriesParallel(m) => {
                m
            }
        }
    }
}

/// One instruction or block call.
#[derive(Debug, Clone, Default)]
pub(crate) struct Part {
    pub name: String,
    /// `FB` or `FC` for a block call.
    pub call: Option<String>,
    pub version: Option<String>,
    pub disabled_eno: bool,
    pub negated: BTreeSet<String>,
    pub templates: BTreeMap<String, String>,
    pub instance: Option<String>,
    pub equation: Option<String>,
    /// Declared parameters of a call, in declaration order.
    pub parameters: Vec<(String, Direction)>,
}

impl Part {
    pub(crate) fn is_or_join(&self) -> bool {
        self.call.is_none() && self.name == OR_JOIN
    }
}

/// One end of a wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum End {
    Rail,
    /// Index into [`FlgNet::accesses`].
    Operand(usize),
    /// Index into [`FlgNet::parts`] and a pin name.
    Pin(usize, String),
    Open,
    OpenBranch,
}

/// The network as the file states it.
#[derive(Debug, Clone, Default)]
pub(crate) struct FlgNet {
    pub parts: Vec<Part>,
    pub accesses: Vec<Rendered>,
    /// Each wire: source first, then sinks.
    pub wires: Vec<Vec<End>>,
    pub labels: Vec<String>,
}

enum Target {
    Access(usize),
    Part(usize),
}

/// Reads a `FlgNet` element.
pub(crate) fn parse(net: XNode<'_, '_>) -> Result<FlgNet, NetError> {
    let mut out = FlgNet::default();
    let mut by_uid: HashMap<&str, Target> = HashMap::new();
    for section in elements(net) {
        match local(section) {
            "Labels" => {
                for declaration in elements(section) {
                    if let Some(name) =
                        child(declaration, "Label").and_then(|label| label.attribute("Name"))
                    {
                        out.labels.push(name.to_string());
                    }
                }
            }
            "Parts" => {
                for item in elements(section) {
                    let uid = item.attribute("UId").ok_or_else(|| {
                        NetError::Malformed(format!("a `{}` without a UId", local(item)))
                    })?;
                    let target = match local(item) {
                        "Access" => {
                            let rendered =
                                access::render_access(item).map_err(NetError::Unrecognised)?;
                            out.accesses.push(rendered);
                            Target::Access(out.accesses.len() - 1)
                        }
                        "Part" => {
                            out.parts.push(parse_part(item)?);
                            Target::Part(out.parts.len() - 1)
                        }
                        "Call" => {
                            out.parts.push(parse_call(item)?);
                            Target::Part(out.parts.len() - 1)
                        }
                        other => {
                            return Err(NetError::Unrecognised(format!(
                                "`{other}` among the parts"
                            )))
                        }
                    };
                    if by_uid.insert(uid, target).is_some() {
                        return Err(NetError::Malformed(format!("UId {uid} is used twice")));
                    }
                }
            }
            "Wires" => {
                for wire in elements(section) {
                    if local(wire) != "Wire" {
                        return Err(NetError::Unrecognised(format!(
                            "`{}` among the wires",
                            local(wire)
                        )));
                    }
                    let mut ends = Vec::new();
                    for end in elements(wire) {
                        ends.push(parse_end(end, &by_uid)?);
                    }
                    out.wires.push(ends);
                }
            }
            other => return Err(NetError::Unrecognised(format!("`{other}` in the network"))),
        }
    }
    Ok(out)
}

fn parse_end(end: XNode<'_, '_>, by_uid: &HashMap<&str, Target>) -> Result<End, NetError> {
    let lookup = || {
        let uid = end.attribute("UId").unwrap_or("");
        by_uid.get(uid).ok_or_else(|| {
            NetError::Malformed(format!(
                "a wire points at UId {uid}, which is not in the network"
            ))
        })
    };
    match local(end) {
        "Powerrail" => Ok(End::Rail),
        "OpenCon" => Ok(End::Open),
        "Openbranch" => Ok(End::OpenBranch),
        "IdentCon" => match lookup()? {
            Target::Access(index) => Ok(End::Operand(*index)),
            Target::Part(_) => Err(NetError::Malformed(
                "a wire treats an instruction as an operand".into(),
            )),
        },
        "NameCon" => match lookup()? {
            Target::Part(index) => {
                let pin = end
                    .attribute("Name")
                    .ok_or_else(|| NetError::Malformed("a wire names no pin".into()))?;
                Ok(End::Pin(*index, pin.to_string()))
            }
            Target::Access(_) => Err(NetError::Malformed(
                "a wire treats an operand as an instruction".into(),
            )),
        },
        other => Err(NetError::Unrecognised(format!("`{other}` on a wire"))),
    }
}

fn parse_part(item: XNode<'_, '_>) -> Result<Part, NetError> {
    let name = item
        .attribute("Name")
        .ok_or_else(|| NetError::Malformed("a part without a name".into()))?;
    let mut part = Part {
        name: name.to_string(),
        version: item.attribute("Version").map(str::to_string),
        disabled_eno: item
            .attribute("DisabledENO")
            .is_some_and(crate::xmlutil::is_true),
        ..Part::default()
    };
    for detail in elements(item) {
        let detail_name = detail.attribute("Name").unwrap_or("");
        match local(detail) {
            "Instance" => part.instance = Some(parse_instance(detail)?),
            "TemplateValue" => {
                part.templates
                    .insert(detail_name.to_string(), text_of(detail).trim().to_string());
            }
            "Negated" => {
                part.negated.insert(detail_name.to_string());
            }
            "Equation" => {
                if elements(detail).next().is_some() {
                    return Err(NetError::Unrecognised(format!(
                        "a structured equation in `{name}`"
                    )));
                }
                part.equation = Some(text_of(detail).trim().to_string());
            }
            // Display only: a type the editor inferred, a hidden pin, a note.
            "AutomaticTyped" | "Invisible" | "Comment" => {}
            other => {
                return Err(NetError::Unrecognised(format!(
                    "`{other}` inside the part `{name}`"
                )))
            }
        }
    }
    Ok(part)
}

fn parse_call(item: XNode<'_, '_>) -> Result<Part, NetError> {
    let info = child(item, "CallInfo")
        .ok_or_else(|| NetError::Malformed("a call without call information".into()))?;
    let name = info
        .attribute("Name")
        .ok_or_else(|| NetError::Malformed("a call without a block name".into()))?;
    let mut part = Part {
        name: name.to_string(),
        call: Some(info.attribute("BlockType").unwrap_or("").to_string()),
        ..Part::default()
    };
    for detail in elements(info) {
        match local(detail) {
            "Instance" => part.instance = Some(parse_instance(detail)?),
            "Parameter" => {
                let direction = match detail.attribute("Section").unwrap_or("") {
                    "Input" => Direction::Input,
                    "Output" | "Return" => Direction::Output,
                    "InOut" => Direction::InOut,
                    _ => Direction::Unknown,
                };
                part.parameters.push((
                    detail.attribute("Name").unwrap_or("").to_string(),
                    direction,
                ));
            }
            "Negated" => {
                part.negated
                    .insert(detail.attribute("Name").unwrap_or("").to_string());
            }
            "IntegerAttribute" | "StringAttribute" | "BooleanAttribute" | "Comment" => {}
            other => {
                return Err(NetError::Unrecognised(format!(
                    "`{other}` inside the call to `{name}`"
                )))
            }
        }
    }
    for detail in elements(item) {
        match local(detail) {
            "CallInfo" | "Comment" => {}
            "Negated" => {
                part.negated
                    .insert(detail.attribute("Name").unwrap_or("").to_string());
            }
            other => {
                return Err(NetError::Unrecognised(format!(
                    "`{other}` inside the call to `{name}`"
                )))
            }
        }
    }
    Ok(part)
}

fn parse_instance(instance: XNode<'_, '_>) -> Result<String, NetError> {
    access::render_path(instance.attribute("Scope").unwrap_or(""), instance, 0)
        .map_err(NetError::Unrecognised)
}

/// Where power comes from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Source {
    Rail,
    /// An output pin of a part.
    Out(usize, String),
}

/// Every connection of a network, sorted into power and operands.
#[derive(Debug, Clone, Default)]
pub(crate) struct Wiring {
    /// Per part: input pins that carry power, with what drives each.
    pub power_in: Vec<Vec<(String, Source)>>,
    /// Per part: input pins fed by an operand (index into `accesses`).
    pub operands_in: Vec<Vec<(String, usize)>>,
    /// Per part: output pins written to an operand, or left open (`None`).
    pub operands_out: Vec<Vec<(String, Option<usize>)>>,
    /// Per power source: the input pins it feeds, in file order.
    pub sinks: BTreeMap<Source, Vec<(usize, String)>>,
}

impl Wiring {
    /// Output pins of a part that feed power onwards.
    pub(crate) fn power_outputs(&self, part: usize) -> Vec<&str> {
        self.sinks
            .keys()
            .filter_map(|source| match source {
                Source::Out(index, pin) if *index == part => Some(pin.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Position of an input pin among the sinks of its source.
    pub(crate) fn sink_position(&self, source: &Source, part: usize, pin: &str) -> usize {
        self.sinks
            .get(source)
            .and_then(|sinks| sinks.iter().position(|(p, name)| *p == part && name == pin))
            .unwrap_or(usize::MAX)
    }
}

/// Sorts the wires into power flow and operands and checks the format's
/// rules: one source per wire, one driver per input pin.
pub(crate) fn classify(net: &FlgNet) -> Result<Wiring, NetError> {
    let count = net.parts.len();
    let mut wiring = Wiring {
        power_in: vec![Vec::new(); count],
        operands_in: vec![Vec::new(); count],
        operands_out: vec![Vec::new(); count],
        sinks: BTreeMap::new(),
    };
    let mut driven: BTreeSet<(usize, &str)> = BTreeSet::new();
    let malformed = |text: &str| NetError::Malformed(text.to_string());

    for wire in &net.wires {
        let Some((source, sinks)) = wire.split_first() else {
            return Err(malformed("a wire with nothing on it"));
        };
        if sinks.is_empty() {
            return Err(malformed("a wire that goes nowhere"));
        }
        for sink in sinks {
            match (source, sink) {
                (End::Rail, End::Pin(part, pin)) | (End::Pin(..), End::Pin(part, pin)) => {
                    let from = match source {
                        End::Pin(from_part, from_pin) => Source::Out(*from_part, from_pin.clone()),
                        _ => Source::Rail,
                    };
                    if !driven.insert((*part, pin.as_str())) {
                        return Err(malformed("an input pin with two drivers"));
                    }
                    if let Some(inputs) = wiring.power_in.get_mut(*part) {
                        inputs.push((pin.clone(), from.clone()));
                    }
                    wiring
                        .sinks
                        .entry(from)
                        .or_default()
                        .push((*part, pin.clone()));
                }
                (End::Operand(access), End::Pin(part, pin)) => {
                    if !driven.insert((*part, pin.as_str())) {
                        return Err(malformed("an input pin with two drivers"));
                    }
                    if let Some(inputs) = wiring.operands_in.get_mut(*part) {
                        inputs.push((pin.clone(), *access));
                    }
                }
                (End::Pin(part, pin), End::Operand(access)) => {
                    if let Some(outputs) = wiring.operands_out.get_mut(*part) {
                        outputs.push((pin.clone(), Some(*access)));
                    }
                }
                (End::Pin(part, pin), End::Open) => {
                    if let Some(outputs) = wiring.operands_out.get_mut(*part) {
                        outputs.push((pin.clone(), None));
                    }
                }
                (_, End::OpenBranch) | (End::OpenBranch, _) => {
                    return Err(NetError::Unrecognised("a branch that is left open".into()));
                }
                _ => return Err(malformed("a wire whose ends do not fit together")),
            }
        }
    }

    // A pin cannot be both fed and feeding.
    for (part, inputs) in wiring.power_in.iter().enumerate() {
        for (pin, _) in inputs {
            if wiring.sinks.contains_key(&Source::Out(part, pin.clone())) {
                return Err(malformed("a pin used as an input and as an output"));
            }
        }
    }
    Ok(wiring)
}

/// Orders pin names the way a person reads them: `in`, `in1`, `in2`, `in10`.
pub(crate) fn pin_order(a: &str, b: &str) -> Ordering {
    fn split(name: &str) -> (&str, Option<u64>) {
        let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = name.get(stem.len()..).unwrap_or("");
        (stem, digits.parse().ok())
    }
    split(a).cmp(&split(b)).then_with(|| a.cmp(b))
}

/// What goes on an input pin when the instruction is built.
pub(crate) enum PowerInput {
    /// Leave power pins out: the instruction sits in series on its one input.
    InSeries,
    /// Write these sub-rungs onto the power pins (a box with several).
    SubRungs(Vec<(String, rung_model::Node)>),
}

/// Builds the model instruction for a part: mnemonic, instance, modifiers
/// and operands. Operands are listed inputs first, then outputs, each group
/// in pin order, so the result does not depend on the order of wires in the
/// file. A block call lists its parameters in declaration order instead. The
/// one operand of a contact or coil is positional.
pub(crate) fn instruction(
    net: &FlgNet,
    wiring: &Wiring,
    index: usize,
    power: PowerInput,
    table: &InstructionSet,
) -> Instruction {
    let Some(part) = net.parts.get(index) else {
        return Instruction::new("?");
    };
    let mut out = Instruction::new(part.name.clone());
    out.instance = part.instance.clone();
    for (key, value) in &part.templates {
        out.attrs.insert(key.clone(), value.clone());
    }
    if let Some(kind) = &part.call {
        out.attrs.insert("call".into(), kind.clone());
    }
    if let Some(version) = &part.version {
        out.attrs.insert("version".into(), version.clone());
    }
    if part.disabled_eno {
        out.attrs.insert("DisabledENO".into(), "true".into());
    }
    if let Some(equation) = &part.equation {
        out.attrs.insert("Equation".into(), equation.clone());
    }

    let text_of_access = |access: usize| net.accesses.get(access).cloned();
    let mut used_negations: BTreeSet<&str> = BTreeSet::new();
    let mut negated = |pin: &str| {
        let hit = part.negated.get(pin);
        if let Some(name) = hit {
            used_negations.insert(name.as_str());
        }
        hit.is_some()
    };

    // Inputs: operands and, for a box with several power inputs, sub-rungs.
    let mut inputs: Vec<(String, Operand)> = Vec::new();
    for (pin, access) in wiring
        .operands_in
        .get(index)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let Some(rendered) = text_of_access(*access) else {
            continue;
        };
        let direction = part
            .parameters
            .iter()
            .find(|(name, _)| name == pin)
            .map(|(_, direction)| *direction)
            .filter(|direction| *direction != Direction::Unknown)
            .unwrap_or(Direction::Input);
        let mut operand = if pin == OPERAND_PIN && part.call.is_none() {
            Operand::positional(rendered.text)
        } else {
            let mut operand = Operand::input(pin.clone(), rendered.text);
            operand.direction = direction;
            operand.access = if direction == Direction::InOut {
                Access::ReadWrite
            } else {
                Access::Read
            };
            operand
        };
        operand.kind = rendered.kind;
        operand.negated = negated(pin);
        inputs.push((pin.clone(), operand));
    }
    if let PowerInput::SubRungs(sub_rungs) = power {
        for (pin, rung) in sub_rungs {
            let operand = Operand::power(pin.clone(), rung).with_negated(negated(&pin));
            inputs.push((pin, operand));
        }
    }
    inputs.sort_by(|a, b| pin_order(&a.0, &b.0));

    let mut outputs: Vec<(String, Operand)> = Vec::new();
    for (pin, access) in wiring
        .operands_out
        .get(index)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let rendered = access.and_then(text_of_access);
        let mut operand = if pin == OPERAND_PIN && part.call.is_none() {
            Operand::positional(
                rendered
                    .as_ref()
                    .map(|r| r.text.clone())
                    .unwrap_or_default(),
            )
        } else {
            Operand::output(
                pin.clone(),
                rendered
                    .as_ref()
                    .map(|r| r.text.clone())
                    .unwrap_or_default(),
            )
            .with_access(Access::Write)
        };
        operand.kind = rendered.map(|r| r.kind).unwrap_or(OperandKind::Unknown);
        operand.negated = negated(pin);
        outputs.push((pin.clone(), operand));
    }
    outputs.sort_by(|a, b| pin_order(&a.0, &b.0));

    let mut all: Vec<(String, Operand)> = inputs.into_iter().chain(outputs).collect();
    if part.call.is_some() {
        // A call lists its parameters in the order the block declares them.
        let declared = |pin: &str| {
            part.parameters
                .iter()
                .position(|(name, _)| name == pin)
                .unwrap_or(usize::MAX)
        };
        all.sort_by_key(|(pin, _)| declared(pin));
    }
    // The positional operand first, as the editor shows it.
    let (positional, named): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|(_, operand)| operand.pin.is_none());
    out.operands = positional
        .into_iter()
        .chain(named)
        .map(|(_, operand)| operand)
        .collect();

    // A negation on a pin that carries no operand (a power pin in series).
    let leftover: Vec<&str> = part
        .negated
        .iter()
        .map(String::as_str)
        .filter(|pin| !used_negations.contains(pin))
        .collect();
    if !leftover.is_empty() {
        out.attrs.insert("negated".into(), leftover.join(","));
    }

    if part.call.is_none() {
        table.apply(&mut out);
        apply_negation_to_symbol(&mut out);
    }
    out
}

/// A contact or coil whose operand is negated draws as its negated form.
fn apply_negation_to_symbol(instruction: &mut Instruction) {
    let operand_negated = instruction
        .operands
        .first()
        .is_some_and(|operand| operand.pin.is_none() && operand.negated);
    if !operand_negated {
        return;
    }
    instruction.symbol = match instruction.symbol {
        Symbol::Contact { edge, .. } => Symbol::Contact {
            negated: true,
            edge,
        },
        Symbol::Coil { latch, edge, .. } => Symbol::Coil {
            negated: true,
            latch,
            edge,
        },
        other => other,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_sort_the_way_people_count() {
        let mut pins = vec!["in10", "out", "in2", "in", "in1", "PT", "IN"];
        pins.sort_by(|a, b| pin_order(a, b));
        assert_eq!(pins, vec!["IN", "PT", "in", "in1", "in2", "in10", "out"]);
    }
}
