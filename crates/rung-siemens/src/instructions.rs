//! The LAD instructions this reader knows how to draw.
//!
//! The table sets drawing hints (role, symbol); nothing in it is
//! fingerprinted, so adding to it never changes a fingerprint. A part that is
//! not listed is drawn as a plain box with its pins as written, which is a
//! correct drawing.

use rung_model::{Edge, InstructionInfo, InstructionSet, Latch, Role, Symbol};

/// Builds the table. Part names are case sensitive (`O` is the OR join).
pub(crate) fn table() -> InstructionSet {
    let mut set = InstructionSet::case_sensitive();
    let contact = |edge| Symbol::Contact {
        negated: false,
        edge,
    };

    set.register(
        InstructionInfo::new("Contact", Role::Condition, contact(Edge::None))
            .operands(&["operand"])
            .summary("Normally open contact: passes power when the bit is on. With the operand negated it is normally closed."),
    );
    set.register(
        InstructionInfo::new("PContact", Role::Condition, contact(Edge::Rising))
            .summary("Passes power for one scan when the operand goes from off to on."),
    );
    set.register(
        InstructionInfo::new("NContact", Role::Condition, contact(Edge::Falling))
            .summary("Passes power for one scan when the operand goes from on to off."),
    );
    set.register(
        InstructionInfo::new("Coil", Role::Action, Symbol::COIL)
            .operands(&["operand"])
            .writes(&[0])
            .summary("Assignment: the bit follows the power reaching the coil."),
    );
    set.register(
        InstructionInfo::new(
            "SCoil",
            Role::Action,
            Symbol::Coil {
                negated: false,
                latch: Latch::Set,
                edge: Edge::None,
            },
        )
        .operands(&["operand"])
        .writes(&[0])
        .summary("Set coil: turns the bit on and leaves it on."),
    );
    set.register(
        InstructionInfo::new(
            "RCoil",
            Role::Action,
            Symbol::Coil {
                negated: false,
                latch: Latch::Reset,
                edge: Edge::None,
            },
        )
        .operands(&["operand"])
        .writes(&[0])
        .summary("Reset coil: turns the bit off and leaves it off."),
    );
    set.register(
        InstructionInfo::new("Not", Role::Condition, Symbol::Inline)
            .summary("Inverts the power flow."),
    );
    set.register(
        InstructionInfo::new("ReturnValue", Role::Action, Symbol::Return)
            .operands(&["operand"])
            .summary("Leaves the block."),
    );
    for name in ["Eq", "Ne", "Gt", "Ge", "Lt", "Le"] {
        set.register(
            InstructionInfo::new(name, Role::Condition, Symbol::Box)
                .summary("Compare: passes power when the comparison holds."),
        );
    }
    set.register(
        InstructionInfo::new("PBox", Role::Condition, Symbol::Box)
            .summary("Rising edge of the power flow, remembered in the bit."),
    );
    for name in [
        "Move", "S_Move", "Add", "Sub", "Mul", "Div", "Convert", "Sqr", "Sqrt", "Sin", "Cos",
        "Exp", "Inc", "TON", "Rs",
    ] {
        set.register(InstructionInfo::new(name, Role::Action, Symbol::Box));
    }
    set
}

/// The part that joins parallel branches. It never appears in the tree: it
/// is what closes a [`rung_model::Node::Parallel`].
pub(crate) const OR_JOIN: &str = "O";

/// The pin name that contacts and coils use for their one operand. It is
/// written as a positional operand, the way the editor shows it above the
/// symbol.
pub(crate) const OPERAND_PIN: &str = "operand";
