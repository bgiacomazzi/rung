//! SCL networks: source text rebuilt from the stored token tree.
//!
//! A project does not keep SCL as text. A network is an `SCLSource`
//! document: a `Symbols` list, then `RootStatements`, a tree whose leaves in
//! document order are the tokens of the text. Blanks (`BL@NumBLs`) and line
//! breaks (`NL`) are tokens too, so the text comes back with its layout.
//!
//! What a leaf writes:
//!
//! * an operator or keyword element writes its fixed text (`OpAs` is `:=`,
//!   `KwTHEN` is `THEN`, ...);
//! * an element with `TE` writes that text: the keyword that opens a
//!   statement, a literal, a comment (`LC` is a `//` comment, `BCL` one
//!   line of a block comment with its delimiters);
//! * an element with `ODN` writes that: the name of a variable, block or
//!   parameter as the editor showed it;
//! * an element with only `SyId` names a symbol of the `Symbols` list, and
//!   the symbol points into the block's reference table. Projects saved by
//!   V14, V15 and V15.1 store most names this way.
//!
//! Anything else is refused: the network is then shown as not understood.

use crate::ident::{Entry, Kind, Table};
use crate::object::Texts;
use rung_safe::xml::{self, roxmltree, XmlLimits};
use std::collections::{BTreeSet, HashMap};

type Node<'a, 'i> = roxmltree::Node<'a, 'i>;

/// Longest text one network may rebuild to.
const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
/// Most blanks or line breaks one element may ask for.
const MAX_REPEAT: usize = 4096;

/// Fixed text of operator and keyword elements.
const FIXED: &[(&str, &str)] = &[
    ("OpAs", ":="),
    ("OpPa", "=>"),
    ("FiSt", ";"),
    ("BracO", "("),
    ("BracC", ")"),
    ("BoxO", "["),
    ("BoxC", "]"),
    ("Dot", "."),
    ("Comma", ","),
    ("Colon", ":"),
    ("OpPl", "+"),
    ("OpMi", "-"),
    ("OpMu", "*"),
    ("OpDi", "/"),
    ("OpG", ">"),
    ("OpL", "<"),
    ("OpE", "="),
    ("OpU", "<>"),
    ("OpLE", "<="),
    ("OpGE", ">="),
    ("OpAND", "AND"),
    ("OpOR", "OR"),
    ("OpNOT", "NOT"),
    ("OpXOR", "XOR"),
    ("OpMOD", "MOD"),
    ("OpPo", "**"),
    ("OpPlAs", "+="),
    ("OpMinAs", "-="),
    ("OpMuAs", "*="),
    ("OpMulAs", "*="),
    ("OpAAND", "&"),
    ("OpDiAs", "/="),
    ("OpAtAs", "?="),
    ("OpDeref", "^"),
    ("LDots", ".."),
    ("KwTHEN", "THEN"),
    ("KwELSE", "ELSE"),
    ("KwELSIF", "ELSIF"),
    ("KwENDIF", "END_IF"),
    ("KwTO", "TO"),
    ("KwBY", "BY"),
    ("KwDO", "DO"),
    ("KwENDFOR", "END_FOR"),
    ("KwOF", "OF"),
    ("KwENDC", "END_CASE"),
    ("KwEndRegion", "END_REGION"),
    ("KwENDW", "END_WHILE"),
    ("KwUNTIL", "UNTIL"),
    ("KwENDR", "END_REPEAT"),
];

/// Elements that write nothing themselves: a block comment's frame (its
/// lines, `BCL@TE`, hold the delimiters) and a token the editor left empty.
const SILENT: &[&str] = &["BC", "BCE", "EToken"];

/// The rebuilt text and how its names were found.
#[derive(Debug, Default)]
pub struct SclText {
    /// The text.
    pub text: String,
    /// Names taken from the reference table because the token had none.
    pub from_table: usize,
    /// Tokens that carry a name and a table reference: how often the table
    /// gives the same name, and how often another. A self-check of the
    /// table path on files that do not need it.
    pub check_same: usize,
    /// See `check_same`.
    pub check_other: usize,
    /// The first few differences of that self-check: the name from the
    /// table, then the name on the token.
    pub check_examples: Vec<(String, String)>,
    /// Elements met that this reader has no text for.
    pub unknown: BTreeSet<String>,
}

struct Symbol {
    /// The element name: what kind of symbol it is.
    element: String,
    name: Option<String>,
    reference: Option<u32>,
    parent: Option<u32>,
}

fn quoted(name: &str) -> String {
    format!("\"{name}\"")
}

/// A member name as written: between quotes when it is not a plain word,
/// starts with a digit, or is a word of the language.
fn member(name: &str) -> String {
    let word_of_the_language = name.eq_ignore_ascii_case("DIV")
        || FIXED.iter().any(|(_, text)| {
            text.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
                && text.eq_ignore_ascii_case(name)
        });
    let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    if plain && !name.starts_with(|c: char| c.is_ascii_digit()) && !word_of_the_language {
        name.to_string()
    } else {
        quoted(name)
    }
}

/// The name of a table entry the way SCL text writes it. `skip` leaves out
/// the first steps of a path: a symbol below another one writes only what
/// it adds.
pub fn entry_name(entry: &Entry, skip: usize) -> Option<String> {
    let steps = |first_quoted: bool, lead: &str| -> String {
        let mut out = String::new();
        for (position, step) in entry.path.iter().enumerate().skip(skip) {
            if position == 0 {
                out.push_str(lead);
                out.push_str(&if first_quoted {
                    quoted(&step.name)
                } else {
                    member(&step.name)
                });
            } else {
                if position > skip {
                    out.push('.');
                }
                out.push_str(&member(&step.name));
            }
        }
        out
    };
    let mut out = match entry.kind {
        Kind::Tag if entry.path.len() > 1 => steps(true, ""),
        Kind::Tag | Kind::GlobalConstant | Kind::Block | Kind::DataBlock => {
            if skip > 0 {
                String::new()
            } else {
                quoted(&entry.name)
            }
        }
        Kind::Global if !entry.path.is_empty() => steps(true, ""),
        Kind::Local if !entry.path.is_empty() => steps(false, "#"),
        Kind::Global => quoted(&entry.name),
        Kind::Local | Kind::LocalConstant => format!("#{}", member(&entry.name)),
        Kind::Instruction | Kind::Label => entry.name.clone(),
        Kind::Literal => entry.literal.as_ref().map(|(_, text)| text.clone())?,
        _ => return None,
    };
    if let Some(slice) = &entry.slice {
        // Below another symbol the dot before a slice is a token of its own.
        if !(skip > 0 && out.is_empty()) {
            out.push('.');
        }
        out.push_str(&format!("%{}", slice.to_ascii_uppercase()));
    }
    if entry.periphery && skip == 0 {
        out.push_str(":P");
    }
    Some(out)
}

struct Walk<'t> {
    table: &'t Table,
    comments: &'t [Texts],
    symbols: HashMap<u32, Symbol>,
    out: SclText,
}

impl Walk<'_> {
    fn push(&mut self, text: &str) -> Result<(), String> {
        if self.out.text.len().saturating_add(text.len()) > MAX_TEXT_BYTES {
            return Err("the network's text is larger than this reader rebuilds".to_string());
        }
        self.out.text.push_str(text);
        Ok(())
    }

    /// The name of a symbol from the symbol list and the reference table.
    fn symbol_name(&self, id: u32) -> Option<String> {
        let symbol = self.symbols.get(&id)?;
        if let Some(name) = &symbol.name {
            return Some(name.clone());
        }
        let entry = self.table.get(symbol.reference?)?;
        let skip = symbol
            .parent
            .and_then(|parent| self.symbols.get(&parent))
            .and_then(|parent| parent.reference)
            .and_then(|reference| self.table.get(reference))
            .map(|parent| parent.path.len().max(1))
            .unwrap_or(0);
        entry_name(entry, skip.min(entry.path.len()))
    }

    /// A type conversion is written by its two types (`INT_TO_REAL`); the
    /// symbol only says `CONVERT`, or `S_CONV` for one with a string. The types are on the token, as the last
    /// field of `src_type` and of `dest_type`.
    fn conversion_name(&self, id: u32, settings: Option<&str>) -> Option<String> {
        let symbol = self.symbols.get(&id)?;
        if symbol.element != "Instruction"
            || !matches!(symbol.name.as_deref(), Some("CONVERT" | "S_CONV"))
        {
            return None;
        }
        let settings = settings?;
        let type_of = |key: &str| -> Option<String> {
            let rest = &settings[settings.find(key)? + key.len()..];
            let value = crate::ident::unescape(rest[..rest.find('\'')?].trim());
            let name = value.rsplit(',').next()?.trim().to_ascii_uppercase();
            (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .then_some(name)
        };
        Some(format!(
            "{}_TO_{}",
            type_of("'src_type ")?,
            type_of("'dest_type ")?
        ))
    }

    fn walk(&mut self, node: Node<'_, '_>, depth: usize) -> Result<(), String> {
        if depth > 120 {
            return Err("statements are nested too deeply".to_string());
        }
        let name = node.tag_name().name();
        let repeat = |attribute: &str| {
            node.attribute(attribute)
                .and_then(|text| text.trim().parse::<usize>().ok())
                .unwrap_or(1)
                .min(MAX_REPEAT)
        };
        match name {
            "BL" => return self.push(&" ".repeat(repeat("NumBLs"))),
            "NL" => return self.push(&"\n".repeat(repeat("NumNLs"))),
            "LC" => {
                self.push("//")?;
                return self.push(node.attribute("TE").unwrap_or(""));
            }
            // A comment that can be translated: its text is kept with the
            // network, not in the code. Only one such comment in a network
            // is read.
            "MLC" => {
                let text = match (node.attribute("DictId"), self.comments) {
                    (Some("1"), [only]) => only
                        .iter()
                        .map(|(_, text)| text.as_str())
                        .find(|text| !text.is_empty())
                        .unwrap_or(""),
                    _ => {
                        return Err(
                            "a translatable comment that is not the only one of its network"
                                .to_string(),
                        )
                    }
                };
                self.push("(/*")?;
                self.push(text)?;
                return self.push("*/)");
            }
            // A parameter name that is not written out.
            "SymPa" if node.attribute("V") == Some("0") => return Ok(()),
            _ => {}
        }
        let symbol = node
            .attribute("SyId")
            .and_then(|text| text.trim().parse::<u32>().ok());
        let converted = symbol.and_then(|id| self.conversion_name(id, node.attribute("Deco")));
        if let Some(text) = node.attribute("TE") {
            self.push(text)?;
        } else if let Some(shown) = node.attribute("ODN") {
            if let Some(from_table) =
                converted.or_else(|| symbol.and_then(|id| self.symbol_name(id)))
            {
                if from_table == shown {
                    self.out.check_same += 1;
                } else {
                    self.out.check_other += 1;
                    if self.out.check_examples.len() < 4 {
                        self.out
                            .check_examples
                            .push((from_table, shown.to_string()));
                    }
                }
            }
            self.push(shown)?;
        } else if let Some((_, text)) = FIXED.iter().find(|(element, _)| *element == name) {
            // An operator can carry a symbol (a conversion it implies); its
            // text is the operator's all the same.
            self.push(text)?;
        } else if let Some(id) = symbol {
            // A parameter of a called block has its name on the token.
            let text = converted.or_else(|| self.symbol_name(id)).or_else(|| node.attribute("FormalName").map(crate::ident::unescape)).ok_or_else(|| {
                let kind = self.symbols.get(&id).map_or("missing", |symbol| symbol.element.as_str());
                format!("a name is neither stored with the code nor found in the block's reference table (a symbol of the kind `{kind}`)")
            })?;
            self.out.from_table += 1;
            self.push(&text)?;
        } else if !node.children().any(|child| child.is_element())
            && depth > 0
            && !SILENT.contains(&name)
        {
            // A leaf without text of its own that is not a known token.
            self.out.unknown.insert(name.to_string());
        }
        for child in node.children().filter(|child| child.is_element()) {
            self.walk(child, depth + 1)?;
        }
        Ok(())
    }
}

/// Rebuilds the text of one stored SCL network.
pub fn text(stored: &str, table: &Table, comments: &[Texts]) -> Result<SclText, String> {
    let limits = XmlLimits {
        max_bytes: 64 * 1024 * 1024,
        max_depth: 128,
        max_elements: 4_000_000,
    };
    let document = xml::parse(stored, &limits).map_err(|error| error.to_string())?;
    let root = document.root_element();
    if root.tag_name().name() != "SCLSource" {
        return Err(format!(
            "a network document named `{}`",
            root.tag_name().name()
        ));
    }
    let mut walk = Walk {
        table,
        comments,
        symbols: HashMap::new(),
        out: SclText::default(),
    };
    for section in root.children().filter(|child| child.is_element()) {
        match section.tag_name().name() {
            "Symbols" => {
                for symbol in section.children().filter(|child| child.is_element()) {
                    let number = |name: &str| {
                        symbol
                            .attribute(name)
                            .and_then(|text| text.trim().parse::<u32>().ok())
                    };
                    let Some(id) = number("SymID") else { continue };
                    walk.symbols.insert(
                        id,
                        Symbol {
                            element: symbol.tag_name().name().to_string(),
                            name: symbol
                                .attribute("Name")
                                .or(symbol.attribute("BIName"))
                                .map(crate::ident::unescape),
                            reference: number("RefId"),
                            parent: number("ParentSymID"),
                        },
                    );
                }
            }
            "RootStatements" => walk.walk(section, 0)?,
            _ => {}
        }
    }
    if !walk.out.unknown.is_empty() {
        let names: Vec<&str> = walk
            .out
            .unknown
            .iter()
            .map(String::as_str)
            .take(5)
            .collect();
        return Err(format!(
            "code elements this reader has no text for: {}",
            names.join(", ")
        ));
    }
    Ok(walk.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ident::tests::TABLE;

    const SOURCE: &str = r##"<SCLSource Version="3.2.0.0"><Symbols>
        <GlobalTag SymID="2" RefId="1" /><LocalTag SymID="3" RefId="3" /><LiteralConst SymID="4" Name="1" />
        <GlobalStructuredTag SymID="5" RefId="2" /></Symbols>
      <RootStatements Version="3.2.0.0"><LC TE=" start" /><NL /><Statement TE="IF" SI="STIf"><BL />
        <Expression><SymVa SyId="2" ODN="&quot;Start PB&quot;.%X0:P" /></Expression><BL /><KwTHEN /><NL /><BL NumBLs="4" />
        <Statements><Statement SI="STAss"><SymVa SyId="3" /><BL /><OpAs /><BL /><Const TE="1" SyId="4" /><FiSt /></Statement></Statements>
        <NL /><KwENDIF /><FiSt /></Statement></RootStatements></SCLSource>"##;

    #[test]
    fn text_comes_back_with_its_layout() {
        let table = Table::read(&[TABLE.to_string()]);
        let out = text(SOURCE, &table, &[]).unwrap();
        assert_eq!(
            out.text,
            "// start\nIF \"Start PB\".%X0:P THEN\n    #index := 1;\nEND_IF;"
        );
        assert_eq!((out.from_table, out.check_same, out.check_other), (1, 1, 0));
    }

    #[test]
    fn names_come_from_the_table() {
        let table = Table::read(&[TABLE.to_string()]);
        assert_eq!(
            entry_name(table.get(2).unwrap(), 0).as_deref(),
            Some("\"Data\".Speed")
        );
        assert_eq!(
            entry_name(table.get(2).unwrap(), 1).as_deref(),
            Some("Speed")
        );
        assert_eq!(
            entry_name(table.get(9).unwrap(), 0).as_deref(),
            Some("#LIMIT")
        );
        assert_eq!(entry_name(table.get(10).unwrap(), 0), None);
    }

    #[test]
    fn what_is_not_known_is_refused() {
        let table = Table::read(&[TABLE.to_string()]);
        assert!(text("<FlgNet/>", &table, &[]).is_err());
        assert!(text(
            "<SCLSource><RootStatements><Mystery/></RootStatements></SCLSource>",
            &table,
            &[]
        )
        .is_err());
        assert!(text(
            "<SCLSource><RootStatements><SymVa SyId=\"9\"/></RootStatements></SCLSource>",
            &table,
            &[]
        )
        .is_err());
    }

    #[test]
    fn hidden_parameter_names_built_in_names_and_translatable_comments() {
        // Hand-written in the stored form.
        let table = Table::read(&[TABLE.to_string()]);
        let source = r#"<SCLSource><Symbols>
            <Instruction SymID="5" RefId="-2" Name="CONVERT" /><LibraryParameter SymID="6" ParentSymID="5" Name="IN" />
            <BuiltInFunction SymID="7" BIName="DW" /><BuiltInParam SymID="8" BIName="IDX" ParentSymID="7" /><BlockParameter SymID="9" ParentSymID="7" ONr="1" />
            </Symbols><RootStatements>
            <MLC DictId="1" /><NL />
            <FctCa><Sub SyId="5" Deco="x§Template0='src_type _x0033_3_x002C_Int_x002C_Int' Template1='dest_type _x0033_4_x002C_Real_x002C_Real'§" /><BracO /><Param><SymPa V="0" SyId="6" /><Const TE="3" /></Param><BracC /></FctCa>
            <Dot /><FctCa><Sub SyId="7" /><BracO /><Param><SymPa V="0" SyId="8" /><Const TE="1" /></Param><Comma /><Param><SymPa SyId="9" FormalName="n" /><OpAs SyId="5" /><Const TE="4" /></Param><BracC /></FctCa>
            <BL /><OpMulAs /><BL /><Const TE="2" /><BL /><OpAAND /><BL /><Const TE="1" /><FiSt />
            </RootStatements></SCLSource>"#;
        let comment = vec![(1031, String::new()), (1033, "why".to_string())];
        let out = text(source, &table, std::slice::from_ref(&comment)).unwrap();
        assert_eq!(out.text, "(/*why*/)\nINT_TO_REAL(3).DW(1,n:=4) *= 2 & 1;");
        // Without the comment's text, or with more than one such comment,
        // the network is not rebuilt.
        assert!(text(source, &table, &[]).is_err());
        assert!(text(source, &table, &[comment.clone(), comment]).is_err());
    }
}
