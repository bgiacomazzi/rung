//! The ladder view of a network.
//!
//! Two stored forms occur. One marks contacts and coils and uses branch
//! objects (files of one vendor edition). The other, which CODESYS itself
//! writes, builds the rung from `AND` and `OR` boxes and stored
//! intermediate results.

use super::stored::{
    assemble, block, deeper, flags, is_gate, known_fields, leg, negated, open_pin, operand,
    outputs, shown, stop, stored, tree_operand, typed, Feed, Line, Part, Parts, Res, ASSIGN, BOX,
    BRANCH, OPEN_PIN, POWER_IN, STORED_RESULT, TREE_OPERAND,
};
use crate::value::{Object, Value};
use rung_model::{Edge, Instruction, Latch, Node};

/// The rung of a network's items.
pub(super) fn rung(items: &[Value]) -> Res<Node> {
    let mut parts = Vec::with_capacity(items.len().min(64));
    for item in items {
        parts.push(match typed(item) {
            Some((STORED_RESULT, result)) => match stored(result)? {
                (number, Some(input)) => Part {
                    defines: Some(number),
                    line: power(input, 0, true)?,
                },
                (_, None) => return stop("a stored result is used where nothing follows it"),
            },
            _ => Part {
                defines: None,
                line: statement(item, 0)?,
            },
        });
    }
    assemble(parts, false)
}

/// A contact. Flag value 0 is a plain contact and 1 a negated one.
fn contact(parts: &Parts<'_>) -> Res<Node> {
    Ok(Instruction::contact(parts.text, negated(parts, "a contact")?, Edge::None).into())
}

/// A coil. Flag value 0 is a plain coil, 2 a set coil and 3 a reset coil.
fn coil(parts: &Parts<'_>) -> Res<Node> {
    if !parts.boolean {
        return stop("an assignment to a variable that is not marked boolean");
    }
    let latch = match parts.flags {
        0 => Latch::None,
        2 => Latch::Set,
        3 => Latch::Reset,
        other => {
            return stop(format!(
                "a coil has flag value {other}, which this reader does not know"
            ))
        }
    };
    Ok(Instruction::coil(parts.text, false, latch, Edge::None).into())
}

/// Something that ends a rung: an assignment to coils, a box nothing
/// follows, or a branch whose legs each end the rung.
fn statement(value: &Value, depth: usize) -> Res<Line> {
    let depth = deeper(depth)?;
    match typed(value) {
        Some((ASSIGN, item)) => assign(item, depth),
        Some((BOX, item)) if is_gate(item, "And")? => last_in_row(item, depth),
        Some((BOX, item)) if is_gate(item, "Or")? => {
            stop("contacts side by side end the rung without a coil or a box")
        }
        Some((BOX, item)) => boxed(item, depth, false, true),
        Some((BRANCH, item)) => branch(item, depth, statement),
        Some((STORED_RESULT, _)) => stop("a stored result inside another item"),
        Some(_) => stop("the network holds an object of a type this reader does not know"),
        None => stop("the network holds an empty item"),
    }
}

/// Something power flows through: a contact, contacts in series or side by
/// side, a box with more after it. `head` says nothing stands before it on
/// the rung, which is the only place a stored result can be picked up.
fn power(value: &Value, depth: usize, head: bool) -> Res<Line> {
    let depth = deeper(depth)?;
    match typed(value) {
        Some((POWER_IN, item)) => {
            known_fields(item, "a power connection", &["Flags", "Id", "Input"])?;
            if flags(item, "a power connection")? != 0 || item.get("Input").is_some_and(|input| !input.is_null()) {
                return stop("a power connection carries content, which this reader does not know");
            }
            Ok(Line::default())
        }
        Some((TREE_OPERAND, item)) => {
            let (parts, is_contact) = tree_operand(item)?;
            if !stands_as_contact(&parts, is_contact) {
                return stop("a value that is not boolean stands where a contact is expected");
            }
            Ok(Line { from: None, nodes: vec![contact(&parts)?] })
        }
        Some((BOX, item)) => boxed(item, depth, true, head),
        Some((BRANCH, item)) => branch(item, depth, |tree, depth| power(tree, depth, false)),
        Some((STORED_RESULT, item)) => match stored(item)? {
            (number, None) if head => Ok(Line { from: Some(number), nodes: Vec::new() }),
            (_, None) => stop("a stored result is used in the middle of a rung, which is not a series and parallel circuit"),
            (_, Some(_)) => stop("a stored result inside another item"),
        },
        Some(_) => stop("the network holds an object of a type this reader does not know"),
        None => stop("a condition is empty"),
    }
}

/// An operand in the power path is a contact when the file marks it as one,
/// or, in files written before that mark existed, when it is boolean.
fn stands_as_contact(parts: &Parts<'_>, is_contact: Option<bool>) -> bool {
    is_contact.unwrap_or(parts.boolean)
}

/// A row that ends the rung in a box: stored as an AND whose last input is
/// an open pin, standing for the output nothing is connected to.
fn last_in_row(item: &Object, depth: usize) -> Res<Line> {
    let inputs = item.list("InputItems");
    let Some((open, row)) = inputs.split_last() else {
        return stop("an AND with no inputs");
    };
    match typed(open) {
        Some((OPEN_PIN, open)) => open_pin(open)?,
        _ => return stop("a row of contacts ends the rung without a coil or a box"),
    }
    let Some((last, before)) = row.split_last() else {
        return stop("an AND with no inputs");
    };
    let mut line = series(before, depth, true)?;
    match typed(last) {
        Some((BOX, last)) if !is_gate(last, "And")? => {
            line.nodes.extend(boxed(last, depth, false, false)?.nodes)
        }
        _ => return stop("a row ends in something other than a box"),
    }
    Ok(line)
}

/// Conditions one after another.
fn series(inputs: &[Value], depth: usize, head: bool) -> Res<Line> {
    let mut line = Line::default();
    for (index, input) in inputs.iter().enumerate() {
        let part = power(input, depth, head && index == 0)?;
        if index == 0 {
            line.from = part.from;
        }
        line.nodes.extend(part.nodes);
    }
    Ok(line)
}

/// A box in the rung. An `AND` is its inputs in series and an `OR` its
/// inputs side by side, which is how CODESYS stores contacts in a row and
/// a parallel branch. Any other box is a block: the rung enters at its
/// first input (`EN` when the box has one) and, when `continues`, leaves by
/// its first output.
fn boxed(item: &Object, depth: usize, continues: bool, head: bool) -> Res<Line> {
    let inputs = item.list("InputItems");
    if is_gate(item, "And")? {
        return series(inputs, depth, head);
    }
    if is_gate(item, "Or")? {
        let mut legs = Vec::with_capacity(inputs.len());
        for input in inputs {
            let nodes = power(input, depth, false)?.nodes;
            if nodes.is_empty() {
                return stop("an OR with an input that holds nothing");
            }
            legs.push(leg(nodes));
        }
        return match legs.len() {
            0 | 1 => stop("an OR with fewer than two inputs"),
            _ => Ok(Line {
                from: None,
                nodes: vec![Node::Parallel(legs)],
            }),
        };
    }
    let has_en = item.flag("EN") == Some(true);
    let mut feeds = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        feeds.push(if index == 0 {
            first_input(input, depth, head, has_en)?
        } else {
            later_input(input, depth)?
        });
    }
    block(item, feeds, continues)
}

/// The input the rung enters a box by.
fn first_input(input: &Value, depth: usize, head: bool, has_en: bool) -> Res<Feed> {
    match typed(input) {
        None if input.is_null() => Ok(Feed::Open),
        Some((OPEN_PIN, open)) => open_pin(open).map(|()| Feed::Open),
        Some((TREE_OPERAND, item)) => {
            let (parts, is_contact) = tree_operand(item)?;
            if stands_as_contact(&parts, is_contact) {
                Ok(Feed::Main(Line {
                    from: None,
                    nodes: vec![contact(&parts)?],
                }))
            } else if has_en {
                stop("a value that is not boolean stands where a contact is expected")
            } else {
                Ok(Feed::Text {
                    text: parts.text.to_string(),
                    negated: negated(&parts, "a box input")?,
                })
            }
        }
        _ => power(input, depth, head).map(Feed::Main),
    }
}

/// Any other input of a box: a variable written at the pin, or a sub-rung
/// wired into it.
fn later_input(input: &Value, depth: usize) -> Res<Feed> {
    match typed(input) {
        None if input.is_null() => Ok(Feed::Open),
        Some((OPEN_PIN, open)) => open_pin(open).map(|()| Feed::Open),
        Some((TREE_OPERAND, item)) => {
            let (parts, is_contact) = tree_operand(item)?;
            if is_contact == Some(true) {
                return stop(
                    "a contact feeds a second input of a box, which this reader does not draw",
                );
            }
            Ok(Feed::Text {
                text: parts.text.to_string(),
                negated: negated(&parts, "a box input")?,
            })
        }
        Some((BOX, _)) => Ok(Feed::Side(Node::Series(power(input, depth, false)?.nodes))),
        _ => stop("a second input of a box is fed by something other than a variable or a box"),
    }
}

/// A branch: what comes before it, then its legs side by side.
fn branch(item: &Object, depth: usize, each: fn(&Value, usize) -> Res<Line>) -> Res<Line> {
    known_fields(item, "a branch", &["Id", "Input", "Mode", "Trees"])?;
    match item.get("Mode").and_then(Value::as_name) {
        Some("Sequential") => {}
        Some(other) => {
            return stop(format!(
                "a branch has the mode {}, which this reader does not know",
                shown(other)
            ))
        }
        None => return stop("a branch has no mode"),
    }
    let mut nodes = match item.get("Input") {
        None | Some(Value::Null) => Vec::new(),
        Some(input) => power(input, depth, false)?.nodes,
    };
    let trees = item.list("Trees");
    let mut legs = Vec::with_capacity(trees.len());
    for tree in trees {
        legs.push(leg(each(tree, depth)?.nodes));
    }
    match legs.len() {
        0 => return stop("a branch has no legs"),
        1 => nodes.extend(legs),
        _ => nodes.push(Node::Parallel(legs)),
    }
    Ok(Line { from: None, nodes })
}

/// `condition -> coil(s)`.
fn assign(item: &Object, depth: usize) -> Res<Line> {
    known_fields(
        item,
        "an assignment",
        &["Flags", "Id", "OutputItems", "RValue"],
    )?;
    if flags(item, "an assignment")? != 0 {
        return stop("an assignment has a non-zero flag value, which this reader does not know");
    }
    let mut line = match item.get("RValue") {
        None | Some(Value::Null) => return stop("an assignment has no condition"),
        Some(value) => power(value, depth, true)?,
    };
    let mut coils = Vec::new();
    for output in outputs(item)? {
        match output {
            Some(object) => coils.push(coil(&operand(object)?)?),
            None => return stop("an assignment has an empty output"),
        }
    }
    match coils.len() {
        0 => return stop("an assignment has no output"),
        1 => line.nodes.extend(coils),
        _ => line.nodes.push(Node::Parallel(coils)),
    }
    Ok(line)
}
