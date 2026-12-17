//! The tag-role model: which tags of a project a small trained model points
//! out as protecting or stopping equipment, and as what kind.
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let project = rung_model::Project::default();
//! let model = rung_roles::RoleModel::read(std::path::Path::new("tag-roles.safetensors"))?;
//! for tag in model.label(&project, 0, &|_done, _of| true) {
//!     if tag.shown {
//!         println!("{} {}", tag.tag.name, tag.kind.label());
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Everything runs on this computer's processor from one weights file. No
//! network, no other program, no Python.
//!
//! What comes out is a guess. It is made from how the tag is named and used;
//! it is not in the vendor's file and it is not checked by anything.
//! [`TagRole::shown`] is the rule for what a view may show: a tag whose
//! [`TagRole::protective`] is at the model's cut or above. A view marks such
//! a tag as pointed out by a model, under the word its [`Kind`] gives, and
//! shows nothing for any other tag.
//!
//! The cut is not in this code. It belongs to the weights and comes with
//! them, in a settings file beside the weights file ([`settings`]).
//!
//! The model reads the cards `rung-label` writes. A weights file names the
//! version of the card text it was trained on ([`RoleModel::card_version`]);
//! [`RoleModel::fits_cards`] says whether that is the version this build
//! writes.

mod math;
mod model;
#[cfg(feature = "sample")]
pub mod sample;
pub mod settings;
mod weights;

pub use model::{Answer, Model, Scratch};
pub use settings::Settings;
pub use weights::{WeightsError, MAX_FILE_BYTES};

use rung_label::{state, Cards, TagRef, Tokenizer, CARD_VERSION};
use rung_model::{Label, LabelSource, LabelTarget, Labels, Project};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use weights::Weights;

/// The classes the model chooses between, in the order its weights file
/// must list them. The first four are protective.
pub const CLASSES: [&str; 5] = ["permissive", "interlock", "trip", "bypass", "other"];

/// What kind of protective tag the model takes a tag for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The signal of a protective device, or a condition that must hold for
    /// equipment to start or to keep running: a permissive or an interlock.
    /// Shown as "Interlock"; data names it `condition`.
    Condition,
    /// Stops equipment and keeps it stopped until it is reset.
    Trip,
    /// Defeats a condition or a trip.
    Bypass,
}

// The names of the kinds are written here and nowhere else: the command
// line, the desktop app, the web build and anything that writes a file take
// them from `key`, `label` and `heading`.
impl Kind {
    /// Every kind, in the order a view lists them.
    pub const ALL: [Kind; 3] = [Kind::Trip, Kind::Condition, Kind::Bypass];

    /// The kind as data names it: in JSON, in labels, in a style sheet.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Condition => "condition",
            Kind::Trip => "trip",
            Kind::Bypass => "bypass",
        }
    }

    /// The words a view puts on a tag.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Condition => "Interlock",
            Kind::Trip => "Trip",
            Kind::Bypass => "Bypass",
        }
    }

    /// The heading over a list of such tags.
    pub fn heading(self) -> &'static str {
        match self {
            Kind::Condition => "Interlocks",
            Kind::Trip => "Trips",
            Kind::Bypass => "Bypasses",
        }
    }
}

/// The line a card carries when no logic uses its tag. The model was
/// trained on tags that logic uses, so such a tag is not put to it.
const UNUSED: &str = "uses in logic: none";

/// The tags of a project as the model is given them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reading {
    /// How many tags have a card: the ones the project declares at
    /// controller scope and in its programs.
    pub declared: usize,
    /// The tags that are put to the model, in the order the project
    /// declares them, each with its state: the text the model reads about
    /// it. A tag is put to the model when its card shows a use in logic;
    /// the others are counted in `declared` and nothing is said of them.
    pub states: Vec<(TagRef, String)>,
}

/// Reads the tags of a project for the model.
///
/// The model reads fewer tags than the project declares. A tag no logic
/// uses is left out, and so is a tag whose uses the card does not show:
/// cards follow references the way Logix writes them
/// (`rung_label`), so in a Siemens, CODESYS or TwinCAT program a tag
/// reached only as `"Name"`, through its data block, or through its
/// variable list has a card without uses. A view that shows what the model
/// points out shows `states.len()` of `declared` beside it, so that "none
/// pointed out" is not read as "all looked at".
pub fn reading(project: &Project) -> Reading {
    let cards = Cards::new(project, "").all();
    let declared = cards.len();
    let states = cards
        .into_iter()
        .map(|(tag, card)| (tag, state(&card)))
        .filter(|(_, state)| !state.lines().any(|line| line == UNUSED))
        .collect();
    Reading { declared, states }
}

/// Every tag of a project that is put to the model: [`Reading::states`].
pub fn states(project: &Project) -> Vec<(TagRef, String)> {
    reading(project).states
}

/// What is said of weights trained on version `trained_on` of the card
/// text when this build writes another: the two versions, and no more.
/// Written here and nowhere else, as the names of the kinds are.
pub fn versions_differ(trained_on: u32) -> String {
    format!(
        "Model trained on tag text version {trained_on}. This build writes version {CARD_VERSION}."
    )
}

/// What the model says about one tag.
#[derive(Debug, Clone, PartialEq)]
pub struct TagRole {
    /// The tag.
    pub tag: TagRef,
    /// The model's probability that the tag is protective at all, 0 to 1:
    /// one less its probability for `other`.
    pub protective: f32,
    /// True when a view may point this tag out: `protective` is at least
    /// the model's cut ([`Settings::show_from`]).
    pub shown: bool,
    /// The likeliest kind, were the tag protective.
    pub kind: Kind,
}

/// Reads the model's answer: how likely the tag is protective, and the
/// likeliest kind. A permissive and an interlock are one kind, so their
/// probabilities are added before the three are compared.
///
/// `None` for an answer that is not five numbers: an overflow in the
/// arithmetic leaves an infinity or no number at all. "Protective" is what is
/// left when `other` is taken away, so a failed sum that read as "no
/// `other`" would read as "surely protective": it is not read at all.
fn read(answer: &Answer) -> Option<(f32, Kind)> {
    if !answer.role.iter().all(|logit| logit.is_finite()) {
        return None;
    }
    let probabilities = answer.probabilities();
    let [permissive, interlock, trip, bypass, other] = *probabilities.as_slice() else {
        return None;
    };
    let condition = permissive + interlock;
    let kind = if bypass > condition.max(trip) {
        Kind::Bypass
    } else if trip > condition {
        Kind::Trip
    } else {
        Kind::Condition
    };
    Some((1.0 - other, kind))
}

/// The model with its tokenizer, ready to label projects.
pub struct RoleModel {
    name: String,
    card_version: u32,
    settings: Settings,
    tokenizer: Tokenizer,
    model: Model,
}

impl RoleModel {
    /// Loads a weights file held in memory, with the text of the settings
    /// file that came with it.
    pub fn from_bytes(bytes: &[u8], settings: &str) -> Result<Self, WeightsError> {
        let mut weights = Weights::open(bytes)?;
        let settings = Settings::parse(settings, weights.text("name")?)?;
        let name: String = weights
            .text("name")?
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        let card_version = weights.number("card_version", u32::MAX as usize)? as u32;
        let classes = weights.list("roles", 256)?;
        if classes != CLASSES {
            return Err(WeightsError::Unsupported(format!(
                "it answers with {} classes that are not the five this version reads",
                classes.len()
            )));
        }
        let tokens = weights.list("tokens", 200_000)?;
        let model = Model::load(&mut weights, CLASSES.len())?;
        if tokens.len() != model.vocabulary() {
            return Err(WeightsError::Malformed(format!(
                "it lists {} tokens for a model of {}",
                tokens.len(),
                model.vocabulary()
            )));
        }
        let tokenizer =
            Tokenizer::new(tokens).map_err(|error| WeightsError::Malformed(error.to_string()))?;
        Ok(Self {
            name,
            card_version,
            settings,
            tokenizer,
            model,
        })
    }

    /// Loads a weights file from disk, and the settings file beside it
    /// ([`settings::beside`]).
    pub fn read(path: &Path) -> Result<Self, WeightsError> {
        let settings = settings::read(&settings::beside(path))?;
        let file = std::fs::File::open(path).map_err(WeightsError::Io)?;
        let length = file.metadata().map_err(WeightsError::Io)?.len();
        Self::from_bytes(&weights::read_whole(file, length)?, &settings)
    }

    /// The cuts that came with the weights.
    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// The model's name, as its file gives it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The version of the card text the model was trained on.
    pub fn card_version(&self) -> u32 {
        self.card_version
    }

    /// True when the model was trained on the card text this build writes.
    /// A model trained on another version labels nothing
    /// ([`RoleModel::label_each_state`]), and [`versions_differ`] is what
    /// is said.
    pub fn fits_cards(&self) -> bool {
        self.card_version == CARD_VERSION
    }

    /// The model's input for one state (a card without its `id:` and
    /// `controller:` lines): the question tokens, then the state's.
    pub fn ids(&self, state: &str) -> Vec<u32> {
        self.tokenizer.pack(state, self.model.max_len())
    }

    /// What the model says about one state.
    pub fn answer(&self, state: &str) -> Option<Answer> {
        self.answer_in(state, &mut Scratch::default())
    }

    /// As [`RoleModel::answer`], working in memory the caller keeps from
    /// one state to the next. The answer is the same.
    pub fn answer_in(&self, state: &str, scratch: &mut Scratch) -> Option<Answer> {
        self.model.answer(&self.ids(state), scratch)
    }

    /// Puts every tag of a project that logic uses to the model, in the
    /// order the project declares them.
    ///
    /// `threads` is how many to work on; 0 chooses. `go_on` is called after
    /// each tag with how many are done and how many there are; when it
    /// returns false the work stops and what is done so far is returned.
    pub fn label(
        &self,
        project: &Project,
        threads: usize,
        go_on: &(dyn Fn(usize, usize) -> bool + Sync),
    ) -> Vec<TagRole> {
        self.label_states(&states(project), threads, go_on)
    }

    /// As [`RoleModel::label`], for a caller that has read the tags
    /// already ([`reading`]): `states` are the tags to put to the model.
    pub fn label_states(
        &self,
        states: &[(TagRef, String)],
        threads: usize,
        go_on: &(dyn Fn(usize, usize) -> bool + Sync),
    ) -> Vec<TagRole> {
        let found: Mutex<Vec<(usize, TagRole)>> = Mutex::new(Vec::new());
        self.label_each_state(
            states,
            threads,
            &|place, role| {
                found
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push((place, role))
            },
            go_on,
        );
        let mut found = found
            .into_inner()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        found.sort_by_key(|(place, _)| *place);
        found.into_iter().map(|(_, role)| role).collect()
    }

    /// As [`RoleModel::label`], handing each answer over as soon as it is
    /// there, for a caller that shows them while the rest are worked on.
    ///
    /// `each` is given the tag's place in the order the project declares
    /// them, and the answer. Answers come from several threads and in no
    /// order. A tag's answer is handed over before `go_on` counts the tag.
    pub fn label_each(
        &self,
        project: &Project,
        threads: usize,
        each: &(dyn Fn(usize, TagRole) + Sync),
        go_on: &(dyn Fn(usize, usize) -> bool + Sync),
    ) {
        self.label_each_state(&states(project), threads, each, go_on);
    }

    /// As [`RoleModel::label_each`], for a caller that has read the tags
    /// already ([`reading`]). The place handed to `each` is the tag's
    /// place in `states`.
    ///
    /// A model trained on another version of the card text than this build
    /// writes ([`RoleModel::fits_cards`]) is not asked: no tag gets an
    /// answer, and neither `each` nor `go_on` is called.
    pub fn label_each_state(
        &self,
        states: &[(TagRef, String)],
        threads: usize,
        each: &(dyn Fn(usize, TagRole) + Sync),
        go_on: &(dyn Fn(usize, usize) -> bool + Sync),
    ) {
        if !self.fits_cards() {
            return;
        }
        let threads = match threads {
            // Every processor but one, which is left to the rest of the program.
            0 => std::thread::available_parallelism()
                .map_or(1, |n| n.get().saturating_sub(1))
                .max(1),
            asked => asked,
        }
        .min(states.len().max(1));
        let (next, done, stop) = (
            AtomicUsize::new(0),
            AtomicUsize::new(0),
            AtomicBool::new(false),
        );
        let work = || {
            // Each thread works in memory of its own, from tag to tag.
            let mut scratch = Scratch::default();
            while !stop.load(Ordering::Relaxed) {
                let place = next.fetch_add(1, Ordering::Relaxed);
                let Some((tag, state)) = states.get(place) else {
                    break;
                };
                if let Some(role) = self.role_in(tag, state, &mut scratch) {
                    each(place, role);
                }
                if !go_on(done.fetch_add(1, Ordering::Relaxed) + 1, states.len()) {
                    stop.store(true, Ordering::Relaxed);
                }
            }
        };
        std::thread::scope(|scope| {
            for _ in 1..threads {
                scope.spawn(work);
            }
            work();
        });
    }

    /// What the model says about one tag, given the tag's state: one entry
    /// of [`states`]. For a caller that spreads the tags over workers of
    /// its own; [`RoleModel::label_each`] is this over threads. `None` when
    /// the model has no answer for the tag.
    pub fn role(&self, tag: &TagRef, state: &str) -> Option<TagRole> {
        self.role_in(tag, state, &mut Scratch::default())
    }

    /// As [`RoleModel::role`], working in memory the caller keeps from one
    /// tag to the next: for a caller with many tags. The answer is the same.
    pub fn role_in(&self, tag: &TagRef, state: &str, scratch: &mut Scratch) -> Option<TagRole> {
        let (protective, kind) = read(&self.answer_in(state, scratch)?)?;
        Some(TagRole {
            tag: tag.clone(),
            protective,
            shown: protective >= self.settings.show_from,
            kind,
        })
    }

    /// The tags a view may point out, as labels beside a project: each
    /// under its kind, marked as this model's guess with its probability
    /// that the tag is protective.
    pub fn labels(&self, roles: &[TagRole]) -> Labels {
        let mut labels = Labels::new();
        for role in roles.iter().filter(|role| role.shown) {
            labels.add(Label {
                target: LabelTarget::Tag {
                    program: role.tag.program.clone(),
                    name: role.tag.name.clone(),
                },
                label: role.kind.key().to_string(),
                source: LabelSource::model(format!("rung-roles/{}", self.name), role.protective),
            });
        }
        labels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_logits(role: [f32; 5]) -> (f32, Kind) {
        read(&Answer {
            role: role.to_vec(),
            protective: 0.0,
        })
        .expect("five classes")
    }

    #[test]
    fn protective_is_everything_but_other() {
        let (protective, _) = read_logits([0.0, 0.0, 0.0, 0.0, 0.0]);
        assert!((protective - 0.8).abs() < 1e-6);
        let (protective, _) = read_logits([-20.0, -20.0, -20.0, -20.0, 0.0]);
        assert!(protective < 1e-6);
    }

    #[test]
    fn a_permissive_and_an_interlock_count_together_towards_the_kind() {
        // Trip is the likeliest single class; the two conditions together are likelier.
        assert_eq!(read_logits([1.0, 1.0, 1.5, 0.0, 0.0]).1, Kind::Condition);
        assert_eq!(read_logits([1.0, 1.0, 2.0, 0.0, 0.0]).1, Kind::Trip);
        assert_eq!(read_logits([0.0, 0.0, 1.0, 2.0, 5.0]).1, Kind::Bypass);
    }

    #[test]
    fn an_answer_that_is_not_made_of_numbers_is_not_read() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for place in 0..CLASSES.len() {
                let mut role = vec![0.0; CLASSES.len()];
                role[place] = bad;
                assert_eq!(
                    read(&Answer {
                        role,
                        protective: 0.0
                    }),
                    None,
                    "{bad} at {place}"
                );
            }
            assert_eq!(
                read(&Answer {
                    role: vec![bad; CLASSES.len()],
                    protective: 0.0
                }),
                None,
                "{bad} everywhere"
            );
        }
    }

    #[test]
    fn an_answer_of_another_length_is_not_read() {
        assert_eq!(
            read(&Answer {
                role: vec![0.0; 18],
                protective: 0.0
            }),
            None
        );
    }
}
