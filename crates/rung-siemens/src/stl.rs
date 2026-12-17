//! STL (statement list) networks, from an export and from source text.
//!
//! # In an export
//!
//! `StatementList > StlStatement* > (LabelDeclaration?, StlToken, Access?)`,
//! with a `LineComment` beside or inside the operand. One statement becomes
//! one line, written the way the editor shows it:
//!
//! ```text
//! label: MNEMONIC operand //comment
//! ```
//!
//! * The token text of an export is a name (`Assign`, `Rise`, `ADD_I`,
//!   `A_BRACK`, `NOP_0`); the line carries the instruction in international
//!   mnemonics (`=`, `FP`, `+I`, `A(`, `NOP 0`). [`mnemonic`] holds the
//!   table. A name that is not in the table is refused, so the network is
//!   kept as an opaque block instead of showing a guessed instruction.
//! * `EMPTY_LINE` is an empty line and `COMMENT` a line with only a comment.
//! * An absolute address is written with `%` (`%DB1.DBW4`, `%DIB10`); an
//!   address through a register or a pointer as `DBW [AR1, P#2.0]` and
//!   `DBW [#pointer]`.
//! * A call is the `CALL` line and one indented line per template value and
//!   parameter (`name := operand`), in the file's order. A parameter left
//!   open is `name :=`.
//!
//! # In source text
//!
//! [`source_networks`] takes the body of a block in an `.awl` source apart
//! at its `NETWORK` lines and writes each statement in the same form: no
//! closing `;`, one blank between the parts, a call's bracketed parameter
//! list as one line per parameter.

use crate::access::{render_access, render_address, render_path};
use crate::flgnet::NetError;
use crate::xmlutil::{child, child_text, elements, local, XNode};

/// How far a parameter line is set in.
const INDENT: &str = "    ";

/// The editor's word for the token text of an export.
///
/// A text that is already an editor mnemonic (capital letters and digits,
/// or starting with a sign) is passed on unchanged.
pub(crate) fn mnemonic(token: &str) -> Option<String> {
    let fixed = match token {
        "Assign" => Some("="),
        "Rise" => Some("FP"),
        "Fall" => Some("FN"),
        "OnDelay" => Some("SD"),
        "OffDelay" => Some("SF"),
        "BRACKET" => Some(")"),
        "OPEN_DB" => Some("OPN"),
        "LAR1_ACCU1" => Some("LAR1"),
        "LAR2_ACCU1" => Some("LAR2"),
        "ADD" => Some("+"),
        "EMPTY_LINE" | "COMMENT" => Some(""),
        "TAR1_ACCU1" => Some("TAR1"),
        "TAR2_ACCU1" => Some("TAR2"),
        _ => None,
    };
    if let Some(word) = fixed {
        return Some(word.to_string());
    }
    if let Some((head, tail)) = token.split_once('_') {
        let sign = match head {
            "ADD" => "+",
            "SUB" => "-",
            "MUL" => "*",
            "DIV" => "/",
            "EQ" => "==",
            "NE" => "<>",
            "GT" => ">",
            "LT" => "<",
            "GE" => ">=",
            "LE" => "<=",
            _ => "",
        };
        return match (head, tail) {
            // `ADD_I` is `+I`, `GE_D` is `>=D`.
            (_, "I" | "D" | "R") if !sign.is_empty() => Some(format!("{sign}{tail}")),
            // `A_BRACK` is `A(`.
            ("A" | "AN" | "O" | "ON" | "X" | "XN", "BRACK") => Some(format!("{head}(")),
            // `NOP_0`, `L_DBNO`, `T_STW`: two words.
            ("NOP", "0" | "1")
            | ("L", "DBNO" | "DBLG" | "DINO" | "DILG" | "STW")
            | ("T", "STW") => Some(format!("{head} {tail}")),
            _ => None,
        };
    }
    let plain = token
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    let signed = token
        .chars()
        .next()
        .is_some_and(|c| !c.is_ascii_alphanumeric());
    let spaced = token.contains(' ');
    (plain || signed || spaced).then(|| token.to_string())
}

/// Renders a `StatementList` element as lines.
pub(crate) fn render(statement_list: XNode<'_, '_>) -> Result<Vec<String>, NetError> {
    let mut lines = Vec::new();
    for statement in elements(statement_list) {
        if local(statement) != "StlStatement" {
            return Err(NetError::Unrecognised(format!(
                "`{}` in a statement list",
                local(statement)
            )));
        }
        statement_lines(statement, &mut lines).map_err(NetError::Unrecognised)?;
    }
    Ok(lines)
}

/// What an operand adds to its statement.
#[derive(Default)]
struct Operand {
    text: String,
    comment: String,
    /// Lines after the statement's own: the parameters of a call.
    more: Vec<String>,
}

fn comment_text(node: XNode<'_, '_>) -> String {
    child_text(node, "Text").unwrap_or_default()
}

/// Puts `//comment` after a line.
fn with_comment(mut line: String, comment: &str) -> String {
    if !comment.is_empty() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str("//");
        line.push_str(comment);
    }
    line.trim_end().to_string()
}

fn statement_lines(statement: XNode<'_, '_>, lines: &mut Vec<String>) -> Result<(), String> {
    let mut label = None;
    let mut word: Option<String> = None;
    let mut operand: Option<Operand> = None;
    let mut comment = String::new();
    for part in elements(statement) {
        match local(part) {
            "LabelDeclaration" => {
                label = child(part, "Label")
                    .and_then(|node| node.attribute("Name"))
                    .map(str::to_string);
                if label.is_none() {
                    return Err("a label without a name".into());
                }
            }
            "StlToken" => {
                if word.is_some() || elements(part).next().is_some() {
                    return Err("a statement with more than one plain token".into());
                }
                let text = part.attribute("Text").unwrap_or("");
                word = Some(mnemonic(text).ok_or_else(|| {
                    format!("the instruction `{text}`, which this reader has no editor word for")
                })?);
            }
            "Access" => {
                if operand.is_some() {
                    return Err("a statement with more than one operand".into());
                }
                operand = Some(operand_of(part, 0)?);
            }
            "LineComment" => comment.push_str(&comment_text(part)),
            "Comment" => {}
            other => return Err(format!("`{other}` in a statement")),
        }
    }
    let operand = operand.unwrap_or_default();
    comment.push_str(&operand.comment);
    let mut line = String::new();
    if let Some(label) = label {
        line.push_str(&label);
        line.push(':');
    }
    for piece in [word.as_deref().unwrap_or(""), operand.text.as_str()] {
        if !piece.is_empty() {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(piece);
        }
    }
    lines.push(with_comment(line, &comment));
    lines.extend(operand.more);
    Ok(())
}

/// One `Access` of a statement or of a call parameter.
fn operand_of(access: XNode<'_, '_>, depth: usize) -> Result<Operand, String> {
    if depth > 4 {
        return Err("operands are nested too deeply".into());
    }
    let mut out = Operand::default();
    for part in elements(access) {
        match local(part) {
            "LineComment" => out.comment.push_str(&comment_text(part)),
            "CallInfo" | "Instruction" if depth == 0 => call(part, &mut out)?,
            "Address" => out.text = render_address(part)?,
            "Indirect" => out.text = indirect(part, depth)?,
            "Symbol" | "Constant" | "Label" => out.text = render_access(access)?.text,
            other => return Err(format!("`{other}` in an operand")),
        }
    }
    Ok(out)
}

/// A called block or instruction, its instance and its parameters.
fn call(info: XNode<'_, '_>, out: &mut Operand) -> Result<(), String> {
    let name = info.attribute("Name").ok_or("a call without a name")?;
    let is_block = local(info) == "CallInfo";
    let mut instance = None;
    for part in elements(info) {
        match local(part) {
            "Instance" => {
                instance = Some((
                    part.attribute("Scope").unwrap_or(""),
                    render_path(part.attribute("Scope").unwrap_or(""), part, 0)?,
                ))
            }
            "TemplateValue" => {
                let key = part
                    .attribute("Name")
                    .ok_or("a template value without a name")?;
                out.more.push(format!(
                    "{INDENT}{key} := {}",
                    part.text().unwrap_or("").trim()
                ));
            }
            "Parameter" => {
                let key = part.attribute("Name").ok_or("a parameter without a name")?;
                let mut value = Operand::default();
                let mut comment = String::new();
                for inner in elements(part) {
                    match local(inner) {
                        "Access" => value = operand_of(inner, 1)?,
                        "LineComment" => comment.push_str(&comment_text(inner)),
                        other => return Err(format!("`{other}` in a call parameter")),
                    }
                }
                comment.push_str(&value.comment);
                out.more.push(with_comment(
                    format!("{INDENT}{key} := {}", value.text),
                    &comment,
                ));
            }
            "LineComment" => out.comment.push_str(&comment_text(part)),
            // The comma between block and instance.
            "Token" if part.attribute("Text") == Some(",") => {}
            other => return Err(format!("`{other}` in a call")),
        }
    }
    let shown = if is_block {
        format!("\"{name}\"")
    } else {
        name.to_string()
    };
    out.text = match instance {
        // A call through an instance of the block's own interface names
        // only the instance.
        Some(("LocalVariable", path)) => path,
        Some((_, path)) => format!("{shown}, {path}"),
        None => shown,
    };
    Ok(())
}

/// The letters of a memory area before the bracket of an indirect address.
fn area_letters(area: &str) -> Option<&'static str> {
    Some(match area {
        "Input" => "I",
        "Output" => "Q",
        "Memory" => "M",
        "Local" => "L",
        "DB" => "DB",
        "DI" => "DI",
        "PeripheryInput" => "PI",
        "PeripheryOutput" => "PQ",
        "None" | "" => "",
        _ => return None,
    })
}

/// The letter of a width after an area: `DBX`, `DBB`, `DBW`, `DBD`; a bit
/// outside a data block has no letter.
fn width_letter(area: &str, width: &str) -> Option<&'static str> {
    Some(match width {
        "Bit" if matches!(area, "DB" | "DI") => "X",
        "Bit" => "",
        "Byte" => "B",
        "Word" => "W",
        "Double" => "D",
        _ => return None,
    })
}

fn pointer(bit_offset: u64) -> String {
    format!("P#{}.{}", bit_offset / 8, bit_offset % 8)
}

fn bit_offset(node: XNode<'_, '_>) -> Option<u64> {
    node.attribute("BitOffset")
        .and_then(|text| text.trim().parse().ok())
}

/// An address through a register (`DBW [AR1, P#2.0]`) or through a pointer
/// held in a variable (`DBW [#pointer]`, `DB [#number]`).
fn indirect(node: XNode<'_, '_>, depth: usize) -> Result<String, String> {
    let area = node.attribute("Area").unwrap_or("");
    let width = node.attribute("Width").unwrap_or("");
    let refuse = || format!("an indirect address in area `{area}` of width `{width}`");
    let letters = area_letters(area).ok_or_else(refuse)?;
    let size = match width {
        "Block" if matches!(area, "DB" | "DI") => "",
        other => width_letter(area, other).ok_or_else(refuse)?,
    };
    let inner = match (node.attribute("Register"), child(node, "Access")) {
        (Some(register @ ("AR1" | "AR2")), None) => format!(
            "{register}, {}",
            pointer(bit_offset(node).ok_or_else(refuse)?)
        ),
        (None, Some(access)) => {
            let operand = operand_of(access, depth + 1)?;
            if operand.text.is_empty() || !operand.more.is_empty() {
                return Err(refuse());
            }
            operand.text
        }
        _ => return Err(refuse()),
    };
    let head = format!("{letters}{size}");
    Ok(if head.is_empty() {
        format!("[{inner}]")
    } else {
        format!("{head} [{inner}]")
    })
}

// ----- source text ----------------------------------------------------------

/// One network of a block in source text.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SourceNetwork {
    pub title: Option<String>,
    /// The comment lines between the title and the first statement.
    pub comment: Vec<String>,
    pub lines: Vec<String>,
}

/// Splits code and `//` comment, minding quoted names and character
/// constants.
fn split_code(line: &str) -> (&str, Option<&str>) {
    let mut quote = None;
    let bytes = line.as_bytes();
    for (at, &byte) in bytes.iter().enumerate() {
        match (quote, byte) {
            (Some(open), _) if byte == open => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'/') if bytes.get(at + 1) == Some(&b'/') => {
                return (line.get(..at).unwrap_or(line), line.get(at + 2..));
            }
            _ => {}
        }
    }
    (line, None)
}

/// One blank between the parts of a statement; text in quotes is kept.
fn squeeze(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut quote = None;
    let mut gap = false;
    for c in code.trim().chars() {
        match quote {
            Some(open) => {
                out.push(c);
                if c == open {
                    quote = None;
                }
            }
            None if c.is_whitespace() => gap = true,
            None => {
                if gap && !out.is_empty() {
                    out.push(' ');
                }
                gap = false;
                if c == '"' || c == '\'' {
                    quote = Some(c);
                }
                out.push(c);
            }
        }
    }
    out
}

/// A statement of source text in the form of [`render`]: `label: WORD
/// operand`, without the closing `;`.
fn source_statement(code: &str) -> String {
    let code = squeeze(code.trim().trim_end_matches(';'));
    // `label: A x` and `label:A x` are the same line.
    let name_end = code
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(code.len());
    let after = code.get(name_end..).unwrap_or("");
    if name_end > 0 && after.starts_with(':') && !after.starts_with(":=") {
        let rest = after.get(1..).unwrap_or("").trim_start();
        let label = code.get(..name_end).unwrap_or("");
        return if rest.is_empty() {
            format!("{label}:")
        } else {
            format!("{label}: {rest}")
        };
    }
    code
}

/// True for a `CALL` statement, with or without a label and a comment.
fn is_call(line: &str) -> bool {
    line.split_whitespace()
        .find(|word| !word.ends_with(':'))
        .is_some_and(|word| word.eq_ignore_ascii_case("CALL"))
}

/// Where `mark` stands outside quotes and square brackets.
fn top_level(text: &str, mark: char) -> Option<usize> {
    let mut quote = None;
    let mut depth = 0usize;
    for (at, c) in text.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '[' => depth += 1,
            None if c == ']' => depth = depth.saturating_sub(1),
            None if c == mark && depth == 0 => return Some(at),
            None => {}
        }
    }
    None
}

/// The parameters in a piece of a call's bracketed list (`a := 1, b := #x);`),
/// each as `name := operand`, and whether the list closes here.
fn call_parameters(text: &str) -> (Vec<String>, bool) {
    let mut rest = text.trim().trim_end_matches(';').trim_end();
    let closed = top_level(rest, ')').is_some();
    if let Some(close) = top_level(rest, ')') {
        rest = rest.get(..close).unwrap_or(rest);
    }
    let mut found = Vec::new();
    loop {
        let (piece, more) = match top_level(rest, ',') {
            Some(comma) => (rest.get(..comma).unwrap_or(""), rest.get(comma + 1..)),
            None => (rest, None),
        };
        let piece = squeeze(piece);
        if !piece.is_empty() {
            found.push(match piece.split_once(":=") {
                // A parameter name is quoted in source text when it reads
                // like a word of the language; an export has the bare name.
                Some((name, value)) => format!(
                    "{} := {}",
                    name.trim().trim_matches('"'),
                    value.trim_start()
                )
                .trim_end()
                .to_string(),
                None => piece,
            });
        }
        match more {
            Some(more) => rest = more,
            None => break,
        }
    }
    (found, closed)
}

/// The networks of a block body in source text (the lines after `BEGIN`).
/// Lines before the first `NETWORK` make a network of their own when they
/// hold anything.
pub(crate) fn source_networks(body: &[String]) -> Vec<SourceNetwork> {
    let mut networks: Vec<SourceNetwork> = Vec::new();
    let mut current = SourceNetwork::default();
    let mut started = false;
    // Inside the bracketed parameter list of a call.
    let mut in_call = false;
    for raw in body {
        let (code, comment) = split_code(raw);
        let code = code.trim();
        if !in_call && code.eq_ignore_ascii_case("NETWORK") {
            if started || !current.lines.is_empty() || !current.comment.is_empty() {
                networks.push(std::mem::take(&mut current));
            }
            started = true;
            continue;
        }
        if !in_call && current.lines.is_empty() {
            let upper = code.to_ascii_uppercase();
            if upper
                .strip_prefix("TITLE")
                .is_some_and(|rest| rest.trim_start().starts_with('='))
            {
                // The title is everything after the `=`.
                let at = raw.find('=').map_or(raw.len(), |at| at + 1);
                let title = raw.get(at..).unwrap_or("").trim();
                current.title = (!title.is_empty()).then(|| title.to_string());
                continue;
            }
            if code.is_empty() {
                if let Some(comment) = comment {
                    current.comment.push(comment.trim().to_string());
                }
                continue;
            }
        }
        // The list of a call may open on the line after it.
        let after_call = current.lines.last().is_some_and(|line| is_call(line));
        if !in_call && after_call && code.starts_with('(') {
            let (found, closed) = call_parameters(code.get(1..).unwrap_or(""));
            current.lines.extend(
                found
                    .into_iter()
                    .map(|parameter| format!("{INDENT}{parameter}")),
            );
            if let Some(comment) = comment {
                let last = current.lines.pop().unwrap_or_default();
                current.lines.push(with_comment(last, comment));
            }
            in_call = !closed;
            continue;
        }
        let mut text = if in_call {
            String::new()
        } else {
            source_statement(code)
        };
        let mut parameters = if in_call { code } else { "" };
        if is_call(&text) {
            // `CALL "Block", "Instance" (` opens the parameter list, which
            // may go on in the same line.
            if let Some(open) = top_level(&text, '(') {
                parameters = code
                    .get(code.find('(').map_or(code.len(), |at| at + 1)..)
                    .unwrap_or("");
                text.truncate(open);
                text = text.trim_end().to_string();
                in_call = true;
            }
        }
        let mut lines: Vec<String> = Vec::new();
        if !text.is_empty() || parameters.is_empty() {
            lines.push(text);
        }
        if in_call {
            let (found, closed) = call_parameters(parameters);
            lines.extend(
                found
                    .into_iter()
                    .map(|parameter| format!("{INDENT}{parameter}")),
            );
            in_call = !closed;
        }
        // The comment of a source line stays with the last line made of it.
        match (lines.pop(), comment) {
            (Some(last), Some(comment)) => {
                current.lines.append(&mut lines);
                current.lines.push(with_comment(last, comment));
            }
            (Some(last), None) => {
                current.lines.append(&mut lines);
                current.lines.push(last);
            }
            (None, Some(comment)) => current.lines.push(with_comment(String::new(), comment)),
            (None, None) => {}
        }
    }
    if started || !current.lines.is_empty() || !current.comment.is_empty() {
        networks.push(current);
    }
    for network in &mut networks {
        while network.lines.last().is_some_and(String::is_empty) {
            network.lines.pop();
        }
    }
    networks
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_safe::xml::{self, XmlLimits};

    fn lines(body: &str) -> Result<Vec<String>, NetError> {
        let text = format!("<StatementList>{body}</StatementList>");
        let doc = xml::parse(&text, &XmlLimits::default()).unwrap();
        render(doc.root_element())
    }

    #[test]
    fn one_statement_per_line_in_the_editors_words() {
        let out = lines(
            r##"<StlStatement UId="21"><StlToken Text="A"/><Access Scope="LocalVariable"><Symbol><Component Name="start"/></Symbol></Access></StlStatement>
            <StlStatement><LabelDeclaration><Label Name="M001"/></LabelDeclaration><StlToken Text="Assign"/><Access Scope="GlobalVariable"><Symbol><Component Name="Run"/></Symbol><LineComment><Text> go</Text></LineComment></Access></StlStatement>
            <StlStatement><StlToken Text="NOP_0"/></StlStatement><StlStatement/>
            <StlStatement><StlToken Text="EMPTY_LINE"/></StlStatement>
            <StlStatement><LineComment><Text> only words</Text></LineComment><StlToken Text="COMMENT"/></StlStatement>
            <StlStatement><StlToken Text="JCN"/><Access Scope="Label"><Label Name="M001"/></Access></StlStatement>
            <StlStatement><StlToken Text="L"/><Access Scope="LiteralConstant"><Constant><ConstantType>Int</ConstantType><ConstantValue>5</ConstantValue></Constant></Access></StlStatement>
            <StlStatement><StlToken Text="GE_D"/></StlStatement><StlStatement><StlToken Text="A_BRACK"/></StlStatement><StlStatement><StlToken Text="BRACKET"/></StlStatement>
            <StlStatement><StlToken Text="L_DBNO"/></StlStatement><StlStatement><StlToken Text="Rise"/><Access Scope="GlobalVariable"><Symbol><Component Name="Edge"/></Symbol></Access></StlStatement>"##,
        )
        .unwrap();
        assert_eq!(
            out,
            vec![
                "A #start",
                "M001: = \"Run\" // go",
                "NOP 0",
                "",
                "",
                "// only words",
                "JCN M001",
                "L 5",
                ">=D",
                "A(",
                ")",
                "L DBNO",
                "FP \"Edge\""
            ]
        );
    }

    #[test]
    fn the_word_table() {
        for (token, word) in [
            ("SUB_R", "-R"),
            ("NE_I", "<>I"),
            ("XN_BRACK", "XN("),
            ("OPEN_DB", "OPN"),
            ("T_STW", "T STW"),
            ("ADD", "+"),
            ("==I", "==I"),
            ("L DINO", "L DINO"),
            ("BEU", "BEU"),
        ] {
            assert_eq!(mnemonic(token).as_deref(), Some(word), "{token}");
        }
        // Names of an export this reader has no word for.
        for token in ["Mystery", "FOO_BAR", "ADD_X", "L_WHAT"] {
            assert_eq!(mnemonic(token), None, "{token}");
        }
    }

    #[test]
    fn addresses() {
        let one = |access: &str| {
            lines(&format!(r#"<StlStatement><StlToken Text="L"/><Access Scope="Address">{access}</Access></StlStatement>"#)).map(|mut l| l.remove(0))
        };
        assert_eq!(
            one(r#"<Address Area="DB" Type="DWord" BlockNumber="3" BitOffset="64"/>"#).unwrap(),
            "L %DB3.DBD8"
        );
        assert_eq!(
            one(r#"<Address Area="DB" Type="Bool" BlockNumber="3" BitOffset="33"/>"#).unwrap(),
            "L %DB3.DBX4.1"
        );
        assert_eq!(
            one(r#"<Address Area="DI" Type="Byte" BitOffset="80"/>"#).unwrap(),
            "L %DIB10"
        );
        assert_eq!(
            one(r#"<Address Area="Memory" Type="Bool" BitOffset="9"/>"#).unwrap(),
            "L %M1.1"
        );
        assert_eq!(
            one(r#"<Indirect Area="DB" Width="Byte" Register="AR1" BitOffset="16"/>"#).unwrap(),
            "L DBB [AR1, P#2.0]"
        );
        assert_eq!(
            one(r#"<Indirect Area="None" Width="Word" Register="AR2" BitOffset="0"/>"#).unwrap(),
            "L W [AR2, P#0.0]"
        );
        assert_eq!(
            one(r#"<Indirect Area="Local" Width="Double" Register="AR1" BitOffset="35"/>"#)
                .unwrap(),
            "L LD [AR1, P#4.3]"
        );
        assert_eq!(
            one(r#"<Indirect Area="DB" Width="Word"><Access Scope="LocalVariable"><Symbol><Component Name="at"/></Symbol></Access></Indirect>"#).unwrap(),
            "L DBW [#at]"
        );
        assert_eq!(
            one(r#"<Indirect Area="DB" Width="Block"><Access Scope="LocalVariable"><Symbol><Component Name="number"/></Symbol></Access></Indirect>"#).unwrap(),
            "L DB [#number]"
        );
        for refused in [
            r#"<Address Area="Memory" Type="Word" BitOffset="9"/>"#,
            r#"<Address Area="Moon" Type="Word" BitOffset="0"/>"#,
            r#"<Address Area="Memory" Type="Word" BlockNumber="2" BitOffset="0"/>"#,
            r#"<Indirect Area="Memory" Width="Block" Register="AR1" BitOffset="0"/>"#,
            r#"<Indirect Area="DB" Width="Word" Register="AR9" BitOffset="0"/>"#,
            r#"<Indirect Area="DB" Width="Word"/>"#,
        ] {
            assert!(one(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn calls() {
        let out = lines(
            r##"<StlStatement><StlToken Text="CALL"/><Access Scope="Call"><CallInfo Name="Scale" BlockType="FC">
                <Parameter Name="in" Section="Input" Type="Int"><Access Scope="GlobalVariable"><Symbol><Component Name="Raw"/></Symbol><LineComment><Text> counts</Text></LineComment></Access></Parameter>
                <Parameter Name="spare" Section="Input" Type="Int"/>
                <Parameter Name="out" Section="Output" Type="Real"><Access Scope="LocalVariable"><Symbol><Component Name="value"/></Symbol></Access></Parameter>
              </CallInfo></Access></StlStatement>
            <StlStatement><StlToken Text="CALL"/><Access Scope="Call"><CallInfo Name="Motor" BlockType="FB"><Instance Scope="GlobalVariable"><Component Name="Motor_DB"/></Instance></CallInfo></Access></StlStatement>
            <StlStatement><StlToken Text="CALL"/><Access Scope="Call"><CallInfo Name="Motor" BlockType="FB"><Instance Scope="LocalVariable"><Component Name="motor"/></Instance></CallInfo></Access></StlStatement>
            <StlStatement><StlToken Text="CALL"/><Access Scope="Call"><Instruction Name="TON"><TemplateValue Name="time_type" Type="Type">Time</TemplateValue><Instance Scope="GlobalVariable"><Component Name="T1"/></Instance>
                <Parameter Name="IN"><Access Scope="LocalVariable"><Symbol><Component Name="go"/></Symbol></Access></Parameter></Instruction></Access></StlStatement>"##,
        )
        .unwrap();
        assert_eq!(
            out,
            vec![
                "CALL \"Scale\"",
                "    in := \"Raw\" // counts",
                "    spare :=",
                "    out := #value",
                "CALL \"Motor\", \"Motor_DB\"",
                "CALL #motor",
                "CALL TON, \"T1\"",
                "    time_type := Time",
                "    IN := #go",
            ]
        );
    }

    #[test]
    fn anything_else_is_refused() {
        assert!(lines(r#"<StlStatement><StlToken Text="A"/><Strange/></StlStatement>"#).is_err());
        assert!(lines(r#"<Other/>"#).is_err());
        assert!(lines(r#"<StlStatement><StlToken Text="L"/><Access Scope="Statusword"/><Access Scope="Statusword"/></StlStatement>"#).is_err());
        assert!(lines(r#"<StlStatement><StlToken Text="Mystery"/></StlStatement>"#).is_err());
        assert!(lines(r#"<StlStatement><StlToken Text="L"/><Access Scope="Call"><CallInfo Name="x"><Odd/></CallInfo></Access></StlStatement>"#).is_err());
        assert!(
            lines(r#"<StlStatement><StlToken Text="A"/><StlToken Text="A"/></StlStatement>"#)
                .is_err()
        );
    }

    #[test]
    fn source_text_is_split_at_networks_and_written_the_same_way() {
        let body: Vec<String> = [
            "NETWORK",
            "TITLE = Start and stop",
            "// first comment line",
            "//second",
            "      A     \"Start\";   // go",
            "      AN    #stop;",
            "      =     \"Run\";",
            "",
            "NETWORK",
            "TITLE =",
            "M001: L     5;",
            "next:NOP 0;",
            "      CALL \"Scale\" (",
            "           in  := \"Raw\", // counts",
            "           out := #value);",
            "      CALL FC 7 (in:=\"Raw\",idx := #t[1,2] , out:=#value); // all in one",
            "      CALL \"Open\"",
            "      (  \"DB\" := 6,",
            "         n := 1 // which",
            "      );",
            "      L     'a;b';",
            "      CALL \"Motor\", \"Motor_DB\" ;",
            "NETWORK",
        ]
        .iter()
        .map(|line| line.to_string())
        .collect();
        let networks = source_networks(&body);
        assert_eq!(networks.len(), 3);
        assert_eq!(networks[0].title.as_deref(), Some("Start and stop"));
        assert_eq!(networks[0].comment, vec!["first comment line", "second"]);
        assert_eq!(
            networks[0].lines,
            vec!["A \"Start\" // go", "AN #stop", "= \"Run\""]
        );
        assert_eq!(networks[1].title, None);
        assert_eq!(
            networks[1].lines,
            vec![
                "M001: L 5",
                "next: NOP 0",
                "CALL \"Scale\"",
                "    in := \"Raw\" // counts",
                "    out := #value",
                "CALL FC 7",
                "    in := \"Raw\"",
                "    idx := #t[1,2]",
                "    out := #value // all in one",
                "CALL \"Open\"",
                "    DB := 6",
                "    n := 1 // which",
                "L 'a;b'",
                "CALL \"Motor\", \"Motor_DB\""
            ]
        );
        assert_eq!(networks[2], SourceNetwork::default());
        // Statements before any NETWORK line still make a network.
        let loose = source_networks(&["      SET;".to_string(), "      SAVE;".to_string()]);
        assert_eq!(loose.len(), 1);
        assert_eq!(loose[0].lines, vec!["SET", "SAVE"]);
    }
}
