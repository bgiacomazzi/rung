//! Canonical logic text, version 1.
//!
//! The canonical text is the one form of a project that fingerprints are
//! computed over, the form a signature would be made over. In short:
//!
//! * UTF-8, LF line ends, Unicode NFC, no byte order mark, no trailing spaces.
//! * No timestamps, no runtime values, no generated ids, no layout, no
//!   comments or descriptions. Rung numbers are left out: position is order.
//! * One rung per line, in a notation close to Rockwell neutral text:
//!   `XIC(Start) [XIC(Guard),XIC(Bypass)] OTE(Run)`.
//! * Collections with no meaningful order (tags, data types, programs,
//!   routines, tasks, modules) are sorted by name. Rungs, text lines,
//!   scheduled programs, data type members and parameters keep their order.
//!
//! **Stability.** For a given model value this module must give the same
//! bytes in every release. Any change to the output is a change of
//! [`CANONICAL_VERSION`], and the golden tests in
//! `crates/rung-model/tests/canonical_golden.rs` exist to make an accidental
//! change fail. Drawing information ([`Role`](crate::Role),
//! [`Symbol`](crate::Symbol), operand hints) is deliberately not part of the
//! text, so instruction tables can be corrected freely.
//!
//! # Atoms
//!
//! Before anything is written, CRLF and CR become LF and the text is put in NFC.
//!
//! - A **name** (mnemonic, instance, pin, key, object name) is written bare when
//!   it is not empty and has only ASCII letters, digits, `_`, `.` and characters
//!   at or above U+00A0. Otherwise it is quoted.
//! - A **value** (operand text, type, setting value) is written bare when it is
//!   not empty and has only ASCII letters, digits, the characters
//!   ``_ . : # $ % + - * / ? @ ^ ~ & | \ '``, characters at or above U+00A0, and
//!   `[`, `]`, `,` forming balanced square brackets with commas only inside
//!   them. Otherwise it is quoted. An empty value is written as nothing.
//! - **Quoted** means between back-quotes, with `` ` `` and `\` escaped by a
//!   backslash, LF as `\n`, tab as `\t`, and every other control character
//!   (below U+0020, and U+007F to U+009F) as `\u{hex}`.
//!
//! The bare rules use no Unicode tables on purpose, so they cannot change with a
//! compiler or library release.
//!
//! # A rung line
//!
//! ```text
//! line      = [ "edit " name " " ] [ "label " name " " ] content
//! content   = series
//!           | "text " language " " quoted          (lines joined with LF)
//!           | "opaque " name " " reason " " quoted
//! series    = [ element { " " element } ]          (a series inside a series is flattened)
//! element   = parallel | instruction
//! parallel  = "[" series { "," series } "]"
//! instruction = name [ "@" name ] [ "{" key "=" value { "," key "=" value } "}" ] "(" [ operand { "," operand } ] ")"
//! operand   = [ prefix ] [ "!" ] ( value | "<" series ">" | nothing )
//! prefix    = name ( "=" | ":=" | "=>" | "<=>" )   pin with direction unknown, input, output, in-out
//!           | ( ":=" | "=>" | "<=>" )              no pin name, direction known
//! language  = "ladder" | "st" | "fbd" | "sfc" | "il" | "other=" name
//! reason    = "unsupported" | "protected" | "not-series-parallel" | "unrecognised"
//! ```
//!
//! The instruction name is the canonical mnemonic. Attribute keys are sorted.
//! `!` marks a negated pin. `<...>` is a sub-rung feeding a pin. Trailing spaces
//! are removed, so an empty ladder rung is an empty line.
//!
//! ```text
//! [XIC(Start_PB),XIC(Motor1_Run_Cmd)] XIC(Stop_PB_OK) XIO(Motor1_Faulted) OTE(Motor1_Run_Cmd)
//! XIC(a) [,XIC(b) XIO(c)] GSV(WALLCLOCKTIME,,DateTime,x) NOP()
//! CMP(`Speed MOD 100 > 1`) OTE(Local:1:O.Data[2].3)
//! contact{negated=true}(Stop) coil{latch=set}(Motor)
//! TON@RunTimer{time_type=Time}(PT:=T#5s,Q=>AtSpeed,ET=>)
//! Rs(s1:=<Contact(a)>,r:=!b,=>q)
//! label Skip Contact(`"HMI_DB".Start`) Coil(#run)
//! text st `#a := 1;\n#b := 2;`
//! opaque Graph not-series-parallel `n1 contact a\nn2 coil b <- n1`
//! ```
//!
//! # A routine
//!
//! ```text
//! logic <language> [safety] [pending-edits]
//! config <key>=<value>                 one per setting, sorted by key
//! declaration                          only when the routine has its own
//! | <line>
//! rung <rung line>                     one per rung, in order         (RoutineBody::Rungs)
//! text                                 then one "| <line>" per line   (RoutineBody::Text)
//! opaque <kind> <reason>               then one "| <line>" per line   (RoutineBody::Opaque)
//! ```
//!
//! An empty source line is written as `|` alone. Text lines have trailing white
//! space removed and are otherwise verbatim, leading tabs and spaces included.
//!
//! # A project
//!
//! Two spaces of indentation per level. Collections with no meaningful order
//! are sorted by name (NFC, byte order; equal names keep file order): modules,
//! data types, Add-On Instructions, programs, routines, tasks, Add-On local
//! tags. Tags are written with the input, output and in-out declarations first
//! in file order (their order is a call signature) and the rest sorted by name.
//! Rungs, text lines, data type members, Add-On parameters, child programs and
//! a task's scheduled programs keep their order.
//!
//! ```text
//! rung-canonical/1 project
//! controller <name> [processor=<v>] [revision=<v>]
//!   config <key>=<value>
//! module <name> [catalog=<v>] [revision=<v>] [parent=<v>] [inhibited]
//!   config ...
//! datatype <name> kind=<kind> [base=<v>] [safety]
//!   config ...
//!   declaration / | <line>
//!   member <tag fields>
//! aoi <name> [revision=<v>] [vendor=<v>] [safety] [protected]
//!   config ...
//!   param <tag fields>
//!   tag <tag fields>
//!   routine <name> [kind=<kind>]
//!     <routine text>
//! tag <name> type=<v> [dims=<v>] [usage=<u>] [kind=<k>] [alias-for=<v>] [address=<v>] [constant] [init=<v>] [safety] [access=<v>] [{key=value,...}]
//!   member <tag fields>                nested members, one level deeper each
//! program <name> kind=<kind> [safety] [disabled] [main=<v>] [fault=<v>]
//!   config ...
//!   child <name>
//!   declaration / | <line>
//!   tag <tag fields>
//!   routine <name> [kind=<kind>]
//!     <routine text>
//! task <name> kind=<kind> [rate=<v>] [priority=<v>] [watchdog=<v>] [safety] [inhibited]
//!   config ...
//!   run <program name>
//! ```
//!
//! A complete example with its SHA-256 is the `EXPECTED_TEXT` constant in
//! `crates/rung-model/tests/canonical_golden.rs`.
//!
//! # Known limits of version 1
//!
//! - Operand text is compared as written. A file that changes only the letter
//!   case of a tag reference gets a different fingerprint even where the
//!   vendor's names are not case sensitive.
//! - Comments, titles and descriptions are not in any fingerprint. A
//!   documentation fingerprint may be added beside the logic one later without
//!   touching version 1.
//! - NFC depends on the Unicode version of the `unicode-normalization` crate
//!   only for code points that were unassigned when a text was written.

use crate::text::{nfc, normalize_newlines};
use crate::{
    AddOn, Config, Controller, DataType, DataTypeKind, Direction, Fingerprint, Instruction,
    Language, Module, Node, Operand, OperandValue, Program, ProgramKind, Project, Routine,
    RoutineBody, RoutineKind, Rung, RungContent, Tag, TagKind, TagUsage, Task, TaskKind,
};

/// Version of the canonical text format. It is written into the first line of
/// every hashed text, so fingerprints of different versions never collide.
pub const CANONICAL_VERSION: u32 = 1;

/// The first line of a hashed text: `rung-canonical/1 <scope>` and a newline.
/// `scope` is `project`, `routine` or `rung`.
pub fn header(scope: &str) -> String {
    format!("rung-canonical/{CANONICAL_VERSION} {scope}\n")
}

// ---------------------------------------------------------------------------
// Atoms
// ---------------------------------------------------------------------------

/// NFC with CRLF and CR turned into LF.
fn clean(s: &str) -> String {
    nfc(&normalize_newlines(s))
}

/// Back-quoted form: `` ` `` and `\` are escaped with a backslash, LF is `\n`,
/// tab is `\t`, every other control character (below U+0020, and U+007F to
/// U+009F) is `\u{hex}`.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('`');
    for c in s.chars() {
        match c {
            '`' => out.push_str("\\`"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (0x7f..=0x9f).contains(&(c as u32)) => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('`');
    out
}

/// Characters at or above U+00A0 are always allowed bare. The rule uses no
/// Unicode tables on purpose, so it cannot change with a compiler release.
fn is_high(c: char) -> bool {
    (c as u32) >= 0xa0
}

/// A name: mnemonic, pin, instance, key, object name. Bare when it is not
/// empty and made of ASCII letters, digits, `_`, `.` and characters at or
/// above U+00A0; back-quoted otherwise.
///
/// Public for text that names an instruction beside its rung and must spell
/// it as [`node_text`] does.
pub fn name_atom(s: &str) -> String {
    let s = clean(s);
    let bare = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || is_high(c));
    if bare {
        s
    } else {
        quote(&s)
    }
}

/// A value: operand text, type, setting value. Bare when it is not empty,
/// every character is an ASCII letter or digit, one of ``_.:#$%+-*/?@^~&|\'``,
/// at or above U+00A0, or a `[`, `]` or `,` forming balanced square brackets
/// (a comma is allowed only inside brackets). Back-quoted otherwise.
fn value_atom(s: &str) -> String {
    let s = clean(s);
    if is_bare_value(&s) {
        s
    } else {
        quote(&s)
    }
}

fn is_bare_value(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let mut depth: u32 = 0;
    for c in s.chars() {
        match c {
            '[' => depth += 1,
            ']' => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            ',' => {
                if depth == 0 {
                    return false;
                }
            }
            c if c.is_ascii_alphanumeric() => {}
            '_' | '.' | ':' | '#' | '$' | '%' | '+' | '-' | '*' | '/' | '?' | '@' | '^' | '~'
            | '&' | '|' | '\\' | '\'' => {}
            c if is_high(c) => {}
            _ => return false,
        }
    }
    depth == 0
}

fn config_inline(config: &Config) -> String {
    let pairs: Vec<String> = config
        .iter()
        .map(|(k, v)| format!("{}={}", name_atom(k), value_or_empty(v)))
        .collect();
    format!("{{{}}}", pairs.join(","))
}

fn value_or_empty(v: &str) -> String {
    if v.is_empty() {
        String::new()
    } else {
        value_atom(v)
    }
}

// ---------------------------------------------------------------------------
// Ladder
// ---------------------------------------------------------------------------

/// A ladder tree on one line.
///
/// Series elements are separated by one space, branch legs are written
/// `[leg,leg]`, an instruction is `MNEMONIC(operand,operand)`. A series inside
/// a series is flattened; nothing else is rearranged.
pub fn node_text(node: &Node) -> String {
    let mut out = String::new();
    write_node(&mut out, node);
    out
}

fn flatten_series<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    match node {
        Node::Series(children) => {
            for child in children {
                flatten_series(child, out);
            }
        }
        other => out.push(other),
    }
}

fn write_node(out: &mut String, node: &Node) {
    match node {
        Node::Series(_) => {
            let mut items = Vec::new();
            flatten_series(node, &mut items);
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(' ');
                }
                write_node(out, item);
            }
        }
        Node::Parallel(legs) => {
            out.push('[');
            for (index, leg) in legs.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_node(out, leg);
            }
            out.push(']');
        }
        Node::Instruction(instruction) => write_instruction(out, instruction),
    }
}

fn write_instruction(out: &mut String, instruction: &Instruction) {
    out.push_str(&name_atom(instruction.canonical_mnemonic()));
    if let Some(instance) = &instruction.instance {
        out.push('@');
        out.push_str(&name_atom(instance));
    }
    if !instruction.attrs.is_empty() {
        out.push_str(&config_inline(&instruction.attrs));
    }
    out.push('(');
    for (index, operand) in instruction.operands.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_operand(out, operand);
    }
    out.push(')');
}

fn write_operand(out: &mut String, operand: &Operand) {
    let arrow = match operand.direction {
        Direction::Unknown => "=",
        Direction::Input => ":=",
        Direction::Output => "=>",
        Direction::InOut => "<=>",
    };
    match &operand.pin {
        Some(pin) => {
            out.push_str(&name_atom(pin));
            out.push_str(arrow);
        }
        None if operand.direction != Direction::Unknown => out.push_str(arrow),
        None => {}
    }
    if operand.negated {
        out.push('!');
    }
    match &operand.value {
        OperandValue::Empty => {}
        OperandValue::Text(text) => out.push_str(&value_or_empty(text)),
        OperandValue::Power(node) => {
            out.push('<');
            write_node(out, node);
            out.push('>');
        }
    }
}

// ---------------------------------------------------------------------------
// Rungs and routines
// ---------------------------------------------------------------------------

fn language_token(language: &Language) -> String {
    match language {
        Language::Other(name) => format!("other={}", name_atom(name)),
        known => known.token().to_string(),
    }
}

/// One rung on one line, without a line end.
///
/// The rung number, title and comment are not written. A label and an
/// online-edit state are, because they are part of what runs.
pub fn rung_line(rung: &Rung) -> String {
    let mut out = String::new();
    if let Some(state) = &rung.edit_state {
        out.push_str("edit ");
        out.push_str(&name_atom(state));
        out.push(' ');
    }
    if let Some(label) = &rung.label {
        out.push_str("label ");
        out.push_str(&name_atom(label));
        out.push(' ');
    }
    match &rung.content {
        RungContent::Ladder(node) => write_node(&mut out, node),
        RungContent::Text { language, lines } => {
            out.push_str("text ");
            out.push_str(&language_token(language));
            out.push(' ');
            out.push_str(&quote(&clean_lines(lines).join("\n")));
        }
        RungContent::Opaque(block) => {
            out.push_str("opaque ");
            out.push_str(&name_atom(&block.kind));
            out.push(' ');
            out.push_str(block.reason.token());
            out.push(' ');
            out.push_str(&quote(&clean(&block.text)));
        }
    }
    let written = without_trailing_spaces(&out).len();
    out.truncate(written);
    out
}

/// The line without the spaces a writer left after its last atom. Only the
/// space character is taken off: a bare name or value may end in a character
/// at or above U+00A0 that Unicode counts as white space, and that character
/// is part of the name.
fn without_trailing_spaces(line: &str) -> &str {
    line.trim_end_matches(' ')
}

/// Fingerprint of a rung: SHA-256 over `header("rung")`, the rung line and a newline.
pub fn rung_fingerprint(rung: &Rung) -> Fingerprint {
    let mut text = header("rung");
    text.push_str(&rung_line(rung));
    text.push('\n');
    Fingerprint::of(text.as_bytes())
}

/// Every stored line as NFC text without trailing white space; an entry that
/// itself holds line breaks is split.
fn clean_lines(lines: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in lines {
        for line in clean(entry).split('\n') {
            out.push(line.trim_end().to_string());
        }
    }
    out
}

struct Writer {
    out: String,
}

impl Writer {
    fn line(&mut self, depth: usize, text: &str) {
        for _ in 0..depth {
            self.out.push_str("  ");
        }
        self.out.push_str(without_trailing_spaces(text));
        self.out.push('\n');
    }

    fn text_lines(&mut self, depth: usize, lines: &[String]) {
        for line in lines {
            if line.is_empty() {
                self.line(depth, "|");
            } else {
                self.line(depth, &format!("| {line}"));
            }
        }
    }

    fn config(&mut self, depth: usize, config: &Config) {
        for (key, value) in config {
            self.line(
                depth,
                &format!("config {}={}", name_atom(key), value_or_empty(value)),
            );
        }
    }

    fn declaration(&mut self, depth: usize, declaration: &Option<String>) {
        if let Some(text) = declaration {
            self.line(depth, "declaration");
            self.text_lines(depth, &clean_lines(&crate::text::split_lines(text)));
        }
    }

    fn routine_logic(&mut self, depth: usize, routine: &Routine) {
        let mut first = format!("logic {}", language_token(&routine.language));
        if routine.safety {
            first.push_str(" safety");
        }
        if routine.pending_edits {
            first.push_str(" pending-edits");
        }
        self.line(depth, &first);
        self.config(depth, &routine.config);
        self.declaration(depth, &routine.declaration);
        match &routine.body {
            RoutineBody::Empty => {}
            RoutineBody::Rungs(rungs) => {
                for rung in rungs {
                    self.line(depth, &format!("rung {}", rung_line(rung)));
                }
            }
            RoutineBody::Text(lines) => {
                self.line(depth, "text");
                self.text_lines(depth, &clean_lines(lines));
            }
            RoutineBody::Opaque(block) => {
                self.line(
                    depth,
                    &format!("opaque {} {}", name_atom(&block.kind), block.reason.token()),
                );
                let lines: Vec<String> = clean(&block.text).split('\n').map(String::from).collect();
                if !(lines.len() == 1 && lines[0].is_empty()) {
                    self.text_lines(depth, &clean_lines(&lines));
                }
            }
        }
    }
}

/// A routine's logic as canonical text, every line ending in LF.
///
/// The first line is `logic <language>` with ` safety` and ` pending-edits`
/// when set; then settings, the declaration if the routine has its own, and
/// the body: `rung <line>` per rung, or `text` followed by `| <line>` per
/// source line, or `opaque <kind> <reason>` followed by `| <line>` lines.
/// The routine's name is not part of it.
pub fn routine_text(routine: &Routine) -> String {
    let mut writer = Writer { out: String::new() };
    writer.routine_logic(0, routine);
    writer.out
}

/// Fingerprint of a routine: SHA-256 over `header("routine")` and [`routine_text`].
pub fn routine_fingerprint(routine: &Routine) -> Fingerprint {
    let mut text = header("routine");
    text.push_str(&routine_text(routine));
    Fingerprint::of(text.as_bytes())
}

// ---------------------------------------------------------------------------
// Project
// ---------------------------------------------------------------------------

/// Builds one keyword line: `keyword name key=value flag`.
struct Fields {
    text: String,
}

impl Fields {
    fn new(keyword: &str, name: &str) -> Self {
        Self {
            text: format!("{keyword} {}", name_atom(name)),
        }
    }

    fn field(mut self, key: &str, value: Option<&str>) -> Self {
        if let Some(value) = value {
            self.text
                .push_str(&format!(" {key}={}", value_or_empty(value)));
        }
        self
    }

    fn token(mut self, key: &str, token: Option<String>) -> Self {
        if let Some(token) = token {
            self.text.push_str(&format!(" {key}={token}"));
        }
        self
    }

    fn flag(mut self, set: bool, word: &str) -> Self {
        if set {
            self.text.push(' ');
            self.text.push_str(word);
        }
        self
    }

    fn inline_config(mut self, config: &Config) -> Self {
        if !config.is_empty() {
            self.text.push(' ');
            self.text.push_str(&config_inline(config));
        }
        self
    }
}

fn other_token(name: &str) -> String {
    format!("other={}", name_atom(name))
}

fn usage_token(usage: &TagUsage) -> Option<String> {
    Some(match usage {
        TagUsage::Unspecified => return None,
        TagUsage::Global => "global".into(),
        TagUsage::Local => "local".into(),
        TagUsage::Input => "input".into(),
        TagUsage::Output => "output".into(),
        TagUsage::InOut => "inout".into(),
        TagUsage::Static => "static".into(),
        TagUsage::Temp => "temp".into(),
        TagUsage::Constant => "constant".into(),
        TagUsage::Return => "return".into(),
        TagUsage::External => "external".into(),
        TagUsage::Member => "member".into(),
        TagUsage::Other(name) => other_token(name),
    })
}

fn tag_kind_token(kind: &TagKind) -> Option<String> {
    Some(match kind {
        TagKind::Base => return None,
        TagKind::Alias => "alias".into(),
        TagKind::Produced => "produced".into(),
        TagKind::Consumed => "consumed".into(),
        TagKind::Other(name) => other_token(name),
    })
}

fn data_type_kind_token(kind: &DataTypeKind) -> String {
    match kind {
        DataTypeKind::Struct => "struct".into(),
        DataTypeKind::Enum => "enum".into(),
        DataTypeKind::Alias => "alias".into(),
        DataTypeKind::Union => "union".into(),
        DataTypeKind::String => "string".into(),
        DataTypeKind::Other(name) => other_token(name),
    }
}

fn program_kind_token(kind: &ProgramKind) -> String {
    match kind {
        ProgramKind::Program => "program".into(),
        ProgramKind::FunctionBlock => "function-block".into(),
        ProgramKind::Function => "function".into(),
        ProgramKind::OrganizationBlock => "organization-block".into(),
        ProgramKind::DataBlock => "data-block".into(),
        ProgramKind::EquipmentPhase => "equipment-phase".into(),
        ProgramKind::Sequence => "sequence".into(),
        ProgramKind::Interface => "interface".into(),
        ProgramKind::Other(name) => other_token(name),
    }
}

fn routine_kind_token(kind: &RoutineKind) -> Option<String> {
    Some(match kind {
        RoutineKind::Routine => return None,
        RoutineKind::Action => "action".into(),
        RoutineKind::Method => "method".into(),
        RoutineKind::PropertyGet => "property-get".into(),
        RoutineKind::PropertySet => "property-set".into(),
        RoutineKind::Transition => "transition".into(),
        RoutineKind::Other(name) => other_token(name),
    })
}

fn task_kind_token(kind: &TaskKind) -> String {
    match kind {
        TaskKind::Continuous => "continuous".into(),
        TaskKind::Periodic => "periodic".into(),
        TaskKind::Event => "event".into(),
        TaskKind::Other(name) => other_token(name),
    }
}

/// Items sorted by NFC name, byte order; equal names keep file order.
fn by_name<T>(items: &[T], name: impl Fn(&T) -> &str) -> Vec<&T> {
    let mut sorted: Vec<(String, &T)> = items.iter().map(|item| (nfc(name(item)), item)).collect();
    sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    sorted.into_iter().map(|(_, item)| item).collect()
}

/// Interface tags (input, output, in-out) first in file order, because their
/// order is a call signature; every other tag after them, sorted by name.
fn ordered_tags(tags: &[Tag]) -> Vec<&Tag> {
    let is_interface = |t: &Tag| {
        matches!(
            t.usage,
            TagUsage::Input | TagUsage::Output | TagUsage::InOut
        )
    };
    let mut out: Vec<&Tag> = tags.iter().filter(|t| is_interface(t)).collect();
    let mut others: Vec<(String, &Tag)> = tags
        .iter()
        .filter(|t| !is_interface(t))
        .map(|t| (nfc(&t.name), t))
        .collect();
    others.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    out.extend(others.into_iter().map(|(_, t)| t));
    out
}

impl Writer {
    fn tag(&mut self, depth: usize, keyword: &str, tag: &Tag) {
        let fields = Fields::new(keyword, &tag.name)
            .field("type", Some(&tag.data_type))
            .field("dims", tag.dimensions.as_deref())
            .token("usage", usage_token(&tag.usage))
            .token("kind", tag_kind_token(&tag.kind))
            .field("alias-for", tag.alias_for.as_deref())
            .field("address", tag.address.as_deref())
            .flag(tag.constant, "constant")
            .field("init", tag.initial_value.as_deref())
            .flag(tag.safety, "safety")
            .field("access", tag.external_access.as_deref())
            .inline_config(&tag.config);
        self.line(depth, &fields.text);
        for member in &tag.members {
            self.tag(depth + 1, "member", member);
        }
    }

    fn routine(&mut self, depth: usize, routine: &Routine) {
        let fields =
            Fields::new("routine", &routine.name).token("kind", routine_kind_token(&routine.kind));
        self.line(depth, &fields.text);
        self.routine_logic(depth + 1, routine);
    }

    fn controller(&mut self, controller: &Controller) {
        let fields = Fields::new("controller", &controller.name)
            .field("processor", controller.processor.as_deref())
            .field("revision", controller.revision.as_deref());
        self.line(0, &fields.text);
        self.config(1, &controller.config);
    }

    fn module(&mut self, module: &Module) {
        let fields = Fields::new("module", &module.name)
            .field("catalog", module.catalog_number.as_deref())
            .field("revision", module.revision.as_deref())
            .field("parent", module.parent.as_deref())
            .flag(module.inhibited, "inhibited");
        self.line(0, &fields.text);
        self.config(1, &module.config);
    }

    fn data_type(&mut self, data_type: &DataType) {
        let fields = Fields::new("datatype", &data_type.name)
            .token("kind", Some(data_type_kind_token(&data_type.kind)))
            .field("base", data_type.base_type.as_deref())
            .flag(data_type.safety, "safety");
        self.line(0, &fields.text);
        self.config(1, &data_type.config);
        self.declaration(1, &data_type.declaration);
        for member in &data_type.members {
            self.tag(1, "member", member);
        }
    }

    fn add_on(&mut self, add_on: &AddOn) {
        let fields = Fields::new("aoi", &add_on.name)
            .field("revision", add_on.revision.as_deref())
            .field("vendor", add_on.vendor.as_deref())
            .flag(add_on.safety, "safety")
            .flag(add_on.protected, "protected");
        self.line(0, &fields.text);
        self.config(1, &add_on.config);
        for parameter in &add_on.parameters {
            self.tag(1, "param", parameter);
        }
        for tag in by_name(&add_on.local_tags, |t| &t.name) {
            self.tag(1, "tag", tag);
        }
        for routine in by_name(&add_on.routines, |r| &r.name) {
            self.routine(1, routine);
        }
    }

    fn program(&mut self, program: &Program) {
        let fields = Fields::new("program", &program.name)
            .token("kind", Some(program_kind_token(&program.kind)))
            .flag(program.safety, "safety")
            .flag(program.disabled, "disabled")
            .field("main", program.main_routine.as_deref())
            .field("fault", program.fault_routine.as_deref());
        self.line(0, &fields.text);
        self.config(1, &program.config);
        for child in &program.children {
            self.line(1, &format!("child {}", name_atom(child)));
        }
        self.declaration(1, &program.declaration);
        for tag in ordered_tags(&program.tags) {
            self.tag(1, "tag", tag);
        }
        for routine in by_name(&program.routines, |r| &r.name) {
            self.routine(1, routine);
        }
    }

    fn task(&mut self, task: &Task) {
        let fields = Fields::new("task", &task.name)
            .token("kind", Some(task_kind_token(&task.kind)))
            .field("rate", task.rate.as_deref())
            .field("priority", task.priority.as_deref())
            .field("watchdog", task.watchdog.as_deref())
            .flag(task.safety, "safety")
            .flag(task.inhibited, "inhibited");
        self.line(0, &fields.text);
        self.config(1, &task.config);
        for program in &task.programs {
            self.line(1, &format!("run {}", name_atom(program)));
        }
    }
}

/// The whole project as canonical text, every line ending in LF.
///
/// The first line is `rung-canonical/1 project`. Then the controller line,
/// modules, data types, Add-On Instructions, controller tags, programs and
/// tasks. [`SourceInfo`](crate::SourceInfo) and diagnostics are not part of
/// it: the same logic read from an L5X and from an ACD should give the same
/// text.
pub fn project_text(project: &Project) -> String {
    let controller = &project.controller;
    let mut writer = Writer {
        out: header("project"),
    };
    writer.controller(controller);
    for module in by_name(&controller.modules, |m| &m.name) {
        writer.module(module);
    }
    for data_type in by_name(&controller.data_types, |d| &d.name) {
        writer.data_type(data_type);
    }
    for add_on in by_name(&controller.add_ons, |a| &a.name) {
        writer.add_on(add_on);
    }
    for tag in ordered_tags(&controller.tags) {
        writer.tag(0, "tag", tag);
    }
    for program in by_name(&controller.programs, |p| &p.name) {
        writer.program(program);
    }
    for task in by_name(&controller.tasks, |t| &t.name) {
        writer.task(task);
    }
    writer.out
}

/// Fingerprint of a project: SHA-256 over [`project_text`].
pub fn project_fingerprint(project: &Project) -> Fingerprint {
    Fingerprint::of(project_text(project).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edge, Latch, OpaqueBlock, OpaqueReason};

    fn i(mnemonic: &str, operands: &[&str]) -> Node {
        let mut instruction = Instruction::new(mnemonic);
        for operand in operands {
            instruction = instruction.operand(*operand);
        }
        instruction.into()
    }

    #[test]
    fn atoms() {
        assert_eq!(name_atom("Motor_1.DN"), "Motor_1.DN");
        assert_eq!(name_atom(""), "``");
        assert_eq!(name_atom("has space"), "`has space`");
        assert_eq!(name_atom("Größe"), "Größe");
        assert_eq!(value_atom("Local:1:I.Data[2].3"), "Local:1:I.Data[2].3");
        assert_eq!(value_atom("Grid[1,3].3"), "Grid[1,3].3");
        assert_eq!(value_atom("16#20"), "16#20");
        assert_eq!(value_atom("?"), "?");
        assert_eq!(value_atom("\\Prog.Tag"), "\\Prog.Tag");
        assert_eq!(value_atom("a,b"), "`a,b`");
        assert_eq!(value_atom("a]b["), "`a]b[`");
        assert_eq!(value_atom("x MOD 100 > 1"), "`x MOD 100 > 1`");
        assert_eq!(value_atom("\"DB\".Start"), "`\"DB\".Start`");
        assert_eq!(value_atom("tick`s\\"), "`tick\\`s\\\\`");
        assert_eq!(
            value_atom("a\r\nb\u{1b}[0m\u{85}"),
            "`a\\nb\\u{1b}[0m\\u{85}`"
        );
    }

    #[test]
    fn series_and_parallel() {
        let rung = Node::series(vec![
            Node::parallel(vec![i("XIC", &["Start"]), i("XIC", &["Run"])]),
            i("XIC", &["Stop_OK"]),
            i("OTE", &["Run"]),
        ]);
        assert_eq!(
            node_text(&rung),
            "[XIC(Start),XIC(Run)] XIC(Stop_OK) OTE(Run)"
        );
    }

    #[test]
    fn empty_legs_and_empty_operands() {
        let rung = Node::series(vec![
            i("XIC", &["a"]),
            Node::parallel(vec![
                Node::wire(),
                Node::series(vec![i("XIC", &["b"]), i("XIO", &["c"])]),
            ]),
            i("GSV", &["WALLCLOCKTIME", "", "DateTime", "x"]),
            i("NOP", &[]),
        ]);
        assert_eq!(
            node_text(&rung),
            "XIC(a) [,XIC(b) XIO(c)] GSV(WALLCLOCKTIME,,DateTime,x) NOP()"
        );
    }

    #[test]
    fn nested_series_is_flattened_and_nothing_else() {
        let nested = Node::series(vec![
            Node::series(vec![i("A", &[]), i("B", &[])]),
            i("C", &[]),
        ]);
        let flat = Node::series(vec![i("A", &[]), i("B", &[]), i("C", &[])]);
        assert_eq!(node_text(&nested), node_text(&flat));
        assert_eq!(node_text(&nested.normalized()), node_text(&nested));
        let one = Node::parallel(vec![
            Node::parallel(vec![i("A", &[]), i("B", &[])]),
            i("C", &[]),
        ]);
        assert_eq!(node_text(&one), "[[A(),B()],C()]");
    }

    #[test]
    fn pins_instances_attrs_and_sub_rungs() {
        let ton = Instruction::new("TON")
            .with_instance("RunTimer")
            .with_attr("time_type", "Time")
            .with_operand(Operand::input("PT", "T#5s"))
            .with_operand(Operand::output("Q", "AtSpeed"))
            .with_operand(Operand::output("ET", ""));
        assert_eq!(
            node_text(&ton.into()),
            "TON@RunTimer{time_type=Time}(PT:=T#5s,Q=>AtSpeed,ET=>)"
        );
        let rs = Instruction::new("Rs")
            .with_operand(Operand::power("s1", i("Contact", &["a"])))
            .with_operand(Operand::input("r", "b").with_negated(true))
            .with_operand(Operand {
                direction: Direction::Output,
                value: OperandValue::Text("q".into()),
                ..Operand::default()
            });
        assert_eq!(node_text(&rs.into()), "Rs(s1:=<Contact(a)>,r:=!b,=>q)");
    }

    #[test]
    fn iec_modifiers_are_in_the_text() {
        let plain = Instruction::contact("Stop", false, Edge::None);
        let negated = Instruction::contact("Stop", true, Edge::None);
        assert_eq!(node_text(&plain.into()), "contact(Stop)");
        assert_eq!(node_text(&negated.into()), "contact{negated=true}(Stop)");
        let set = Instruction::coil("Run", false, Latch::Set, Edge::Rising);
        assert_eq!(node_text(&set.into()), "coil{edge=rising,latch=set}(Run)");
    }

    #[test]
    fn drawing_information_is_not_in_the_text() {
        let mut a = Instruction::new("XIO").operand("x");
        let before = node_text(&a.clone().into());
        a.symbol = crate::Symbol::NC_CONTACT;
        a.role = crate::Role::Condition;
        a.operands[0].access = crate::Access::Read;
        a.operands[0].kind = crate::OperandKind::Tag;
        assert_eq!(node_text(&a.into()), before);
    }

    #[test]
    fn alias_uses_the_canonical_mnemonic() {
        let mut moved = Instruction::new("MOVE").operand("a").operand("b");
        moved.canonical = Some("MOV".into());
        let old = Instruction::new("MOV").operand("a").operand("b");
        assert_eq!(node_text(&moved.into()), node_text(&old.into()));
    }

    #[test]
    fn rung_line_leaves_out_number_and_comment() {
        let a = Rung::ladder(3, i("OTE", &["x"])).with_comment("first");
        let b = Rung::ladder(9, i("OTE", &["x"])).with_title("other");
        assert_eq!(rung_line(&a), "OTE(x)");
        assert_eq!(a.fingerprint(), b.fingerprint());
        let mut labelled = a.clone();
        labelled.label = Some("Skip".into());
        labelled.edit_state = Some("I".into());
        assert_eq!(rung_line(&labelled), "edit I label Skip OTE(x)");
        assert_ne!(labelled.fingerprint(), a.fingerprint());
        assert_eq!(rung_line(&Rung::default()), "");
    }

    #[test]
    fn a_name_that_ends_in_a_no_break_space_is_not_the_name_without_it() {
        // U+00A0 and U+3000 are bare in an atom and white space to Unicode.
        for space in ['\u{a0}', '\u{3000}'] {
            let plain = Rung {
                label: Some("Skip".into()),
                ..Rung::default()
            };
            let spaced = Rung {
                label: Some(format!("Skip{space}")),
                ..Rung::default()
            };
            assert_eq!(rung_line(&plain), "label Skip");
            assert_eq!(rung_line(&spaced), format!("label Skip{space}"));
            assert_ne!(plain.fingerprint(), spaced.fingerprint());

            let project = |revision: &str, run: &str| {
                let mut project = Project::default();
                project.controller.name = "C".into();
                project.controller.revision = Some(revision.into());
                let mut task = Task {
                    name: "T".into(),
                    ..Task::default()
                };
                task.programs.push(run.into());
                project.controller.tasks.push(task);
                project
            };
            let base = project_text(&project("1", "Main"));
            assert_ne!(base, project_text(&project(&format!("1{space}"), "Main")));
            assert_ne!(base, project_text(&project("1", &format!("Main{space}"))));
            assert!(project_text(&project("1", &format!("Main{space}")))
                .contains(&format!("  run Main{space}\n")));
        }
    }

    #[test]
    fn text_and_opaque_rungs_are_one_line() {
        let text = Rung {
            content: RungContent::Text {
                language: Language::StructuredText,
                lines: vec!["#a := 1;  ".into(), "#b := 2;\r\n#c := 3;".into()],
            },
            ..Rung::default()
        };
        assert_eq!(rung_line(&text), "text st `#a := 1;\\n#b := 2;\\n#c := 3;`");
        let opaque = Rung::opaque(
            1,
            OpaqueBlock::new(
                "Graph",
                OpaqueReason::NotSeriesParallel,
                "n1 contact a\r\nn2 coil b <- n1\r\n",
            ),
        );
        assert_eq!(
            rung_line(&opaque),
            "opaque Graph not-series-parallel `n1 contact a\\nn2 coil b <- n1`"
        );
    }

    #[test]
    fn routine_text_forms() {
        let mut ladder =
            Routine::ladder("R", vec![Rung::ladder(0, i("NOP", &[])), Rung::default()]);
        ladder.safety = true;
        assert_eq!(
            routine_text(&ladder),
            "logic ladder safety\nrung NOP()\nrung\n"
        );
        let st = Routine::structured_text("S", "IF a THEN\r\n\r\n    b := 1;\t\r\nEND_IF;\r\n");
        assert_eq!(
            routine_text(&st),
            "logic st\ntext\n| IF a THEN\n|\n|     b := 1;\n| END_IF;\n"
        );
        let fbd = Routine::opaque(
            "F",
            Language::FunctionBlock,
            OpaqueBlock::new("FBD", OpaqueReason::Unsupported, "<Sheet/>"),
        );
        assert_eq!(
            routine_text(&fbd),
            "logic fbd\nopaque FBD unsupported\n| <Sheet/>\n"
        );
        let protected = Routine::opaque(
            "P",
            Language::Ladder,
            OpaqueBlock::new("EncodedData", OpaqueReason::Protected, ""),
        );
        assert_eq!(
            routine_text(&protected),
            "logic ladder\nopaque EncodedData protected\n"
        );
        let empty = Routine {
            name: "E".into(),
            ..Routine::default()
        };
        assert_eq!(routine_text(&empty), "logic ladder\n");
    }

    #[test]
    fn routine_fingerprint_ignores_name_and_description() {
        let a = Routine::ladder("A", vec![Rung::ladder(0, i("NOP", &[]))]);
        let mut b = a.clone();
        b.name = "B".into();
        b.description = Some("words".into());
        b.folder = Some("Folder".into());
        b.signature = Some("ABCD".into());
        assert_eq!(a.fingerprint(), b.fingerprint());
        b.safety = true;
        assert_ne!(a.fingerprint(), b.fingerprint());
    }

    #[test]
    fn interface_tags_keep_order_and_the_rest_are_sorted() {
        let tags = vec![
            Tag::new("zeta", "BOOL"),
            Tag::new("Out", "BOOL").with_usage(TagUsage::Output),
            Tag::new("alpha", "BOOL"),
            Tag::new("In", "BOOL").with_usage(TagUsage::Input),
        ];
        let names: Vec<&str> = ordered_tags(&tags)
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(names, vec!["Out", "In", "alpha", "zeta"]);
    }
}
