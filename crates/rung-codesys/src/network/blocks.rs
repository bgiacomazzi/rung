//! The function block diagram view of a network.
//!
//! Every box is drawn as a block, `AND` and `OR` included. Blocks whose
//! first input is another block stand in a row, left to right; a block on
//! any other input is drawn wired into that pin. A variable an output goes
//! to is written at the output pin; set and reset outputs are drawn as set
//! and reset coils after the block. Where no block stands before an output
//! (one variable assigned to another, or a value picked up from an earlier
//! row), the output is an element of its own named `assign`.

use super::stored::{
    assemble, block, deeper, flags, known_fields, negated, open_pin, operand, outputs, stop,
    stored, tree_operand, typed, Feed, Line, Part, Res, ASSIGN, BOX, OPEN_PIN, STORED_RESULT,
    TREE_OPERAND,
};
use crate::value::{Object, Value};
use std::collections::{HashMap, HashSet};

use rung_model::{Direction, Edge, Instruction, Latch, Node, Operand, OperandValue, Role};

/// The drawing of a network's items.
pub(super) fn diagram(items: &[Value]) -> Res<Node> {
    let view = View {
        variables: stored_variables(items)?,
    };
    let mut parts = Vec::with_capacity(items.len().min(64));
    for item in items {
        match typed(item) {
            Some((STORED_RESULT, result)) => match stored(result)? {
                (number, Some(_)) if view.variable(number).is_some() => {}
                (number, Some(input)) => parts.push(Part {
                    defines: Some(number),
                    line: view.row(input, 0)?,
                }),
                (_, None) => return stop("a stored result is used where nothing follows it"),
            },
            _ => parts.push(Part {
                defines: None,
                line: view.statement(item)?,
            }),
        }
    }
    assemble(parts, true)
}

/// Stored results that only hold a variable: number and operand item. Such
/// a result is one variable wired to several pins, and is written at each.
fn stored_variables(items: &[Value]) -> Res<HashMap<i64, &Object>> {
    let mut variables = HashMap::new();
    let mut numbers = HashSet::new();
    for item in items {
        if let Some((STORED_RESULT, result)) = typed(item) {
            if let (number, Some(input)) = stored(result)? {
                // Which of two would a later pin mean? Not for this reader to say.
                if !numbers.insert(number) {
                    return stop("a stored result is stored twice");
                }
                if let Some((TREE_OPERAND, variable)) = typed(input) {
                    variables.insert(number, variable);
                }
            }
        }
    }
    Ok(variables)
}

struct View<'a> {
    variables: HashMap<i64, &'a Object>,
}

impl View<'_> {
    fn variable(&self, number: i64) -> Option<&Object> {
        self.variables.get(&number).copied()
    }

    /// An item that ends in outputs or in a block nothing follows.
    fn statement(&self, item: &Value) -> Res<Line> {
        match typed(item) {
            Some((ASSIGN, item)) => self.assign(item),
            Some((BOX, item)) => self.boxed(item, 1, false),
            Some(_) => stop("the network holds an object of a type this reader does not know"),
            None => stop("the network holds an empty item"),
        }
    }

    /// The row of blocks that computes a value.
    fn row(&self, value: &Value, depth: usize) -> Res<Line> {
        let depth = deeper(depth)?;
        match typed(value) {
            Some((BOX, item)) => self.boxed(item, depth, true),
            Some((STORED_RESULT, item)) => match stored(item)? {
                (number, None) => Ok(Line {
                    from: Some(number),
                    nodes: Vec::new(),
                }),
                (_, Some(_)) => stop("a stored result inside another item"),
            },
            Some(_) => stop("the network holds an object of a type this reader does not know"),
            None => stop("a value is missing"),
        }
    }

    fn boxed(&self, item: &Object, depth: usize, continues: bool) -> Res<Line> {
        let inputs = item.list("InputItems");
        let mut feeds = Vec::with_capacity(inputs.len());
        for (index, input) in inputs.iter().enumerate() {
            feeds.push(self.feed(input, depth, index == 0)?);
        }
        block(item, feeds, continues)
    }

    /// What stands on one input of a block. The first input carries the
    /// row; a block on any other input is wired into the pin.
    fn feed(&self, input: &Value, depth: usize, first: bool) -> Res<Feed> {
        match typed(input) {
            None if input.is_null() => Ok(Feed::Open),
            Some((OPEN_PIN, open)) => open_pin(open).map(|()| Feed::Open),
            Some((TREE_OPERAND, item)) => variable(item),
            Some((STORED_RESULT, item)) => match stored(item)? {
                (number, None) => match self.variable(number) {
                    Some(item) => variable(item),
                    None if first => Ok(Feed::Main(Line { from: Some(number), nodes: Vec::new() })),
                    None => stop("the output of a block feeds several places, and not each by its first input"),
                },
                (_, Some(_)) => stop("a stored result inside another item"),
            },
            Some((BOX, _)) => {
                let line = self.row(input, depth)?;
                if first {
                    Ok(Feed::Main(line))
                } else if line.from.is_some() {
                    stop("the output of a block feeds several places, and not each by its first input")
                } else {
                    Ok(Feed::Side(Node::Series(line.nodes)))
                }
            }
            Some((ASSIGN, _)) => stop("a value is written to a variable in the middle of a row, which this reader does not draw"),
            Some(_) => stop("a block input is fed by an object of a type this reader does not know"),
            None => stop("a block input is fed by something that is not an object"),
        }
    }

    /// `value -> output variable(s)`.
    fn assign(&self, item: &Object) -> Res<Line> {
        known_fields(
            item,
            "an assignment",
            &["Flags", "Id", "OutputItems", "RValue"],
        )?;
        if flags(item, "an assignment")? != 0 {
            return stop(
                "an assignment has a non-zero flag value, which this reader does not know",
            );
        }
        let mut targets = Vec::new();
        for output in outputs(item)? {
            let Some(object) = output else {
                return stop("an assignment has an empty output");
            };
            let parts = operand(object)?;
            let latch = match parts.flags {
                0 => Latch::None,
                2 => Latch::Set,
                3 => Latch::Reset,
                other => {
                    return stop(format!(
                        "an output has flag value {other}, which this reader does not know"
                    ))
                }
            };
            targets.push((parts.text, latch));
        }
        if targets.is_empty() {
            return stop("an assignment has no output");
        }
        let latched = targets.iter().any(|(_, latch)| *latch != Latch::None);
        let Some(value) = item.get("RValue") else {
            return stop("an assignment has no value");
        };
        // The usual case: a block, and the variables written at its output.
        if let (Some((BOX, source)), false) = (typed(value), latched) {
            let mut line = self.boxed(source, 1, false)?;
            let Some(Node::Instruction(last)) = line.nodes.last_mut() else {
                return stop("an assignment has no value");
            };
            write_at_first_output(last, targets.iter().map(|(text, _)| *text))?;
            return Ok(line);
        }
        match self.feed(value, 1, true)? {
            Feed::Main(mut line) if latched => {
                let coils: Vec<Node> = targets
                    .into_iter()
                    .map(|(text, latch)| Instruction::coil(text, false, latch, Edge::None).into())
                    .collect();
                match coils.len() {
                    1 => line.nodes.extend(coils),
                    _ => line.nodes.push(Node::Parallel(coils)),
                }
                Ok(line)
            }
            Feed::Main(mut line) => {
                line.nodes.push(assignment(None, &targets));
                Ok(line)
            }
            Feed::Text { .. } if latched => {
                stop("a variable is set or reset straight from another, with no block between")
            }
            Feed::Text { text, negated } => {
                let source = Operand {
                    direction: Direction::Input,
                    negated,
                    value: OperandValue::Text(text),
                    ..Operand::default()
                };
                Ok(Line {
                    from: None,
                    nodes: vec![assignment(Some(source), &targets)],
                })
            }
            Feed::Open | Feed::Side(_) => stop("an assignment has no value"),
        }
    }
}

/// An output that no block stands before: the variables written, and the
/// variable read when the value does not come along the row.
fn assignment(source: Option<Operand>, targets: &[(&str, Latch)]) -> Node {
    let mut element = Instruction::new("assign").with_role(Role::Action);
    element.operands.extend(source);
    for (text, _) in targets {
        element.operands.push(Operand {
            direction: Direction::Output,
            value: OperandValue::Text((*text).to_string()),
            ..Operand::default()
        });
    }
    element.into()
}

/// A variable or literal on a pin. Flag value 1 is a negated pin.
fn variable(item: &Object) -> Res<Feed> {
    let (parts, _) = tree_operand(item)?;
    Ok(Feed::Text {
        text: parts.text.to_string(),
        negated: negated(&parts, "a block input")?,
    })
}

/// Writes the variables a block's result goes to at its first output pin,
/// one pin entry per variable. An operator stores no output pins; its
/// result pin is named as the vendor's export names it, `Out1`.
fn write_at_first_output<'t>(
    block: &mut Instruction,
    targets: impl Iterator<Item = &'t str>,
) -> Res<()> {
    let at = block
        .operands
        .iter()
        .position(|pin| pin.direction == Direction::Output);
    let (at, name) = match at {
        Some(at) => match block.operands.get(at) {
            Some(pin) if pin.value == OperandValue::Empty => (at, pin.pin.clone()),
            _ => return stop("the first output of a block is assigned twice"),
        },
        None => (block.operands.len(), Some("Out1".to_string())),
    };
    let pins: Vec<Operand> = targets
        .map(|text| Operand {
            pin: name.clone(),
            direction: Direction::Output,
            value: if text.is_empty() {
                OperandValue::Empty
            } else {
                OperandValue::Text(text.to_string())
            },
            ..Operand::default()
        })
        .collect();
    let end = (at + 1).min(block.operands.len());
    block.operands.splice(at..end, pins);
    Ok(())
}
