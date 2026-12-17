//! The Logix ladder instruction table: what each mnemonic is, what its
//! operands are called, and which mnemonics are the same instruction.
//!
//! The table holds the common instructions only. Logix has about 190 ladder
//! instructions; one that is not listed here is drawn as a plain box with its
//! operands as written, which is a correct drawing, not an error.
//!
//! How an instruction is drawn ([`Symbol`]) is not part of any fingerprint,
//! so a wrong entry here can be corrected without changing one.

use rung_model::{
    Access, Instruction, InstructionInfo, InstructionSet, Operand, OperandKind, Role, Symbol,
    TagUsage,
};
use std::collections::BTreeMap;

/// One row of the table.
struct Row {
    mnemonic: &'static str,
    role: Role,
    symbol: Symbol,
    /// Operand names in order.
    operands: &'static [&'static str],
    /// Positions the instruction only writes.
    writes: &'static [usize],
    /// Positions the instruction reads and writes (a timer structure).
    read_write: &'static [usize],
    /// Positions that hold a name that is not a tag: a routine, a label, a
    /// system class.
    names: &'static [usize],
    /// Positions that hold an expression.
    expressions: &'static [usize],
    summary: &'static str,
}

const fn row(
    mnemonic: &'static str,
    role: Role,
    symbol: Symbol,
    operands: &'static [&'static str],
    summary: &'static str,
) -> Row {
    Row {
        mnemonic,
        role,
        symbol,
        operands,
        writes: &[],
        read_write: &[],
        names: &[],
        expressions: &[],
        summary,
    }
}

impl Row {
    const fn writes(mut self, positions: &'static [usize]) -> Self {
        self.writes = positions;
        self
    }
    const fn read_write(mut self, positions: &'static [usize]) -> Self {
        self.read_write = positions;
        self
    }
    const fn names(mut self, positions: &'static [usize]) -> Self {
        self.names = positions;
        self
    }
    const fn expressions(mut self, positions: &'static [usize]) -> Self {
        self.expressions = positions;
        self
    }
}

use Role::{Action, Block, Condition};

const TIMER: &[&str] = &["timer", "preset", "accum"];
const COUNTER: &[&str] = &["counter", "preset", "accum"];
const MATH: &[&str] = &["source_A", "source_B", "destination"];
const COMPARE: &[&str] = &["source_A", "source_B"];
const COPY: &[&str] = &["source", "destination", "length"];

/// The common instructions, with roles and operand names.
const ROWS: &[Row] = &[
    row("XIC", Condition, Symbol::NO_CONTACT, &["data_bit"], "Examine if closed: passes power when the bit is on."),
    row("XIO", Condition, Symbol::NC_CONTACT, &["data_bit"], "Examine if open: passes power when the bit is off."),
    row("OTE", Action, Symbol::COIL, &["data_bit"], "Output energize: turns the bit on while the rung is true and off when it is false.").writes(&[0]),
    row("OTL", Action, Symbol::SET_COIL, &["data_bit"], "Output latch: turns the bit on and leaves it on.").writes(&[0]),
    row("OTU", Action, Symbol::RESET_COIL, &["data_bit"], "Output unlatch: turns the bit off and leaves it off.").writes(&[0]),
    row("ONS", Condition, Symbol::Inline, &["storage_bit"], "One shot: passes power for one scan each time the rung goes true.").read_write(&[0]),
    row("OSR", Action, Symbol::Box, &["storage_bit", "output_bit"], "One shot rising: turns the output bit on for one scan when the rung goes true.").read_write(&[0]).writes(&[1]),
    row("OSF", Action, Symbol::Box, &["storage_bit", "output_bit"], "One shot falling: turns the output bit on for one scan when the rung goes false.").read_write(&[0]).writes(&[1]),
    row("TON", Action, Symbol::Box, TIMER, "Timer on delay: times while the rung is true and is done when it reaches the preset.").read_write(&[0]),
    row("TOF", Action, Symbol::Box, TIMER, "Timer off delay: times after the rung goes false.").read_write(&[0]),
    row("RTO", Action, Symbol::Box, TIMER, "Retentive timer on: times while the rung is true and keeps its time when the rung goes false.").read_write(&[0]),
    row("CTU", Action, Symbol::Box, COUNTER, "Count up: adds one each time the rung goes true.").read_write(&[0]),
    row("CTD", Action, Symbol::Box, COUNTER, "Count down: takes one away each time the rung goes true.").read_write(&[0]),
    row("RES", Action, Symbol::Box, &["structure"], "Reset: clears a timer, counter or control structure.").writes(&[0]),
    row("MOV", Action, Symbol::Box, &["source", "destination"], "Move: copies the source value to the destination.").writes(&[1]),
    row("ADD", Action, Symbol::Box, MATH, "Add: destination = source A + source B.").writes(&[2]),
    row("SUB", Action, Symbol::Box, MATH, "Subtract: destination = source A - source B.").writes(&[2]),
    row("MUL", Action, Symbol::Box, MATH, "Multiply: destination = source A x source B.").writes(&[2]),
    row("DIV", Action, Symbol::Box, MATH, "Divide: destination = source A / source B.").writes(&[2]),
    row("CPT", Action, Symbol::Box, &["destination", "expression"], "Compute: works out the expression and stores the result in the destination.").writes(&[0]).expressions(&[1]),
    row("CLR", Action, Symbol::Box, &["destination"], "Clear: sets the destination to zero.").writes(&[0]),
    row("CMP", Condition, Symbol::Box, &["expression"], "Compare: passes power when the expression is true.").expressions(&[0]),
    row("EQU", Condition, Symbol::Box, COMPARE, "Equal: passes power when source A equals source B."),
    row("NEQ", Condition, Symbol::Box, COMPARE, "Not equal: passes power when source A differs from source B."),
    row("GRT", Condition, Symbol::Box, COMPARE, "Greater than: passes power when source A is greater than source B."),
    row("GEQ", Condition, Symbol::Box, COMPARE, "Greater than or equal: passes power when source A is at least source B."),
    row("LES", Condition, Symbol::Box, COMPARE, "Less than: passes power when source A is less than source B."),
    row("LEQ", Condition, Symbol::Box, COMPARE, "Less than or equal: passes power when source A is at most source B."),
    row("LIM", Condition, Symbol::Box, &["low_limit", "test", "high_limit"], "Limit: passes power when the test value is between the low and high limits."),
    row("MEQ", Condition, Symbol::Box, &["source", "mask", "compare"], "Masked equal: compares the source with the compare value through a mask."),
    row("JSR", Action, Symbol::Box, &["routine_name", "input_count"], "Jump to subroutine: runs another routine, then carries on here.").names(&[0]),
    row("SBR", Block, Symbol::Box, &[], "Subroutine: receives the values passed by the JSR that called this routine."),
    row("RET", Action, Symbol::Return, &[], "Return: ends the subroutine and passes values back to the caller."),
    row("JMP", Action, Symbol::Jump, &["label_name"], "Jump: skips ahead to the rung with the matching label.").names(&[0]),
    row("LBL", Condition, Symbol::Label, &["label_name"], "Label: the place a JMP with the same name jumps to.").names(&[0]),
    row("NOP", Block, Symbol::Inline, &[], "No operation: a placeholder that does nothing."),
    row("AFI", Condition, Symbol::Inline, &[], "Always false: disables everything after it on the rung."),
    row("MCR", Action, Symbol::Inline, &[], "Master control reset: starts or ends a zone whose rungs run as false while the zone is off."),
    row("TND", Action, Symbol::Inline, &[], "Temporary end: stops scanning the routine here."),
    row("MSG", Action, Symbol::Box, &["message_control"], "Message: sends or reads data over the network. The target is set in the message tag, not on the rung.").read_write(&[0]),
    row("GSV", Action, Symbol::Box, &["class_name", "instance_name", "attribute_name", "destination"], "Get system value: reads a controller attribute into the destination.").names(&[0, 1, 2]).writes(&[3]),
    row("SSV", Action, Symbol::Box, &["class_name", "instance_name", "attribute_name", "source"], "Set system value: writes the source into a controller attribute.").names(&[0, 1, 2]),
    row("COP", Action, Symbol::Box, COPY, "Copy: copies a number of elements from the source to the destination.").writes(&[1]),
    row("CPS", Action, Symbol::Box, COPY, "Synchronous copy: like COP, and nothing can change the data part way through.").writes(&[1]),
    row("FLL", Action, Symbol::Box, COPY, "Fill: writes the source value into a number of elements of the destination.").writes(&[1]),
    row("PID", Action, Symbol::Box, &["PID", "process_variable", "tieback", "control_variable", "pid_master_loop", "inhold_bit", "inhold_value"], "PID: closed loop control of a process variable.").read_write(&[0]).writes(&[3]),
];

/// Instructions that are in the table only because version 36 renamed them.
/// Nothing is claimed about them: no role, no operand names, no read or
/// write.
const RENAMED_ONLY: &[&str] = &["SQR", "ACS", "ASN", "ATN", "XPY", "TOD", "FRD", "TRN"];

/// The mnemonic renames of Logix Designer version 36: `(new name, old name)`.
///
/// The old name is the canonical one. Which direction is canonical does not
/// matter to anyone reading a rung (the file's spelling is what is shown), but
/// fingerprints are built from it, so it can never be swapped.
pub const V36_RENAMES: &[(&str, &str)] = &[
    ("EQ", "EQU"),
    ("GT", "GRT"),
    ("GE", "GEQ"),
    ("LT", "LES"),
    ("LE", "LEQ"),
    ("LIMIT", "LIM"),
    ("NE", "NEQ"),
    ("MOVE", "MOV"),
    ("SQRT", "SQR"),
    ("ACOS", "ACS"),
    ("ASIN", "ASN"),
    ("ATAN", "ATN"),
    ("EXPT", "XPY"),
    ("TO_BCD", "TOD"),
    ("BCD_TO", "FRD"),
    ("TRUNC", "TRN"),
];

/// What a file says about the Add-On Instructions it defines, as far as a
/// call on a rung needs it.
///
/// A call is written `Name(instance, parameter, ...)`. The first operand is
/// the instance tag; the rest are taken to be the definition's required
/// parameters in definition order. That only ever sets read/write hints,
/// never anything that is fingerprinted, and it is dropped when the operand
/// count does not fit.
#[derive(Debug, Clone, Default)]
pub struct AddOnSignatures {
    by_name: BTreeMap<String, Option<Vec<(String, TagUsage)>>>,
}

impl AddOnSignatures {
    /// No Add-On Instructions known.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a definition with the name and usage of each required
    /// parameter, in definition order.
    pub fn define(&mut self, name: &str, required: Vec<(String, TagUsage)>) {
        self.by_name.insert(name.to_uppercase(), Some(required));
    }

    /// Records that an Add-On Instruction of this name exists but its
    /// parameters cannot be read (a source-protected definition).
    pub fn define_closed(&mut self, name: &str) {
        self.by_name.entry(name.to_uppercase()).or_insert(None);
    }

    /// True when the file defines an Add-On Instruction of this name. Names
    /// are matched without regard to case.
    pub fn contains(&self, name: &str) -> bool {
        self.by_name.contains_key(&name.to_uppercase())
    }

    fn required(&self, name: &str) -> Option<&[(String, TagUsage)]> {
        self.by_name.get(&name.to_uppercase())?.as_deref()
    }
}

/// What kind of instruction a mnemonic turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// In the built-in table.
    BuiltIn,
    /// A call of an Add-On Instruction the file defines.
    AddOn,
    /// Neither. Drawn as a plain box.
    Unknown,
}

/// The Logix instruction table with the version 36 aliases registered.
#[derive(Debug, Clone)]
pub struct LogixInstructions {
    set: InstructionSet,
}

impl Default for LogixInstructions {
    fn default() -> Self {
        Self::new()
    }
}

impl LogixInstructions {
    /// Builds the table.
    pub fn new() -> Self {
        let mut set = InstructionSet::case_insensitive();
        for row in ROWS {
            let mut writes: Vec<usize> = row.writes.to_vec();
            writes.extend_from_slice(row.read_write);
            writes.sort_unstable();
            set.register(
                InstructionInfo::new(row.mnemonic, row.role, row.symbol)
                    .operands(row.operands)
                    .writes(&writes)
                    .summary(row.summary),
            );
        }
        for mnemonic in RENAMED_ONLY {
            set.register(InstructionInfo::new(*mnemonic, Role::Block, Symbol::Box));
        }
        for (new, old) in V36_RENAMES {
            set.alias(new, old);
        }
        Self { set }
    }

    /// The table in the model's own form, for hover text and for other
    /// readers of Logix rung text.
    pub fn set(&self) -> &InstructionSet {
        &self.set
    }

    /// The table entry for a mnemonic or one of its aliases.
    pub fn lookup(&self, mnemonic: &str) -> Option<&InstructionInfo> {
        self.set.lookup(mnemonic)
    }

    /// Builds the model instruction for `mnemonic(operands...)`.
    ///
    /// Operand text is kept exactly as given. An Add-On Instruction defined in
    /// the file wins over a built-in of the same name, so a project older
    /// than version 36 that has its own `LIMIT` or `MOVE` instruction is not
    /// mistaken for the renamed built-in.
    pub fn build(
        &self,
        mnemonic: &str,
        operands: Vec<String>,
        add_ons: &AddOnSignatures,
    ) -> (Instruction, Known) {
        let mut instruction = Instruction::new(mnemonic);
        instruction.operands = operands.into_iter().map(Operand::positional).collect();
        for operand in &mut instruction.operands {
            operand.kind = classify(operand.text());
        }

        if add_ons.contains(mnemonic) {
            apply_add_on(&mut instruction, add_ons.required(mnemonic));
            return (instruction, Known::AddOn);
        }
        let Some(info) = self.set.lookup(mnemonic) else {
            return (instruction, Known::Unknown);
        };
        instruction.role = info.role;
        instruction.symbol = info.symbol;
        if info.mnemonic != mnemonic {
            instruction.canonical = Some(info.mnemonic.clone());
        }
        if let Some(row) = ROWS.iter().find(|row| row.mnemonic == info.mnemonic) {
            apply_row(&mut instruction, row);
        }
        (instruction, Known::BuiltIn)
    }
}

fn apply_row(instruction: &mut Instruction, row: &Row) {
    for (position, operand) in instruction.operands.iter_mut().enumerate() {
        if matches!(operand.value, rung_model::OperandValue::Empty) {
            continue;
        }
        if row.names.contains(&position) {
            operand.kind = OperandKind::Name;
        } else if row.expressions.contains(&position) {
            operand.kind = OperandKind::Expression;
        }
        operand.access = if row.read_write.contains(&position) {
            Access::ReadWrite
        } else if row.writes.contains(&position) {
            Access::Write
        } else {
            Access::Read
        };
    }
    match row.mnemonic {
        "JSR" => apply_jsr(instruction),
        "SBR" => set_access(instruction, 0, usize::MAX, Access::Write),
        _ => {}
    }
}

/// `JSR(routine, input_count, inputs..., returns...)`: the second operand
/// says how many of the following operands are inputs; the rest are written
/// with the values the subroutine returns.
fn apply_jsr(instruction: &mut Instruction) {
    let count = instruction
        .operands
        .get(1)
        .and_then(Operand::text)
        .and_then(|text| text.parse::<usize>().ok());
    let total = instruction.operands.len();
    match count {
        Some(count) if count.saturating_add(2) <= total => {
            set_access(instruction, 2, count.saturating_add(2), Access::Read);
            set_access(
                instruction,
                count.saturating_add(2),
                usize::MAX,
                Access::Write,
            );
        }
        _ => set_access(instruction, 2, usize::MAX, Access::Unknown),
    }
}

fn set_access(instruction: &mut Instruction, from: usize, to: usize, access: Access) {
    for (position, operand) in instruction.operands.iter_mut().enumerate() {
        if position >= from && position < to {
            operand.access = access;
        }
    }
}

fn apply_add_on(instruction: &mut Instruction, required: Option<&[(String, TagUsage)]>) {
    if let Some(instance) = instruction.operands.first_mut() {
        instance.access = Access::ReadWrite;
    }
    let Some(required) = required else { return };
    if instruction.operands.len() != required.len().saturating_add(1) {
        return;
    }
    for (operand, (name, usage)) in instruction.operands.iter_mut().skip(1).zip(required) {
        // Logix Designer writes the parameter name beside each operand.
        operand.label = Some(name.clone()).filter(|name| !name.is_empty());
        operand.access = match usage {
            TagUsage::Input => Access::Read,
            TagUsage::Output => Access::Write,
            TagUsage::InOut => Access::ReadWrite,
            _ => Access::Unknown,
        };
    }
}

/// A cautious guess at what an operand's text is. Only used as a hint for the
/// cross-reference; anything not obviously a literal or a tag stays unknown.
fn classify(text: Option<&str>) -> OperandKind {
    let Some(text) = text else {
        return OperandKind::Unknown;
    };
    if text == "?" {
        return OperandKind::Placeholder;
    }
    if is_literal(text) {
        return OperandKind::Literal;
    }
    let mut chars = text.chars();
    let starts_like_a_tag = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '\\');
    let plain = !text
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | '\''));
    if starts_like_a_tag && plain {
        OperandKind::Tag
    } else {
        OperandKind::Unknown
    }
}

fn is_literal(text: &str) -> bool {
    if text.len() >= 2 && text.starts_with('\'') && text.ends_with('\'') {
        return true;
    }
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    if let Some((radix, digits)) = unsigned.split_once('#') {
        return !radix.is_empty()
            && radix.chars().all(|c| c.is_ascii_digit())
            && !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_hexdigit() || c == '_');
    }
    let mut chars = unsigned.chars();
    chars.next().is_some_and(|c| c.is_ascii_digit() || c == '.')
        && unsigned.chars().any(|c| c.is_ascii_digit())
        && unsigned
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(mnemonic: &str, operands: &[&str]) -> Instruction {
        let table = LogixInstructions::new();
        table
            .build(
                mnemonic,
                operands.iter().map(|s| s.to_string()).collect(),
                &AddOnSignatures::new(),
            )
            .0
    }

    #[test]
    fn every_listed_instruction_has_a_summary_and_valid_positions() {
        let table = LogixInstructions::new();
        for row in ROWS {
            let info = table.lookup(row.mnemonic).unwrap();
            assert!(!info.summary.is_empty(), "{}", row.mnemonic);
            assert_eq!(info.operands.len(), row.operands.len());
            for position in row
                .writes
                .iter()
                .chain(row.read_write)
                .chain(row.expressions)
            {
                assert!(
                    *position < row.operands.len(),
                    "{} position {position}",
                    row.mnemonic
                );
            }
        }
        assert_eq!(table.set().len(), ROWS.len() + RENAMED_ONLY.len());
    }

    #[test]
    fn contacts_and_coils_draw_as_such() {
        assert_eq!(build("XIC", &["a"]).symbol, Symbol::NO_CONTACT);
        assert_eq!(build("XIO", &["a"]).symbol, Symbol::NC_CONTACT);
        assert_eq!(build("OTE", &["a"]).symbol, Symbol::COIL);
        assert_eq!(build("OTL", &["a"]).symbol, Symbol::SET_COIL);
        assert_eq!(build("OTU", &["a"]).symbol, Symbol::RESET_COIL);
        assert_eq!(build("XIC", &["a"]).role, Role::Condition);
        assert_eq!(build("OTE", &["a"]).role, Role::Action);
        assert_eq!(build("OTE", &["a"]).operands[0].access, Access::Write);
        assert_eq!(build("XIC", &["a"]).operands[0].access, Access::Read);
    }

    #[test]
    fn all_sixteen_v36_names_are_aliases_of_the_old_ones() {
        assert_eq!(V36_RENAMES.len(), 16);
        let table = LogixInstructions::new();
        for (new, old) in V36_RENAMES {
            let renamed = build(new, &["a", "b"]);
            let original = build(old, &["a", "b"]);
            assert_eq!(renamed.mnemonic, *new, "display keeps what the file says");
            assert_eq!(renamed.canonical_mnemonic(), *old);
            assert_eq!(original.canonical, None);
            assert_eq!(
                rung_model::canonical::node_text(&renamed.into()),
                rung_model::canonical::node_text(&original.into())
            );
            assert_eq!(table.lookup(new).map(|i| i.mnemonic.as_str()), Some(*old));
        }
    }

    #[test]
    fn mnemonic_case_is_folded_for_comparing_only() {
        let lower = build("xic", &["a"]);
        assert_eq!(lower.mnemonic, "xic");
        assert_eq!(lower.canonical_mnemonic(), "XIC");
        assert_eq!(lower.symbol, Symbol::NO_CONTACT);
    }

    #[test]
    fn timers_read_and_write_their_structure_and_show_placeholders() {
        let ton = build("TON", &["T1", "?", "?"]);
        assert_eq!(ton.operands[0].access, Access::ReadWrite);
        assert_eq!(ton.operands[0].kind, OperandKind::Tag);
        assert_eq!(ton.operands[1].kind, OperandKind::Placeholder);
        assert_eq!(ton.operands[2].kind, OperandKind::Placeholder);
    }

    #[test]
    fn jsr_splits_inputs_from_returns_by_the_count() {
        let jsr = build("JSR", &["DayOfWeek", "1", "TestDateTime", "Test_Result"]);
        assert_eq!(jsr.operands[0].kind, OperandKind::Name);
        assert_eq!(jsr.operands[1].kind, OperandKind::Literal);
        assert_eq!(jsr.operands[2].access, Access::Read);
        assert_eq!(jsr.operands[3].access, Access::Write);
        let plain = build("JSR", &["Motor_Control", "0"]);
        assert_eq!(plain.operands.len(), 2);
        // A count that does not fit the operand list claims nothing.
        let odd = build("JSR", &["R", "9", "a"]);
        assert_eq!(odd.operands[2].access, Access::Unknown);
        let no_count = build("JSR", &["R", "x", "a"]);
        assert_eq!(no_count.operands[2].access, Access::Unknown);
    }

    #[test]
    fn gsv_names_are_not_tags_and_empty_operands_stay_empty() {
        let gsv = build("GSV", &["WALLCLOCKTIME", "", "DateTime", "x"]);
        assert_eq!(gsv.operands[0].kind, OperandKind::Name);
        assert_eq!(gsv.operands[1].value, rung_model::OperandValue::Empty);
        assert_eq!(gsv.operands[1].kind, OperandKind::Unknown);
        assert_eq!(gsv.operands[2].kind, OperandKind::Name);
        assert_eq!(gsv.operands[3].access, Access::Write);
    }

    #[test]
    fn expressions_and_literals_are_classified() {
        assert_eq!(
            build("CMP", &["a MOD 100 > 1"]).operands[0].kind,
            OperandKind::Expression
        );
        assert_eq!(
            build("CPT", &["d", "a+b"]).operands[1].kind,
            OperandKind::Expression
        );
        assert_eq!(
            build("CPT", &["d", "a+b"]).operands[0].access,
            Access::Write
        );
        for literal in [
            "0",
            "-1",
            "1.0",
            "1.5e+01",
            "16#20",
            "2#0000_1111",
            "8#017",
            "'abc'",
        ] {
            assert_eq!(
                build("MOV", &[literal, "d"]).operands[0].kind,
                OperandKind::Literal,
                "{literal}"
            );
        }
        for tag in [
            "a",
            "Local:1:O.Data[2].3",
            "\\Program.Tag",
            "Arr[i+1]",
            "_x",
            "A.[B.C]",
        ] {
            assert_eq!(
                build("MOV", &[tag, "d"]).operands[0].kind,
                OperandKind::Tag,
                "{tag}"
            );
        }
        assert_eq!(
            build("MOV", &["ATAN(x) > 1", "d"]).operands[0].kind,
            OperandKind::Unknown
        );
    }

    #[test]
    fn unknown_instruction_is_a_plain_box_with_no_claims() {
        let table = LogixInstructions::new();
        let (instruction, known) = table.build(
            "MAOC",
            vec!["a".into(), "b".into()],
            &AddOnSignatures::new(),
        );
        assert_eq!(known, Known::Unknown);
        assert_eq!(instruction.role, Role::Block);
        assert_eq!(instruction.symbol, Symbol::Box);
        assert_eq!(instruction.operands[0].access, Access::Unknown);
        // Renamed-only entries make no claims either.
        let sqrt = build("SQRT", &["a", "b"]);
        assert_eq!(sqrt.canonical_mnemonic(), "SQR");
        assert_eq!(sqrt.role, Role::Block);
        assert_eq!(sqrt.operands[1].access, Access::Unknown);
    }

    #[test]
    fn add_on_calls_take_access_from_the_definition() {
        let table = LogixInstructions::new();
        let mut add_ons = AddOnSignatures::new();
        add_ons.define(
            "FaultLatch",
            vec![
                ("Trip".into(), TagUsage::Input),
                ("Reset".into(), TagUsage::Input),
                ("Latched".into(), TagUsage::Output),
            ],
        );
        let operands = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (call, known) = table.build(
            "FaultLatch",
            operands(&["inst", "trip", "reset", "out"]),
            &add_ons,
        );
        assert_eq!(known, Known::AddOn);
        assert_eq!(call.canonical, None);
        assert_eq!(call.operands[0].access, Access::ReadWrite);
        assert_eq!(call.operands[1].access, Access::Read);
        assert_eq!(call.operands[3].access, Access::Write);
        assert!(
            call.operands.iter().all(|o| o.pin.is_none()),
            "pins are fingerprinted; none are invented"
        );
        // The count does not fit: only the instance is claimed.
        let (short, _) = table.build("faultlatch", operands(&["inst", "trip"]), &add_ons);
        assert_eq!(short.operands[1].access, Access::Unknown);
        // A closed definition is still recognised as an Add-On Instruction.
        add_ons.define_closed("Sealed");
        let (sealed, known) = table.build("Sealed", operands(&["inst", "x"]), &add_ons);
        assert_eq!(known, Known::AddOn);
        assert_eq!(sealed.operands[1].access, Access::Unknown);
    }

    #[test]
    fn an_add_on_named_like_a_v36_mnemonic_is_not_an_alias() {
        let table = LogixInstructions::new();
        let mut add_ons = AddOnSignatures::new();
        add_ons.define("LIMIT", vec![]);
        let (call, known) = table.build("LIMIT", vec!["inst".into()], &add_ons);
        assert_eq!(known, Known::AddOn);
        assert_eq!(call.canonical_mnemonic(), "LIMIT");
    }
}
