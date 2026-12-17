//! The text form of a graph that is kept but not drawn: a ladder network
//! that is not a series/parallel circuit, or a whole function block diagram.
//!
//! One line per element, producers before consumers (ties in file order),
//! each element renumbered `n1`, `n2`, ... in that order and each input
//! written with the new numbers:
//!
//! ```text
//! n1 contact a <- rail
//! n2 contact b <- rail
//! n3 contact{negated=true} c <- n1, n2
//! n4 block TON@T1
//!   in IN <- n3
//!   in PT <- n5
//!   out Q
//! ```
//!
//! Coordinates, local ids and comments are not part of the text. The
//! numbering follows the wiring first and the file order second, so two
//! exports of the same logic give the same text unless the editor both
//! renumbers and reorders unconnected elements.

use super::index::{Element, InPin, Index, Kind, Modifiers, Wire};
use crate::outline::{self, IdMap};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// Writes the netlist of the elements in `members` (indexes into
/// `index.elements`, in file order). `with_execution_order` adds each
/// element's `executionOrderId`, which changes what a function block diagram
/// computes and is meaningless in ladder.
pub(crate) fn write(
    index: &Index<'_, '_>,
    members: &[usize],
    with_execution_order: bool,
) -> String {
    let numbers = number_in_wiring_order(index, members);
    let mut ordered: Vec<(usize, usize)> = numbers
        .iter()
        .map(|(element, number)| (*number, *element))
        .collect();
    ordered.sort_unstable();

    let mut ids = IdMap::default();
    for (number, element) in &ordered {
        if let Some(id) = index.elements.get(*element).and_then(|e| e.id) {
            ids.set(id, *number);
        }
    }

    let source = |wire: &Wire<'_>| -> String {
        let Some(producer) = index.producer(wire) else {
            return "?".to_string();
        };
        let name = match numbers.get(&producer) {
            Some(number) => format!("n{number}"),
            None => match index.elements.get(producer).map(|e| &e.kind) {
                Some(Kind::LeftRail) => "rail".to_string(),
                _ => "outside".to_string(),
            },
        };
        match wire.formal {
            Some(formal) if !formal.is_empty() => format!("{name}.\"{}\"", outline::escape(formal)),
            _ => name,
        }
    };
    let sources = |wires: &[Wire<'_>]| -> String {
        let mut names: Vec<String> = wires.iter().map(&source).collect();
        names.sort();
        names.dedup();
        names.join(", ")
    };

    let mut out = String::new();
    for (number, element_index) in &ordered {
        let Some(element) = index.elements.get(*element_index) else {
            continue;
        };
        if matches!(element.kind, Kind::Other) || element.unreadable.is_some() {
            outline::write(element.node, &ids, 0, &mut out);
            continue;
        }
        out.push_str(&format!("n{number} {}", element.tag));
        out.push_str(&braces(&element.modifiers, element, with_execution_order));
        let text = main_text(element);
        if !text.is_empty() {
            out.push(' ');
            out.push_str(&outline::escape(&text));
        }
        if let Some(expression) = &element.input_expression {
            out.push_str(&format!(" <- expression {}", outline::escape(expression)));
        } else if !element.wires.is_empty() {
            out.push_str(&format!(" <- {}", sources(&element.wires)));
        }
        out.push('\n');
        if let Kind::Block {
            inputs,
            in_outs,
            outputs,
            ..
        } = &element.kind
        {
            let mut pin_line = |word: &str, pin: &InPin<'_>| {
                out.push_str(&format!("  {word} {}", outline::escape(pin.name)));
                out.push_str(&pin_braces(&pin.modifiers));
                if let Some(expression) = &pin.expression {
                    out.push_str(&format!(" <- expression {}", outline::escape(expression)));
                } else if !pin.wires.is_empty() {
                    out.push_str(&format!(" <- {}", sources(&pin.wires)));
                }
                out.push('\n');
            };
            for pin in inputs {
                pin_line("in", pin);
            }
            for pin in in_outs {
                pin_line("inout", pin);
            }
            for pin in outputs {
                out.push_str(&format!("  out {}", outline::escape(pin.name)));
                out.push_str(&pin_braces(&pin.modifiers));
                if let Some(expression) = &pin.expression {
                    out.push_str(&format!(" => {}", outline::escape(expression)));
                }
                out.push('\n');
            }
        }
    }
    out
}

/// The words after the element name: a variable, an expression, a label, a
/// block's type and instance.
fn main_text(element: &Element<'_, '_>) -> String {
    match &element.kind {
        Kind::Contact { variable } | Kind::Coil { variable } => variable.clone(),
        Kind::InVariable { expression }
        | Kind::OutVariable { expression }
        | Kind::InOutVariable { expression } => expression.clone(),
        Kind::Label { label } | Kind::Jump { label } => (*label).to_string(),
        Kind::Block {
            type_name,
            instance,
            ..
        } => match instance {
            Some(instance) => format!("{type_name}@{instance}"),
            None => (*type_name).to_string(),
        },
        Kind::ParallelBranch { mode } => format!("mode={}", mode.unwrap_or("")),
        _ => String::new(),
    }
}

fn braces(modifiers: &Modifiers, element: &Element<'_, '_>, with_execution_order: bool) -> String {
    let mut pairs: Vec<String> = modifiers
        .pairs()
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    if with_execution_order {
        if let Some(order) = element.execution_order {
            pairs.push(format!("order={}", outline::escape(order)));
        }
    }
    if pairs.is_empty() {
        String::new()
    } else {
        format!("{{{}}}", pairs.join(","))
    }
}

fn pin_braces(modifiers: &Modifiers) -> String {
    let pairs: Vec<String> = modifiers
        .pairs()
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    if pairs.is_empty() {
        String::new()
    } else {
        format!("{{{}}}", pairs.join(","))
    }
}

/// Numbers the members from 1: producers before consumers, ties in file
/// order. Elements on a wiring loop cannot be ordered and come last, in file
/// order.
fn number_in_wiring_order(index: &Index<'_, '_>, members: &[usize]) -> HashMap<usize, usize> {
    let mut waiting_for: HashMap<usize, usize> = members.iter().map(|m| (*m, 0)).collect();
    let mut consumers: HashMap<usize, Vec<usize>> = HashMap::new();
    for member in members {
        let Some(element) = index.elements.get(*member) else {
            continue;
        };
        for wire in element.all_wires() {
            let Some(producer) = index.producer(wire) else {
                continue;
            };
            if producer == *member || !waiting_for.contains_key(&producer) {
                continue;
            }
            if let Some(count) = waiting_for.get_mut(member) {
                *count += 1;
            }
            consumers.entry(producer).or_default().push(*member);
        }
    }
    let mut ready: BinaryHeap<Reverse<usize>> = members
        .iter()
        .filter(|m| waiting_for.get(*m) == Some(&0))
        .map(|m| Reverse(*m))
        .collect();
    let mut numbers: HashMap<usize, usize> = HashMap::new();
    while let Some(Reverse(element)) = ready.pop() {
        if numbers.contains_key(&element) {
            continue;
        }
        numbers.insert(element, numbers.len() + 1);
        for consumer in consumers.get(&element).map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(count) = waiting_for.get_mut(consumer) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    ready.push(Reverse(*consumer));
                }
            }
        }
    }
    let mut rest: Vec<usize> = members
        .iter()
        .copied()
        .filter(|m| !numbers.contains_key(m))
        .collect();
    rest.sort_unstable();
    rest.dedup();
    for element in rest {
        numbers.insert(element, numbers.len() + 1);
    }
    numbers
}
