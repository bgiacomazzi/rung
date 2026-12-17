//! How an instruction is named in a sentence, and what its operands are called.
//!
//! The model keeps operands as the file writes them and has no names for
//! positional operands, so the few names a sentence needs (a timer's preset,
//! the limits of a limit test) are listed here. The list is short on purpose:
//! anything not on it gets the generic wording, which is always correct.

use rung_model::{canonical, Direction, Instruction, Node, Operand, OperandValue, Role, Symbol};

/// The mnemonic used for comparing, in upper case.
pub(crate) fn key(instruction: &Instruction) -> String {
    instruction.canonical_mnemonic().to_uppercase()
}

/// What an instruction is, as far as the wording goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Timer,
    Counter,
    Contact,
    Coil,
    Condition,
    Action,
    Other,
}

/// Classifies an instruction from its mnemonic, symbol and role.
pub(crate) fn class(instruction: &Instruction) -> Class {
    match key(instruction).as_str() {
        "TON" | "TOF" | "RTO" | "TP" | "TONR" => return Class::Timer,
        "CTU" | "CTD" | "CTUD" => return Class::Counter,
        _ => {}
    }
    match (instruction.symbol, instruction.role) {
        (Symbol::Contact { .. }, _) => Class::Contact,
        (Symbol::Coil { .. }, _) => Class::Coil,
        (_, Role::Condition) => Class::Condition,
        (_, Role::Action) => Class::Action,
        _ => Class::Other,
    }
}

/// True for anything that only passes or blocks power.
pub(crate) fn is_condition(instruction: &Instruction) -> bool {
    matches!(class(instruction), Class::Contact | Class::Condition)
}

/// True when every operand is positional, as in Rockwell neutral text.
fn positional(instruction: &Instruction) -> bool {
    instruction
        .operands
        .iter()
        .all(|operand| operand.pin.is_none())
}

/// Index of the preset operand of a timer or counter, when it is known.
fn preset_index(instruction: &Instruction) -> Option<usize> {
    let wanted = match class(instruction) {
        Class::Timer => "PT",
        Class::Counter => "PV",
        _ => return None,
    };
    if let Some(index) = instruction.operands.iter().position(|operand| {
        operand
            .pin
            .as_deref()
            .is_some_and(|pin| pin.eq_ignore_ascii_case(wanted))
    }) {
        return Some(index);
    }
    // Rockwell: TON(timer,preset,accum), CTU(counter,preset,accum).
    let rockwell = matches!(
        key(instruction).as_str(),
        "TON" | "TOF" | "RTO" | "CTU" | "CTD"
    );
    (rockwell && positional(instruction) && instruction.operands.len() >= 2).then_some(1)
}

/// The preset of a timer or counter as written on the rung. `None` when the
/// instruction has none or the rung does not state it (Logix writes `?` when
/// the value lives in the tag).
pub(crate) fn preset(instruction: &Instruction) -> Option<String> {
    let operand = instruction.operands.get(preset_index(instruction)?)?;
    let text = operand.text()?;
    // `?` on a Logix rung: the reader's hint holds the preset from the tag.
    let value = if text == "?" {
        operand.shown.as_deref()?
    } else {
        text
    };
    Some(with_unit(instruction, value))
}

/// A preset with its unit where the unit is certain: a Logix timer counts
/// milliseconds. Anything that is not a plain number is left as written.
pub(crate) fn with_unit(instruction: &Instruction, value: &str) -> String {
    let logix_timer =
        matches!(key(instruction).as_str(), "TON" | "TOF" | "RTO") && positional(instruction);
    let number = !value.is_empty() && value.chars().all(|c| c.is_ascii_digit());
    if logix_timer && number {
        format!("{value} ms")
    } else {
        value.to_string()
    }
}

/// True when the node is a parallel branch with a leg that is a plain wire:
/// power always passes it, whatever the other legs hold.
pub(crate) fn has_empty_leg(node: &Node) -> bool {
    matches!(node, Node::Parallel(legs) if legs.iter().any(Node::is_wire))
}

/// What the operand at `index` is called in a sentence, when it has a name.
pub(crate) fn operand_name(instruction: &Instruction, index: usize) -> Option<String> {
    if preset_index(instruction) == Some(index) {
        return Some("preset".to_string());
    }
    if let Some(pin) = instruction
        .operands
        .get(index)
        .and_then(|operand| operand.pin.as_deref())
    {
        return Some(format!("pin {pin}"));
    }
    if !positional(instruction) {
        return None;
    }
    let count = instruction.operands.len();
    let name = match (key(instruction).as_str(), count, index) {
        ("TON" | "TOF" | "RTO", 3, 0) => "timer",
        ("CTU" | "CTD", 3, 0) => "counter",
        ("TON" | "TOF" | "RTO" | "CTU" | "CTD", 3, 2) => "accumulated value",
        ("LIM", 3, 0) => "low limit",
        ("LIM", 3, 1) => "tested value",
        ("LIM", 3, 2) => "high limit",
        ("EQU" | "NEQ" | "GRT" | "GEQ" | "LES" | "LEQ", 2, 0) => "source A",
        ("EQU" | "NEQ" | "GRT" | "GEQ" | "LES" | "LEQ", 2, 1) => "source B",
        ("MOV", 2, 0) => "source",
        ("MOV", 2, 1) => "destination",
        _ => return None,
    };
    Some(name.to_string())
}

/// The operand a person would name the instruction by: the instance of a
/// box, otherwise the first operand that has text.
pub(crate) fn main_operand(instruction: &Instruction) -> Option<&str> {
    if let Some(instance) = instruction.instance.as_deref() {
        return Some(instance);
    }
    // A limit test is about the value it tests, which is its second operand.
    if key(instruction) == "LIM" && positional(instruction) && instruction.operands.len() == 3 {
        if let Some(tested) = instruction.operands.get(1).and_then(Operand::text) {
            return Some(tested);
        }
    }
    instruction.operands.iter().find_map(Operand::text)
}

/// Modifiers written beside an IEC contact or coil, as words.
fn modifiers(instruction: &Instruction) -> String {
    let mut words = String::new();
    let attr = |name: &str| instruction.attrs.get(name).map(String::as_str);
    if attr("negated") == Some("true") {
        words.push_str("negated ");
    }
    match attr("latch") {
        Some("set") => words.push_str("set "),
        Some("reset") => words.push_str("reset "),
        _ => {}
    }
    match attr("edge") {
        Some("rising") => words.push_str("rising-edge "),
        Some("falling") => words.push_str("falling-edge "),
        _ => {}
    }
    words
}

/// Short name for a sentence: `XIC Guard_Closed`, `negated contact Stop`,
/// `TON RunTimer`. The mnemonic is the file's own spelling.
pub(crate) fn label(instruction: &Instruction) -> String {
    let mut out = modifiers(instruction);
    out.push_str(&instruction.mnemonic);
    if let Some(operand) = main_operand(instruction) {
        out.push(' ');
        out.push_str(operand);
    }
    out
}

/// One operand as written, with its pin when it has one.
pub(crate) fn operand_text(operand: &Operand) -> String {
    let mut out = String::new();
    let arrow = match operand.direction {
        Direction::Unknown => "=",
        Direction::Input => ":=",
        Direction::Output => "=>",
        Direction::InOut => "<=>",
    };
    match (&operand.pin, operand.direction) {
        (Some(pin), _) => {
            out.push_str(pin);
            out.push_str(arrow);
        }
        (None, Direction::Unknown) => {}
        (None, _) => out.push_str(arrow),
    }
    if operand.negated {
        out.push('!');
    }
    out.push_str(&value_text(&operand.value));
    out
}

/// An operand value as written; a sub-rung feeding a pin in canonical text.
pub(crate) fn value_text(value: &OperandValue) -> String {
    match value {
        OperandValue::Empty => String::new(),
        OperandValue::Text(text) => text.clone(),
        OperandValue::Power(node) => format!("<{}>", canonical::node_text(node)),
    }
}

/// An operand value for a sentence, where an empty one must still be a word.
pub(crate) fn value_words(value: &OperandValue) -> String {
    match value {
        OperandValue::Empty => "nothing".to_string(),
        other => value_text(other),
    }
}

/// True for the `?` a Logix rung carries where the value lives in the tag:
/// the preset and the accumulated value in `TON(Timer,?,?)`.
fn is_placeholder(operand: &Operand) -> bool {
    operand.pin.is_none() && matches!(&operand.value, OperandValue::Text(text) if text == "?")
}

/// The exact terms of an instruction for the line under the sentence:
/// `XIC Guard_Closed`, `TON Delay_Tmr, 2000, 0`,
/// `TON RunTimer PT:=T#5s, Q=>AtSpeed`, `contact{negated=true} Stop`.
/// A placeholder says nothing and is left out: `TON Delay_Tmr` for
/// `TON(Delay_Tmr,?,?)`.
pub(crate) fn exact(instruction: &Instruction) -> String {
    let mut out = instruction.mnemonic.clone();
    if !instruction.attrs.is_empty() {
        let attrs: Vec<String> = instruction
            .attrs
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        out.push('{');
        out.push_str(&attrs.join(","));
        out.push('}');
    }
    if let Some(instance) = &instruction.instance {
        out.push(' ');
        out.push_str(instance);
    }
    let operands: Vec<String> = instruction
        .operands
        .iter()
        .filter(|operand| !is_placeholder(operand))
        .map(operand_text)
        .collect();
    if !operands.is_empty() {
        out.push(' ');
        out.push_str(&operands.join(", "));
    }
    out
}

/// "A", "A and B", "A, B and C", "A, B, C and 4 more".
pub(crate) fn list(items: &[String]) -> String {
    const SHOWN: usize = 3;
    match items {
        [] => String::new(),
        [one] => one.clone(),
        _ if items.len() <= SHOWN => {
            let last = items.len() - 1;
            format!("{} and {}", items[..last].join(", "), items[last])
        }
        _ => format!(
            "{} and {} more",
            items[..SHOWN].join(", "),
            items.len() - SHOWN
        ),
    }
}

/// The labels of some instructions as a list.
pub(crate) fn labels(instructions: &[Instruction]) -> String {
    list(&instructions.iter().map(label).collect::<Vec<_>>())
}

/// Every instruction of a tree, cloned, in drawing order.
pub(crate) fn instructions(node: &Node) -> Vec<Instruction> {
    node.instructions().into_iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_model::Edge;

    #[test]
    fn labels_and_exact_terms() {
        let xic = Instruction::new("XIC").operand("Guard_Closed");
        assert_eq!(label(&xic), "XIC Guard_Closed");
        assert_eq!(exact(&xic), "XIC Guard_Closed");

        let ton = Instruction::new("TON")
            .operand("Delay")
            .operand("2000")
            .operand("0");
        assert_eq!(label(&ton), "TON Delay");
        assert_eq!(exact(&ton), "TON Delay, 2000, 0");
        assert_eq!(preset(&ton).as_deref(), Some("2000 ms"));
        assert_eq!(operand_name(&ton, 1).as_deref(), Some("preset"));

        let iec = Instruction::new("TON")
            .with_instance("RunTimer")
            .with_operand(Operand::input("PT", "T#5s"))
            .with_operand(Operand::output("Q", "AtSpeed"));
        assert_eq!(label(&iec), "TON RunTimer");
        assert_eq!(exact(&iec), "TON RunTimer PT:=T#5s, Q=>AtSpeed");
        assert_eq!(preset(&iec).as_deref(), Some("T#5s"));
        assert_eq!(operand_name(&iec, 1).as_deref(), Some("pin Q"));

        let kept_in_the_tag = Instruction::new("TON")
            .operand("Delay")
            .operand("?")
            .operand("?");
        assert_eq!(
            exact(&kept_in_the_tag),
            "TON Delay",
            "a placeholder is not a term"
        );

        let nc = Instruction::contact("Stop", true, Edge::None);
        assert_eq!(label(&nc), "negated contact Stop");
        assert_eq!(exact(&nc), "contact{negated=true} Stop");
    }

    #[test]
    fn a_preset_kept_in_the_tag_is_not_invented() {
        let ton = Instruction::new("TON")
            .operand("Delay")
            .operand("?")
            .operand("?");
        assert_eq!(preset(&ton), None);
    }

    #[test]
    fn lists_read_naturally() {
        let items: Vec<String> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(list(&items[..1]), "a");
        assert_eq!(list(&items[..2]), "a and b");
        assert_eq!(list(&items[..3]), "a, b and c");
        assert_eq!(list(&items), "a, b, c and 2 more");
    }
}
