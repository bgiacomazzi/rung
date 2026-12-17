//! Siemens statement list (STL): what each statement does to its operand.
//!
//! The Siemens reader writes one statement a line, `label: WORD operand
//! //comment`, and one line per parameter under a `CALL` (`name := operand`).
//! This module takes such a line apart and says, from the operation alone,
//! whether the operand is read or written. The table holds both the
//! international mnemonics and the German ones (`U`, `UN`, `ZV`, `SPA`).
//!
//! An operation that is not in the table gives [`Op::Other`], and its
//! operand is listed as used with nothing claimed about how.
//!
//! [`logic_strings`] finds the logic strings that are nothing but bit checks
//! ended by `=`, `S` or `R`. Only for those are the checks given as the
//! conditions of the write.

/// What a statement does to its operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    /// `A AN O ON X XN` with an operand: checks a bit and combines the
    /// result with the result of logic operation.
    Check { negated: bool },
    /// `=`, `S`, `R`: writes a bit and ends the logic string.
    Assign,
    /// `L`, `LC`, `LAR1`, `LAR2`: loads the operand.
    Load,
    /// `T`, `TAR1`, `TAR2`: transfers to the operand.
    Transfer,
    /// `FP`, `FN` (the edge flag holds the last result and is compared with
    /// it), the timer starts `SP SE SD SS SF`, the counters `CU CD` and
    /// `FR`: the operand's state is read and written.
    Update,
    /// A jump or `LOOP`: the operand is a label, not a tag.
    Jump,
    /// `CALL`: a block, an instance, and parameter lines after it.
    Call,
    /// `L` or `T` with a word of the processor (`STW`, `DBNO`): no tag.
    Register,
    /// Does not touch the result of logic operation and names no tag that
    /// matters to a logic string: `NOP`, `BLD`.
    Nothing,
    /// Anything else. The operand is a use; how is not known.
    Other,
}

/// One statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Statement<'a> {
    /// The line starts with a jump label.
    pub labelled: bool,
    /// The operation as written; empty for a line with only a label.
    pub word: &'a str,
    /// The operand as written, without the comment.
    pub operand: &'a str,
    /// Where the operand starts in the line, in bytes.
    pub operand_at: usize,
    pub op: Op,
}

/// One line of a statement list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Line<'a> {
    /// Empty, or only a comment.
    Blank,
    /// `name := operand`: a parameter of the `CALL` above.
    Parameter {
        name: &'a str,
        actual: &'a str,
        /// Where `actual` starts in the line, in bytes.
        actual_at: usize,
    },
    Statement(Statement<'a>),
}

/// The code of a line without its `//` comment. Quoted names and character
/// constants may hold slashes.
fn code(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut quote = None;
    for (at, &byte) in bytes.iter().enumerate() {
        match (quote, byte) {
            (Some(open), _) if byte == open => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'/') if bytes.get(at + 1) == Some(&b'/') => {
                return line.get(..at).unwrap_or(line);
            }
            _ => {}
        }
    }
    line
}

/// End of the name at the start of `text`, in bytes; 0 when there is none.
fn name_end(text: &str) -> usize {
    text.char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
        .map_or(text.len(), |(at, _)| at)
}

/// Takes one line apart.
pub(crate) fn parse(line: &str) -> Line<'_> {
    let code = code(line).trim_end().trim_end_matches(';').trim_end();
    let start = code.len() - code.trim_start().len();
    let mut rest = code.get(start..).unwrap_or("");
    let mut at = start;
    if rest.is_empty() {
        return Line::Blank;
    }
    let mut labelled = false;
    let name = name_end(rest);
    if name > 0 {
        let after = rest.get(name..).unwrap_or("");
        let gap = after.len() - after.trim_start().len();
        let after_gap = after.get(gap..).unwrap_or("");
        if let Some(actual) = after_gap.strip_prefix(":=") {
            let lead = actual.len() - actual.trim_start().len();
            return Line::Parameter {
                name: rest.get(..name).unwrap_or(""),
                actual: actual.trim(),
                actual_at: at + name + gap + 2 + lead,
            };
        }
        if after.starts_with(':') {
            labelled = true;
            let body = after.get(1..).unwrap_or("");
            let lead = body.len() - body.trim_start().len();
            at += name + 1 + lead;
            rest = body.get(lead..).unwrap_or("");
        }
    }
    let word_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let word = rest.get(..word_end).unwrap_or("");
    let tail = rest.get(word_end..).unwrap_or("");
    let lead = tail.len() - tail.trim_start().len();
    let operand = tail.get(lead..).unwrap_or("");
    Line::Statement(Statement {
        labelled,
        word,
        operand,
        operand_at: at + word_end + lead,
        op: classify(word, operand),
    })
}

/// The table. `word` as written; letter case is ignored.
fn classify(word: &str, operand: &str) -> Op {
    let upper = word.to_ascii_uppercase();
    let has_operand = !operand.is_empty();
    match upper.as_str() {
        // Bit logic. Without an operand, `O` is "and before or".
        "A" | "O" | "X" | "U" if has_operand => Op::Check { negated: false },
        "AN" | "ON" | "XN" | "UN" if has_operand => Op::Check { negated: true },
        "=" | "S" | "R" if has_operand => Op::Assign,
        "FP" | "FN" => Op::Update,
        // Timers (international, then German where the word differs) and
        // counters.
        "SP" | "SE" | "SD" | "SS" | "SF" | "SI" | "SV" | "SA" => Op::Update,
        "CU" | "CD" | "ZV" | "ZR" | "FR" => Op::Update,
        // Load and transfer.
        "L" | "T" if is_register(operand) => Op::Register,
        "L" | "LC" if has_operand => Op::Load,
        "LAR1" | "LAR2" if has_operand => Op::Load,
        "T" if has_operand => Op::Transfer,
        "TAR1" | "TAR2" if has_operand => Op::Transfer,
        "CALL" => Op::Call,
        "NOP" | "BLD" => Op::Nothing,
        "LOOP" => Op::Jump,
        // International jumps.
        "JU" | "JL" | "JC" | "JCN" | "JCB" | "JNB" | "JBI" | "JNBI" | "JO" | "JOS" | "JZ"
        | "JN" | "JP" | "JM" | "JPZ" | "JMZ" | "JUO" => Op::Jump,
        // German jumps: SPA, SPB, SPBN and the rest. `SP` alone is the
        // pulse timer above.
        _ if upper.len() > 2 && upper.starts_with("SP") => Op::Jump,
        _ => Op::Other,
    }
}

/// The words after `L` and `T` that name a register of the processor.
fn is_register(operand: &str) -> bool {
    ["STW", "DBNO", "DBLG", "DINO", "DILG"]
        .iter()
        .any(|word| operand.eq_ignore_ascii_case(word))
}

/// For each line, the number of the logic string it belongs to, when that
/// string is one whose conditions can be told: bit checks one after another,
/// then one or more of `=`, `S`, `R`. Numbers count from 0 in line order.
///
/// A string starts at the top of the network (the network before it is
/// taken to have ended its own) or after an `=`, `S` or `R`. `L`, `T` and `NOP` do not
/// touch the result of logic operation and may stand anywhere. Anything else
/// (a nesting bracket, `NOT`, an edge, a compare, a jump, a label, a call)
/// makes the string one this reader does not explain: its writes are still
/// listed, without conditions.
pub(crate) fn logic_strings(lines: &[Line<'_>]) -> Vec<Option<usize>> {
    let mut out = vec![None; lines.len()];
    let mut next = 0usize;
    // Lines of the string being read: the checks, then the writes.
    let mut current: Vec<usize> = Vec::new();
    let mut writes = 0usize;
    // False from a statement that is not understood until the next write.
    let mut clear = true;
    let mut finish =
        |current: &mut Vec<usize>, writes: &mut usize, out: &mut Vec<Option<usize>>| {
            if *writes > 0 {
                for line in current.iter() {
                    if let Some(slot) = out.get_mut(*line) {
                        *slot = Some(next);
                    }
                }
                next += 1;
            }
            current.clear();
            *writes = 0;
        };
    for (number, line) in lines.iter().enumerate() {
        let statement = match line {
            Line::Blank => continue,
            Line::Parameter { .. } => None,
            Line::Statement(statement) if statement.labelled => None,
            Line::Statement(statement) => Some(statement),
        };
        match statement.map(|s| s.op) {
            Some(Op::Check { .. }) => {
                if writes > 0 {
                    finish(&mut current, &mut writes, &mut out);
                }
                if clear {
                    current.push(number);
                }
            }
            Some(Op::Assign) => {
                if clear && !current.is_empty() {
                    current.push(number);
                    writes += 1;
                } else {
                    // The write ends whatever string this was.
                    current.clear();
                    clear = true;
                }
            }
            Some(Op::Load | Op::Transfer | Op::Register | Op::Nothing) => {}
            _ => {
                finish(&mut current, &mut writes, &mut out);
                clear = false;
            }
        }
    }
    finish(&mut current, &mut writes, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn statement(line: &str) -> Statement<'_> {
        match parse(line) {
            Line::Statement(statement) => statement,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn lines_are_taken_apart() {
        let s = statement("      AN    #Stop;   // not stopped");
        assert_eq!(
            (s.word, s.operand, s.op),
            ("AN", "#Stop", Op::Check { negated: true })
        );
        assert_eq!(
            "      AN    #Stop;".get(s.operand_at..s.operand_at + 5),
            Some("#Stop")
        );

        let s = statement("M001: = \"Out // not a comment\"");
        assert!(s.labelled);
        assert_eq!(
            (s.word, s.operand, s.op),
            ("=", "\"Out // not a comment\"", Op::Assign)
        );

        let s = statement("next:");
        assert!(s.labelled);
        assert_eq!((s.word, s.operand, s.op), ("", "", Op::Other));

        assert_eq!(parse(""), Line::Blank);
        assert_eq!(parse("   // only words"), Line::Blank);
        assert_eq!(
            parse("    IN := #Start //go"),
            Line::Parameter {
                name: "IN",
                actual: "#Start",
                actual_at: 10
            }
        );
        assert_eq!(
            parse("    Q :="),
            Line::Parameter {
                name: "Q",
                actual: "",
                actual_at: 8
            }
        );
    }

    #[test]
    fn operations_by_the_table() {
        let op = |line: &str| statement(line).op;
        for line in ["A #a", "O #a", "X #a", "U #a", "a \"x\""] {
            assert_eq!(op(line), Op::Check { negated: false }, "{line}");
        }
        for line in ["AN #a", "ON #a", "XN #a", "UN #a"] {
            assert_eq!(op(line), Op::Check { negated: true }, "{line}");
        }
        for line in ["= #a", "S #a", "R #a"] {
            assert_eq!(op(line), Op::Assign, "{line}");
        }
        for line in ["L #a", "LC #t", "LAR1 #p"] {
            assert_eq!(op(line), Op::Load, "{line}");
        }
        for line in ["T #a", "TAR2 #p"] {
            assert_eq!(op(line), Op::Transfer, "{line}");
        }
        for line in [
            "FP #m", "FN #m", "SD #t", "SP #t", "SI #t", "CU #c", "ZR #c", "FR #c",
        ] {
            assert_eq!(op(line), Op::Update, "{line}");
        }
        for line in ["JU done", "JCN m1", "SPA m1", "SPBN m1", "LOOP top"] {
            assert_eq!(op(line), Op::Jump, "{line}");
        }
        for line in ["L STW", "T STW", "L DBNO"] {
            assert_eq!(op(line), Op::Register, "{line}");
        }
        assert_eq!(op("CALL \"FC_Scale\""), Op::Call);
        assert_eq!(op("NOP 0"), Op::Nothing);
        // No operand, a bracket, or a word this table does not hold.
        for line in [
            "O",
            "A(",
            ")",
            "NOT",
            "SET",
            "==I",
            "+I",
            "OPN \"DB\"",
            "UC FC1",
            "LAR1",
            "BE",
            "XYZ #a",
        ] {
            assert_eq!(op(line), Op::Other, "{line}");
        }
    }

    fn strings(lines: &[&str]) -> Vec<Option<usize>> {
        let parsed: Vec<Line<'_>> = lines.iter().map(|line| parse(line)).collect();
        logic_strings(&parsed)
    }

    #[test]
    fn plain_strings_are_found() {
        assert_eq!(
            strings(&["A #Start", "AN #Stop", "= #Motor"]),
            vec![Some(0), Some(0), Some(0)]
        );
        // Two writes share one result; the next check starts a new string.
        assert_eq!(
            strings(&["A #a", "// why", "L 5", "= #b", "S #c", "O #d", "ON #e", "R #f"]),
            vec![
                Some(0),
                None,
                None,
                Some(0),
                Some(0),
                Some(1),
                Some(1),
                Some(1)
            ]
        );
    }

    #[test]
    fn strings_this_reader_does_not_explain_get_no_number() {
        // A bracket: the string is not a plain run of checks.
        assert_eq!(
            strings(&["A(", "O #a", "O #b", ")", "A #c", "= #d", "A #e", "= #f"]),
            vec![None, None, None, None, None, None, Some(0), Some(0)]
        );
        // An edge between the checks and the write.
        assert_eq!(
            strings(&["A #a", "FP #m", "= #pulse"]),
            vec![None, None, None]
        );
        // A label: a jump may arrive here with another result.
        assert_eq!(
            strings(&["A #a", "m1: A #b", "= #c"]),
            vec![None, None, None]
        );
        // A write with nothing in front of it, and checks nothing ends.
        assert_eq!(strings(&["= #a", "A #b"]), vec![None, None]);
        // A call and its parameters.
        assert_eq!(
            strings(&[
                "A #a",
                "CALL \"FC\"",
                "    IN := #x",
                "= #b",
                "A #c",
                "= #d"
            ]),
            vec![None, None, None, None, Some(0), Some(0)]
        );
    }

    #[test]
    fn hostile_lines_do_not_panic() {
        for line in [
            "",
            ":",
            ":=",
            "é:",
            "é := ü",
            "\"",
            "'",
            "//",
            "a:=",
            "ａ: ｂ ｃ",
            ";;;",
            "x:y:z",
            "\u{0}",
        ] {
            let _ = parse(line);
        }
        let many: Vec<String> = (0..10_000).map(|n| format!("A #x{n}")).collect();
        let parsed: Vec<Line<'_>> = many.iter().map(|line| parse(line)).collect();
        assert!(logic_strings(&parsed).iter().all(Option::is_none));
    }
}
