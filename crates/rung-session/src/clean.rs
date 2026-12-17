//! The last step before anything reaches the page: file text made safe to show.
//!
//! The page writes text with `textContent`, so markup in a tag name is only
//! ever text. What that does not stop is a character that changes how text
//! is laid out: a bidirectional override in a structured text line or a name
//! can make a reviewer see something other than what the controller runs
//! (the "Trojan Source" problem). The terminal output
//! and the HTML export strip those characters and the other control
//! characters. The app does the same, here, for every string in every
//! answer, so a new field cannot be forgotten.

use rung_safe::escape;
use serde::{Serialize, Serializer};
use serde_json::Value;

/// An answer for the page with control and bidirectional override characters
/// removed from every string in it. Line breaks and tabs are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clean<T>(pub T);

/// What a command gives the page: the answer or a sentence, both cleaned.
pub type Answer<T> = Result<Clean<T>, Clean<String>>;

/// Wraps a command's result for the page.
pub fn answer<T>(result: Result<T, String>) -> Answer<T> {
    result.map(Clean).map_err(Clean)
}

impl<T: Serialize> Serialize for Clean<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut value = serde_json::to_value(&self.0).map_err(serde::ser::Error::custom)?;
        strip(&mut value);
        value.serialize(serializer)
    }
}

fn clean_text(text: &mut String) {
    let cleaned = escape::terminal(text);
    if cleaned.len() != text.len() {
        *text = cleaned;
    }
}

/// Cleans every string of a value, map keys included. Walks with its own
/// stack, so a deeply nested answer cannot overflow the thread's.
fn strip(root: &mut Value) {
    let mut stack: Vec<&mut Value> = vec![root];
    while let Some(value) = stack.pop() {
        match value {
            Value::String(text) => clean_text(text),
            Value::Array(items) => stack.extend(items.iter_mut()),
            Value::Object(map) => {
                let dirty = map
                    .keys()
                    .any(|key| escape::terminal(key).len() != key.len());
                if dirty {
                    let entries = std::mem::take(map);
                    for (key, value) in entries {
                        map.insert(escape::terminal(&key), value);
                    }
                }
                stack.extend(map.values_mut());
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_string_is_cleaned_and_everything_else_is_kept() {
        let dirty = json!({
            "name": "Pump\u{202e}tuO_",
            "lines": ["IF a\u{2066} THEN", "\tb := 1;\r", "plain"],
            "nested": { "k\u{1b}ey": [1, true, null, "x\u{9b}31m"] },
        });
        let text = serde_json::to_string(&Clean(dirty)).unwrap();
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            back,
            json!({
                "name": "PumptuO_",
                "lines": ["IF a THEN", "\tb := 1;", "plain"],
                "nested": { "key": [1, true, null, "x31m"] },
            })
        );
    }

    #[test]
    fn a_sentence_for_the_page_is_cleaned_too() {
        let failed: Answer<u32> = answer(Err("Cannot read a\u{202e}b.L5X".to_string()));
        assert_eq!(
            serde_json::to_string(&failed.unwrap_err()).unwrap(),
            "\"Cannot read ab.L5X\""
        );
    }
}
