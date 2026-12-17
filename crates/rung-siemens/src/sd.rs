//! SIMATIC SD: the `.s7dcl` text format of TIA Portal V20 and later, with
//! its `.s7res` text resources.
//!
//! Support is deliberately shallow. The format is new and it changed
//! between V20 and V21. What this module does:
//!
//! * splits a `.s7dcl` file into blocks and, inside a block, into `NETWORK`
//!   units;
//! * keeps SCL networks as text, and LAD and FBD networks as opaque text
//!   (the `RUNG ... END_RUNG` lines exactly as written, minus indentation):
//!   they are compared, not drawn;
//! * keeps everything outside the networks as the block's declaration text,
//!   with attribute blocks rewritten on one line and the `MLC_...` text ids
//!   taken out, since those are ids of comments, not logic;
//! * resolves a network title through the `.s7res` file when one is given.

use crate::source::{block_name, block_start};
use rung_model::{
    DataType, DataTypeKind, Diagnostic, Language, Location, OpaqueBlock, OpaqueReason, Program,
    ProgramKind, Routine, RoutineBody, Rung, RungContent,
};
use std::collections::BTreeMap;

/// Everything one `.s7dcl` file holds.
#[derive(Debug, Default)]
pub(crate) struct Loaded {
    pub programs: Vec<Program>,
    pub data_types: Vec<DataType>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Texts of a `.s7res` file: id to `(language, text)` pairs.
pub(crate) type Resources = BTreeMap<String, Vec<(String, String)>>;

/// True when the start of a file looks like SIMATIC SD: an attribute block
/// or a block keyword first.
pub(crate) fn looks_like(head: &str) -> bool {
    head.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .is_some_and(|line| line.starts_with('{') || block_start(line).is_some())
}

/// Reads the texts of a `.s7res` file. The file is a small YAML list:
///
/// ```text
/// MultiLingualTexts:
///   - id: MLC_pD
///     en-US: Enable simulation input
/// ```
///
/// Only that plain shape is read. A text written in another YAML style
/// (block scalars, continuation lines) is skipped, which costs a title, not
/// logic. A V20 file holding `<root />` gives no texts.
pub(crate) fn parse_resources(text: &str) -> Resources {
    let mut out = Resources::new();
    let mut current: Option<String> = None;
    for line in rung_model::text::split_lines(text) {
        let trimmed = line.trim();
        let (entry, starts_item) = match trimmed.strip_prefix("- ") {
            Some(rest) => (rest.trim(), true),
            None => (trimmed, false),
        };
        let Some((key, value)) = entry.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), unquote(value.trim()));
        if starts_item || key == "id" {
            current = (key == "id" && !value.is_empty()).then(|| value.to_string());
            if let Some(id) = &current {
                out.entry(id.clone()).or_default();
            }
            continue;
        }
        let plain =
            !value.is_empty() && !matches!(value.chars().next(), Some('|' | '>' | '&' | '*' | '!'));
        if let (Some(id), true) = (&current, plain) {
            if let Some(texts) = out.get_mut(id) {
                texts.push((key.to_string(), value.to_string()));
            }
        }
    }
    out
}

fn unquote(value: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner;
        }
    }
    value
}

/// One `{ key := "value"; ... }` attribute block.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Attributes {
    entries: Vec<(String, String)>,
}

impl Attributes {
    fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    /// The block on one line without text ids, or `None` when nothing is left.
    fn logic_line(&self, indent: &str) -> Option<String> {
        let kept: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, value)| !is_text_id(value))
            .map(|(key, value)| format!("{key} := \"{value}\""))
            .collect();
        (!kept.is_empty()).then(|| format!("{indent}{{ {} }}", kept.join("; ")))
    }
}

/// `MLC_463`: the id of a text in the `.s7res` file.
fn is_text_id(value: &str) -> bool {
    value
        .strip_prefix("MLC_")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Parses the inside of an attribute block. `None` when it is not a list of
/// `key := "value"` entries.
fn parse_attributes(inner: &str) -> Option<Attributes> {
    let mut entries = Vec::new();
    let mut rest = inner.trim();
    while !rest.is_empty() {
        let (key, after) = rest.split_once(":=")?;
        let key = key.trim();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        let after = after.trim_start().strip_prefix('"')?;
        let (value, tail) = after.split_once('"')?;
        entries.push((key.to_string(), value.to_string()));
        rest = tail.trim_start();
        rest = match rest.strip_prefix(';') {
            Some(more) => more.trim_start(),
            None if rest.is_empty() => rest,
            None => return None,
        };
    }
    Some(Attributes { entries })
}

/// Reads one `.s7dcl` file.
pub(crate) fn load(
    text: &str,
    resources: Option<&Resources>,
    culture: Option<&str>,
    file: Option<&str>,
    folder: Option<&str>,
) -> Loaded {
    let lines = rung_model::text::split_lines(text);
    let mut loaded = Loaded::default();
    let located = |location: Location| match file {
        Some(file) => location.with_file(file),
        None => location,
    };

    let mut state = State::default();
    let mut index = 0usize;
    while let Some(line) = lines.get(index) {
        index += 1;
        let trimmed = line.trim();
        let indent = line
            .get(..line.len() - line.trim_start().len())
            .unwrap_or("");

        // An attribute block, possibly over several lines.
        if trimmed.starts_with('{') {
            let mut raw = trimmed.to_string();
            let mut closed = trimmed.contains('}');
            while !closed {
                let Some(more) = lines.get(index) else { break };
                index += 1;
                closed = more.contains('}');
                raw.push(' ');
                raw.push_str(more.trim());
            }
            let inner = raw
                .strip_prefix('{')
                .and_then(|rest| rest.rsplit_once('}'))
                .map(|(inner, _)| inner);
            state.flush_pending();
            match inner.and_then(parse_attributes) {
                Some(attributes) => state.pending = Some((indent.to_string(), attributes)),
                None => state.declaration.push(format!("{indent}{raw}")),
            }
            continue;
        }

        if trimmed.eq_ignore_ascii_case("NETWORK") && state.block.is_some() {
            let attributes = state
                .pending
                .take()
                .map(|(_, attributes)| attributes)
                .unwrap_or_default();
            let start = index;
            let mut end = lines.len();
            while let Some(inner) = lines.get(index) {
                index += 1;
                if inner.trim().eq_ignore_ascii_case("END_NETWORK") {
                    end = index - 1;
                    break;
                }
            }
            let body = lines.get(start..end).unwrap_or(&[]);
            state.networks.push((attributes, dedent(body)));
            continue;
        }

        if let Some((open, close, rest)) = block_start(line) {
            if state.block.is_none() {
                let leading = state.pending.take();
                let (name, after) = block_name(rest);
                state.block = Some(OpenBlock {
                    keyword: open,
                    close,
                    name,
                    after_name: after.trim().to_string(),
                });
                if let Some((leading_indent, attributes)) = leading {
                    state.preferred_language =
                        attributes.get("S7_PreferredLanguage").map(str::to_string);
                    if let Some(text) = attributes.logic_line(&leading_indent) {
                        state.declaration.push(text);
                    }
                }
                continue;
            }
        }

        let closes = state.block.as_ref().is_some_and(|block| {
            trimmed
                .trim_end_matches(';')
                .trim_end()
                .eq_ignore_ascii_case(block.close)
        });
        if closes {
            state.flush_pending();
            state.finish(resources, culture, folder, &located, &mut loaded);
            continue;
        }

        state.flush_pending();
        if state.block.is_some() {
            // A data type's name is on the line after TYPE.
            if let Some(block) = state
                .block
                .as_mut()
                .filter(|block| block.name.is_empty() && !trimmed.is_empty())
            {
                block.name = block_name(trimmed).0;
            }
            state.declaration.push(line.clone());
        } else if !trimmed.is_empty() && !trimmed.starts_with("//") {
            state.stray += 1;
        }
    }
    if state.block.is_some() {
        let name = state
            .block
            .as_ref()
            .map(|block| block.name.clone())
            .unwrap_or_default();
        loaded.diagnostics.push(Diagnostic::warning(
            "block-not-closed",
            located(Location::program(name.clone())),
            format!(
                "`{name}` is not closed. Everything to the end of the file was taken as the block."
            ),
        ));
        state.finish(resources, culture, folder, &located, &mut loaded);
    }
    if state.stray > 0 {
        loaded.diagnostics.push(Diagnostic::warning(
            "text-outside-blocks",
            located(Location::project()),
            format!(
                "{} line(s) of the file are outside any block and were not read.",
                state.stray
            ),
        ));
    }
    loaded
}

struct OpenBlock {
    keyword: &'static str,
    close: &'static str,
    name: String,
    after_name: String,
}

#[derive(Default)]
struct State {
    block: Option<OpenBlock>,
    preferred_language: Option<String>,
    /// An attribute block not yet known to belong to a network.
    pending: Option<(String, Attributes)>,
    declaration: Vec<String>,
    networks: Vec<(Attributes, Vec<String>)>,
    stray: usize,
}

impl State {
    /// An attribute block that was not followed by NETWORK belongs to the
    /// declaration.
    fn flush_pending(&mut self) {
        if let Some((indent, attributes)) = self.pending.take() {
            if let Some(text) = attributes.logic_line(&indent) {
                self.declaration.push(text);
            }
        }
    }

    fn finish(
        &mut self,
        resources: Option<&Resources>,
        culture: Option<&str>,
        folder: Option<&str>,
        located: &dyn Fn(Location) -> Location,
        loaded: &mut Loaded,
    ) {
        let Some(block) = self.block.take() else {
            return;
        };
        let mut declaration_lines = std::mem::take(&mut self.declaration);
        while declaration_lines
            .last()
            .is_some_and(|line| line.trim().is_empty())
        {
            declaration_lines.pop();
        }
        let declaration = (!declaration_lines.is_empty()).then(|| declaration_lines.join("\n"));
        let networks = std::mem::take(&mut self.networks);
        let preferred = self.preferred_language.take();
        let name = block.name.clone();

        if block.keyword == "TYPE" {
            loaded.data_types.push(DataType {
                name,
                kind: DataTypeKind::Struct,
                declaration,
                ..DataType::default()
            });
            return;
        }
        let mut program = Program::new(name.clone());
        program.kind = match block.keyword {
            "FUNCTION_BLOCK" => ProgramKind::FunctionBlock,
            "FUNCTION" => ProgramKind::Function,
            "ORGANIZATION_BLOCK" => ProgramKind::OrganizationBlock,
            _ => ProgramKind::DataBlock,
        };
        program.folder = folder.map(str::to_string);
        program.declaration = declaration;
        if block.keyword == "FUNCTION" {
            let return_type = block.after_name.trim_start_matches(':').trim();
            if !return_type.is_empty() {
                program
                    .config
                    .insert("ReturnType".into(), return_type.to_string());
            }
        }
        if program.kind == ProgramKind::DataBlock {
            loaded.programs.push(program);
            return;
        }

        let block_language = preferred.or_else(|| {
            networks
                .first()
                .and_then(|(a, _)| a.get("S7_Language").map(str::to_string))
        });
        let mut routine = Routine {
            name: name.clone(),
            language: crate::simaticml::model_language(block_language.as_deref().unwrap_or("")),
            source_language: block_language.clone(),
            ..Routine::default()
        };
        let mut kept_as_text = 0usize;
        let mut rungs = Vec::with_capacity(networks.len());
        for (index, (attributes, body)) in networks.into_iter().enumerate() {
            let language = attributes
                .get("S7_Language")
                .or(block_language.as_deref())
                .unwrap_or("")
                .to_string();
            let mut rung = Rung {
                number: u32::try_from(index + 1).unwrap_or(u32::MAX),
                ..Rung::default()
            };
            rung.title = attributes
                .get("S7_NetworkTitle")
                .and_then(|id| resources.and_then(|texts| texts.get(id)))
                .and_then(|texts| crate::mltext::pick(texts, culture));
            rung.content = if language == "SCL" {
                RungContent::Text {
                    language: Language::StructuredText,
                    lines: body,
                }
            } else {
                kept_as_text += 1;
                let kind = if language.is_empty() {
                    "SD".to_string()
                } else {
                    format!("SD {language}")
                };
                RungContent::Opaque(OpaqueBlock::new(
                    kind,
                    OpaqueReason::Unsupported,
                    &body.join("\n"),
                ))
            };
            rungs.push(rung);
        }
        routine.body = RoutineBody::Rungs(rungs);
        if kept_as_text > 0 {
            loaded.diagnostics.push(Diagnostic::warning(
                "opaque-sd-network",
                located(Location::routine(name.clone(), name.clone())),
                format!("`{name}` has {kept_as_text} ladder or function block network(s) in SIMATIC SD text. They are not drawn yet; each is kept and compared as the text the file holds."),
            ));
        }
        program.routines.push(routine);
        loaded.programs.push(program);
    }
}

/// Removes the indentation all lines share, and blank lines at both ends.
fn dedent(lines: &[String]) -> Vec<String> {
    let common = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let first = lines
        .iter()
        .position(|line| !line.trim().is_empty())
        .unwrap_or(lines.len());
    let mut out: Vec<String> = lines
        .iter()
        .skip(first)
        .map(|line| {
            line.get(common..)
                .unwrap_or_else(|| line.trim_start())
                .to_string()
        })
        .collect();
    while out.last().is_some_and(|line| line.trim().is_empty()) {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_blocks() {
        let parsed =
            parse_attributes(r#" S7_Language := "LAD"; S7_NetworkTitle := "MLC_463" "#).unwrap();
        assert_eq!(parsed.get("S7_Language"), Some("LAD"));
        assert_eq!(
            parsed.logic_line("  ").as_deref(),
            Some(r#"  { S7_Language := "LAD" }"#)
        );
        let access =
            parse_attributes(r#"S7_Access := "ReadOnly := External"; S7_MLC := "MLC_pD""#).unwrap();
        assert_eq!(access.get("S7_Access"), Some("ReadOnly := External"));
        assert_eq!(
            parse_attributes(r#"S7_MLC := "MLC_4M4""#)
                .unwrap()
                .logic_line(""),
            None
        );
        assert!(parse_attributes("not attributes").is_none());
        assert!(parse_attributes(r#"a := "1" b := "2""#).is_none());
        assert!(is_text_id("MLC_4HH") && !is_text_id("MLC_") && !is_text_id("TRUE"));
    }

    #[test]
    fn resources() {
        let texts = parse_resources(
            "\u{feff}MultiLingualTexts:\n  - id: MLC_pD\n    en-US: Enable: simulation\n    de-DE: \"Simulation\"\n  - id: MLC_x\n    en-US: |\n      block\n",
        );
        assert_eq!(
            texts["MLC_pD"],
            vec![
                ("en-US".to_string(), "Enable: simulation".to_string()),
                ("de-DE".to_string(), "Simulation".to_string())
            ]
        );
        assert!(texts["MLC_x"].is_empty());
        assert!(parse_resources("<root />").is_empty());
    }

    #[test]
    fn dedent_keeps_relative_indentation() {
        let lines: Vec<String> = [
            "",
            "    RUNG wire#powerrail",
            "        Contact( #a )",
            "    END_RUNG",
            "  ",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            dedent(&lines),
            vec!["RUNG wire#powerrail", "    Contact( #a )", "END_RUNG"]
        );
    }
}
