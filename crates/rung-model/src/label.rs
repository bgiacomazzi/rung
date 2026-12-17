//! Labels: advice about a tag, a rung or a change.
//!
//! A label says what something looks like ("interlock", "start/stop
//! seal-in"). It is advice and nothing else: labels are kept beside a
//! [`Project`](crate::Project), never inside it, so they take no part in the
//! canonical text or the fingerprints, and nothing that checks or approves a
//! program may read them.
//!
//! Every label says where it came from. A rule is code that anyone can read;
//! a model is a guess with a confidence. A view must show the two differently.

use serde::{Deserialize, Serialize};

/// Version of the label types. Raised when their meaning changes.
pub const LABEL_VERSION: u32 = 1;

/// What a label is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum LabelTarget {
    /// A tag. `program` is `None` for a controller tag.
    Tag {
        /// The program that owns the tag, if it is not a controller tag.
        program: Option<String>,
        /// The tag's name as the file writes it.
        name: String,
    },
    /// One rung of a ladder routine.
    Rung {
        /// The program, or Add-On Instruction, that owns the routine.
        program: String,
        /// The routine.
        routine: String,
        /// The rung's number as the vendor editor shows it.
        rung: u32,
    },
    /// One change of a comparison, by the change's identifier.
    Change {
        /// The identifier the comparison gave the change.
        id: String,
    },
}

/// Where a label came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum LabelSource {
    /// A rule in code: the same input always gives the same label.
    Rule {
        /// The rule's stable name, in kebab-case.
        name: String,
    },
    /// A trained model: a guess.
    Model {
        /// The model's name and version, such as `tag-roles-1`.
        name: String,
        /// How sure the model is, in thousandths: 0 to 1000.
        confidence: u16,
    },
}

impl LabelSource {
    /// A rule.
    pub fn rule(name: impl Into<String>) -> Self {
        LabelSource::Rule { name: name.into() }
    }

    /// A model with a confidence between 0 and 1. Values outside that range,
    /// and values that are not numbers, are taken to the nearest end.
    pub fn model(name: impl Into<String>, confidence: f32) -> Self {
        let clamped = if confidence.is_nan() {
            0.0
        } else {
            confidence.clamp(0.0, 1.0)
        };
        LabelSource::Model {
            name: name.into(),
            confidence: (clamped * 1000.0).round() as u16,
        }
    }

    /// True for a label a model guessed.
    pub fn is_model(&self) -> bool {
        matches!(self, LabelSource::Model { .. })
    }

    /// The confidence between 0 and 1. A rule has none.
    pub fn confidence(&self) -> Option<f32> {
        match self {
            LabelSource::Rule { .. } => None,
            LabelSource::Model { confidence, .. } => {
                Some(f32::from((*confidence).min(1000)) / 1000.0)
            }
        }
    }
}

/// One label on one target.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Label {
    /// What it is about.
    pub target: LabelTarget,
    /// The label, in kebab-case, such as `interlock` or `seal-in`. Which
    /// labels exist is up to whoever writes them; the model crate does not
    /// keep a list.
    pub label: String,
    /// Where it came from.
    pub source: LabelSource,
}

/// The labels of one project or one comparison, kept in a fixed order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Labels {
    /// [`LABEL_VERSION`] of the code that wrote this value.
    pub label_version: u32,
    labels: Vec<Label>,
}

impl Labels {
    /// No labels.
    pub fn new() -> Self {
        Self {
            label_version: LABEL_VERSION,
            labels: Vec::new(),
        }
    }

    /// Adds a label. The same label from the same source is kept once; when
    /// a model gives it twice, the later confidence wins.
    pub fn add(&mut self, label: Label) {
        let same = |known: &Label| {
            known.target == label.target
                && known.label == label.label
                && match (&known.source, &label.source) {
                    (LabelSource::Rule { name: a }, LabelSource::Rule { name: b }) => a == b,
                    (LabelSource::Model { name: a, .. }, LabelSource::Model { name: b, .. }) => {
                        a == b
                    }
                    _ => false,
                }
        };
        self.labels.retain(|known| !same(known));
        let place = self
            .labels
            .binary_search(&label)
            .unwrap_or_else(|place| place);
        self.labels.insert(place, label);
    }

    /// Every label, sorted by target, then label, then source.
    pub fn all(&self) -> &[Label] {
        &self.labels
    }

    /// The labels of one target, rules before models.
    pub fn of(&self, target: &LabelTarget) -> Vec<&Label> {
        let mut found: Vec<&Label> = self
            .labels
            .iter()
            .filter(|label| &label.target == target)
            .collect();
        found.sort_by_key(|label| label.source.is_model());
        found
    }

    /// True when there are none.
    pub fn is_empty(&self) -> bool {
        self.labels.is_empty()
    }

    /// How many there are.
    pub fn len(&self) -> usize {
        self.labels.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(name: &str) -> LabelTarget {
        LabelTarget::Tag {
            program: None,
            name: name.to_string(),
        }
    }

    #[test]
    fn a_rule_has_no_confidence_and_a_model_has_one_between_zero_and_one() {
        assert_eq!(LabelSource::rule("always-true-branch").confidence(), None);
        assert_eq!(LabelSource::model("m/1", 0.875).confidence(), Some(0.875));
        assert_eq!(LabelSource::model("m/1", 7.0).confidence(), Some(1.0));
        assert_eq!(LabelSource::model("m/1", -1.0).confidence(), Some(0.0));
        assert_eq!(LabelSource::model("m/1", f32::NAN).confidence(), Some(0.0));
        let forged = LabelSource::Model {
            name: "m/1".into(),
            confidence: 60_000,
        };
        assert_eq!(forged.confidence(), Some(1.0));
    }

    #[test]
    fn labels_keep_one_order_whatever_order_they_were_added_in() {
        let a = Label {
            target: tag("A"),
            label: "interlock".into(),
            source: LabelSource::rule("r"),
        };
        let b = Label {
            target: tag("B"),
            label: "alarm".into(),
            source: LabelSource::model("m/1", 0.4),
        };
        let (mut one, mut two) = (Labels::new(), Labels::new());
        one.add(a.clone());
        one.add(b.clone());
        two.add(b);
        two.add(a);
        assert_eq!(one, two);
        assert_eq!(
            serde_json::to_string(&one).unwrap(),
            serde_json::to_string(&two).unwrap()
        );
    }

    #[test]
    fn the_same_label_from_the_same_source_is_kept_once() {
        let mut labels = Labels::new();
        for confidence in [0.2, 0.9] {
            labels.add(Label {
                target: tag("A"),
                label: "bypass".into(),
                source: LabelSource::model("m/1", confidence),
            });
        }
        labels.add(Label {
            target: tag("A"),
            label: "bypass".into(),
            source: LabelSource::rule("named-bypass"),
        });
        assert_eq!(labels.len(), 2);
        let of_a = labels.of(&tag("A"));
        assert!(!of_a[0].source.is_model(), "the rule comes first");
        assert_eq!(of_a[1].source.confidence(), Some(0.9));
        assert!(labels.of(&tag("B")).is_empty());
    }

    #[test]
    fn a_label_goes_to_json_and_back() {
        let mut labels = Labels::new();
        labels.add(Label {
            target: LabelTarget::Rung {
                program: "MainProgram".into(),
                routine: "Main".into(),
                rung: 3,
            },
            label: "seal-in".into(),
            source: LabelSource::model("tag-roles-1", 0.93),
        });
        labels.add(Label {
            target: LabelTarget::Change { id: "c4".into() },
            label: "bypass-added".into(),
            source: LabelSource::rule("parallel-contact-around-permissive"),
        });
        let text = serde_json::to_string(&labels).unwrap();
        assert!(text.contains("\"kind\":\"model\"") && text.contains("\"confidence\":930"));
        assert_eq!(serde_json::from_str::<Labels>(&text).unwrap(), labels);
    }

    #[test]
    fn labels_are_not_part_of_a_project() {
        // Fingerprints are made from the project alone. If this stops
        // compiling because Project gained a label field, the fingerprints
        // have changed meaning and the canonical version must be raised.
        let crate::Project {
            model_version: _,
            source: _,
            controller: _,
            diagnostics: _,
        } = crate::Project::default();
    }
}
