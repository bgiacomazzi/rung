//! Ladder logic as a tree: series, parallel, instruction.

use crate::Config;
use serde::{Deserialize, Serialize};

/// The deepest nesting of [`Node`]s a reader may build.
///
/// Trees are walked recursively (drawing, canonical text, serialisation), so a
/// hostile file with thousands of nested branches must not reach the model.
/// A reader that meets deeper nesting keeps the rung as an
/// [`OpaqueBlock`](crate::OpaqueBlock) and adds a diagnostic. Real ladder is a
/// handful of levels deep.
pub const MAX_NODE_DEPTH: usize = 64;

/// One element of a rung.
///
/// A rung is one `Node`, almost always a [`Node::Series`] read left to right.
/// `Series(vec![])` is a plain wire: it is how an empty branch leg and an
/// empty rung are written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Node {
    /// Elements one after another on the same wire, left to right.
    Series(Vec<Node>),
    /// Branch legs between two common rails, top to bottom, in file order.
    Parallel(Vec<Node>),
    /// A contact, coil or box.
    Instruction(Instruction),
}

impl Default for Node {
    fn default() -> Self {
        Node::Series(Vec::new())
    }
}

/// Address of a node inside a rung: child indexes from the root.
///
/// The empty path is the root. Only series and parallel children are
/// addressed; a sub-rung wired into an instruction pin
/// ([`OperandValue::Power`]) belongs to that instruction.
pub type NodePath = Vec<u32>;

impl Node {
    /// A series of nodes.
    pub fn series(children: Vec<Node>) -> Self {
        Node::Series(children)
    }

    /// A parallel branch with these legs.
    pub fn parallel(legs: Vec<Node>) -> Self {
        Node::Parallel(legs)
    }

    /// A plain wire with nothing on it.
    pub fn wire() -> Self {
        Node::Series(Vec::new())
    }

    /// True for a series with no children.
    pub fn is_wire(&self) -> bool {
        matches!(self, Node::Series(children) if children.is_empty())
    }

    /// Children of a series or parallel node; empty for an instruction.
    pub fn children(&self) -> &[Node] {
        match self {
            Node::Series(children) | Node::Parallel(children) => children,
            Node::Instruction(_) => &[],
        }
    }

    /// The node at `path`, if there is one.
    pub fn get(&self, path: &[u32]) -> Option<&Node> {
        let mut node = self;
        for index in path {
            node = node.children().get(*index as usize)?;
        }
        Some(node)
    }

    /// Nesting depth: 1 for an instruction or a wire.
    pub fn depth(&self) -> usize {
        match self {
            Node::Instruction(instruction) => {
                1 + instruction
                    .operands
                    .iter()
                    .filter_map(|operand| match &operand.value {
                        OperandValue::Power(node) => Some(node.depth()),
                        _ => None,
                    })
                    .max()
                    .unwrap_or(0)
            }
            Node::Series(children) | Node::Parallel(children) => {
                1 + children.iter().map(Node::depth).max().unwrap_or(0)
            }
        }
    }

    /// Every instruction in drawing order (left to right, top to bottom),
    /// including instructions on sub-rungs wired into a box pin, which come
    /// before the box they feed.
    pub fn instructions(&self) -> Vec<&Instruction> {
        let mut out = Vec::new();
        self.collect_instructions(&mut out);
        out
    }

    fn collect_instructions<'a>(&'a self, out: &mut Vec<&'a Instruction>) {
        match self {
            Node::Series(children) | Node::Parallel(children) => {
                for child in children {
                    child.collect_instructions(out);
                }
            }
            Node::Instruction(instruction) => {
                for operand in &instruction.operands {
                    if let OperandValue::Power(node) = &operand.value {
                        node.collect_instructions(out);
                    }
                }
                out.push(instruction);
            }
        }
    }

    /// The same logic in the tidiest tree: a series inside a series is
    /// flattened, a parallel inside a parallel is kept (it draws differently),
    /// and a series with one child becomes that child. Canonical text applies
    /// the same flattening, so a tree and its normalised form have the same
    /// fingerprint.
    pub fn normalized(&self) -> Node {
        match self {
            Node::Instruction(instruction) => {
                let mut instruction = instruction.clone();
                for operand in &mut instruction.operands {
                    if let OperandValue::Power(node) = &mut operand.value {
                        **node = node.normalized();
                    }
                }
                Node::Instruction(instruction)
            }
            Node::Parallel(legs) => Node::Parallel(legs.iter().map(Node::normalized).collect()),
            Node::Series(children) => {
                let mut flat = Vec::new();
                for child in children {
                    match child.normalized() {
                        Node::Series(inner) => flat.extend(inner),
                        other => flat.push(other),
                    }
                }
                if flat.len() == 1 {
                    flat.pop().unwrap_or_default()
                } else {
                    Node::Series(flat)
                }
            }
        }
    }
}

impl From<Instruction> for Node {
    fn from(instruction: Instruction) -> Self {
        Node::Instruction(instruction)
    }
}

/// What an instruction does to the rung, in the vendor manuals' terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Passes or blocks power depending on what it evaluates: contacts, compares.
    Condition,
    /// Does something when the rung is true: coils, moves, timers.
    Action,
    /// A box whose role is not known or is both: calls, unknown instructions.
    #[default]
    Block,
}

/// Edge detection on a contact or coil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    /// Level, no edge detection.
    #[default]
    None,
    /// Rising edge (P).
    Rising,
    /// Falling edge (N).
    Falling,
}

/// Set or reset behaviour of a coil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Latch {
    /// Plain coil: follows the rung.
    #[default]
    None,
    /// Set (latch) coil.
    Set,
    /// Reset (unlatch) coil.
    Reset,
}

/// How an instruction is drawn. The renderer turns this into each vendor's own
/// symbol: a set coil is `(L)` in Logix and `(S)` in TIA and CODESYS.
///
/// `Symbol` and [`Role`] are drawing information. They are **not** part of the
/// canonical text, so correcting an instruction table never changes a
/// fingerprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symbol {
    /// A contact on the wire.
    Contact {
        /// Normally closed.
        negated: bool,
        /// Edge contact.
        edge: Edge,
    },
    /// A coil on the wire.
    Coil {
        /// Negated coil.
        negated: bool,
        /// Set or reset coil.
        latch: Latch,
        /// Edge coil.
        edge: Edge,
    },
    /// A box with its operands listed inside.
    #[default]
    Box,
    /// A short element drawn in line with its mnemonic between brackets, such
    /// as a Logix `ONS` or a TIA `NOT`.
    Inline,
    /// A jump to a label.
    Jump,
    /// A jump target.
    Label,
    /// A return from the routine.
    Return,
}

impl Symbol {
    /// A normally open contact.
    pub const NO_CONTACT: Symbol = Symbol::Contact {
        negated: false,
        edge: Edge::None,
    };
    /// A normally closed contact.
    pub const NC_CONTACT: Symbol = Symbol::Contact {
        negated: true,
        edge: Edge::None,
    };
    /// A plain output coil.
    pub const COIL: Symbol = Symbol::Coil {
        negated: false,
        latch: Latch::None,
        edge: Edge::None,
    };
    /// A set (latch) coil.
    pub const SET_COIL: Symbol = Symbol::Coil {
        negated: false,
        latch: Latch::Set,
        edge: Edge::None,
    };
    /// A reset (unlatch) coil.
    pub const RESET_COIL: Symbol = Symbol::Coil {
        negated: false,
        latch: Latch::Reset,
        edge: Edge::None,
    };
}

/// Which side of a box a pin is on, when the file says so.
///
/// Part of the canonical text. Formats with positional operands (Rockwell
/// neutral text) leave it [`Direction::Unknown`] and use [`Access`] instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// The file does not say (positional operands).
    #[default]
    Unknown,
    /// Input pin.
    Input,
    /// Output pin.
    Output,
    /// In-out pin.
    InOut,
}

/// Whether an instruction reads or writes an operand. Filled from an
/// instruction table or from the pin direction; used by the cross-reference
/// ("what turns this on"). Not part of the canonical text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Not known.
    #[default]
    Unknown,
    /// The instruction only reads it.
    Read,
    /// The instruction writes it.
    Write,
    /// The instruction reads and writes it (a timer structure).
    ReadWrite,
}

/// What kind of thing an operand's text is. A hint for the cross-reference and
/// for hover text; not part of the canonical text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperandKind {
    /// The reader did not classify it.
    #[default]
    Unknown,
    /// A tag or variable reference, possibly with members, bits and indexes.
    Tag,
    /// A literal value.
    Literal,
    /// An expression that may name several tags (`CMP`, `CPT`).
    Expression,
    /// A placeholder the editor fills from the tag, written `?` in Logix.
    Placeholder,
    /// A name that is not a tag: a routine, a label, a system class.
    Name,
}

/// What is connected to an operand position or pin.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperandValue {
    /// Nothing: an empty operand (`GSV(X,,A,B)`) or an unconnected pin.
    #[default]
    Empty,
    /// A tag reference, literal or expression, exactly as the file writes it.
    Text(String),
    /// A sub-rung feeding this pin. Used for boxes with more than one power
    /// input (a TIA `Rs` flip-flop, an IEC block with a wired boolean input).
    Power(Box<Node>),
}

/// One operand of an instruction.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Operand {
    /// Pin or formal parameter name where the format has one (`PT`, `in1`).
    /// `None` for positional operands.
    pub pin: Option<String>,
    /// Which side of the box the pin is on, when the file says so.
    pub direction: Direction,
    /// True when the pin itself is negated (the small circle on a box pin).
    pub negated: bool,
    /// What is connected.
    pub value: OperandValue,
    /// Hint: what kind of text `value` holds.
    pub kind: OperandKind,
    /// Hint: whether the instruction reads or writes it.
    pub access: Access,
    /// Hint: the name the vendor editor writes beside a positional operand
    /// when only the project can say what it is: the parameter name of an
    /// Add-On Instruction call. Drawing only; not part of the canonical text.
    pub label: Option<String>,
    /// Hint: what the vendor editor shows where the rung text has a
    /// placeholder, such as a timer's preset read from the tag for the `?`
    /// in `TON(T1,?,?)`. Drawing only; not part of the canonical text. The
    /// value itself is compared as part of the tag it belongs to.
    pub shown: Option<String>,
}

impl Operand {
    /// A positional operand with this text. Empty text is an empty operand.
    pub fn positional(text: impl Into<String>) -> Self {
        Self {
            value: text_value(text.into()),
            ..Self::default()
        }
    }

    /// An input pin connected to this text.
    pub fn input(pin: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            pin: Some(pin.into()),
            direction: Direction::Input,
            value: text_value(text.into()),
            ..Self::default()
        }
    }

    /// An output pin connected to this text.
    pub fn output(pin: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            pin: Some(pin.into()),
            direction: Direction::Output,
            value: text_value(text.into()),
            ..Self::default()
        }
    }

    /// An in-out pin connected to this text.
    pub fn in_out(pin: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            pin: Some(pin.into()),
            direction: Direction::InOut,
            value: text_value(text.into()),
            ..Self::default()
        }
    }

    /// An input pin fed by a sub-rung.
    pub fn power(pin: impl Into<String>, rung: Node) -> Self {
        Self {
            pin: Some(pin.into()),
            direction: Direction::Input,
            value: OperandValue::Power(Box::new(rung)),
            ..Self::default()
        }
    }

    /// Sets the kind hint.
    pub fn with_kind(mut self, kind: OperandKind) -> Self {
        self.kind = kind;
        self
    }

    /// Sets the access hint.
    pub fn with_access(mut self, access: Access) -> Self {
        self.access = access;
        self
    }

    /// Marks the pin as negated.
    pub fn with_negated(mut self, negated: bool) -> Self {
        self.negated = negated;
        self
    }

    /// The operand text, if it is text.
    pub fn text(&self) -> Option<&str> {
        match &self.value {
            OperandValue::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Read or write: the access hint if set, otherwise what the pin direction implies.
    pub fn effective_access(&self) -> Access {
        if self.access != Access::Unknown {
            return self.access;
        }
        match self.direction {
            Direction::Input => Access::Read,
            Direction::Output => Access::Write,
            Direction::InOut => Access::ReadWrite,
            Direction::Unknown => Access::Unknown,
        }
    }
}

fn text_value(text: String) -> OperandValue {
    if text.is_empty() {
        OperandValue::Empty
    } else {
        OperandValue::Text(text)
    }
}

/// One instruction on a rung.
///
/// # What identifies an instruction
///
/// The canonical text, and so every fingerprint, is built from the canonical
/// mnemonic, [`instance`](Self::instance), [`attrs`](Self::attrs) and
/// [`operands`](Self::operands) (pin, direction, negation, value). `role`,
/// `symbol` and the operand hints are for drawing and cross-reference only.
///
/// In Rockwell and Siemens files the mnemonic already says everything (`XIO`,
/// `SCoil`). In PLCopen and TwinCAT files a contact is just a contact with
/// `negated`, `edge` and `storage` written beside it. For those, build the
/// instruction with [`Instruction::contact`] or [`Instruction::coil`], which
/// write the modifiers both into `symbol` (so it draws correctly) and into
/// `attrs` (so it is fingerprinted).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Instruction {
    /// The mnemonic exactly as the file writes it. This is what is displayed.
    pub mnemonic: String,
    /// The mnemonic used for comparing and fingerprinting when it differs from
    /// the file's, for example `MOV` for a v36 `MOVE`. Set through
    /// [`InstructionSet`](crate::InstructionSet) aliases. `None` means the
    /// file's mnemonic is already canonical.
    pub canonical: Option<String>,
    /// Condition, action or block.
    pub role: Role,
    /// How to draw it.
    pub symbol: Symbol,
    /// Function block instance name, where the format keeps it apart from the
    /// operands (IEC and Siemens boxes).
    pub instance: Option<String>,
    /// Operands in the order the vendor editor lists them.
    pub operands: Vec<Operand>,
    /// Modifiers that are part of the logic and have no field of their own:
    /// `negated`, `edge`, `latch` from the helpers; a Siemens `TemplateValue`;
    /// an unrecognised TwinCAT flag kept as its raw number. Fingerprinted.
    pub attrs: Config,
}

impl Instruction {
    /// A box with this mnemonic and no operands. Role and symbol are the
    /// defaults ([`Role::Block`], [`Symbol::Box`]).
    pub fn new(mnemonic: impl Into<String>) -> Self {
        Self {
            mnemonic: mnemonic.into(),
            ..Self::default()
        }
    }

    /// A contact for formats that write negation and edge as attributes
    /// (PLCopen, TwinCAT). The mnemonic is `contact`; the modifiers go into
    /// both the symbol and the fingerprinted attributes.
    pub fn contact(operand: impl Into<String>, negated: bool, edge: Edge) -> Self {
        let mut instruction = Self::new("contact");
        instruction.role = Role::Condition;
        instruction.symbol = Symbol::Contact { negated, edge };
        instruction.set_modifiers(negated, Latch::None, edge);
        instruction.operands.push(
            Operand::positional(operand)
                .with_kind(OperandKind::Tag)
                .with_access(Access::Read),
        );
        instruction
    }

    /// A coil for formats that write negation, set/reset and edge as
    /// attributes (PLCopen, TwinCAT). The mnemonic is `coil`.
    pub fn coil(operand: impl Into<String>, negated: bool, latch: Latch, edge: Edge) -> Self {
        let mut instruction = Self::new("coil");
        instruction.role = Role::Action;
        instruction.symbol = Symbol::Coil {
            negated,
            latch,
            edge,
        };
        instruction.set_modifiers(negated, latch, edge);
        instruction.operands.push(
            Operand::positional(operand)
                .with_kind(OperandKind::Tag)
                .with_access(Access::Write),
        );
        instruction
    }

    fn set_modifiers(&mut self, negated: bool, latch: Latch, edge: Edge) {
        if negated {
            self.attrs.insert("negated".into(), "true".into());
        }
        match latch {
            Latch::None => {}
            Latch::Set => {
                self.attrs.insert("latch".into(), "set".into());
            }
            Latch::Reset => {
                self.attrs.insert("latch".into(), "reset".into());
            }
        }
        match edge {
            Edge::None => {}
            Edge::Rising => {
                self.attrs.insert("edge".into(), "rising".into());
            }
            Edge::Falling => {
                self.attrs.insert("edge".into(), "falling".into());
            }
        }
    }

    /// Adds a positional operand.
    pub fn operand(mut self, text: impl Into<String>) -> Self {
        self.operands.push(Operand::positional(text));
        self
    }

    /// Adds an operand built elsewhere.
    pub fn with_operand(mut self, operand: Operand) -> Self {
        self.operands.push(operand);
        self
    }

    /// Sets the role.
    pub fn with_role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }

    /// Sets the symbol.
    pub fn with_symbol(mut self, symbol: Symbol) -> Self {
        self.symbol = symbol;
        self
    }

    /// Sets the function block instance name.
    pub fn with_instance(mut self, instance: impl Into<String>) -> Self {
        self.instance = Some(instance.into());
        self
    }

    /// Adds a fingerprinted attribute.
    pub fn with_attr(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.attrs.insert(key.into(), value.into());
        self
    }

    /// The mnemonic used for comparing: the alias target if there is one,
    /// otherwise the file's mnemonic.
    pub fn canonical_mnemonic(&self) -> &str {
        self.canonical.as_deref().unwrap_or(&self.mnemonic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xic(tag: &str) -> Node {
        Instruction::new("XIC")
            .operand(tag)
            .with_symbol(Symbol::NO_CONTACT)
            .into()
    }

    #[test]
    fn paths_address_children() {
        let rung = Node::series(vec![Node::parallel(vec![xic("a"), xic("b")]), xic("c")]);
        assert_eq!(rung.get(&[]), Some(&rung));
        assert_eq!(rung.get(&[0, 1]), Some(&xic("b")));
        assert_eq!(rung.get(&[1]), Some(&xic("c")));
        assert_eq!(rung.get(&[2]), None);
        assert_eq!(rung.get(&[1, 0]), None);
        assert_eq!(rung.depth(), 3);
    }

    #[test]
    fn instructions_in_drawing_order() {
        let boxed = Instruction::new("Rs")
            .with_operand(Operand::power("s1", xic("set")))
            .with_operand(Operand::power("r", xic("reset")));
        let rung = Node::series(vec![xic("a"), boxed.into()]);
        let names: Vec<&str> = rung
            .instructions()
            .iter()
            .map(|i| {
                i.operands
                    .first()
                    .and_then(Operand::text)
                    .unwrap_or(&i.mnemonic)
            })
            .collect();
        assert_eq!(names, vec!["a", "set", "reset", "Rs"]);
    }

    #[test]
    fn normalising_flattens_series_only() {
        let rung = Node::series(vec![
            Node::series(vec![xic("a"), Node::series(vec![xic("b")])]),
            Node::parallel(vec![Node::series(vec![xic("c")]), Node::wire()]),
        ]);
        assert_eq!(
            rung.normalized(),
            Node::series(vec![
                xic("a"),
                xic("b"),
                Node::parallel(vec![xic("c"), Node::wire()])
            ])
        );
        assert!(Node::wire().is_wire());
    }

    #[test]
    fn helpers_put_modifiers_in_both_places() {
        let nc = Instruction::contact("Stop", true, Edge::None);
        assert_eq!(nc.symbol, Symbol::NC_CONTACT);
        assert_eq!(nc.attrs.get("negated").map(String::as_str), Some("true"));
        let set = Instruction::coil("Run", false, Latch::Set, Edge::None);
        assert_eq!(set.symbol, Symbol::SET_COIL);
        assert_eq!(set.attrs.get("latch").map(String::as_str), Some("set"));
        assert!(Instruction::contact("x", false, Edge::None)
            .attrs
            .is_empty());
    }

    #[test]
    fn access_falls_back_to_direction() {
        assert_eq!(Operand::output("Q", "x").effective_access(), Access::Write);
        assert_eq!(Operand::positional("x").effective_access(), Access::Unknown);
        assert_eq!(
            Operand::input("IN", "x")
                .with_access(Access::ReadWrite)
                .effective_access(),
            Access::ReadWrite
        );
    }
}
