//! External source text: `.scl`, `.awl` / `.stl`, `.db`, `.udt`.
//!
//! This is what "Generate source from blocks" writes: plain text, one or
//! more blocks per file.
//!
//! ```text
//! FUNCTION_BLOCK "FB_Latch"
//! TITLE = Latch with on-delay
//! { S7_Optimized_Access := 'TRUE' }
//! VERSION : 0.1
//!    VAR_INPUT
//!       Set : Bool;   // Request to latch
//!    END_VAR
//! BEGIN
//!     #latched := #Set;
//! END_FUNCTION_BLOCK
//! ```
//!
//! Each block becomes a [`Program`] (or a [`DataType`] for `TYPE`). The text
//! between the header line and `BEGIN` is kept as the declaration, the text
//! after `BEGIN` as the routine body; a statement list body is split into
//! its networks (see [`crate::stl`]). Variables are also listed as tags when
//! every line of the declaration is of a simple form; when one is not, the
//! declaration stays text only and a diagnostic says so.

use rung_model::{
    DataType, DataTypeKind, Diagnostic, Language, Location, Program, ProgramKind, Routine,
    RoutineBody, Rung, RungContent, Tag, TagUsage,
};

/// The block keywords, longest first so that `FUNCTION_BLOCK` is not taken
/// for `FUNCTION`.
const BLOCKS: [(&str, &str); 5] = [
    ("FUNCTION_BLOCK", "END_FUNCTION_BLOCK"),
    ("ORGANIZATION_BLOCK", "END_ORGANIZATION_BLOCK"),
    ("DATA_BLOCK", "END_DATA_BLOCK"),
    ("FUNCTION", "END_FUNCTION"),
    ("TYPE", "END_TYPE"),
];

/// Structures nested deeper than this stop the variable listing.
const MAX_STRUCT_DEPTH: usize = 24;

/// Everything one source file holds.
#[derive(Debug, Default)]
pub(crate) struct Loaded {
    pub programs: Vec<Program>,
    pub data_types: Vec<DataType>,
    pub diagnostics: Vec<Diagnostic>,
}

/// The block keyword a line opens with, if any, and the rest of the line.
pub(crate) fn block_start(line: &str) -> Option<(&'static str, &'static str, &str)> {
    let trimmed = line.trim_start();
    BLOCKS.iter().find_map(|(open, close)| {
        let head = trimmed.get(..open.len())?;
        let rest = trimmed.get(open.len()..)?;
        let ends = rest.is_empty() || rest.starts_with(char::is_whitespace);
        (head.eq_ignore_ascii_case(open) && ends).then_some((*open, *close, rest))
    })
}

/// True when the start of a file looks like source text: its first line that
/// is not blank or a comment opens a block.
pub(crate) fn looks_like(head: &str) -> bool {
    head.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .is_some_and(|line| block_start(line).is_some())
}

/// A block name: between double quotes, a block kind and its number, or up
/// to white space or a colon.
pub(crate) fn block_name(rest: &str) -> (String, &str) {
    let rest = rest.trim_start();
    if let Some(quoted) = rest.strip_prefix('"') {
        if let Some((name, after)) = quoted.split_once('"') {
            return (name.to_string(), after);
        }
    }
    let end = rest
        .find(|c: char| c.is_whitespace() || c == ':')
        .unwrap_or(rest.len());
    let (name, after) = (rest.get(..end).unwrap_or(""), rest.get(end..).unwrap_or(""));
    // A block named by its number, the older way: `FC 12` is `FC12`.
    let kinds = ["FC", "FB", "OB", "DB", "UDT", "SFC", "SFB"];
    if kinds.iter().any(|kind| name.eq_ignore_ascii_case(kind)) {
        let digits = after.trim_start();
        let stop = digits
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(digits.len());
        if stop > 0 {
            return (
                format!("{name}{}", digits.get(..stop).unwrap_or("")),
                digits.get(stop..).unwrap_or(""),
            );
        }
    }
    (name.to_string(), after)
}

/// Reads source text. `language` is the language of code bodies, taken from
/// the file extension. `file` and `folder` are for diagnostics and the tree.
pub(crate) fn load(
    text: &str,
    language: Language,
    file: Option<&str>,
    folder: Option<&str>,
) -> Loaded {
    let lines = rung_model::text::split_lines(text);
    let mut loaded = Loaded::default();
    let located = |location: Location| match file {
        Some(file) => location.with_file(file),
        None => location,
    };
    let mut stray = 0usize;
    let mut index = 0usize;
    while let Some(line) = lines.get(index) {
        index += 1;
        let Some((open, close, rest)) = block_start(line) else {
            if !line.trim().is_empty() && !line.trim_start().starts_with("//") {
                stray += 1;
            }
            continue;
        };
        let (mut name, after_name) = block_name(rest);
        if name.is_empty() {
            name = file
                .map(|f| {
                    f.rsplit_once('.')
                        .map(|(stem, _)| stem)
                        .unwrap_or(f)
                        .to_string()
                })
                .unwrap_or_default();
        }
        let start = index;
        let mut end = None;
        while let Some(inner) = lines.get(index) {
            index += 1;
            let word = inner.trim().trim_end_matches(';').trim_end();
            if word.eq_ignore_ascii_case(close) {
                end = Some(index - 1);
                break;
            }
        }
        if end.is_none() {
            loaded.diagnostics.push(Diagnostic::warning(
                "block-not-closed",
                located(Location::program(name.clone())),
                format!("`{name}` has no `{close}` line. Everything to the end of the file was taken as the block."),
            ));
        }
        let body = lines.get(start..end.unwrap_or(lines.len())).unwrap_or(&[]);
        let block = Block {
            keyword: open,
            name,
            after_name,
            lines: body,
        };
        block.into_model(&language, folder, &located, &mut loaded);
    }
    if stray > 0 {
        loaded.diagnostics.push(Diagnostic::warning(
            "text-outside-blocks",
            located(Location::project()),
            format!("{stray} line(s) of the file are outside any block and were not read."),
        ));
    }
    loaded
}

struct Block<'a> {
    keyword: &'static str,
    name: String,
    after_name: &'a str,
    lines: &'a [String],
}

impl Block<'_> {
    fn into_model(
        self,
        language: &Language,
        folder: Option<&str>,
        located: &dyn Fn(Location) -> Location,
        loaded: &mut Loaded,
    ) {
        let is_code = matches!(
            self.keyword,
            "FUNCTION_BLOCK" | "FUNCTION" | "ORGANIZATION_BLOCK"
        );
        // Code blocks split at BEGIN; a data block's BEGIN section holds its
        // start values and stays part of the declaration.
        let begin = self
            .lines
            .iter()
            .position(|line| line.trim().eq_ignore_ascii_case("BEGIN"));
        let (declaration_lines, body_lines) = match (is_code, begin) {
            (true, Some(at)) => (
                self.lines.get(..at).unwrap_or(&[]),
                self.lines.get(at + 1..),
            ),
            _ => (self.lines, None),
        };

        let mut description = None;
        let mut kept: Vec<&str> = Vec::new();
        for line in declaration_lines {
            match title_of(line) {
                Some(title) if description.is_none() => {
                    description = Some(title).filter(|t| !t.is_empty())
                }
                _ => kept.push(line.as_str()),
            }
        }
        let first = kept
            .iter()
            .position(|line| !line.trim().is_empty())
            .unwrap_or(kept.len());
        kept.drain(..first);
        while kept.last().is_some_and(|line| line.trim().is_empty()) {
            kept.pop();
        }
        let declaration = (!kept.is_empty()).then(|| kept.join("\n"));

        let for_type = self.keyword == "TYPE";
        let tags = match list_variables(&kept, for_type) {
            Ok(tags) => tags,
            Err(line) => {
                loaded.diagnostics.push(Diagnostic::info(
                    "declaration-as-text",
                    located(Location::program(self.name.clone())),
                    format!(
                        "The declaration of `{}` has a line this reader does not take apart (`{}`). The declaration is kept and compared as text; its variables are not listed.",
                        self.name,
                        line.trim().chars().take(60).collect::<String>()
                    ),
                ));
                Vec::new()
            }
        };

        if for_type {
            loaded.data_types.push(DataType {
                name: self.name,
                description,
                kind: DataTypeKind::Struct,
                members: tags,
                declaration,
                ..DataType::default()
            });
            return;
        }

        let mut program = Program::new(self.name.clone());
        program.kind = match self.keyword {
            "FUNCTION_BLOCK" => ProgramKind::FunctionBlock,
            "FUNCTION" => ProgramKind::Function,
            "ORGANIZATION_BLOCK" => ProgramKind::OrganizationBlock,
            _ => ProgramKind::DataBlock,
        };
        program.description = description;
        program.folder = folder.map(str::to_string);
        program.declaration = declaration;
        program.tags = tags;
        if self.keyword == "FUNCTION" {
            let return_type = self.after_name.trim().trim_start_matches(':').trim();
            if !return_type.is_empty() {
                program
                    .config
                    .insert("ReturnType".into(), return_type.to_string());
            }
        }
        if is_code {
            let mut routine = Routine {
                name: self.name.clone(),
                language: language.clone(),
                ..Routine::default()
            };
            match body_lines {
                // Statement list is taken apart into its networks, each
                // statement written as an export's would be.
                Some(body) if *language == Language::InstructionList => {
                    let networks = crate::stl::source_networks(body);
                    let rungs = networks
                        .into_iter()
                        .zip(1u32..)
                        .map(|(network, number)| Rung {
                            number,
                            title: network.title,
                            comment: (!network.comment.is_empty())
                                .then(|| network.comment.join("\n")),
                            content: RungContent::Text {
                                language: Language::InstructionList,
                                lines: network.lines,
                            },
                            ..Rung::default()
                        });
                    routine.body = RoutineBody::Rungs(rungs.collect());
                }
                Some(body) => routine.body = RoutineBody::Text(body.to_vec()),
                None => loaded.diagnostics.push(Diagnostic::warning(
                    "no-begin",
                    located(Location::routine(self.name.clone(), self.name.clone())),
                    format!(
                        "`{}` has no `BEGIN` line, so no code was found in it.",
                        self.name
                    ),
                )),
            }
            program.routines.push(routine);
        }
        loaded.programs.push(program);
    }
}

/// `TITLE = text` gives the block's title.
fn title_of(line: &str) -> Option<String> {
    let trimmed = line.trim();
    let head = trimmed.get(..5)?;
    let rest = trimmed.get(5..)?.trim_start();
    (head.eq_ignore_ascii_case("TITLE") && rest.starts_with('='))
        .then(|| rest.get(1..).unwrap_or("").trim().to_string())
}

/// Lists the variables of a declaration, or returns the first line that is
/// not of a form this function takes apart.
fn list_variables<'a>(lines: &[&'a str], for_type: bool) -> Result<Vec<Tag>, &'a str> {
    let mut top: Vec<Tag> = Vec::new();
    // The section being read, and the structures open inside it.
    let mut section: Option<TagUsage> = None;
    let mut open: Vec<Tag> = Vec::new();

    for line in lines {
        let (code, comment) = split_comment(line);
        let code = code.trim();
        if code.is_empty() {
            continue;
        }
        let upper = code.to_ascii_uppercase();
        let first_word = upper.split_whitespace().next().unwrap_or("");

        if section.is_none() {
            let usage = match first_word {
                "VAR_INPUT" => Some(TagUsage::Input),
                "VAR_OUTPUT" => Some(TagUsage::Output),
                "VAR_IN_OUT" => Some(TagUsage::InOut),
                "VAR_TEMP" => Some(TagUsage::Temp),
                "VAR" => Some(if upper.contains("CONSTANT") {
                    TagUsage::Constant
                } else {
                    TagUsage::Static
                }),
                "STRUCT" => Some(TagUsage::Member),
                _ => None,
            };
            if usage.is_some() && !code.contains(':') {
                section = if for_type {
                    Some(TagUsage::Member)
                } else {
                    usage
                };
            }
            // Header lines (attributes, AUTHOR, VERSION, a type name) are
            // part of the declaration text and hold no variables.
            continue;
        }

        if open.is_empty()
            && matches!(
                upper.trim_end_matches(';').trim_end(),
                "END_VAR" | "END_STRUCT"
            )
        {
            section = None;
            continue;
        }
        if upper.trim_end_matches(';').trim_end() == "END_STRUCT" {
            let done = open.pop().ok_or(*line)?;
            match open.last_mut() {
                Some(parent) => parent.members.push(done),
                None => top.push(done),
            }
            continue;
        }

        let usage = if open.is_empty() {
            section.clone().unwrap_or_default()
        } else {
            TagUsage::Member
        };
        let (mut tag, opens_struct) = parse_variable(code).ok_or(*line)?;
        tag.constant = usage == TagUsage::Constant;
        tag.usage = usage;
        tag.description = comment
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        if opens_struct {
            if open.len() >= MAX_STRUCT_DEPTH {
                return Err(line);
            }
            open.push(tag);
        } else {
            match open.last_mut() {
                Some(parent) => parent.members.push(tag),
                None => top.push(tag),
            }
        }
    }
    if !open.is_empty() {
        return Err(lines.last().copied().unwrap_or(""));
    }
    Ok(top)
}

/// Splits a line at a `//` comment that is not inside quotes.
fn split_comment(line: &str) -> (&str, Option<&str>) {
    let mut quote: Option<char> = None;
    let mut previous = '\0';
    for (at, c) in line.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '/' && previous == '/' => {
                return (line.get(..at - 1).unwrap_or(line), line.get(at + 1..));
            }
            None => {}
        }
        previous = c;
    }
    (line, None)
}

/// One declaration: `name {attributes} : Type := value;` or
/// `name : Struct`. Returns the tag and whether it opens a structure.
fn parse_variable(code: &str) -> Option<(Tag, bool)> {
    // Name.
    let (name, mut rest) = if let Some(quoted) = code.strip_prefix('"') {
        let (name, after) = quoted.split_once('"')?;
        (name, after)
    } else {
        let end = code.find(|c: char| c.is_whitespace() || c == '{' || c == ':')?;
        (code.get(..end)?, code.get(end..)?)
    };
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == ' ' || c == '.' || c == '-')
    {
        return None;
    }
    let mut tag = Tag::new(name, "");

    // Attributes.
    rest = rest.trim_start();
    if let Some(inner) = rest.strip_prefix('{') {
        let (attributes, after) = inner.split_once('}')?;
        let mut exposure = Vec::new();
        for pair in attributes
            .split(';')
            .map(str::trim)
            .filter(|pair| !pair.is_empty())
        {
            let (key, value) = pair.split_once(":=")?;
            let (key, value) = (key.trim(), value.trim().trim_matches('\''));
            let default = match key {
                "ExternalAccessible" | "ExternalVisible" | "ExternalWritable" => Some(true),
                "SetPoint" => Some(false),
                _ => None,
            };
            match default {
                Some(default) if value.eq_ignore_ascii_case("true") == default => {}
                Some(_) => exposure.push(format!("{key}={}", value.to_ascii_lowercase())),
                None => {
                    tag.config.insert(key.to_string(), value.to_string());
                }
            }
        }
        if !exposure.is_empty() {
            exposure.sort();
            tag.external_access = Some(exposure.join(","));
        }
        rest = after.trim_start();
    }

    // Type and start value.
    let declared = rest.strip_prefix(':')?.trim();
    if declared.eq_ignore_ascii_case("STRUCT") {
        tag.data_type = "Struct".to_string();
        return Some((tag, true));
    }
    let declared = declared.strip_suffix(';')?.trim_end();
    if declared.contains(';') || declared.is_empty() {
        return None;
    }
    match declared.split_once(":=") {
        Some((data_type, value)) => {
            tag.data_type = data_type.trim().to_string();
            tag.initial_value = Some(value.trim().to_string());
        }
        None => tag.data_type = declared.to_string(),
    }
    if tag.data_type.is_empty() || tag.data_type.to_ascii_uppercase().starts_with("AT ") {
        return None;
    }
    Some((tag, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_and_names() {
        assert_eq!(
            block_start("FUNCTION_BLOCK \"a\"").map(|b| b.0),
            Some("FUNCTION_BLOCK")
        );
        assert_eq!(
            block_start("  function \"f\" : Void").map(|b| b.0),
            Some("FUNCTION")
        );
        assert_eq!(block_start("TYPE").map(|b| b.0), Some("TYPE"));
        assert!(block_start("FUNCTIONAL").is_none());
        assert!(block_start("TYPES x").is_none());
        assert_eq!(block_name(" \"FC Scale\" : Real").0, "FC Scale");
        assert_eq!(block_name(" Plain_DB").0, "Plain_DB");
        assert_eq!(block_name("\"unterminated").0, "\"unterminated");
        assert!(looks_like(
            "\u{feff}// generated\r\n\r\nDATA_BLOCK \"x\"\r\n"
        ));
        assert!(!looks_like("SQLite format 3\0"));
        assert!(!looks_like(""));
    }

    #[test]
    fn comments_split_outside_quotes() {
        assert_eq!(
            split_comment("a : Bool;   // note"),
            ("a : Bool;   ", Some(" note"))
        );
        assert_eq!(
            split_comment("s : String := 'http://x';"),
            ("s : String := 'http://x';", None)
        );
        assert_eq!(split_comment("// whole"), ("", Some(" whole")));
    }

    #[test]
    fn variables() {
        let (tag, opens) = parse_variable("ib_Start { ExternalAccessible := 'False'; ExternalVisible := 'False'; ExternalWritable := 'False'} : Bool;").unwrap();
        assert!(!opens);
        assert_eq!(
            (tag.name.as_str(), tag.data_type.as_str()),
            ("ib_Start", "Bool")
        );
        assert_eq!(
            tag.external_access.as_deref(),
            Some("ExternalAccessible=false,ExternalVisible=false,ExternalWritable=false")
        );
        let (tag, _) =
            parse_variable("inst {InstructionName := 'TOF_TIME'; LibVersion := '1.0'} : TOF_TIME;")
                .unwrap();
        assert_eq!(
            tag.config.get("LibVersion").map(String::as_str),
            Some("1.0")
        );
        let (tag, _) = parse_variable("Delay : Time := T#2s;").unwrap();
        assert_eq!(tag.initial_value.as_deref(), Some("T#2s"));
        let (tag, _) = parse_variable("a : Array[0..7] of Byte;").unwrap();
        assert_eq!(tag.data_type, "Array[0..7] of Byte");
        assert!(parse_variable("s : Struct").unwrap().1);
        for bad in [
            "x AT y : Byte;",
            "a : Int",
            "a, b : Int;",
            ": Int;",
            "a : Array[0..1] of Int := [1,",
            "a {x} : Int;",
        ] {
            assert!(parse_variable(bad).is_none(), "{bad}");
        }
    }
}
