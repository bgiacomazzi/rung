//! A text form of a stored object, for content that is kept and compared
//! but not drawn.
//!
//! One line per value that says something: its path of field names and the
//! value. Identifiers the editor generates (`Id`, GUIDs) and empty values
//! are left out. The text is the same for the same stored content; whether
//! two saves of unchanged logic store the same content is not known for
//! every editor, and the diagnostics say so.

use crate::value::{Object, Value};
use crate::wire::Allowance;

/// Most lines of one dump. A chart of thousands of elements is cut here,
/// with a last line saying so.
const MAX_LINES: usize = 20_000;

/// Longest path of field names followed.
const MAX_PATH: usize = 8_000;

/// The lines written so far. Each is taken from the project's allowance
/// before it is kept; when that is spent nothing more is written, and the
/// caller refuses the project.
struct Lines<'a> {
    lines: Vec<String>,
    allowance: &'a Allowance,
}

impl Lines<'_> {
    fn is_full(&self) -> bool {
        self.lines.len() >= MAX_LINES || self.allowance.is_spent()
    }

    fn push(&mut self, path: &str, value: std::fmt::Arguments<'_>) {
        let line = format!("{path} = {value}");
        if self.allowance.take(line.len()) {
            self.lines.push(line);
        }
    }
}

pub(crate) fn text(object: &Object, allowance: &Allowance) -> String {
    let mut lines = Lines {
        lines: Vec::new(),
        allowance,
    };
    walk_object(object, "", &mut lines);
    let mut lines = lines.lines;
    if lines.len() >= MAX_LINES {
        lines.truncate(MAX_LINES);
        lines.push("... (cut)".to_string());
    }
    lines.join("\n")
}

fn generated(name: &str) -> bool {
    name == "Id"
        || name.ends_with("Guid")
        || name.ends_with("GUID")
        || name == "UniqueIdGenerator"
        || name == "ValidIds"
}

fn walk_object(object: &Object, path: &str, lines: &mut Lines<'_>) {
    for (name, value) in &object.fields {
        // A path too long to follow is not built either.
        if generated(name) || path.len().saturating_add(name.len()) > MAX_PATH {
            continue;
        }
        let inner = if path.is_empty() {
            name.to_string()
        } else {
            format!("{path}.{name}")
        };
        walk(value, &inner, lines);
    }
}

/// True for a value [`walk`] writes no line for, whatever its path: an
/// empty one, or one with nothing but such values in it. The decoder caps
/// nesting, which bounds the recursion here.
fn writes_nothing(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Text(text) | Value::Named { text, .. } => text.is_empty(),
        Value::Bytes(bytes) => bytes.is_empty(),
        Value::List(items) => items.iter().all(writes_nothing),
        Value::Map(entries) => entries
            .iter()
            .all(|(key, item)| writes_nothing(key) && writes_nothing(item)),
        Value::Object(object) => object
            .fields
            .iter()
            .all(|(name, value)| generated(name) || writes_nothing(value)),
        _ => false,
    }
}

fn walk(value: &Value, path: &str, lines: &mut Lines<'_>) {
    // The decoder caps nesting; the path grows by one part per level, so
    // its length bounds the recursion here as well.
    if lines.is_full() || path.len() > MAX_PATH {
        return;
    }
    match value {
        Value::Null => {}
        Value::Bool(flag) => lines.push(path, format_args!("{flag}")),
        Value::Int(number) => lines.push(path, format_args!("{number}")),
        Value::UInt(number) => lines.push(path, format_args!("{number}")),
        Value::Float(number) => lines.push(path, format_args!("{number}")),
        Value::Text(text) | Value::Named { text, .. } => {
            if !text.is_empty() {
                lines.push(
                    path,
                    format_args!("{}", text.replace('\r', "").replace('\n', "\\n")),
                );
            }
        }
        Value::Bytes(bytes) => {
            if !bytes.is_empty() {
                lines.push(path, format_args!("({} bytes)", bytes.len()));
            }
        }
        // A value that writes nothing is passed over before its path is
        // written out: a long list of them must cost nothing per item.
        Value::List(items) => {
            for (at, item) in items
                .iter()
                .enumerate()
                .filter(|(_, item)| !writes_nothing(item))
            {
                if lines.is_full() {
                    break;
                }
                walk(item, &format!("{path}[{at}]"), lines);
            }
        }
        Value::Map(entries) => {
            for (at, (key, item)) in entries.iter().enumerate() {
                if lines.is_full() {
                    break;
                }
                if !writes_nothing(key) {
                    walk(key, &format!("{path}{{{at}}}.key"), lines);
                }
                if !writes_nothing(item) {
                    walk(item, &format!("{path}{{{at}}}"), lines);
                }
            }
        }
        Value::Object(object) => walk_object(object, path, lines),
    }
}
