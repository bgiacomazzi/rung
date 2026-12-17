//! What an instruction does, in plain words, and the names of its operands.
//!
//! This is the beginner's way in: hover a symbol and it says what it is. The
//! table covers the common Rockwell ladder instructions. Anything not in the
//! table gets no help text rather than a guess.

use rung_model::{Convention, Edge, Instruction, Latch, Symbol};

/// One row of the Rockwell table.
struct Entry {
    /// Mnemonic before Logix Designer v36.
    mnemonic: &'static str,
    /// The v36 name of the same instruction, when it was renamed.
    renamed: &'static str,
    /// Name, then what it does.
    help: &'static str,
    /// Operand names in neutral-text order, as shown on the instruction face.
    operands: &'static [&'static str],
}

const fn entry(
    mnemonic: &'static str,
    renamed: &'static str,
    help: &'static str,
    operands: &'static [&'static str],
) -> Entry {
    Entry {
        mnemonic,
        renamed,
        help,
        operands,
    }
}

const TIMER: &[&str] = &["Timer", "Preset", "Accum"];
const COUNTER: &[&str] = &["Counter", "Preset", "Accum"];
const MATH: &[&str] = &["Source A", "Source B", "Dest"];
const COMPARE: &[&str] = &["Source A", "Source B"];
const COPY: &[&str] = &["Source", "Dest", "Length"];

const ROCKWELL: &[Entry] = &[
    entry("XIC", "", "Examine if closed. Passes when the tag is on.", &[]),
    entry("XIO", "", "Examine if open. Passes when the tag is off.", &[]),
    entry("OTE", "", "Output energize. Turns the tag on while the rung is true and off when it is false.", &[]),
    entry("OTL", "", "Output latch. Turns the tag on and leaves it on.", &[]),
    entry("OTU", "", "Output unlatch. Turns the tag off and leaves it off.", &[]),
    entry("ONS", "", "One shot. Passes for one scan each time the rung goes from false to true.", &[]),
    entry("OSR", "", "One shot rising. Turns the output bit on for one scan when the rung goes from false to true.", &["Storage Bit", "Output Bit"]),
    entry("OSF", "", "One shot falling. Turns the output bit on for one scan when the rung goes from true to false.", &["Storage Bit", "Output Bit"]),
    entry("TON", "", "Timer on delay. Its done bit comes on after the rung has been true for the preset time.", TIMER),
    entry("TOF", "", "Timer off delay. Its done bit stays on until the rung has been false for the preset time.", TIMER),
    entry("RTO", "", "Retentive timer on. Adds up the time the rung is true and keeps it when the rung goes false.", TIMER),
    entry("CTU", "", "Count up. Adds one each time the rung goes from false to true.", COUNTER),
    entry("CTD", "", "Count down. Takes one away each time the rung goes from false to true.", COUNTER),
    entry("RES", "", "Reset. Clears a timer, counter or control structure.", &["Structure"]),
    entry("MOV", "MOVE", "Move. Copies the source value to the destination.", &["Source", "Dest"]),
    entry("ADD", "", "Add. Puts source A plus source B in the destination.", MATH),
    entry("SUB", "", "Subtract. Puts source A minus source B in the destination.", MATH),
    entry("MUL", "", "Multiply. Puts source A times source B in the destination.", MATH),
    entry("DIV", "", "Divide. Puts source A divided by source B in the destination.", MATH),
    entry("CPT", "", "Compute. Works out the expression and puts the result in the destination.", &["Dest", "Expression"]),
    entry("CLR", "", "Clear. Sets the destination to zero.", &["Dest"]),
    entry("CMP", "", "Compare. Passes when the expression is true.", &["Expression"]),
    entry("EQU", "EQ", "Equal. Passes when source A equals source B.", COMPARE),
    entry("NEQ", "NE", "Not equal. Passes when source A differs from source B.", COMPARE),
    entry("GRT", "GT", "Greater than. Passes when source A is greater than source B.", COMPARE),
    entry("GEQ", "GE", "Greater than or equal. Passes when source A is at least source B.", COMPARE),
    entry("LES", "LT", "Less than. Passes when source A is less than source B.", COMPARE),
    entry("LEQ", "LE", "Less than or equal. Passes when source A is at most source B.", COMPARE),
    entry("LIM", "LIMIT", "Limit test. Passes when the test value is between the low and high limits.", &["Low Limit", "Test", "High Limit"]),
    entry("MEQ", "", "Masked equal. Passes when the source and the compare value match in the bits the mask selects.", &["Source", "Mask", "Compare"]),
    entry("JSR", "", "Jump to subroutine. Runs another routine, then carries on here.", &["Routine Name", "Input Count"]),
    entry("SBR", "", "Subroutine. Receives the values passed by the JSR that called this routine.", &[]),
    entry("RET", "", "Return. Ends the subroutine and hands values back to the caller.", &[]),
    entry("JMP", "", "Jump to label. Skips ahead to the rung with the matching label.", &[]),
    entry("LBL", "", "Label. The place a JMP with the same name jumps to.", &[]),
    entry("NOP", "", "No operation. A placeholder that does nothing.", &[]),
    entry("AFI", "", "Always false. Disables every instruction on this rung.", &[]),
    entry("MCR", "", "Master control reset. Starts or ends a zone in which rungs run as false.", &[]),
    entry("TND", "", "Temporary end. Stops scanning the routine here.", &[]),
    entry("MSG", "", "Message. Sends or reads data over the network. The target is set in the message tag, not on the rung.", &["Message Control"]),
    entry("GSV", "", "Get system value. Reads a controller attribute into the destination.", &["Class Name", "Instance Name", "Attribute Name", "Dest"]),
    entry("SSV", "", "Set system value. Writes the source into a controller attribute.", &["Class Name", "Instance Name", "Attribute Name", "Source"]),
    entry("COP", "", "Copy file. Copies a number of elements from the source to the destination.", COPY),
    entry("CPS", "", "Synchronous copy. Copies like COP, and nothing can change the data part way through.", COPY),
    entry("FLL", "", "File fill. Writes the source value into a number of elements of the destination.", COPY),
    entry("PID", "", "Proportional integral derivative. A control loop that moves the control variable to hold the process variable at its setpoint.", &["PID", "Process Variable", "Tieback", "Control Variable", "PID Master Loop", "Inhold Bit", "Inhold Value"]),
];

fn rockwell_entry(mnemonic: &str) -> Option<&'static Entry> {
    ROCKWELL.iter().find(|entry| {
        entry.mnemonic.eq_ignore_ascii_case(mnemonic)
            || (!entry.renamed.is_empty() && entry.renamed.eq_ignore_ascii_case(mnemonic))
    })
}

/// Plain-word help for a Rockwell ladder mnemonic, in either its old or its
/// v36 spelling (`EQU` or `EQ`). `None` for an instruction not in the table.
pub fn rockwell_help(mnemonic: &str) -> Option<&'static str> {
    rockwell_entry(mnemonic).map(|entry| entry.help)
}

/// Names of a Rockwell instruction's operands, in the order the rung text
/// writes them. Empty for instructions drawn without names (contacts, coils)
/// and for instructions not in the table.
pub fn rockwell_operand_names(mnemonic: &str) -> &'static [&'static str] {
    rockwell_entry(mnemonic)
        .map(|entry| entry.operands)
        .unwrap_or(&[])
}

/// Every Rockwell mnemonic that has help text, old spelling first.
pub fn rockwell_mnemonics() -> Vec<&'static str> {
    ROCKWELL.iter().map(|entry| entry.mnemonic).collect()
}

fn symbol_help(symbol: Symbol) -> Option<&'static str> {
    match symbol {
        Symbol::Contact {
            negated: false,
            edge: Edge::None,
        } => Some("Normally open contact. Passes when the tag is on."),
        Symbol::Contact {
            negated: true,
            edge: Edge::None,
        } => Some("Normally closed contact. Passes when the tag is off."),
        Symbol::Contact {
            negated: false,
            edge: Edge::Rising,
        } => Some("Rising edge contact. Passes for one scan when the tag turns on."),
        Symbol::Contact {
            negated: false,
            edge: Edge::Falling,
        } => Some("Falling edge contact. Passes for one scan when the tag turns off."),
        Symbol::Coil {
            negated: false,
            latch: Latch::None,
            edge: Edge::None,
        } => Some("Coil. Turns the tag on while the rung is true and off when it is false."),
        Symbol::Coil {
            negated: true,
            latch: Latch::None,
            edge: Edge::None,
        } => {
            Some("Negated coil. Turns the tag off while the rung is true and on when it is false.")
        }
        Symbol::Coil {
            negated: false,
            latch: Latch::Set,
            edge: Edge::None,
        } => Some("Set coil. Turns the tag on and leaves it on."),
        Symbol::Coil {
            negated: false,
            latch: Latch::Reset,
            edge: Edge::None,
        } => Some("Reset coil. Turns the tag off and leaves it off."),
        _ => None,
    }
}

/// Plain-word help for an instruction as drawn in this convention.
///
/// Rockwell instructions are looked up by mnemonic. In the other conventions
/// only plain contacts and coils are described, from their symbol; boxes get
/// no text because their meaning depends on the vendor's library.
pub fn instruction_help(instruction: &Instruction, convention: Convention) -> Option<&'static str> {
    if convention == Convention::Rockwell {
        if let Some(help) = rockwell_help(instruction.canonical_mnemonic())
            .or_else(|| rockwell_help(&instruction.mnemonic))
        {
            return Some(help);
        }
    }
    symbol_help(instruction.symbol)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_spellings_find_the_same_help() {
        assert_eq!(
            rockwell_help("XIC"),
            Some("Examine if closed. Passes when the tag is on.")
        );
        assert_eq!(rockwell_help("xic"), rockwell_help("XIC"));
        assert_eq!(rockwell_help("MOVE"), rockwell_help("MOV"));
        assert_eq!(rockwell_help("EQ"), rockwell_help("EQU"));
        assert_eq!(rockwell_help("LIMIT"), rockwell_help("LIM"));
        assert_eq!(rockwell_help("NOT_AN_INSTRUCTION"), None);
        assert_eq!(rockwell_help(""), None);
    }

    #[test]
    fn every_entry_is_a_name_and_a_sentence() {
        for entry in ROCKWELL {
            let (name, rest) = entry.help.split_once(". ").expect(entry.mnemonic);
            assert!(
                !name.is_empty() && rest.ends_with('.'),
                "{}",
                entry.mnemonic
            );
            assert!(entry.help.is_ascii(), "{}", entry.mnemonic);
        }
        assert_eq!(rockwell_mnemonics().len(), ROCKWELL.len());
    }

    #[test]
    fn operand_names_follow_rung_text_order() {
        assert_eq!(rockwell_operand_names("TON"), ["Timer", "Preset", "Accum"]);
        assert_eq!(rockwell_operand_names("MOVE"), ["Source", "Dest"]);
        assert!(rockwell_operand_names("XIC").is_empty());
        assert!(rockwell_operand_names("Valve_2Pos").is_empty());
    }

    #[test]
    fn other_conventions_describe_contacts_and_coils_only() {
        let contact = Instruction::contact("Stop", true, Edge::None);
        assert_eq!(
            instruction_help(&contact, Convention::Iec),
            Some("Normally closed contact. Passes when the tag is off.")
        );
        let ton = Instruction::new("TON");
        assert_eq!(instruction_help(&ton, Convention::Siemens), None);
        assert!(instruction_help(&ton, Convention::Rockwell).is_some());
    }
}
