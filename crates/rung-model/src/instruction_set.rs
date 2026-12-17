//! Instruction tables: what each mnemonic is, and which mnemonics are the same instruction.

use crate::{Access, Instruction, Operand, OperandKind, Role, Symbol};
use std::collections::BTreeMap;

/// What is known about one instruction of one vendor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstructionInfo {
    /// The canonical mnemonic.
    pub mnemonic: String,
    /// Condition, action or block.
    pub role: Role,
    /// How it is drawn.
    pub symbol: Symbol,
    /// Operand names in order, as the vendor manual lists them (`timer`,
    /// `preset`, `accum`). May be shorter than the operand list of a real
    /// call; missing names mean "unnamed".
    pub operands: Vec<String>,
    /// Zero-based positions of the operands the instruction writes.
    pub writes: Vec<usize>,
    /// What the instruction does, in one plain sentence, for hover text.
    pub summary: String,
}

impl InstructionInfo {
    /// A new entry with no operand names and no summary.
    pub fn new(mnemonic: impl Into<String>, role: Role, symbol: Symbol) -> Self {
        Self {
            mnemonic: mnemonic.into(),
            role,
            symbol,
            ..Self::default()
        }
    }

    /// Sets the operand names.
    pub fn operands(mut self, names: &[&str]) -> Self {
        self.operands = names.iter().map(|n| n.to_string()).collect();
        self
    }

    /// Sets which operand positions are written.
    pub fn writes(mut self, positions: &[usize]) -> Self {
        self.writes = positions.to_vec();
        self
    }

    /// Sets the plain-words summary.
    pub fn summary(mut self, text: impl Into<String>) -> Self {
        self.summary = text.into();
        self
    }
}

/// One vendor's instruction table, with aliases.
///
/// Each reader builds its own set once and uses it to fill in
/// [`Instruction::role`], [`Instruction::symbol`] and
/// [`Instruction::canonical`]. The model has no built-in table: Rockwell's
/// instructions live in `rung-rockwell`, and so on.
///
/// Aliases are how the Logix v36 renames are handled. The Rockwell reader
/// registers `EQU` and adds `EQ` as an alias of it; an instruction read from a
/// v36 file then keeps `mnemonic: "EQ"` for display and gets
/// `canonical: Some("EQU")` for comparing, so upgrading a project is not a
/// mass change.
#[derive(Debug, Clone, Default)]
pub struct InstructionSet {
    case_sensitive: bool,
    entries: BTreeMap<String, InstructionInfo>,
    aliases: BTreeMap<String, String>,
}

impl InstructionSet {
    /// A set whose mnemonics are matched without regard to case (Rockwell).
    pub fn case_insensitive() -> Self {
        Self {
            case_sensitive: false,
            ..Self::default()
        }
    }

    /// A set whose mnemonics are matched exactly (Siemens part names).
    pub fn case_sensitive() -> Self {
        Self {
            case_sensitive: true,
            ..Self::default()
        }
    }

    fn key(&self, mnemonic: &str) -> String {
        if self.case_sensitive {
            mnemonic.to_string()
        } else {
            mnemonic.to_uppercase()
        }
    }

    /// Adds or replaces an instruction.
    pub fn register(&mut self, info: InstructionInfo) {
        self.entries.insert(self.key(&info.mnemonic), info);
    }

    /// Declares that `alias` is another spelling of the registered instruction
    /// `canonical`.
    pub fn alias(&mut self, alias: &str, canonical: &str) {
        self.aliases.insert(self.key(alias), canonical.to_string());
    }

    /// The canonical mnemonic for an alias, or `None` when `mnemonic` is not an alias.
    pub fn alias_target(&self, mnemonic: &str) -> Option<&str> {
        self.aliases.get(&self.key(mnemonic)).map(String::as_str)
    }

    /// The table entry for a mnemonic or one of its aliases.
    pub fn lookup(&self, mnemonic: &str) -> Option<&InstructionInfo> {
        let key = self.key(mnemonic);
        match self.aliases.get(&key) {
            Some(canonical) => self.entries.get(&self.key(canonical)),
            None => self.entries.get(&key),
        }
    }

    /// Number of registered instructions, aliases not counted.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Builds an instruction with positional operands from this table.
    ///
    /// The mnemonic is kept as written. A known instruction gets its role,
    /// symbol, canonical mnemonic (when written as an alias) and write access
    /// on the operands the table lists. An unknown mnemonic (an Add-On
    /// Instruction call, an instruction not in the table yet) becomes a plain
    /// box with its operands as written; that is a correct drawing, not an error.
    pub fn instruction(&self, mnemonic: &str, operands: &[&str]) -> Instruction {
        let mut instruction = Instruction::new(mnemonic);
        instruction.operands = operands
            .iter()
            .map(|text| Operand::positional(*text))
            .collect();
        self.apply(&mut instruction);
        instruction
    }

    /// Fills role, symbol, canonical mnemonic and operand access on an
    /// instruction the reader built itself. Leaves an unknown mnemonic untouched.
    pub fn apply(&self, instruction: &mut Instruction) {
        let Some(info) = self.lookup(&instruction.mnemonic) else {
            return;
        };
        instruction.role = info.role;
        instruction.symbol = info.symbol;
        if self.alias_target(&instruction.mnemonic).is_some() {
            instruction.canonical = Some(info.mnemonic.clone());
        }
        for (position, operand) in instruction.operands.iter_mut().enumerate() {
            if operand.access == Access::Unknown {
                operand.access = if info.writes.contains(&position) {
                    Access::Write
                } else {
                    Access::Read
                };
            }
            if operand.kind == OperandKind::Unknown && operand.text() == Some("?") {
                operand.kind = OperandKind::Placeholder;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_set() -> InstructionSet {
        let mut set = InstructionSet::case_insensitive();
        set.register(
            InstructionInfo::new("XIC", Role::Condition, Symbol::NO_CONTACT)
                .operands(&["data_bit"])
                .summary("Passes power when the bit is on."),
        );
        set.register(
            InstructionInfo::new("MOV", Role::Action, Symbol::Box)
                .operands(&["source", "destination"])
                .writes(&[1]),
        );
        set.alias("MOVE", "MOV");
        set
    }

    #[test]
    fn known_instruction_gets_role_and_symbol() {
        let set = demo_set();
        let i = set.instruction("xic", &["Start"]);
        assert_eq!(i.mnemonic, "xic");
        assert_eq!(i.role, Role::Condition);
        assert_eq!(i.symbol, Symbol::NO_CONTACT);
        assert_eq!(i.canonical, None);
        assert_eq!(i.operands[0].access, Access::Read);
    }

    #[test]
    fn alias_keeps_display_and_sets_canonical() {
        let set = demo_set();
        let i = set.instruction("MOVE", &["a", "b"]);
        assert_eq!(i.mnemonic, "MOVE");
        assert_eq!(i.canonical_mnemonic(), "MOV");
        assert_eq!(i.operands[1].access, Access::Write);
        assert_eq!(set.instruction("MOV", &["a", "b"]).canonical, None);
        assert_eq!(set.len(), 2);
    }

    #[test]
    fn unknown_instruction_is_a_box() {
        let set = demo_set();
        let i = set.instruction("FaultLatch", &["inst", "Trip"]);
        assert_eq!(i.role, Role::Block);
        assert_eq!(i.symbol, Symbol::Box);
        assert_eq!(i.operands[0].access, Access::Unknown);
    }

    #[test]
    fn case_sensitive_sets_match_exactly() {
        let mut set = InstructionSet::case_sensitive();
        set.register(InstructionInfo::new(
            "Contact",
            Role::Condition,
            Symbol::NO_CONTACT,
        ));
        assert!(set.lookup("Contact").is_some());
        assert!(set.lookup("CONTACT").is_none());
        assert!(!set.is_empty());
    }

    #[test]
    fn placeholder_operands_are_marked() {
        let set = demo_set();
        let i = set.instruction("MOV", &["?", "b"]);
        assert_eq!(i.operands[0].kind, OperandKind::Placeholder);
    }
}
