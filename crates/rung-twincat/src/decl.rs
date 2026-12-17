//! A careful, partial reading of IEC 61131-3 declaration text.
//!
//! The declaration of a POU, GVL or DUT is always kept whole as text, and
//! that text is what is compared. This module only adds a view on top: the
//! kind of the object and its plainly declared variables, so that they can
//! be listed and cross-referenced. A declaration this module is not sure
//! about is skipped and counted, never guessed; nothing here is an ST parser.

use rung_model::{DataTypeKind, ProgramKind, Tag, TagUsage};

/// The text with comments and pragmas blanked out, byte for byte the same
/// length, so offsets in it are offsets in the original. String literals are
/// kept. Nested `(* *)` comments are followed to their end.
fn code_only(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for byte in out.iter_mut().take(to).skip(from) {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|b| *b == b'\n')
                .map_or(bytes.len(), |p| i + p);
            blank(&mut out, i, end);
            i = end;
        } else if rest.starts_with(b"(*") {
            let mut depth = 1usize;
            let mut j = i + 2;
            while j < bytes.len() && depth > 0 {
                if bytes[j..].starts_with(b"(*") {
                    depth += 1;
                    j += 2;
                } else if bytes[j..].starts_with(b"*)") {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            blank(&mut out, i, j);
            i = j;
        } else if rest[0] == b'{' {
            let end = rest
                .iter()
                .position(|b| *b == b'}')
                .map_or(bytes.len(), |p| i + p + 1);
            blank(&mut out, i, end);
            i = end;
        } else if rest[0] == b'\'' || rest[0] == b'"' {
            // A string literal; `$` escapes the next character.
            let quote = rest[0];
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != quote && bytes[j] != b'\n' {
                j += if bytes[j] == b'$' { 2 } else { 1 };
            }
            i = (j + 1).min(bytes.len());
        } else {
            i += 1;
        }
    }
    // Only whole comments, pragmas and ASCII bytes inside them were replaced
    // by spaces; a multi-byte character is replaced in full or not at all.
    String::from_utf8(out).unwrap_or_default()
}

/// A byte of a name. Every byte of a character outside ASCII counts: the
/// editors allow such letters in identifiers, and none of them is IEC
/// punctuation.
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

/// Words (letters, digits and `_`) with their byte offsets.
fn words(code: &str) -> Vec<(usize, &str)> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if is_word_byte(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_word_byte(bytes[i]) {
                i += 1;
            }
            out.push((start, &code[start..i]));
        } else if bytes[i] == b'\'' || bytes[i] == b'"' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' {
                i += if bytes[i] == b'$' { 2 } else { 1 };
            }
            i = (i + 1).min(bytes.len());
        } else {
            i += 1;
        }
    }
    out
}

/// What kind of POU the declaration opens, from its first keyword.
pub fn program_kind(declaration: &str) -> Option<ProgramKind> {
    let code = code_only(declaration);
    let (_, first) = words(&code).into_iter().next()?;
    match first.to_ascii_uppercase().as_str() {
        "PROGRAM" => Some(ProgramKind::Program),
        "FUNCTION_BLOCK" | "FUNCTIONBLOCK" => Some(ProgramKind::FunctionBlock),
        "FUNCTION" => Some(ProgramKind::Function),
        "INTERFACE" => Some(ProgramKind::Interface),
        _ => None,
    }
}

/// What was read from a declaration.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Variables {
    /// The variables that were understood, in order.
    pub tags: Vec<Tag>,
    /// Declarations seen but not understood well enough to list.
    pub skipped: usize,
}

fn section_usage(keyword: &str) -> Option<TagUsage> {
    Some(match keyword {
        "VAR" => TagUsage::Local,
        "VAR_INPUT" => TagUsage::Input,
        "VAR_OUTPUT" => TagUsage::Output,
        "VAR_IN_OUT" => TagUsage::InOut,
        "VAR_GLOBAL" => TagUsage::Global,
        "VAR_TEMP" => TagUsage::Temp,
        "VAR_STAT" => TagUsage::Static,
        "VAR_EXTERNAL" => TagUsage::External,
        "VAR_INST" | "VAR_CONFIG" | "VAR_ACCESS" => TagUsage::Other(keyword.to_string()),
        _ => return None,
    })
}

/// The variables declared in `VAR ... END_VAR` sections.
pub fn variables(declaration: &str) -> Variables {
    let code = code_only(declaration);
    let words = words(&code);
    let mut found = Variables::default();
    let mut index = 0;
    while index < words.len() {
        let (_, word) = words[index];
        index += 1;
        let Some(usage) = section_usage(&word.to_ascii_uppercase()) else {
            continue;
        };
        let mut constant = false;
        let mut retain = false;
        let mut persistent = false;
        let mut body_start = words.get(index - 1).map_or(0, |(at, w)| at + w.len());
        while let Some((at, qualifier)) = words.get(index) {
            match qualifier.to_ascii_uppercase().as_str() {
                "CONSTANT" => constant = true,
                "RETAIN" => retain = true,
                "PERSISTENT" => persistent = true,
                "NON_RETAIN" => {}
                _ => break,
            }
            body_start = at + qualifier.len();
            index += 1;
        }
        let end = words[index..]
            .iter()
            .position(|(_, w)| w.eq_ignore_ascii_case("END_VAR"));
        let Some(end) = end else {
            found.skipped += 1;
            break;
        };
        let body_end = words[index + end].0;
        let section = Section {
            usage,
            constant,
            retain,
            persistent,
        };
        statements(
            declaration,
            &code,
            body_start,
            body_end,
            &section,
            &mut found,
        );
        index += end + 1;
    }
    found
}

struct Section {
    usage: TagUsage,
    constant: bool,
    retain: bool,
    persistent: bool,
}

/// Reads `name[, name] [AT address] : type [:= initial];` statements in
/// `code[from..to]`.
fn statements(
    original: &str,
    code: &str,
    from: usize,
    to: usize,
    section: &Section,
    found: &mut Variables,
) {
    let Some(body) = code.get(from..to) else {
        return;
    };
    let nested = words(body).iter().any(|(_, w)| {
        matches!(
            w.to_ascii_uppercase().as_str(),
            "STRUCT" | "UNION" | "END_STRUCT" | "END_UNION" | "VAR" | "TYPE"
        )
    });
    if nested {
        // An inline structure: its members would be mistaken for variables.
        found.skipped += 1;
        return;
    }
    let mut start = 0;
    for end in statement_ends(body) {
        let statement = body.get(start..end).unwrap_or("");
        let after = from + end + 1;
        start = end + 1;
        if statement.trim().is_empty() {
            continue;
        }
        match parse_statement(statement) {
            Some(parsed) => {
                let description = trailing_comment(original, after);
                for name in parsed.names {
                    let mut tag =
                        Tag::new(name, parsed.data_type.clone()).with_usage(section.usage.clone());
                    tag.address = parsed.address.clone();
                    tag.initial_value = parsed.initial.clone();
                    tag.constant = section.constant;
                    tag.description = description.clone();
                    if section.retain {
                        tag.config.insert("retain".into(), "true".into());
                    }
                    if section.persistent {
                        tag.config.insert("persistent".into(), "true".into());
                    }
                    found.tags.push(tag);
                }
            }
            None => found.skipped += 1,
        }
    }
    if body
        .get(start..)
        .is_some_and(|rest| !rest.trim().is_empty())
    {
        found.skipped += 1;
    }
}

/// Offsets of the `;` that end statements: outside brackets and strings.
fn statement_ends(body: &str) -> Vec<usize> {
    let bytes = body.as_bytes();
    let mut ends = Vec::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b';' if depth == 0 => ends.push(i),
            quote @ (b'\'' | b'"') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' {
                    i += if bytes[i] == b'$' { 2 } else { 1 };
                }
            }
            _ => {}
        }
        i += 1;
    }
    ends
}

struct Statement {
    names: Vec<String>,
    address: Option<String>,
    data_type: String,
    initial: Option<String>,
}

fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Position of the first `needle` outside brackets and strings.
fn top_level(text: &str, needle: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        if depth == 0 && bytes[i..].starts_with(needle.as_bytes()) {
            return Some(i);
        }
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            quote @ (b'\'' | b'"') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' {
                    i += if bytes[i] == b'$' { 2 } else { 1 };
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_statement(statement: &str) -> Option<Statement> {
    // The first top-level ':' that is not part of ':=' separates names from type.
    let mut search = 0;
    let colon = loop {
        let at = search + top_level(statement.get(search..)?, ":")?;
        if statement.as_bytes().get(at + 1) == Some(&b'=') {
            search = at + 2;
        } else {
            break at;
        }
    };
    let head = statement.get(..colon)?;
    let tail = statement.get(colon + 1..)?;
    let (names_text, address) = match words(head)
        .iter()
        .find(|(_, w)| w.eq_ignore_ascii_case("AT"))
    {
        Some((at, _)) => {
            let address = head.get(at + 2..)?.trim();
            if address.is_empty() || address.contains(char::is_whitespace) {
                return None;
            }
            (head.get(..*at)?, Some(address.to_string()))
        }
        None => (head, None),
    };
    let names: Vec<String> = names_text
        .split(',')
        .map(|n| n.trim().to_string())
        .collect();
    if names.is_empty() || !names.iter().all(|n| is_identifier(n)) {
        return None;
    }
    let (type_text, initial) = match top_level(tail, ":=") {
        Some(at) => (tail.get(..at)?, Some(one_line(tail.get(at + 2..)?))),
        None => (tail, None),
    };
    let data_type = one_line(type_text);
    if data_type.is_empty() || initial.as_deref() == Some("") {
        return None;
    }
    Some(Statement {
        names,
        address,
        data_type,
        initial,
    })
}

/// A comment that follows a statement on the same line, as its description.
fn trailing_comment(original: &str, after: usize) -> Option<String> {
    let rest = original.get(after..)?;
    let line = rest.lines().next()?.trim();
    let text = if let Some(comment) = line.strip_prefix("//") {
        comment.trim()
    } else {
        line.strip_prefix("(*")?.strip_suffix("*)")?.trim()
    };
    if text.is_empty() || text.contains("*)") {
        None
    } else {
        Some(text.to_string())
    }
}

/// What a `TYPE ... END_TYPE` declaration says about itself.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TypeShape {
    /// Structure, union, enumeration or alias, when the text says.
    pub kind: Option<DataTypeKind>,
    /// The type an alias or enumeration is built on.
    pub base_type: Option<String>,
    /// The members of a plain structure or union.
    pub members: Variables,
}

/// Reads the shape of a data type declaration: structure, union,
/// enumeration or alias, and the members of a plain structure or union.
pub fn type_shape(declaration: &str) -> TypeShape {
    let code = code_only(declaration);
    let words = words(&code);
    let mut shape = TypeShape::default();
    let Some(type_index) = words
        .iter()
        .position(|(_, w)| w.eq_ignore_ascii_case("TYPE"))
    else {
        return shape;
    };
    let Some((name_at, name)) = words.get(type_index + 1) else {
        return shape;
    };
    let after_name = name_at + name.len();
    let Some(colon) = code
        .get(after_name..)
        .and_then(|rest| rest.find(':'))
        .map(|p| after_name + p)
    else {
        return shape;
    };
    let between = code.get(after_name..colon).unwrap_or("");
    let between_words: Vec<&str> = between.split_whitespace().collect();
    match between_words.as_slice() {
        [] => {}
        [extends, base] if extends.eq_ignore_ascii_case("EXTENDS") && is_identifier(base) => {
            shape.base_type = Some((*base).to_string());
        }
        _ => return shape,
    }
    let body_start = colon + 1;
    let body = code.get(body_start..).unwrap_or("");
    let first = body.trim_start();
    let first_word = first
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .unwrap_or("");
    let block = |open: &str, close: &str| -> Option<(usize, usize)> {
        let open_at = body_start + body.find(first)? + open.len();
        let close_at = words
            .iter()
            .find(|(at, w)| *at >= open_at && w.eq_ignore_ascii_case(close))?
            .0;
        Some((open_at, close_at))
    };
    let upper = first_word.to_ascii_uppercase();
    if upper == "STRUCT" || upper == "UNION" {
        shape.kind = Some(if upper == "STRUCT" {
            DataTypeKind::Struct
        } else {
            DataTypeKind::Union
        });
        let close = if upper == "STRUCT" {
            "END_STRUCT"
        } else {
            "END_UNION"
        };
        match block(&upper, close) {
            Some((from, to)) => {
                let section = Section {
                    usage: TagUsage::Member,
                    constant: false,
                    retain: false,
                    persistent: false,
                };
                statements(declaration, &code, from, to, &section, &mut shape.members);
            }
            None => shape.members.skipped += 1,
        }
    } else if first.starts_with('(') {
        shape.kind = Some(DataTypeKind::Enum);
    } else if !first_word.is_empty() {
        // An alias or a subrange: `TYPE T_Name : STRING(80); END_TYPE`.
        if let Some(end) = top_level(first, ";") {
            let base = one_line(first.get(..end).unwrap_or(""));
            if !base.is_empty() && shape.base_type.is_none() {
                shape.kind = Some(DataTypeKind::Alias);
                shape.base_type = Some(base);
            }
        }
    }
    shape
}

/// The values of an enumeration declaration in order: each name, and what is
/// written after `:=` when the value is given a number.
pub fn enum_values(declaration: &str) -> Vec<(String, Option<String>)> {
    let code = code_only(declaration);
    let words = words(&code);
    let Some(type_index) = words
        .iter()
        .position(|(_, w)| w.eq_ignore_ascii_case("TYPE"))
    else {
        return Vec::new();
    };
    let Some((name_at, name)) = words.get(type_index + 1) else {
        return Vec::new();
    };
    let after_name = name_at + name.len();
    let Some(body) = code
        .get(after_name..)
        .and_then(|rest| rest.split_once(':'))
        .map(|(_, body)| body.trim_start())
    else {
        return Vec::new();
    };
    let Some(inside) = body.strip_prefix('(') else {
        return Vec::new();
    };
    let Some(close) = top_level(inside, ")") else {
        return Vec::new();
    };
    let mut rest = inside.get(..close).unwrap_or("");
    let mut values = Vec::new();
    loop {
        let (item, more) = match top_level(rest, ",") {
            Some(comma) => (rest.get(..comma).unwrap_or(""), rest.get(comma + 1..)),
            None => (rest, None),
        };
        let (name, number) = match item.split_once(":=") {
            Some((name, number)) => (
                name.trim(),
                Some(one_line(number)).filter(|n| !n.is_empty()),
            ),
            None => (item.trim(), None),
        };
        if !name.is_empty() && !name.contains(char::is_whitespace) {
            values.push((name.to_string(), number));
        }
        match more {
            Some(more) => rest = more,
            None => break,
        }
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumeration_values() {
        let text = "{attribute 'strict'}\nTYPE E_Mode :\n(\n  Idle := 0, // rest\n  Run,\n  Fault := 16#10 (* a, b *)\n) INT;\nEND_TYPE";
        assert_eq!(
            enum_values(text),
            vec![
                ("Idle".to_string(), Some("0".to_string())),
                ("Run".to_string(), None),
                ("Fault".to_string(), Some("16#10".to_string()))
            ]
        );
        assert_eq!(
            enum_values("TYPE E_\u{72b6}\u{6001} : (\u{5f00}, \u{5173}); END_TYPE").len(),
            2
        );
        assert_eq!(
            type_shape("TYPE E_\u{72b6}\u{6001} : (\u{5f00}, \u{5173}); END_TYPE").kind,
            Some(DataTypeKind::Enum)
        );
        assert!(enum_values("TYPE T : STRUCT a : INT; END_STRUCT END_TYPE").is_empty());
    }

    #[test]
    fn an_escape_before_a_letter_of_several_bytes_keeps_the_declaration() {
        // `$` skips one byte, which may be the first of a longer character.
        // Comments start at an ASCII byte and strings end at one, so what is
        // blanked is always whole characters and the text stays text.
        let endings = [
            "'",
            "",
            "\n",
            "' // \u{e9}",
            "' (* \u{1f600} *)",
            "$",
            "$'",
            "\u{e9}$",
        ];
        let letters = ["\u{e9}", "\u{72b6}", "\u{1f600}", "\u{e9}\u{e9}", ""];
        for ending in endings {
            for letter in letters {
                for quote in ["'", "\""] {
                    let ending = ending.replace('\'', quote);
                    let text = format!(
                        "PROGRAM MAIN\nVAR\n  s : STRING := {quote}${letter}{ending}; // \u{e9}\n  n\u{e9} : INT; (* $\u{e9} *)\nEND_VAR"
                    );
                    let code = code_only(&text);
                    assert_eq!(code.len(), text.len(), "{text:?}");
                    assert_eq!(program_kind(&text), Some(ProgramKind::Program), "{text:?}");
                    let _ = variables(&text);
                    let _ = words(&code);
                }
            }
        }
        let found = variables("PROGRAM MAIN\nVAR\n  s : STRING := '$\u{e9}';\n  n : INT;\nEND_VAR");
        assert_eq!(
            found
                .tags
                .iter()
                .map(|tag| tag.name.as_str())
                .collect::<Vec<_>>(),
            ["s", "n"]
        );
    }

    #[test]
    fn kinds() {
        assert_eq!(
            program_kind("PROGRAM MAIN\nVAR\nEND_VAR"),
            Some(ProgramKind::Program)
        );
        assert_eq!(
            program_kind("(* a FUNCTION *)\n{attribute 'x'}\nfunction_block FB_A EXTENDS FB_B"),
            Some(ProgramKind::FunctionBlock)
        );
        assert_eq!(
            program_kind("// PROGRAM\nFUNCTION F : BOOL"),
            Some(ProgramKind::Function)
        );
        assert_eq!(program_kind("INTERFACE I_X"), Some(ProgramKind::Interface));
        assert_eq!(program_kind("VAR_GLOBAL\nEND_VAR"), None);
        assert_eq!(program_kind(""), None);
    }

    #[test]
    fn plain_variables() {
        let text = "PROGRAM MAIN\nVAR_INPUT\n\tbStart, bStop : BOOL; // push buttons\nEND_VAR\n\
                    VAR CONSTANT\n\tcMax : INT := 10; (* limit *)\n\tsText : STRING(20) := 'a;b : c';\nEND_VAR\n\
                    VAR RETAIN PERSISTENT\n\tnCount AT %MW10 : UDINT;\n\taData : ARRAY[0..3] OF INT := [1, 2, 3, 4];\nEND_VAR\n";
        let found = variables(text);
        assert_eq!(found.skipped, 0);
        let names: Vec<&str> = found.tags.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["bStart", "bStop", "cMax", "sText", "nCount", "aData"]
        );
        assert_eq!(found.tags[0].usage, TagUsage::Input);
        assert_eq!(found.tags[1].description.as_deref(), Some("push buttons"));
        assert_eq!(found.tags[2].initial_value.as_deref(), Some("10"));
        assert!(found.tags[2].constant);
        assert_eq!(found.tags[2].description.as_deref(), Some("limit"));
        assert_eq!(found.tags[3].data_type, "STRING(20)");
        assert_eq!(found.tags[3].initial_value.as_deref(), Some("'a;b : c'"));
        assert_eq!(found.tags[4].address.as_deref(), Some("%MW10"));
        assert_eq!(
            found.tags[4].config.get("retain").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            found.tags[4].config.get("persistent").map(String::as_str),
            Some("true")
        );
        assert_eq!(found.tags[5].data_type, "ARRAY[0..3] OF INT");
        assert_eq!(found.tags[5].initial_value.as_deref(), Some("[1, 2, 3, 4]"));
    }

    #[test]
    fn comments_and_pragmas_do_not_declare_anything() {
        let text = "VAR_GLOBAL\n\t// x : INT;\n\t(* y : INT; (* nested *) z : INT; *)\n\t{attribute 'hide'}\n\ta : INT;\nEND_VAR";
        let found = variables(text);
        assert_eq!(found.tags.len(), 1);
        assert_eq!(found.tags[0].name, "a");
        assert_eq!(found.tags[0].usage, TagUsage::Global);
    }

    #[test]
    fn unsure_declarations_are_counted_not_guessed() {
        let inline = "VAR\n\ts : STRUCT a : INT; b : INT; END_STRUCT;\nEND_VAR";
        assert_eq!(
            variables(inline),
            Variables {
                tags: vec![],
                skipped: 1
            }
        );
        let odd = "VAR\n\t1bad : INT;\n\tok : INT;\n\tno colon;\n\ttrailing : INT\nEND_VAR";
        let found = variables(odd);
        assert_eq!(found.tags.len(), 1);
        assert_eq!(found.skipped, 3);
        assert_eq!(variables("VAR\n\ta : INT;").skipped, 1);
        assert_eq!(variables("no sections here"), Variables::default());
    }

    #[test]
    fn data_type_shapes() {
        let st = type_shape(
            "TYPE ST_A :\nSTRUCT\n\tx : REAL; // x axis\n\ty : REAL := 1.0;\nEND_STRUCT\nEND_TYPE",
        );
        assert_eq!(st.kind, Some(DataTypeKind::Struct));
        assert_eq!(st.members.tags.len(), 2);
        assert_eq!(st.members.tags[0].usage, TagUsage::Member);
        assert_eq!(st.members.tags[0].description.as_deref(), Some("x axis"));
        let en =
            type_shape("{attribute 'strict'}\nTYPE E_A :\n(\n\tA := 0,\n\tB\n) INT;\nEND_TYPE");
        assert_eq!(en.kind, Some(DataTypeKind::Enum));
        assert!(en.members.tags.is_empty());
        let alias = type_shape("TYPE T_Name : STRING(80); END_TYPE");
        assert_eq!(alias.kind, Some(DataTypeKind::Alias));
        assert_eq!(alias.base_type.as_deref(), Some("STRING(80)"));
        let ext = type_shape("TYPE ST_B EXTENDS ST_A :\nSTRUCT\n\tz : REAL;\nEND_STRUCT\nEND_TYPE");
        assert_eq!(ext.base_type.as_deref(), Some("ST_A"));
        assert_eq!(ext.members.tags.len(), 1);
        let un = type_shape("TYPE U_A :\nUNION\n\ta : DWORD;\n\tb : REAL;\nEND_UNION\nEND_TYPE");
        assert_eq!(un.kind, Some(DataTypeKind::Union));
        assert_eq!(un.members.tags.len(), 2);
        assert_eq!(type_shape("garbage"), TypeShape::default());
        assert_eq!(type_shape("TYPE"), TypeShape::default());
        assert_eq!(type_shape("TYPE X"), TypeShape::default());
    }

    #[test]
    fn odd_bytes_do_not_panic() {
        for text in [
            "(*",
            "'",
            "\"$",
            "{",
            "VAR (((",
            "VAR a : 'x$",
            "TYPE é : (",
            "VAR\né : INT;\nEND_VAR",
            "x : (* é *) INT;",
        ] {
            let _ = variables(text);
            let _ = type_shape(text);
            let _ = program_kind(text);
        }
    }
}
