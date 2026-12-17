//! Parser for Logix rung "neutral text", the one-line form a rung has inside
//! an L5X `<Text>` element, an L5K file and an ACD database:
//!
//! ```text
//! [XIC(Start_PB) ,XIC(Motor1_Run_Cmd) ]XIO(Motor1_Faulted)OTE(Motor1_Run_Cmd);
//! ```
//!
//! The grammar used here:
//!
//! ```text
//! rung        = ws [ sequence ] ws [ ";" ] ws
//! sequence    = element { ws element }
//! element     = instruction | branch
//! branch      = "[" leg { "," leg } "]"
//! leg         = ws [ sequence ] ws                 an empty leg is a plain wire
//! instruction = name ws "(" [ operand { "," operand } ] ")"
//! name        = ( letter | "_" ) { letter | digit | "_" }
//! operand     = anything, with ( ) and [ ] balanced and '...' strings kept whole;
//!               may be empty
//! ```
//!
//! Outside an instruction's parentheses `[`, `,` and `]` are branch
//! punctuation. Inside them they belong to an operand (an array index, an
//! expression), so the two never collide.
//!
//! The parser is a loop with an explicit stack. It never recurses, never
//! indexes past the text, and refuses nesting the model does not allow.

use rung_model::{Instruction, Node, MAX_NODE_DEPTH};
use std::fmt;

/// The deepest branch nesting that still fits the model's
/// [`MAX_NODE_DEPTH`]: every level adds a parallel node and a leg, and the
/// root series and the instruction take one level each.
pub const MAX_BRANCH_NESTING: usize = (MAX_NODE_DEPTH - 2) / 2;

/// Why a rung's text could not be turned into a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RungTextError {
    /// Branches are nested deeper than the model allows.
    TooDeep {
        /// The deepest nesting accepted.
        limit: usize,
    },
    /// The text does not follow the grammar.
    Syntax {
        /// Byte offset in the rung text where the problem was noticed.
        offset: usize,
        /// What is wrong, in plain words.
        message: &'static str,
    },
}

impl fmt::Display for RungTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RungTextError::TooDeep { limit } => {
                write!(f, "branches are nested more than {limit} deep")
            }
            RungTextError::Syntax { offset, message } => {
                write!(f, "{message} (at character {offset})")
            }
        }
    }
}

impl std::error::Error for RungTextError {}

fn syntax(offset: usize, message: &'static str) -> RungTextError {
    RungTextError::Syntax { offset, message }
}

/// A branch that has been opened and not closed yet.
#[derive(Default)]
struct OpenBranch {
    /// Legs finished so far, top to bottom.
    legs: Vec<Node>,
    /// The leg being read.
    current: Vec<Node>,
}

/// Parses one rung of neutral text into a tree.
///
/// `make` is called for each instruction, in reading order, with the mnemonic
/// as written and the operands as written (outer white space removed, empty
/// operands as empty strings).
///
/// The tree has the same shape for every rung: the root is a
/// [`Node::Series`]; a branch is a [`Node::Parallel`] whose legs are each a
/// `Series`, in file order; an empty leg or an empty rung is an empty
/// `Series`. Nothing is reordered, merged or simplified.
///
/// The closing `;` is accepted and not required, so text taken from places
/// that do not store it can be parsed too.
pub fn parse_rung_with<F>(text: &str, mut make: F) -> Result<Node, RungTextError>
where
    F: FnMut(&str, Vec<String>) -> Instruction,
{
    let bytes = text.as_bytes();
    let mut root: Vec<Node> = Vec::new();
    let mut open: Vec<OpenBranch> = Vec::new();
    let mut i = skip_white_space(bytes, 0);

    while let Some(&c) = bytes.get(i) {
        match c {
            b';' => {
                if !open.is_empty() {
                    return Err(syntax(i, "the rung ends inside a branch"));
                }
                let after = skip_white_space(bytes, i + 1);
                if after < bytes.len() {
                    return Err(syntax(after, "there is text after the end of the rung"));
                }
                return Ok(Node::Series(root));
            }
            b'[' => {
                if open.len() >= MAX_BRANCH_NESTING {
                    return Err(RungTextError::TooDeep {
                        limit: MAX_BRANCH_NESTING,
                    });
                }
                open.push(OpenBranch::default());
                i += 1;
            }
            b',' => {
                let Some(branch) = open.last_mut() else {
                    return Err(syntax(i, "a comma outside a branch"));
                };
                let leg = std::mem::take(&mut branch.current);
                branch.legs.push(Node::Series(leg));
                i += 1;
            }
            b']' => {
                let Some(mut branch) = open.pop() else {
                    return Err(syntax(i, "a branch is closed that was never opened"));
                };
                branch.legs.push(Node::Series(branch.current));
                let parallel = Node::Parallel(branch.legs);
                match open.last_mut() {
                    Some(parent) => parent.current.push(parallel),
                    None => root.push(parallel),
                }
                i += 1;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let (instruction, next) = parse_instruction(text, i, &mut make)?;
                match open.last_mut() {
                    Some(branch) => branch.current.push(Node::Instruction(instruction)),
                    None => root.push(Node::Instruction(instruction)),
                }
                i = next;
            }
            _ => {
                return Err(syntax(
                    i,
                    "a character that cannot start an instruction or a branch",
                ))
            }
        }
        i = skip_white_space(bytes, i);
    }

    if !open.is_empty() {
        return Err(syntax(bytes.len(), "a branch is never closed"));
    }
    Ok(Node::Series(root))
}

fn skip_white_space(bytes: &[u8], mut i: usize) -> usize {
    while bytes
        .get(i)
        .is_some_and(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
    {
        i += 1;
    }
    i
}

/// Reads `name ( operands )` starting at `start`, which is the first
/// character of the name. Returns the instruction and the offset after `)`.
fn parse_instruction<F>(
    text: &str,
    start: usize,
    make: &mut F,
) -> Result<(Instruction, usize), RungTextError>
where
    F: FnMut(&str, Vec<String>) -> Instruction,
{
    let bytes = text.as_bytes();
    let mut i = start;
    while bytes
        .get(i)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
    {
        i += 1;
    }
    let name = text.get(start..i).unwrap_or("");
    i = skip_white_space(bytes, i);
    if bytes.get(i) != Some(&b'(') {
        return Err(syntax(
            i,
            "an instruction name is not followed by its operands in parentheses",
        ));
    }
    i += 1;

    let mut operands: Vec<String> = Vec::new();
    let mut operand_start = i;
    let mut parens: usize = 1;
    let mut brackets: usize = 0;
    loop {
        let Some(&c) = bytes.get(i) else {
            return Err(syntax(bytes.len(), "an instruction is never closed"));
        };
        match c {
            b'\'' => {
                i = skip_string(bytes, i)?;
                continue;
            }
            b'(' => parens += 1,
            b')' => {
                parens -= 1;
                if parens == 0 {
                    if brackets != 0 {
                        return Err(syntax(i, "an instruction ends inside square brackets"));
                    }
                    push_operand(text, operand_start, i, &mut operands);
                    break;
                }
            }
            b'[' => brackets += 1,
            b']' => {
                if brackets == 0 {
                    return Err(syntax(
                        i,
                        "a square bracket is closed that was never opened",
                    ));
                }
                brackets -= 1;
            }
            b',' if parens == 1 && brackets == 0 => {
                push_operand(text, operand_start, i, &mut operands);
                operand_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }

    // "NOP()" has no operands; "GSV(X,,A,B)" has an empty second one.
    if operands.len() == 1 && operands.first().is_some_and(String::is_empty) {
        operands.clear();
    }
    Ok((make(name, operands), i + 1))
}

fn push_operand(text: &str, from: usize, to: usize, operands: &mut Vec<String>) {
    operands.push(text.get(from..to).unwrap_or("").trim().to_string());
}

/// Skips a quoted string starting at the opening quote. Inside a string `$`
/// escapes the next character. Returns the offset after the closing quote.
fn skip_string(bytes: &[u8], start: usize) -> Result<usize, RungTextError> {
    let mut i = start + 1;
    loop {
        match bytes.get(i) {
            None => return Err(syntax(start, "a quoted string is never closed")),
            Some(b'$') => i += 2,
            Some(b'\'') => return Ok(i + 1),
            Some(_) => i += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_model::canonical::node_text;

    fn plain(text: &str) -> Result<Node, RungTextError> {
        parse_rung_with(text, |name, operands| {
            let mut instruction = Instruction::new(name);
            for operand in operands {
                instruction = instruction.operand(operand);
            }
            instruction
        })
    }

    fn canonical(text: &str) -> String {
        node_text(&plain(text).unwrap_or_else(|error| panic!("{text}: {error}")))
    }

    fn operands(text: &str) -> Vec<String> {
        let node = plain(text).unwrap();
        let instructions = node.instructions();
        instructions
            .last()
            .map(|i| {
                i.operands
                    .iter()
                    .map(|o| o.text().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn the_manual_examples() {
        assert_eq!(
            canonical("XIC(input1)XIC(input2)OTE(output1)OTE(output2);"),
            "XIC(input1) XIC(input2) OTE(output1) OTE(output2)"
        );
        assert_eq!(
            canonical("XIC(conveyor_a)[,XIC(input_1) XIO(input_2) ]OTE(light_1);"),
            "XIC(conveyor_a) [,XIC(input_1) XIO(input_2)] OTE(light_1)"
        );
        assert_eq!(
            canonical("XIC(conveyor_b)[,XIC(input_1) XIO(input_2) ,XIC(input_a) XIO(input_b) ]OTE(light_2);"),
            "XIC(conveyor_b) [,XIC(input_1) XIO(input_2),XIC(input_a) XIO(input_b)] OTE(light_2)"
        );
        assert_eq!(canonical("NOP();"), "NOP()");
        assert_eq!(
            canonical("XIC(Test_CurrentDate)GSV(WALLCLOCKTIME,,DateTime,TestDateTime.Year);"),
            "XIC(Test_CurrentDate) GSV(WALLCLOCKTIME,,DateTime,TestDateTime.Year)"
        );
        assert_eq!(
            canonical("JSR(DayOfWeek,1,TestDateTime,Test_Result)MOV(Test_Result,Test_Result);"),
            "JSR(DayOfWeek,1,TestDateTime,Test_Result) MOV(Test_Result,Test_Result)"
        );
    }

    #[test]
    fn tree_shape_is_uniform() {
        let node = plain("[XIC(a) ,XIC(b) ]OTE(c);").unwrap();
        let Node::Series(root) = &node else {
            panic!("root is a series")
        };
        assert_eq!(root.len(), 2);
        let Node::Parallel(legs) = &root[0] else {
            panic!("first element is the branch")
        };
        assert_eq!(legs.len(), 2);
        assert!(legs
            .iter()
            .all(|leg| matches!(leg, Node::Series(children) if children.len() == 1)));
        assert!(
            matches!(node.get(&[0, 1, 0]), Some(Node::Instruction(i)) if i.operands[0].text() == Some("b"))
        );
    }

    #[test]
    fn empty_legs_are_wires_in_file_order() {
        let node = plain("[,XIC(a) ,]OTE(b);").unwrap();
        let legs = node.get(&[0]).unwrap().children();
        assert_eq!(legs.len(), 3);
        assert!(legs[0].is_wire());
        assert!(!legs[1].is_wire());
        assert!(legs[2].is_wire());
        assert_eq!(node_text(&node), "[,XIC(a),] OTE(b)");
    }

    #[test]
    fn white_space_is_optional_everywhere_outside_operands() {
        let tight = canonical("[XIC(a),XIC(b)]OTE(c);");
        assert_eq!(tight, canonical("[XIC(a) ,XIC(b) ]OTE(c);"));
        assert_eq!(
            tight,
            canonical("  [ XIC (a)\t,\r\n XIC(b) ]  OTE(c) ;  \n")
        );
        assert_eq!(
            canonical("XIC(input_1) XIO(input_2)"),
            "XIC(input_1) XIO(input_2)"
        );
    }

    #[test]
    fn branches_back_to_back_and_on_the_output_side() {
        assert_eq!(
            canonical("[XIC(a) ,XIC(b) ][OTE(c) ,OTU(d) ];"),
            "[XIC(a),XIC(b)] [OTE(c),OTU(d)]"
        );
        assert_eq!(
            canonical("XIC(s)[TON(TimerArray[0],?,?) ,OTU(x.y.z) ];"),
            "XIC(s) [TON(TimerArray[0],?,?),OTU(x.y.z)]"
        );
    }

    #[test]
    fn nested_branches() {
        let node = plain("[XIC(a) [XIC(b) ,XIC(c) ] ,XIC(d) ]OTE(e);").unwrap();
        assert_eq!(node_text(&node), "[XIC(a) [XIC(b),XIC(c)],XIC(d)] OTE(e)");
        // root > parallel > leg > parallel > leg > instruction
        assert_eq!(node.depth(), 6);
        assert!(
            matches!(node.get(&[0, 0, 1, 1, 0]), Some(Node::Instruction(i)) if i.operands[0].text() == Some("c"))
        );
    }

    #[test]
    fn instructions_with_no_operands() {
        for text in ["NOP();", "AFI();", "MCR();", "TND();", "NOP( );"] {
            let node = plain(text).unwrap();
            assert_eq!(node.instructions()[0].operands.len(), 0, "{text}");
        }
    }

    #[test]
    fn operand_edge_cases_from_real_exports() {
        assert_eq!(operands("TON(TestTimer,?,?);"), ["TestTimer", "?", "?"]);
        assert_eq!(
            operands("XIC(MultiDimensionalArray[1,3].3);"),
            ["MultiDimensionalArray[1,3].3"]
        );
        assert_eq!(operands("XIC(SimpleArray[4].0);"), ["SimpleArray[4].0"]);
        assert_eq!(
            operands("XIC(SimpleDint.[TestSimpleTag.IntMember]);"),
            ["SimpleDint.[TestSimpleTag.IntMember]"]
        );
        assert_eq!(operands("MOV(Array[idx+1],x);"), ["Array[idx+1]", "x"]);
        assert_eq!(
            operands("XIC(FlexIO:3:I.Pt01.Data);"),
            ["FlexIO:3:I.Pt01.Data"]
        );
        assert_eq!(
            operands("MOV(L1M1:1:C.Ch0Config.HighSignal,x);"),
            ["L1M1:1:C.Ch0Config.HighSignal", "x"]
        );
        assert_eq!(operands("XIC(\\Program.Tag);"), ["\\Program.Tag"]);
        assert_eq!(operands("MOV(16#20,a);"), ["16#20", "a"]);
        assert_eq!(operands("MOV(2#0000_1111,a);"), ["2#0000_1111", "a"]);
        assert_eq!(operands("ADD(-1,1.5e+01,a);"), ["-1", "1.5e+01", "a"]);
        assert_eq!(
            operands("GSV(WALLCLOCKTIME,,DateTime,x);"),
            ["WALLCLOCKTIME", "", "DateTime", "x"]
        );
        assert_eq!(operands("GSV(a,b,c,);"), ["a", "b", "c", ""]);
        assert_eq!(operands("X(,);"), ["", ""]);
    }

    #[test]
    fn expressions_stay_one_operand() {
        assert_eq!(
            operands("CMP(TestSimpleTag.DintMember MOD 100 > 1);"),
            ["TestSimpleTag.DintMember MOD 100 > 1"]
        );
        assert_eq!(operands("CMP(ATAN(_Test) > 1.0);"), ["ATAN(_Test) > 1.0"]);
        assert_eq!(
            operands("CPT(dest,(a+b)*Arr[i,j]);"),
            ["dest", "(a+b)*Arr[i,j]"]
        );
        assert_eq!(
            operands("FAL(control,10,0,ALL,dest[control.POS],src[control.POS]+1);"),
            [
                "control",
                "10",
                "0",
                "ALL",
                "dest[control.POS]",
                "src[control.POS]+1"
            ]
        );
        assert_eq!(operands("CPT(d,MAX(a,b));"), ["d", "MAX(a,b)"]);
    }

    #[test]
    fn strings_hide_punctuation() {
        assert_eq!(operands("EQ(MyString,'abc');"), ["MyString", "'abc'"]);
        assert_eq!(
            operands("EQ(MyString,'a,b)c[;');"),
            ["MyString", "'a,b)c[;'"]
        );
        assert_eq!(operands("EQ(MyString,'it$'s');"), ["MyString", "'it$'s'"]);
        assert_eq!(operands("EQ(MyString,'$$');"), ["MyString", "'$$'"]);
    }

    #[test]
    fn calls_keep_their_names_and_operands() {
        let node = plain("aoi_Test(aoiTestInstance,TestSimpleTag,SimpleInt,RealArray,0);").unwrap();
        let call = node.instructions()[0];
        assert_eq!(call.mnemonic, "aoi_Test");
        assert_eq!(call.operands.len(), 5);
        assert_eq!(
            operands("JSR(FBD,1,InputParameter,OutputParameter);").len(),
            4
        );
        assert_eq!(operands("JSR(R,0);"), ["R", "0"]);
    }

    #[test]
    fn operand_text_is_verbatim_inside() {
        assert_eq!(operands("CMP( a  >  b );"), ["a  >  b"]);
        assert_eq!(operands("MOV(Tag_A , tag_a);"), ["Tag_A", "tag_a"]);
    }

    #[test]
    fn empty_rungs() {
        for text in ["", ";", "  ;  ", "\n"] {
            assert_eq!(plain(text), Ok(Node::Series(vec![])), "{text:?}");
        }
        // The terminator is accepted, not required.
        assert_eq!(canonical("XIC(a)OTE(b)"), "XIC(a) OTE(b)");
    }

    #[test]
    fn a_single_leg_branch_is_kept_as_written() {
        let node = plain("[XIC(a)]OTE(b);").unwrap();
        assert!(matches!(node.get(&[0]), Some(Node::Parallel(legs)) if legs.len() == 1));
    }

    #[test]
    fn broken_text_is_an_error_not_a_guess() {
        let broken = [
            "XIC(a",
            "XIC a)",
            "XIC",
            "[XIC(a)",
            "XIC(a)]",
            "XIC(a),XIC(b);",
            "[XIC(a);]",
            "XIC(a);OTE(b);",
            "XIC(a[1);",
            "XIC(a]);",
            "XIC(a))OTE(b);",
            "EQ(a,'abc);",
            "EQ(a,'abc$",
            "1XIC(a);",
            "XIC(a) + OTE(b);",
            "(XIC(a));",
            "Test",
            "]",
            ",",
            "[[[",
            "\u{feff}XIC(a);",
            "ÉTAT(a);",
        ];
        for text in broken {
            assert!(
                matches!(plain(text), Err(RungTextError::Syntax { .. })),
                "{text:?}"
            );
        }
    }

    #[test]
    fn non_ascii_operands_are_kept() {
        assert_eq!(operands("XIC(Größe_OK);"), ["Größe_OK"]);
        assert_eq!(operands("EQ(s,'日本語');"), ["s", "'日本語'"]);
    }

    #[test]
    fn nesting_is_accepted_up_to_the_model_limit_and_refused_beyond() {
        let nested = |levels: usize| format!("{}XIC(a){};", "[".repeat(levels), "]".repeat(levels));
        let deepest = plain(&nested(MAX_BRANCH_NESTING)).unwrap();
        assert_eq!(deepest.depth(), MAX_NODE_DEPTH);
        assert_eq!(
            plain(&nested(MAX_BRANCH_NESTING + 1)),
            Err(RungTextError::TooDeep {
                limit: MAX_BRANCH_NESTING
            })
        );
        // Thousands of open brackets must not be a problem either.
        assert!(plain(&"[".repeat(100_000)).is_err());
        assert!(plain(&format!("XIC({}", "(".repeat(100_000))).is_err());
        assert!(plain(&format!("XIC({}", "[".repeat(100_000))).is_err());
    }

    #[test]
    fn errors_read_as_sentences() {
        let error = plain("[XIC(a)").unwrap_err();
        assert_eq!(
            error.to_string(),
            "a branch is never closed (at character 7)"
        );
        let deep = RungTextError::TooDeep { limit: 31 };
        assert_eq!(deep.to_string(), "branches are nested more than 31 deep");
    }
}
