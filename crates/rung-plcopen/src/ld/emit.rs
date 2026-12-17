//! The last step of the ladder conversion: from the reduced tree and the
//! parts it refers to, to model nodes and instructions.
//!
//! What goes where on an instruction, because fingerprints depend on it:
//!
//! * A contact or coil is built with `Instruction::contact` / `coil`, which
//!   put `negated`, `edge` and set/reset into the fingerprinted attributes.
//! * A block's mnemonic is its `typeName`, its instance is `instanceName`,
//!   and every pin the file lists is an operand, in file order: inputs,
//!   in-outs, outputs. A pin wired to a variable holds that text. A pin left
//!   open, and the pin the rung's power passes through, hold nothing.
//! * Which input the power comes in on and which output it leaves by are the
//!   attributes `power_in` and `power_out` (pin names). `power_out` is absent
//!   when nothing follows the block.
//! * A second input fed by contacts holds its own sub-rung.
//! * `negated` on a pin is the operand's `negated`; `edge` and `storage` on a
//!   pin are attributes named `edge.<pin>` and `storage.<pin>`.

use super::circuit::{Circuit, PinUse};
use super::index::{Kind, Modifiers};
use super::reduce::{Shape, Tree};
use rung_model::{Direction, Instruction, Node, Operand, OperandKind, OperandValue, Role, Symbol};

impl Circuit<'_, '_, '_> {
    /// Where a part is drawn: orders parallel legs top to bottom, and in
    /// file order where the file gives no positions.
    pub(super) fn drawing_key(&self, part: usize) -> (i64, usize) {
        match self
            .parts
            .get(part)
            .and_then(|p| self.index.elements.get(p.element))
        {
            Some(element) => (element.y, element.order),
            None => (0, part),
        }
    }

    /// Turns a reduced tree into a model node. The tree is at most
    /// `MAX_NODE_DEPTH` deep, which bounds the recursion.
    pub(super) fn build_node(&mut self, tree: Tree) -> Node {
        match tree.shape {
            Shape::Leaf(part) => Node::Instruction(self.instruction(part)),
            Shape::Series(items) => Node::Series(
                items
                    .into_iter()
                    .map(|item| self.build_node(item))
                    .collect(),
            ),
            Shape::Parallel(mut legs) => {
                legs.sort_by_key(|leg| leg.key);
                Node::Parallel(legs.into_iter().map(|leg| self.build_node(leg)).collect())
            }
        }
    }

    fn instruction(&mut self, part_number: usize) -> Instruction {
        let Some(part) = self.parts.get_mut(part_number) else {
            return Instruction::default();
        };
        let Some(element) = self.index.elements.get(part.element) else {
            return Instruction::default();
        };
        let modifiers = &element.modifiers;
        match &element.kind {
            Kind::Contact { variable } => {
                let mut contact =
                    Instruction::contact(variable.clone(), modifiers.negated, modifiers.edge);
                // The schema allows `storage` on a contact. It has no drawing;
                // it is kept so that a change to it is still a change.
                for (key, value) in modifiers.pairs() {
                    if key == "storage" {
                        contact.attrs.insert(key.to_string(), value.to_string());
                    }
                }
                contact
            }
            Kind::Coil { variable } => Instruction::coil(
                variable.clone(),
                modifiers.negated,
                modifiers.latch,
                modifiers.edge,
            ),
            Kind::Jump { label } => Instruction::new("jump")
                .with_role(Role::Action)
                .with_symbol(Symbol::Jump)
                .with_operand(Operand::positional(*label).with_kind(OperandKind::Name)),
            Kind::Return => Instruction::new("return")
                .with_role(Role::Action)
                .with_symbol(Symbol::Return),
            Kind::Block {
                type_name,
                instance,
                inputs,
                in_outs,
                outputs,
            } => {
                let mut block = Instruction::new(*type_name);
                block.instance = instance.map(str::to_string);
                for (pin, usage) in inputs.iter().zip(part.pins.iter()) {
                    let value = match usage {
                        PinUse::Unconnected => OperandValue::Empty,
                        PinUse::Text(text) => text_value(text),
                        PinUse::Main => {
                            block
                                .attrs
                                .insert("power_in".to_string(), pin.name.to_string());
                            OperandValue::Empty
                        }
                        PinUse::Side(side) => {
                            let node = part
                                .side_nodes
                                .get_mut(*side)
                                .and_then(Option::take)
                                .unwrap_or_default();
                            OperandValue::Power(Box::new(node))
                        }
                    };
                    let kind = match &value {
                        OperandValue::Text(text) => operand_kind(text),
                        _ => OperandKind::Unknown,
                    };
                    pin_attrs(&mut block, pin.name, &pin.modifiers);
                    block.operands.push(Operand {
                        pin: Some(pin.name.to_string()),
                        direction: Direction::Input,
                        negated: pin.modifiers.negated,
                        value,
                        kind,
                        ..Operand::default()
                    });
                }
                for (pin, text) in in_outs.iter().zip(part.in_outs.iter()) {
                    pin_attrs(&mut block, pin.name, &pin.modifiers);
                    let value = text.as_deref().map(text_value).unwrap_or_default();
                    let kind = text.as_deref().map(operand_kind).unwrap_or_default();
                    block.operands.push(Operand {
                        pin: Some(pin.name.to_string()),
                        direction: Direction::InOut,
                        negated: pin.modifiers.negated,
                        value,
                        kind,
                        ..Operand::default()
                    });
                }
                if let Some(name) = &part.power_out {
                    block.attrs.insert("power_out".to_string(), name.clone());
                }
                for pin in outputs {
                    pin_attrs(&mut block, pin.name, &pin.modifiers);
                    let mut texts: Vec<&str> = pin.expression.iter().map(String::as_str).collect();
                    texts.extend(
                        part.assigned
                            .iter()
                            .filter(|(name, _)| name == pin.name)
                            .map(|(_, text)| text.as_str()),
                    );
                    if texts.is_empty() {
                        texts.push("");
                    }
                    for text in texts {
                        block.operands.push(Operand {
                            pin: Some(pin.name.to_string()),
                            direction: Direction::Output,
                            negated: pin.modifiers.negated,
                            value: text_value(text),
                            kind: operand_kind(text),
                            ..Operand::default()
                        });
                    }
                }
                block
            }
            _ => Instruction::default(),
        }
    }
}

fn text_value(text: &str) -> OperandValue {
    if text.is_empty() {
        OperandValue::Empty
    } else {
        OperandValue::Text(text.to_string())
    }
}

/// Edge and storage modifiers on a block pin have no field of their own in
/// the model, so they are kept as instruction attributes named after the pin.
fn pin_attrs(block: &mut Instruction, pin: &str, modifiers: &Modifiers) {
    for (key, value) in modifiers.pairs() {
        if key != "negated" {
            block
                .attrs
                .insert(format!("{key}.{pin}"), value.to_string());
        }
    }
}

/// A hint for the cross-reference: what the text wired to a pin looks like.
/// Not part of any fingerprint.
fn operand_kind(text: &str) -> OperandKind {
    let text = text.trim();
    let Some(first) = text.chars().next() else {
        return OperandKind::Unknown;
    };
    if text.chars().all(|c| c == '?') {
        return OperandKind::Placeholder;
    }
    if text.eq_ignore_ascii_case("TRUE") || text.eq_ignore_ascii_case("FALSE") {
        return OperandKind::Literal;
    }
    let is_path = text
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']' | ',' | '%'));
    if (first.is_alphabetic() || first == '_' || first == '%') && is_path {
        return OperandKind::Tag;
    }
    let is_literal = text
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '#' | '+' | '-' | '\'' | ':'));
    if is_literal
        && (first.is_ascii_digit()
            || first == '-'
            || first == '+'
            || first == '\''
            || text.contains('#'))
    {
        return OperandKind::Literal;
    }
    OperandKind::Expression
}
