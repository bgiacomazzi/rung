//! The settings file: what comes with a weights file besides the weights.
//!
//! It sits beside the weights file under the same name with `.json` for an
//! ending. It is written where the weights are made; what ships is cut
//! down to this (`app/weights/trim.py`):
//!
//! ```text
//! { "name": "tag-roles-3",
//!   "sha256": "...",
//!   "outputs": { "classes": ["permissive", "interlock", "trip", "bypass", "other"] },
//!   "protective": { "computed_as": "...", "show_when": "..." },
//!   "display_cut": 0.97,
//!   "strict_cut": 0.99 }
//! ```
//!
//! `name` must be the name the weights file gives itself, so that settings
//! are not read with other weights. `classes` must be the classes this
//! version reads, in its order. `display_cut` is the cut a view shows from.
//! `strict_cut` is stricter and is kept for later. `sha256` is the
//! checksum of the weights file, checked when the files are fetched and not
//! here; `protective` says in words the rule `rung-roles` implements. Like
//! the weights, the file is untrusted: it is bounded, and anything
//! unexpected in what is read from it is an error.

use crate::weights::WeightsError;
use crate::CLASSES;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The largest settings file read from disk.
pub const MAX_BYTES: u64 = 256 * 1024;

/// The cuts that came with a weights file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// A tag is shown when the model's probability that it is protective
    /// is at least this.
    pub show_from: f32,
    /// A stricter cut: fewer tags shown. Nothing uses it yet.
    pub show_from_strict: f32,
}

/// Where the settings of a weights file are: beside it, ending in `.json`.
pub fn beside(weights: &Path) -> PathBuf {
    weights.with_extension("json")
}

/// The text of a settings file on disk.
pub fn read(path: &Path) -> Result<String, WeightsError> {
    let file = std::fs::File::open(path)
        .map_err(|error| malformed(format!("its settings file could not be read ({error})")))?;
    let mut text = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|error| malformed(format!("its settings file could not be read ({error})")))?;
    if text.len() as u64 > MAX_BYTES {
        return Err(malformed(
            "its settings file is longer than a settings file",
        ));
    }
    Ok(text)
}

fn malformed(why: impl Into<String>) -> WeightsError {
    WeightsError::Malformed(why.into())
}

/// A probability a cut may be: above 0 and at most 1.
fn cut(value: &Value, what: &str) -> Result<f32, WeightsError> {
    match value.as_f64() {
        Some(cut) if cut > 0.0 && cut <= 1.0 => Ok(cut as f32),
        _ => Err(malformed(format!("its settings give no usable {what}"))),
    }
}

impl Settings {
    /// Reads the text of the settings file of the weights named `name`.
    pub fn parse(text: &str, name: &str) -> Result<Self, WeightsError> {
        let file: Value = serde_json::from_str(text)
            .map_err(|error| malformed(format!("its settings are not JSON ({error})")))?;
        if file["name"].as_str() != Some(name) {
            return Err(malformed("its settings are those of other weights"));
        }
        let classes = file["outputs"]["classes"]
            .as_array()
            .ok_or_else(|| malformed("its settings name no classes"))?;
        if !classes
            .iter()
            .map(Value::as_str)
            .eq(CLASSES.iter().copied().map(Some))
        {
            return Err(WeightsError::Unsupported(
                "its settings name classes that are not the five this version reads".to_string(),
            ));
        }
        let show_from = cut(&file["display_cut"], "cut")?;
        let show_from_strict = cut(&file["strict_cut"], "stricter cut")?;
        if show_from_strict < show_from {
            return Err(malformed("its stricter cut is below its cut"));
        }
        Ok(Self {
            show_from,
            show_from_strict,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file() -> Value {
        json!({ "name": "m", "outputs": { "classes": CLASSES }, "display_cut": 0.9, "strict_cut": 0.95, "more": [1, 2] })
    }

    #[test]
    fn the_cuts_are_read_and_the_rest_is_left_alone() {
        assert_eq!(
            Settings::parse(&file().to_string(), "m").unwrap(),
            Settings {
                show_from: 0.9,
                show_from_strict: 0.95
            }
        );
    }

    #[test]
    fn anything_unexpected_is_an_error() {
        let with = |change: &dyn Fn(&mut Value)| {
            let mut changed = file();
            change(&mut changed);
            Settings::parse(&changed.to_string(), "m")
        };
        assert!(matches!(
            Settings::parse(&file().to_string(), "another"),
            Err(WeightsError::Malformed(_))
        ));
        assert!(matches!(
            with(&|f| f["name"] = json!(null)),
            Err(WeightsError::Malformed(_))
        ));
        assert!(matches!(
            with(&|f| f["outputs"]["classes"] = json!(["trip", "other"])),
            Err(WeightsError::Unsupported(_))
        ));
        assert!(matches!(
            with(&|f| f["outputs"]["classes"][0] = json!(7)),
            Err(WeightsError::Unsupported(_))
        ));
        for bad in [
            json!(0.0),
            json!(1.5),
            json!(-0.2),
            json!("0.9"),
            json!(null),
        ] {
            assert!(
                matches!(
                    with(&|f| f["display_cut"] = bad.clone()),
                    Err(WeightsError::Malformed(_))
                ),
                "{bad}"
            );
        }
        assert!(matches!(
            with(&|f| f["strict_cut"] = json!(null)),
            Err(WeightsError::Malformed(_))
        ));
        assert!(matches!(
            with(&|f| f["strict_cut"] = json!(0.5)),
            Err(WeightsError::Malformed(_))
        ));
        for text in ["", "[]", "{", "null", "7"] {
            assert!(Settings::parse(text, "m").is_err(), "{text:?}");
        }
    }

    #[test]
    fn the_settings_sit_beside_the_weights() {
        assert_eq!(
            beside(Path::new("/x/roles/tag-roles.safetensors")),
            Path::new("/x/roles/tag-roles.json")
        );
    }
}
