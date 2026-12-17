//! Finding tag references in text by token, never by substring.
//!
//! Two layers. [`Lexer`] cuts a line into tokens: tag paths, the few
//! operators that matter, and everything else. [`TextScanner`] reads the
//! tokens of structured text and says how each path is used: read, written,
//! called, or not a tag at all (a keyword, a formal parameter name).
//!
//! The same lexer reads ladder operands, so `Timer1.DN` and
//! `Recipe[Step].Speed` are taken apart the same way everywhere.
//!
//! Nothing here recurses without a bound or slices a string anywhere but at a
//! position it has just checked, so hostile text gives odd tokens, not a panic.

use crate::names::{fold, is_keyword};
use rung_model::Convention;

/// How far ahead the `]` of an array index is looked for. Index expressions
/// are short; the cap keeps a line of unclosed brackets from costing the
/// square of its length.
const MAX_INDEX_BYTES: usize = 1024;
/// How many open parentheses are tracked before the rest are ignored.
const MAX_FRAMES: usize = 256;

/// What the text may contain, by vendor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Dialect {
    /// Logix: `Local:1:O.Data` module tags, `\Program.Tag`, and `JSR`, `GSV`
    /// and `SSV` written as calls in structured text.
    pub logix: bool,
    /// Siemens: `"Global name"`, `#local`, `REGION` title lines.
    pub siemens: bool,
    /// The text is source code with comments, not a ladder operand.
    pub comments: bool,
}

impl Dialect {
    /// Ladder operands of this vendor.
    pub(crate) fn operands(convention: Convention) -> Self {
        Self {
            logix: convention == Convention::Rockwell,
            siemens: convention == Convention::Siemens,
            comments: false,
        }
    }

    /// Source text of this vendor.
    pub(crate) fn source(convention: Convention) -> Self {
        Self {
            comments: true,
            ..Self::operands(convention)
        }
    }
}

/// A tag reference found in text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PathTok<'a> {
    /// The whole reference as written.
    pub text: &'a str,
    /// The program of a Logix `\Program.Tag` reference.
    pub program: Option<&'a str>,
    /// Written with the Siemens `#`: a block-local name.
    pub local: bool,
    /// The base name was written in quotes: a Siemens global name.
    pub quoted: bool,
    /// An IEC direct address (`%IX0.0`); `base` is the whole text.
    pub address: bool,
    /// The first name of the path, without `#` or quotes.
    pub base: &'a str,
    /// The name after the first dot, when the path has one.
    pub member: Option<&'a str>,
    /// The text between each pair of square brackets.
    pub indexes: Vec<&'a str>,
    /// Nothing follows the base name: no member, bit, index or `^`.
    pub plain: bool,
    /// What is written after the base name (`.DN`, `[3].Speed`).
    pub after_base: &'a str,
    /// What is written after the first member; empty without one.
    pub after_member: &'a str,
    /// Where the reference starts in the line it was read from, in bytes.
    pub at: usize,
}

impl PathTok<'_> {
    /// True when the path is a bare name with no vendor marking.
    pub(crate) fn is_simple(&self) -> bool {
        self.plain && !self.local && !self.quoted && !self.address && self.program.is_none()
    }

    /// True when the path can be the name of a formal parameter in a call:
    /// a bare name, or one in quotes, which is how TIA Portal writes a
    /// parameter whose name is also a keyword or a global name
    /// (`"TimerStart"(Timer_Nr := #Nr, "Time" := #Value)`).
    fn names_a_formal(&self) -> bool {
        self.plain && !self.local && !self.address && self.program.is_none()
    }
}

/// One token of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Tok<'a> {
    Path(PathTok<'a>),
    /// `:=` or the Logix `[:=]`.
    Assign,
    /// `=>`.
    Arrow,
    Open,
    Close,
    Comma,
    Semi,
    /// A number, as written.
    Number(&'a str),
    /// Anything else: an operator, a string.
    Other,
}

/// Cuts lines into tokens, remembering an open block comment between lines.
#[derive(Debug, Clone)]
pub(crate) struct Lexer {
    dialect: Dialect,
    /// The terminator of the block comment the previous line left open.
    open_comment: Option<&'static str>,
}

impl Lexer {
    pub(crate) fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            open_comment: None,
        }
    }

    /// The tokens of one line.
    pub(crate) fn line<'a>(&mut self, line: &'a str) -> Vec<Tok<'a>> {
        let bytes = line.as_bytes();
        let mut tokens = Vec::new();
        let mut i = 0;
        if self.open_comment.is_none()
            && self.dialect.siemens
            && self.dialect.comments
            && is_region_title(line)
        {
            return tokens;
        }
        while i < bytes.len() {
            if let Some(terminator) = self.open_comment {
                match line.get(i..).and_then(|rest| rest.find(terminator)) {
                    Some(at) => {
                        i = i.saturating_add(at).saturating_add(terminator.len());
                        self.open_comment = None;
                        continue;
                    }
                    None => return tokens,
                }
            }
            let byte = bytes[i];
            let next = bytes.get(i + 1).copied();
            if byte.is_ascii_whitespace() {
                i += 1;
                continue;
            }
            if self.dialect.comments {
                match (byte, next) {
                    (b'/', Some(b'/')) => return tokens,
                    (b'(', Some(b'*')) => {
                        self.open_comment = Some("*)");
                        i += 2;
                        continue;
                    }
                    (b'/', Some(b'*')) => {
                        self.open_comment = Some("*/");
                        i += 2;
                        continue;
                    }
                    _ => {}
                }
            }
            let token = match byte {
                b'\'' => {
                    i = skip_string(line, i, '\'');
                    Tok::Other
                }
                b'"' if !self.dialect.siemens => {
                    i = skip_string(line, i, '"');
                    Tok::Other
                }
                b'0'..=b'9' => {
                    let start = i;
                    i = skip_number(bytes, i);
                    Tok::Number(line.get(start..i).unwrap_or(""))
                }
                b':' if next == Some(b'=') => {
                    i += 2;
                    Tok::Assign
                }
                b'[' if line.get(i..).is_some_and(|rest| rest.starts_with("[:=]")) => {
                    i += 4;
                    Tok::Assign
                }
                b'=' if next == Some(b'>') => {
                    i += 2;
                    Tok::Arrow
                }
                b'(' => {
                    i += 1;
                    Tok::Open
                }
                b')' => {
                    i += 1;
                    Tok::Close
                }
                b',' => {
                    i += 1;
                    Tok::Comma
                }
                b';' => {
                    i += 1;
                    Tok::Semi
                }
                b'%' => {
                    let end = skip_address(bytes, i);
                    if end > i + 1 {
                        let text = line.get(i..end).unwrap_or("");
                        i = end;
                        Tok::Path(PathTok {
                            text,
                            program: None,
                            local: false,
                            quoted: false,
                            address: true,
                            base: text,
                            member: None,
                            indexes: Vec::new(),
                            plain: true,
                            after_base: "",
                            after_member: "",
                            at: i - text.len(),
                        })
                    } else {
                        i += 1;
                        Tok::Other
                    }
                }
                _ => match self.path_or_literal(line, i) {
                    Some((token, end)) if end > i => {
                        i = end;
                        token
                    }
                    _ => {
                        i += char_len(line, i);
                        Tok::Other
                    }
                },
            };
            if token != Tok::Other || tokens.last() != Some(&Tok::Other) {
                tokens.push(token);
            }
        }
        tokens
    }

    /// A path, or a typed literal such as `T#5s`, starting at `i`.
    fn path_or_literal<'a>(&self, line: &'a str, i: usize) -> Option<(Tok<'a>, usize)> {
        let bytes = line.as_bytes();
        let name_end = ident_end(line, i);
        if name_end > i && bytes.get(name_end) == Some(&b'#') {
            return Some((Tok::Other, skip_typed_literal(bytes, name_end)));
        }
        let (path, end) = scan_path(line, i, self.dialect)?;
        Some((Tok::Path(path), end))
    }
}

/// True for an SCL `REGION <free text>` line. The text after the word is a
/// title, not code.
fn is_region_title(line: &str) -> bool {
    let trimmed = line.trim_start();
    let Some(word) = trimmed.get(..6) else {
        return false;
    };
    word.eq_ignore_ascii_case("region")
        && trimmed
            .get(6..)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// Byte length of the character at `i`, at least 1.
fn char_len(line: &str, i: usize) -> usize {
    line.get(i..)
        .and_then(|rest| rest.chars().next())
        .map_or(1, char::len_utf8)
}

/// End of the string literal that opens at `i`. `$` escapes the next
/// character, as in IEC and Logix strings. An unterminated string ends with
/// the line.
fn skip_string(line: &str, i: usize, quote: char) -> usize {
    let Some(rest) = line.get(i + 1..) else {
        return line.len();
    };
    let mut escaped = false;
    for (offset, c) in rest.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '$' {
            escaped = true;
        } else if c == quote {
            return i + 1 + offset + c.len_utf8();
        }
    }
    line.len()
}

/// End of a number: digits, a radix (`16#FF`), a fraction, an exponent.
fn skip_number(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    let mut radix = false;
    while let Some(&byte) = bytes.get(i) {
        let more = match byte {
            b'#' => {
                radix = true;
                true
            }
            b'.' => bytes.get(i + 1).is_some_and(u8::is_ascii_digit),
            b'+' | b'-' => {
                !radix
                    && i > start
                    && matches!(bytes[i - 1], b'e' | b'E')
                    && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)
            }
            _ => byte.is_ascii_alphanumeric() || byte == b'_',
        };
        if !more {
            break;
        }
        i += 1;
    }
    i
}

/// End of a typed literal whose `#` is at `hash`: `T#1h30m`, `D#2026-11-30`,
/// `TOD#12:30:00`, `INT#16#FF`.
fn skip_typed_literal(bytes: &[u8], hash: usize) -> usize {
    let mut i = hash + 1;
    while let Some(&byte) = bytes.get(i) {
        let digit_follows = bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
        let more = match byte {
            b'#' | b'_' => true,
            b'.' | b':' => digit_follows,
            b'+' | b'-' => digit_follows && (bytes[i - 1] == b'#' || bytes[i - 1].is_ascii_digit()),
            _ => byte.is_ascii_alphanumeric(),
        };
        if !more {
            break;
        }
        i += 1;
    }
    i
}

/// End of an IEC direct address (`%IX0.0`, `%MW10`, `%Q*`).
fn skip_address(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while let Some(&byte) = bytes.get(i) {
        let more = byte.is_ascii_alphanumeric()
            || byte == b'*'
            || (byte == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit));
        if !more {
            break;
        }
        i += 1;
    }
    i
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// End of the identifier that starts at `i`; `i` itself when there is none.
fn ident_end(line: &str, i: usize) -> usize {
    let Some(rest) = line.get(i..) else { return i };
    if !rest.chars().next().is_some_and(is_ident_start) {
        return i;
    }
    segment_end(line, i)
}

/// End of a run of identifier characters starting at `i` (a digit may lead:
/// a bit number, the slot in `Local:1:O`).
fn segment_end(line: &str, i: usize) -> usize {
    let Some(rest) = line.get(i..) else { return i };
    for (offset, c) in rest.char_indices() {
        if !is_ident_char(c) {
            return i + offset;
        }
    }
    line.len()
}

/// Position just after the quote that closes the one at `i`.
fn quote_end(line: &str, i: usize) -> Option<usize> {
    let rest = line.get(i + 1..)?;
    rest.find('"').map(|at| i + 1 + at + 1)
}

/// Position of the `]` that closes the `[` at `i`.
fn bracket_close(bytes: &[u8], i: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (offset, &byte) in bytes.get(i..)?.iter().take(MAX_INDEX_BYTES).enumerate() {
        match byte {
            b'[' => depth += 1,
            b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i + offset);
                }
            }
            _ => {}
        }
    }
    None
}

/// Reads one tag path starting at `i`: an optional `\Program.` or `#`, a
/// base name, then any number of `.member`, `.bit`, `[index]`, `.[bit index]`
/// and `^`. Returns the path and where it ends.
fn scan_path(line: &str, start: usize, dialect: Dialect) -> Option<(PathTok<'_>, usize)> {
    let bytes = line.as_bytes();
    let mut i = start;
    let mut program = None;
    let mut local = false;
    if dialect.logix && bytes.get(i) == Some(&b'\\') {
        let end = ident_end(line, i + 1);
        if end == i + 1 || bytes.get(end) != Some(&b'.') {
            return None;
        }
        program = line.get(i + 1..end);
        i = end + 1;
    } else if dialect.siemens && bytes.get(i) == Some(&b'#') {
        local = true;
        i += 1;
    }

    let quoted = dialect.siemens && bytes.get(i) == Some(&b'"');
    let (base, mut end) = if quoted {
        let close = quote_end(line, i)?;
        (line.get(i + 1..close - 1)?, close)
    } else {
        let mut end = ident_end(line, i);
        if end == i {
            return None;
        }
        // Logix module tags: Local:1:O, Rack3:I.
        while dialect.logix
            && bytes.get(end) == Some(&b':')
            && line
                .get(end + 1..)
                .and_then(|rest| rest.chars().next())
                .is_some_and(is_ident_char)
        {
            end = segment_end(line, end + 1);
        }
        (line.get(i..end)?, end)
    };
    if base.is_empty() {
        return None;
    }

    let base_end = end;
    let mut member = None;
    let mut member_end = None;
    let mut first = true;
    let mut indexes = Vec::new();
    loop {
        match bytes.get(end) {
            Some(b'.') => {
                let after = end + 1;
                match bytes.get(after) {
                    Some(b'"') if dialect.siemens => {
                        let Some(close) = quote_end(line, after) else {
                            break;
                        };
                        if first {
                            member = line.get(after + 1..close - 1);
                            member_end = Some(close);
                        }
                        end = close;
                    }
                    Some(b'[') => {
                        let Some(close) = bracket_close(bytes, after) else {
                            break;
                        };
                        indexes.push(line.get(after + 1..close).unwrap_or(""));
                        end = close + 1;
                    }
                    _ => {
                        let segment = segment_end(line, after);
                        if segment == after {
                            break;
                        }
                        if first {
                            member = line.get(after..segment);
                            member_end = Some(segment);
                        }
                        end = segment;
                    }
                }
            }
            Some(b'[') => {
                let Some(close) = bracket_close(bytes, end) else {
                    break;
                };
                let inner = line.get(end + 1..close).unwrap_or("");
                if inner.trim() == ":=" {
                    break;
                }
                indexes.push(inner);
                end = close + 1;
            }
            Some(b'^') => {
                end += 1;
                continue;
            }
            _ => break,
        }
        first = false;
    }
    let text = line.get(start..end)?;
    let plain = end == base_end;
    Some((
        PathTok {
            text,
            program,
            local,
            quoted,
            address: false,
            base,
            member,
            indexes,
            plain,
            after_base: line.get(base_end..end).unwrap_or(""),
            after_member: member_end
                .and_then(|from| line.get(from..end))
                .unwrap_or(""),
            at: start,
        },
        end,
    ))
}

/// The path that `text` is, when the whole of it is one tag path.
pub(crate) fn single_path(text: &str, dialect: Dialect) -> Option<PathTok<'_>> {
    let trimmed = text.trim();
    let mut lexer = Lexer::new(Dialect {
        comments: false,
        ..dialect
    });
    let mut tokens = lexer.line(trimmed);
    if tokens.len() != 1 {
        return None;
    }
    match tokens.pop() {
        Some(Tok::Path(path)) if path.text.len() == trimmed.len() => Some(path),
        _ => None,
    }
}

/// The path that `text` starts with, for a name someone is still typing
/// (`Timer1.`, `Recipe[`).
pub(crate) fn leading_path(text: &str, dialect: Dialect) -> Option<PathTok<'_>> {
    let trimmed = text.trim();
    let mut lexer = Lexer::new(Dialect {
        comments: false,
        ..dialect
    });
    match lexer.line(trimmed).into_iter().next() {
        Some(Tok::Path(path)) if trimmed.starts_with(path.text) => Some(path),
        _ => None,
    }
}

/// How a path in text is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UseKind {
    /// Its value is read.
    Read,
    /// It is assigned, or connected to an output of a call.
    Write,
    /// It is followed by `(`: a function, a function block instance, a
    /// routine, or a method of an instance.
    Call,
    /// The first argument of a Logix `JSR(...)`: a routine name.
    Routine,
    /// Used, but whether read or written cannot be told from the text (a
    /// parameter of a Logix `JSR`, which may be an input or a return value).
    Unknown,
}

/// A path and its use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Use<'a> {
    pub path: PathTok<'a>,
    pub kind: UseKind,
    /// For a path read between the parentheses of `Name(...)`: the folded
    /// `Name`. Whether such an argument is only read depends on what is
    /// called, which the caller of the scanner may know.
    pub argument_of: Option<String>,
}

/// A formal parameter connected at a call: `IN := Start` or `Q => Done`
/// between the parentheses of `Name(...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Formal {
    /// What is called, as written (`fbValve`, `"Conveyor"`, `THIS^.Belt`).
    /// Empty when it is longer than [`MAX_CALLEE_BYTES`].
    pub callee: String,
    /// The formal parameter's name as written.
    pub name: String,
    /// Connected with `=>`: the caller takes the value.
    pub output: bool,
    /// What is connected, as far as it is written on the same line.
    pub actual: String,
}

/// The longest callee kept for [`Formal::callee`]. Real ones are a name or
/// a short path.
const MAX_CALLEE_BYTES: usize = 256;
/// The longest connected expression kept for [`Formal::actual`].
const MAX_ACTUAL_BYTES: usize = 200;

/// The input count of a Logix `JSR`, its second argument: so many of the
/// parameters after it are copied into the subroutine, and the rest are
/// tags the subroutine's results are copied to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputCount {
    /// Not reached yet.
    NotSeen,
    /// One plain number and nothing else.
    Plain(usize),
    /// A tag, an expression, or a number that is not a plain count.
    NotPlain,
}

/// A plain count has no more digits than this.
const MAX_COUNT_DIGITS: usize = 4;

/// What an open parenthesis belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Frame {
    /// Grouping in an expression.
    Group,
    /// The arguments of a call: the callee's folded name (empty when it is
    /// not a bare name) and the callee as written.
    Call(String, String),
    /// The arguments of a Logix `JSR`, with the argument position and the
    /// input count.
    Jsr(usize, InputCount),
    /// The arguments of a Logix `SBR`: the tags a subroutine receives its
    /// input parameters in, which the call writes.
    Sbr,
    /// The arguments of a Logix `GSV` or `SSV`, with the argument position
    /// and whether the fourth argument is written (`GSV`).
    SystemValue(usize, bool),
}

/// Reads structured text line by line and reports how each path is used.
#[derive(Debug, Clone)]
pub(crate) struct TextScanner {
    dialect: Dialect,
    lexer: Lexer,
    frames: Vec<Frame>,
    /// Parentheses opened beyond [`MAX_FRAMES`], so that closing ones match.
    overflow: usize,
    /// The next path is connected to an output (`Q => Done`).
    write_next: bool,
    /// The formal parameters connected since [`TextScanner::take_formals`].
    formals: Vec<Formal>,
}

impl TextScanner {
    pub(crate) fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            lexer: Lexer::new(dialect),
            frames: Vec::new(),
            overflow: 0,
            write_next: false,
            formals: Vec::new(),
        }
    }

    /// The formal parameters connected on the lines read since the last
    /// call of this function, in order.
    pub(crate) fn take_formals(&mut self) -> Vec<Formal> {
        std::mem::take(&mut self.formals)
    }

    /// Notes `name := actual` or `name => actual` inside a call.
    fn formal(&mut self, line: &str, path: &PathTok<'_>, output: bool) {
        let Some(Frame::Call(_, callee)) = self.frames.last() else {
            return;
        };
        let after = path.at.saturating_add(path.text.len());
        let rest = line.get(after..).unwrap_or("").trim_start();
        let rest = rest.get(2..).unwrap_or("");
        self.formals.push(Formal {
            callee: callee.clone(),
            name: path.base.to_string(),
            output,
            actual: argument_text(rest).to_string(),
        });
    }

    /// The uses on one line, left to right. Array indexes are not opened:
    /// they stay in [`PathTok::indexes`] for the caller.
    pub(crate) fn line<'a>(&mut self, line: &'a str) -> Vec<Use<'a>> {
        let tokens = self.lexer.line(line);
        let mut uses = Vec::new();
        let mut iter = tokens.into_iter().peekable();
        while let Some(token) = iter.next() {
            self.input_count(&token);
            match token {
                Tok::Path(path) => {
                    let write_here = std::mem::take(&mut self.write_next);
                    let folded = fold(path.base);
                    if path.is_simple() && is_keyword(&folded) {
                        continue;
                    }
                    let kind = match iter.peek() {
                        Some(Tok::Open) => UseKind::Call,
                        Some(Tok::Assign) => match self.frames.last() {
                            None => UseKind::Write,
                            // `PT := x` inside a call: the name of a formal
                            // parameter, not a tag.
                            Some(Frame::Group) => UseKind::Read,
                            Some(_) if path.names_a_formal() => {
                                self.formal(line, &path, false);
                                continue;
                            }
                            Some(_) => UseKind::Read,
                        },
                        // `Q => x` inside a call: again a formal parameter.
                        Some(Tok::Arrow) if !self.frames.is_empty() && path.names_a_formal() => {
                            self.formal(line, &path, true);
                            continue;
                        }
                        _ => match self.frames.last() {
                            Some(Frame::Jsr(0, _)) if path.is_simple() => UseKind::Routine,
                            // An input parameter is read and a return
                            // parameter is written; which is which is
                            // known from a plain input count.
                            Some(Frame::Jsr(position, count)) if *position >= 2 => match count {
                                InputCount::Plain(inputs) if *position - 2 < *inputs => {
                                    UseKind::Read
                                }
                                InputCount::Plain(_) => UseKind::Write,
                                InputCount::NotSeen | InputCount::NotPlain => UseKind::Unknown,
                            },
                            Some(Frame::Sbr) => UseKind::Write,
                            Some(Frame::SystemValue(position, _)) if *position < 3 => continue,
                            Some(Frame::SystemValue(3, true)) => UseKind::Write,
                            _ if write_here => UseKind::Write,
                            _ => UseKind::Read,
                        },
                    };
                    let argument_of = match self.frames.last() {
                        Some(Frame::Call(name, _)) if kind == UseKind::Read && !name.is_empty() => {
                            Some(name.clone())
                        }
                        _ => None,
                    };
                    if kind == UseKind::Call {
                        // Consume the parenthesis here so the frame knows its call.
                        iter.next();
                        self.push(self.call_frame(&path, folded));
                    }
                    uses.push(Use {
                        path,
                        kind,
                        argument_of,
                    });
                }
                Tok::Open => self.push(Frame::Group),
                Tok::Close => {
                    if self.overflow > 0 {
                        self.overflow -= 1;
                    } else {
                        self.frames.pop();
                    }
                    self.write_next = false;
                }
                Tok::Comma => {
                    self.write_next = false;
                    match self.frames.last_mut() {
                        Some(Frame::Jsr(position, _)) | Some(Frame::SystemValue(position, _)) => {
                            *position = position.saturating_add(1);
                        }
                        _ => {}
                    }
                }
                Tok::Arrow => self.write_next = !self.frames.is_empty(),
                Tok::Semi => {
                    // A statement never ends inside parentheses; a stray
                    // one must not colour the rest of the routine.
                    self.frames.clear();
                    self.overflow = 0;
                    self.write_next = false;
                }
                Tok::Assign | Tok::Other | Tok::Number(_) => {}
            }
        }
        uses
    }

    /// Notes the input count of the `JSR` being read: its second argument,
    /// when that is one plain number and nothing else.
    fn input_count(&mut self, token: &Tok<'_>) {
        let Some(Frame::Jsr(1, count)) = self.frames.last_mut() else {
            return;
        };
        *count = match token {
            Tok::Comma | Tok::Close | Tok::Semi => return,
            Tok::Number(number)
                if *count == InputCount::NotSeen && number.len() <= MAX_COUNT_DIGITS =>
            {
                number
                    .parse()
                    .map_or(InputCount::NotPlain, InputCount::Plain)
            }
            _ => InputCount::NotPlain,
        };
    }

    fn call_frame(&self, path: &PathTok<'_>, folded: String) -> Frame {
        let written = if path.text.len() <= MAX_CALLEE_BYTES {
            path.text.to_string()
        } else {
            String::new()
        };
        if !path.is_simple() {
            return Frame::Call(String::new(), written);
        }
        if self.dialect.logix {
            match folded.as_str() {
                "jsr" => return Frame::Jsr(0, InputCount::NotSeen),
                "sbr" => return Frame::Sbr,
                "gsv" => return Frame::SystemValue(0, true),
                "ssv" => return Frame::SystemValue(0, false),
                _ => {}
            }
        }
        Frame::Call(folded, written)
    }

    fn push(&mut self, frame: Frame) {
        if self.frames.len() < MAX_FRAMES {
            self.frames.push(frame);
        } else {
            self.overflow = self.overflow.saturating_add(1);
        }
    }
}

/// The start of `text` up to the end of one call argument: a comma or a
/// closing parenthesis outside any brackets, a `;`, a comment, or the end
/// of the line. Cut at [`MAX_ACTUAL_BYTES`].
fn argument_text(text: &str) -> &str {
    let mut depth = 0usize;
    let mut quote = None;
    let mut end = text.len();
    let mut previous = '\0';
    for (at, c) in text.char_indices() {
        if at >= MAX_ACTUAL_BYTES {
            end = at;
            break;
        }
        match quote {
            Some(open) => {
                if c == open && previous != '$' {
                    quote = None;
                }
            }
            None => match c {
                '\'' => quote = Some(c),
                '(' | '[' => depth += 1,
                ')' | ']' if depth > 0 => depth -= 1,
                ',' if depth > 0 => {}
                ')' | ',' | ';' => {
                    end = at;
                    break;
                }
                '/' if previous == '/' => {
                    end = at - 1;
                    break;
                }
                '*' if previous == '(' => {
                    end = at - 1;
                    break;
                }
                _ => {}
            },
        }
        previous = c;
    }
    text.get(..end).unwrap_or("").trim()
}

/// The uses in an expression: a `CMP` or `CPT` operand, or what stands
/// between the square brackets of an array index. Every path is read; a name
/// followed by `(` is a call. Array indexes are not opened.
pub(crate) fn expression_uses(text: &str, dialect: Dialect) -> Vec<Use<'_>> {
    let mut out = Vec::new();
    let mut lexer = Lexer::new(Dialect {
        comments: false,
        ..dialect
    });
    let tokens = lexer.line(text);
    let mut iter = tokens.into_iter().peekable();
    while let Some(token) = iter.next() {
        let Tok::Path(path) = token else { continue };
        if path.is_simple() && is_keyword(&fold(path.base)) {
            continue;
        }
        let kind = if iter.peek() == Some(&Tok::Open) {
            UseKind::Call
        } else {
            UseKind::Read
        };
        out.push(Use {
            path,
            kind,
            argument_of: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGIX: Dialect = Dialect {
        logix: true,
        siemens: false,
        comments: true,
    };
    const IEC: Dialect = Dialect {
        logix: false,
        siemens: false,
        comments: true,
    };
    const SCL: Dialect = Dialect {
        logix: false,
        siemens: true,
        comments: true,
    };

    fn uses(dialect: Dialect, lines: &[&str]) -> Vec<(String, UseKind)> {
        let mut scanner = TextScanner::new(dialect);
        let mut out = Vec::new();
        for line in lines {
            for u in scanner.line(line) {
                out.push((u.path.text.to_string(), u.kind));
            }
        }
        out
    }

    fn pairs(list: &[(&str, UseKind)]) -> Vec<(String, UseKind)> {
        list.iter()
            .map(|(text, kind)| (text.to_string(), *kind))
            .collect()
    }

    use UseKind::{Call, Read, Routine, Unknown, Write};

    #[test]
    fn paths_are_taken_apart() {
        let path = single_path("Motor1_StartDelay.DN", LOGIX).unwrap();
        assert_eq!((path.base, path.member), ("Motor1_StartDelay", Some("DN")));
        assert!(!path.is_simple());

        let module = single_path("Local:1:O.Data[2].3", LOGIX).unwrap();
        assert_eq!((module.base, module.member), ("Local:1:O", Some("Data")));
        assert_eq!(module.indexes, vec!["2"]);

        let scoped = single_path("\\Mixer.Speed.Value", LOGIX).unwrap();
        assert_eq!(
            (scoped.program, scoped.base, scoped.member),
            (Some("Mixer"), "Speed", Some("Value"))
        );

        let indirect = single_path("Flags.[BitIndex]", LOGIX).unwrap();
        assert_eq!((indirect.base, indirect.member), ("Flags", None));
        assert_eq!(indirect.indexes, vec!["BitIndex"]);

        let nested = single_path("Recipe[Step[Line]].Speed", LOGIX).unwrap();
        assert_eq!(nested.indexes, vec!["Step[Line]"]);

        let global = single_path("\"HMI DB\".Start", SCL).unwrap();
        assert_eq!(
            (global.base, global.member, global.quoted),
            ("HMI DB", Some("Start"), true)
        );

        let local = single_path("#run.\"odd name\"", SCL).unwrap();
        assert_eq!(
            (local.base, local.member, local.local),
            ("run", Some("odd name"), true)
        );

        let pointer = single_path("pMotor^.Running", IEC).unwrap();
        assert_eq!((pointer.base, pointer.member), ("pMotor", Some("Running")));

        let address = single_path("%IX0.3", IEC).unwrap();
        assert!(address.address);
        assert_eq!(address.base, "%IX0.3");
    }

    #[test]
    fn things_that_are_not_one_path() {
        for text in [
            "", "5", "16#FF", "T#5s", "'text'", "a + b", "ABS(x)", "?", "1.5e-3", "-3", "a b",
        ] {
            assert!(single_path(text, LOGIX).is_none(), "{text}");
        }
        // In IEC text a double quote opens a string; in Siemens text a name.
        assert!(single_path("\"words\"", IEC).is_none());
        assert!(single_path("\"words\"", SCL).is_some());
        // A colon only joins a Logix module tag.
        assert!(single_path("Local:1:I", IEC).is_none());
    }

    #[test]
    fn assignment_and_reads() {
        assert_eq!(
            uses(IEC, &["Motor := Start AND NOT Stop; // Motor := Wrong"]),
            pairs(&[("Motor", Write), ("Start", Read), ("Stop", Read)])
        );
        assert_eq!(
            uses(
                IEC,
                &["IF Level > 16#10 THEN", "  Pump.Run := TRUE;", "END_IF;"]
            ),
            pairs(&[("Level", Read), ("Pump.Run", Write)])
        );
    }

    #[test]
    fn tokens_not_substrings() {
        // Motor1 is not Motor, and Motor inside a string or comment is not a use.
        assert_eq!(
            uses(
                IEC,
                &["Motor1 := Motor_Old; msg := 'Motor'; (* Motor *) x := Motor;"]
            ),
            pairs(&[
                ("Motor1", Write),
                ("Motor_Old", Read),
                ("msg", Write),
                ("x", Write),
                ("Motor", Read)
            ])
        );
    }

    #[test]
    fn block_comments_span_lines() {
        assert_eq!(
            uses(
                IEC,
                &[
                    "a := 1; (* b := 2;",
                    "c := 3;",
                    "*) d := e;",
                    "/* f */ g := 1;"
                ]
            ),
            pairs(&[("a", Write), ("d", Write), ("e", Read), ("g", Write)])
        );
        // An unterminated comment swallows the rest and nothing panics.
        assert_eq!(uses(IEC, &["(* never closed", "a := b;"]), pairs(&[]));
    }

    #[test]
    fn calls_and_formal_parameters() {
        assert_eq!(
            uses(
                IEC,
                &["RunTimer(IN := Start, PT := T#5s, Q => Done, ET => Elapsed.Value);"]
            ),
            pairs(&[
                ("RunTimer", Call),
                ("Start", Read),
                ("Done", Write),
                ("Elapsed.Value", Write)
            ])
        );
        // The call spans lines; the formal names are still not tags.
        assert_eq!(
            uses(
                IEC,
                &["fb(", "  IN := (a AND b),", "  Q => c", ");", "d := e;"]
            ),
            pairs(&[
                ("fb", Call),
                ("a", Read),
                ("b", Read),
                ("c", Write),
                ("d", Write),
                ("e", Read)
            ])
        );
        assert_eq!(
            uses(IEC, &["y := LIMIT(0, Speed, Max) + inst.Method(x);"]),
            pairs(&[
                ("y", Write),
                ("LIMIT", Call),
                ("Speed", Read),
                ("Max", Read),
                ("inst.Method", Call),
                ("x", Read)
            ])
        );
    }

    #[test]
    fn formal_parameters_are_kept_with_what_is_connected() {
        let mut scanner = TextScanner::new(IEC);
        scanner.line("fbValve(bEnable := bEstopOk AND (a OR b), bOpened => bOpen); // done");
        scanner.line("GVL.fb[2](");
        scanner.line("  IN := LIMIT(0, x, 9),");
        scanner.line("  Q => y);");
        scanner.line("z := 1;");
        let formals: Vec<(String, String, bool, String)> = scanner
            .take_formals()
            .into_iter()
            .map(|f| (f.callee, f.name, f.output, f.actual))
            .collect();
        let expected = [
            ("fbValve", "bEnable", false, "bEstopOk AND (a OR b)"),
            ("fbValve", "bOpened", true, "bOpen"),
            ("GVL.fb[2]", "IN", false, "LIMIT(0, x, 9)"),
            ("GVL.fb[2]", "Q", true, "y"),
        ];
        assert_eq!(formals.len(), expected.len());
        for (found, (callee, name, output, actual)) in formals.iter().zip(expected) {
            assert_eq!(
                (
                    found.0.as_str(),
                    found.1.as_str(),
                    found.2,
                    found.3.as_str()
                ),
                (callee, name, output, actual)
            );
        }
        assert!(scanner.take_formals().is_empty());
        assert_eq!(argument_text("'a,b$'c', d"), "'a,b$'c'");
        assert_eq!(argument_text("x (* why *), y"), "x");
        assert_eq!(argument_text(&"é".repeat(500)).len(), 200);
    }

    #[test]
    fn a_formal_parameter_in_quotes_is_not_a_use_of_a_tag() {
        let siemens = Dialect::source(Convention::Siemens);
        let mut scanner = TextScanner::new(siemens);
        let mut found = Vec::new();
        for line in [
            "\"TimerStart\"(Timer_Nr := #TimerNr,",
            "    \"Time\" := \"Timer_values_DB\".timer_value[#TimerNr]);",
            "\"K1\" := \"Ready\";",
        ] {
            found.extend(
                scanner
                    .line(line)
                    .into_iter()
                    .map(|u| (u.path.text.to_string(), u.kind)),
            );
        }
        assert_eq!(
            found,
            pairs(&[
                ("\"TimerStart\"", Call),
                ("#TimerNr", Read),
                ("\"Timer_values_DB\".timer_value[#TimerNr]", Read),
                // Outside a call a name in quotes is a global tag.
                ("\"K1\"", Write),
                ("\"Ready\"", Read),
            ])
        );
        let formals: Vec<(String, String)> = scanner
            .take_formals()
            .into_iter()
            .map(|f| (f.callee, f.name))
            .collect();
        assert_eq!(
            formals,
            [
                ("\"TimerStart\"".to_string(), "Timer_Nr".to_string()),
                ("\"TimerStart\"".to_string(), "Time".to_string())
            ]
        );
    }

    #[test]
    fn a_stray_parenthesis_does_not_colour_the_next_statement() {
        assert_eq!(
            uses(IEC, &["x := (a + b;", "y := c;"]),
            pairs(&[
                ("x", Write),
                ("a", Read),
                ("b", Read),
                ("y", Write),
                ("c", Read)
            ])
        );
        let deep = "(".repeat(5000) + "a" + &")".repeat(5000) + "; b := c;";
        assert_eq!(
            uses(IEC, &[deep.as_str()]),
            pairs(&[("a", Read), ("b", Write), ("c", Read)])
        );
    }

    #[test]
    fn for_loops_and_case_labels() {
        assert_eq!(
            uses(
                IEC,
                &[
                    "FOR i := 0 TO Count - 1 DO",
                    "  Total := Total + Values[i];",
                    "END_FOR;"
                ]
            ),
            pairs(&[
                ("i", Write),
                ("Count", Read),
                ("Total", Write),
                ("Total", Read),
                ("Values[i]", Read)
            ])
        );
        assert_eq!(
            uses(IEC, &["CASE State OF", "  1..3: Out := 1;", "END_CASE;"]),
            pairs(&[("State", Read), ("Out", Write)])
        );
    }

    #[test]
    fn literals_are_not_tags() {
        assert_eq!(
            uses(
                IEC,
                &["t := T#1h30m; d := D#2026-11-30; n := INT#16#FF + 2#1010 + 1.5E-3; s := \"wide\"; q := 'it$'s';"]
            ),
            pairs(&[("t", Write), ("d", Write), ("n", Write), ("s", Write), ("q", Write)])
        );
        assert_eq!(
            uses(IEC, &["x := T#5s-y;"]),
            pairs(&[("x", Write), ("y", Read)])
        );
    }

    #[test]
    fn logix_text() {
        assert_eq!(
            uses(LOGIX, &["JSR(Motor_Control, 1, Speed, Result);"]),
            pairs(&[
                ("JSR", Call),
                ("Motor_Control", Routine),
                ("Speed", Read),
                ("Result", Write)
            ])
        );
        // The input count says which parameters go in and which come back.
        let parameters = |line: &str| -> Vec<UseKind> {
            uses(LOGIX, &[line])
                .into_iter()
                .skip(2)
                .map(|(_, kind)| kind)
                .collect()
        };
        assert_eq!(
            parameters("JSR(Sub, 2, A, B[n], C, D);"),
            vec![Read, Read, Write, Write]
        );
        assert_eq!(parameters("JSR(Sub, 0, A);"), vec![Write]);
        assert_eq!(parameters("JSR(Sub, 9, A);"), vec![Read]);
        // A count that is not one plain number leaves them unknown.
        assert_eq!(parameters("JSR(Sub, 1 + 1, A, B);"), vec![Unknown, Unknown]);
        assert_eq!(parameters("JSR(Sub, 16#1, A);"), vec![Unknown]);
        // A subroutine's input parameters are written by the call.
        assert_eq!(
            uses(LOGIX, &["SBR(In_A, In_B);"]),
            pairs(&[("SBR", Call), ("In_A", Write), ("In_B", Write)])
        );
        assert_eq!(
            uses(
                LOGIX,
                &[
                    "GSV(WallClockTime, , LocalDateTime, Now[0]);",
                    "SSV(Task, MainTask, Rate, NewRate);"
                ]
            ),
            pairs(&[
                ("GSV", Call),
                ("Now[0]", Write),
                ("SSV", Call),
                ("NewRate", Read)
            ])
        );
        assert_eq!(
            uses(LOGIX, &["Local:2:O.Data.0 [:=] \\Mixer.Run;"]),
            pairs(&[("Local:2:O.Data.0", Write), ("\\Mixer.Run", Read)])
        );
    }

    #[test]
    fn siemens_text() {
        assert_eq!(
            uses(
                SCL,
                &[
                    "REGION Start the motor and friends",
                    "#run := \"HMI_DB\".Start AND NOT #stop;",
                    "END_REGION"
                ]
            ),
            pairs(&[("#run", Write), ("\"HMI_DB\".Start", Read), ("#stop", Read)])
        );
        assert_eq!(
            uses(SCL, &["\"Conveyor\"(speed := #sp, running => #ok);"]),
            pairs(&[("\"Conveyor\"", Call), ("#sp", Read), ("#ok", Write)])
        );
    }

    #[test]
    fn expressions() {
        let found: Vec<(String, UseKind)> =
            expression_uses("ABS(Speed - Setpoint[Zone]) > Band.High", LOGIX)
                .into_iter()
                .map(|u| (u.path.text.to_string(), u.kind))
                .collect();
        assert_eq!(
            found,
            pairs(&[
                ("ABS", Call),
                ("Speed", Read),
                ("Setpoint[Zone]", Read),
                ("Band.High", Read)
            ])
        );
    }

    #[test]
    fn hostile_text_gives_tokens_not_panics() {
        let nested = "a".to_string() + &"[a".repeat(5_000);
        let closed = "a".to_string() + &"[a".repeat(2_000) + &"]".repeat(2_000);
        let samples = [
            "\u{0}\u{1}\u{7f}",
            "'unterminated $",
            "\"unterminated",
            "#",
            "\\",
            "\\.",
            "%",
            "a.",
            "a..b",
            "a[",
            "a]",
            "a.[",
            ":=",
            "=>",
            "[:=]",
            "é := ü.ß[ö];",
            "$'é",
            "x := 'é$",
            "1e",
            "1e+",
            "T#",
            "T#-",
            "ａ := ｂ;",
            nested.as_str(),
            closed.as_str(),
        ];
        for dialect in [LOGIX, IEC, SCL] {
            for sample in samples {
                let mut scanner = TextScanner::new(dialect);
                let _ = scanner.line(sample);
                let _ = single_path(sample, dialect);
                let _ = expression_uses(sample, dialect);
            }
        }
        assert_eq!(
            uses(IEC, &["é := ü.ß[ö];"]),
            pairs(&[("é", Write), ("ü.ß[ö]", Read)])
        );
    }
}
