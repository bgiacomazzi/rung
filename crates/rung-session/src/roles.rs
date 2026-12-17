//! Tag roles: the tags of an open file that a small model points out as
//! protecting or stopping equipment.
//!
//! The model does not run here. The host runs it, on this computer, after
//! the file is open: the desktop app on threads of its own, the web build
//! in workers. This is where what it says is kept ([`RoleState`]) and
//! turned into what a view may show. Each tag the model points out is kept
//! as soon as its answer is there, so every time the page asks how far the
//! labelling is, it also gets the tags pointed out so far.
//!
//! What the page is given is only what a view may show: a tag the model
//! points out ([`rung_roles::TagRole::shown`]), under the words of its kind
//! ([`rung_roles::Kind::label`]). Every other tag gets nothing. What is
//! pointed out is the model's suggestion. It is kept beside the project and
//! never inside it: it is not part of the file, the comparison or the
//! fingerprint.

use crate::compare::Comparison;
use crate::document::Document;
use crate::to_u32;
use crate::view::{ChangeRoles, CompareRoles, RoleCounts, RoleKind, RoleMark, RoleRow, RolesView};
use rung_diff::{Category, Change};
use rung_label::TagRef;
use rung_model::{OperandKind, Rung};
use rung_roles::{Kind, RoleModel};
use rung_xref::TagEntry;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock, RwLockReadGuard};

/// Most marks given with one change of a comparison.
const MAX_CHANGE_MARKS: usize = 8;
/// Most tags listed.
const MAX_ROLE_ROWS: usize = 5_000;

/// Where a kind stands in the order a view lists them.
fn place(kind: Kind) -> usize {
    Kind::ALL
        .iter()
        .position(|listed| *listed == kind)
        .unwrap_or(Kind::ALL.len())
}

/// The tags the model points out: by the program that declares the tag
/// (`None` at controller scope) and the tag's name, both as the file writes
/// them.
type Shown = HashMap<(Option<String>, String), Kind>;

/// The labelling of one document: its counters, the tags pointed out so
/// far and, at the end, what there is to say of the whole.
///
/// The host that runs the model calls, in this order: [`RoleState::begin`]
/// once, [`RoleState::read`] when the tags are read, [`RoleState::keep`]
/// and [`RoleState::progress`] as answers come, and [`RoleState::finish`],
/// [`RoleState::give_up`] or [`RoleState::stop`] at the end.
#[derive(Default)]
pub struct RoleState {
    begun: AtomicBool,
    /// Tags the file declares that have a card ([`rung_roles::Reading::declared`]).
    declared: AtomicU32,
    done: AtomicU32,
    total: AtomicU32,
    shown: RwLock<Shown>,
    /// The tags whose cards were handed out, for a host that runs the model
    /// itself: the only tags it may answer for.
    dealt: OnceLock<std::collections::HashSet<(Option<String>, String)>>,
    /// Set when the labelling ends.
    end: OnceLock<End>,
}

/// How the labelling of a document ended.
enum End {
    /// Every tag was put to the model.
    Labelled(Labelled),
    /// This build has no model.
    NoModel,
    /// There is a model, and it did not get through the tags.
    Stopped,
}

impl RoleState {
    /// Claims the labelling of this document. False when it was claimed
    /// before: a document is labelled once.
    pub fn begin(&self) -> bool {
        !self.begun.swap(true, Ordering::Relaxed)
    }

    /// Notes what was read of the file for the model: how many tags it
    /// declares, of which `total` are put to the model.
    pub fn read(&self, declared: usize, total: usize) {
        self.declared.store(to_u32(declared), Ordering::Relaxed);
        self.total.store(to_u32(total), Ordering::Relaxed);
    }

    /// Notes the tags whose cards are handed to a host that runs the model.
    pub fn deal(&self, tags: impl Iterator<Item = (Option<String>, String)>) {
        let _ = self.dealt.set(tags.collect());
    }

    /// True when a card of this tag was handed out.
    pub fn dealt(&self, program: &Option<String>, name: &str) -> bool {
        self.dealt
            .get()
            .is_some_and(|dealt| dealt.contains(&(program.clone(), name.to_string())))
    }

    /// Keeps a tag the model points out, as `kind`. Hosts go through
    /// [`Document::point_out`], which asks the cross-reference first.
    fn keep(&self, tag: TagRef, kind: Kind) {
        let mut shown = self
            .shown
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        shown.insert((tag.program, tag.name), kind);
    }

    /// Notes how many tags are labelled, of how many. Several workers
    /// report; the count shown never steps back.
    pub fn progress(&self, done: usize, total: usize) {
        self.done.fetch_max(to_u32(done), Ordering::Relaxed);
        self.total.store(to_u32(total), Ordering::Relaxed);
    }

    /// Settles the labelling: `model` is the model's name, `note` what there
    /// is to say of it ([`note`]), `labelled` how many tags it answered for.
    pub fn finish(&self, model: &str, note: Option<String>, labelled: usize) {
        let _ = self.end.set(End::Labelled(Labelled {
            model: model.to_string(),
            note,
            labelled,
        }));
    }

    /// Settles on no model: this build has none.
    pub fn give_up(&self) {
        let _ = self.end.set(End::NoModel);
    }

    /// Settles on a labelling that could not be finished: the model did
    /// not load, or stopped part of the way. What it had pointed out goes,
    /// so that a view never shows part of a file's tags as all of them.
    pub fn stop(&self) {
        if self.end.set(End::Stopped).is_ok() {
            self.shown
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clear();
        }
    }

    /// The state a view is given: `working`, `ready`, `none` or `stopped`.
    fn state(&self) -> &'static str {
        match self.end.get() {
            None => "working",
            Some(End::Labelled(_)) => "ready",
            Some(End::NoModel) => "none",
            Some(End::Stopped) => "stopped",
        }
    }

    fn shown(&self) -> RwLockReadGuard<'_, Shown> {
        self.shown
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// What is known once a document's tags are labelled.
struct Labelled {
    model: String,
    note: Option<String>,
    labelled: usize,
}

/// What a view says of a model whose weights were trained on another
/// version of the card text than this build writes: the two versions.
pub fn note(model: &RoleModel) -> Option<String> {
    (!model.fits_cards()).then(|| rung_roles::versions_differ(model.card_version()))
}

/// Labels a file with `model`, keeping each tag it points out as soon as
/// it is answered, for as long as `still_wanted` says so. Without a model
/// the file settles on no roles. A file that is labelled already, or is
/// being labelled, is left alone.
pub fn label_with(
    document: &Document,
    model: Option<&RoleModel>,
    still_wanted: &(dyn Fn() -> bool + Sync),
) {
    let state = document.roles();
    if !state.begin() {
        return;
    }
    let Some(model) = model else {
        return state.give_up();
    };
    let labelled = AtomicUsize::new(0);
    let keep = |_place: usize, role: rung_roles::TagRole| {
        labelled.fetch_add(1, Ordering::Relaxed);
        if role.shown {
            document.point_out(role.tag, role.kind);
        }
    };
    let reading = rung_roles::reading(&document.project);
    state.read(reading.declared, reading.states.len());
    model.label_each_state(&reading.states, 0, &keep, &|done, total| {
        state.progress(done, total);
        still_wanted()
    });
    state.finish(model.name(), note(model), labelled.into_inner());
}

/// One tag to put to the model, for a host that runs the model outside
/// this code: which tag, and the text the model reads about it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Card {
    /// The program that declares the tag; `None` for a controller tag.
    pub program: Option<String>,
    /// The tag's name.
    pub name: String,
    /// The text the model reads ([`rung_roles::states`]).
    pub state: String,
}

/// One tag the model points out, as such a host gives it back.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pointed {
    /// The program that declares the tag; `None` for a controller tag.
    pub program: Option<String>,
    /// The tag's name.
    pub name: String,
    /// The kind, as data names it ([`Kind::key`]).
    pub kind: String,
}

/// What the model says about some cards.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Answers {
    /// How many of the cards the model answered for.
    pub labelled: u32,
    /// The tags it points out.
    pub shown: Vec<Pointed>,
}

/// Puts some cards to the model. A model trained on another version of
/// the card text than this build writes ([`note`]) is not asked, as when
/// it labels a project itself: it answers for no card.
pub fn answers(model: &RoleModel, cards: Vec<Card>) -> Answers {
    let mut answers = Answers::default();
    if !model.fits_cards() {
        return answers;
    }
    let mut scratch = rung_roles::Scratch::default();
    for card in cards {
        let tag = TagRef {
            program: card.program,
            name: card.name,
        };
        let Some(role) = model.role_in(&tag, &card.state, &mut scratch) else {
            continue;
        };
        answers.labelled += 1;
        if role.shown {
            answers.shown.push(Pointed {
                program: role.tag.program,
                name: role.tag.name,
                kind: role.kind.key().to_string(),
            });
        }
    }
    answers
}

/// True when the cross-reference has a use of the tag: the test a tag
/// passes before any surface lists it as pointed out.
///
/// The model's reader and the cross-reference do not read every reference
/// alike: in a Siemens call, `RET_VAL := #Result` names a parameter of the
/// block that is called, and the model's reader takes it for a use of a tag
/// called `Ret_Val`. The uses a view or `rung xref` lists are the
/// cross-reference's, so a tag pointed out on a use the cross-reference
/// does not have would be listed as protective with no use to show.
pub fn has_use(index: &rung_xref::Index, tag: &TagRef) -> bool {
    let entry = match &tag.program {
        Some(program) => index.lookup_in(program, &tag.name),
        None => index.lookup(&tag.name),
    };
    entry.is_some_and(|entry| !entry.references.is_empty())
}

/// The kind that data names `key` ([`Kind::key`]).
pub fn kind_of(key: &str) -> Option<Kind> {
    Kind::ALL.into_iter().find(|kind| kind.key() == key)
}

/// How far the labelling of one document is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Tags labelled so far.
    pub done: u32,
    /// Tags to label.
    pub total: u32,
    /// The labelling has ended.
    pub ready: bool,
}

fn mark(tag: &str, kind: Kind) -> RoleMark {
    RoleMark {
        tag: tag.to_string(),
        kind: kind.key(),
        label: kind.label(),
    }
}

/// The tag operands drawn on a rung, as written.
pub(crate) fn operands(rung: &Rung) -> Vec<&str> {
    let mut found = Vec::new();
    let Some(logic) = rung.logic() else {
        return found;
    };
    for instruction in logic.instructions() {
        found.extend(instruction.instance.as_deref());
        for operand in &instruction.operands {
            if matches!(operand.kind, OperandKind::Tag | OperandKind::Unknown) {
                found.extend(operand.text());
            }
        }
    }
    found
}

/// The words of a source line that could be tag names.
fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty() && !word.starts_with(|c: char| c.is_ascii_digit()))
}

impl Document {
    /// The labelling of this document, for the host that runs the model.
    pub fn roles(&self) -> &RoleState {
        &self.roles
    }

    /// Keeps a tag the model points out, as `kind`, when the cross-reference
    /// has a use of it ([`has_use`]).
    pub fn point_out(&self, tag: TagRef, kind: Kind) {
        if has_use(self.index(), &tag) {
            self.roles.keep(tag, kind);
        }
    }

    /// How far the labelling is.
    pub fn role_progress(&self) -> Progress {
        Progress {
            done: self.roles.done.load(Ordering::Relaxed),
            total: self.roles.total.load(Ordering::Relaxed),
            ready: self.roles.end.get().is_some(),
        }
    }

    /// The kind a view may show for a tag reference written in `owner` (a
    /// program, block or Add-On Instruction), or anywhere when `None`: of
    /// the tags pointed out so far.
    fn shown_kind(&self, owner: Option<&str>, reference: &str) -> Option<Kind> {
        if self.roles.shown().is_empty() {
            return None;
        }
        let index = self.index();
        let entry = owner
            .and_then(|owner| index.lookup_in(owner, reference))
            .or_else(|| index.lookup(reference))?;
        let declaration = entry.declaration.as_ref()?;
        self.roles
            .shown()
            .get(&(declaration.scope.program.clone(), declaration.name.clone()))
            .copied()
    }

    /// What a tag reference written in a routine is pointed out as, for its
    /// hover card.
    pub fn role_mark(&self, routine: Option<u32>, reference: &str) -> Option<RoleMark> {
        let owner = self
            .project
            .routines()
            .get(routine? as usize)
            .map(|item| item.owner);
        self.shown_kind(owner, reference)
            .map(|kind| mark(reference, kind))
    }

    /// The tags drawn in one routine that are pointed out, each under the
    /// text the drawing carries for it.
    pub fn routine_roles(&self, routine: u32) -> Result<Vec<RoleMark>, String> {
        let item = self
            .project
            .routines()
            .get(routine as usize)
            .copied()
            .ok_or_else(|| "That routine is not in this file.".to_string())?;
        let mut marks: Vec<RoleMark> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for rung in item.routine.rungs() {
            for operand in operands(rung) {
                if seen.insert(operand) {
                    marks.extend(
                        self.shown_kind(Some(item.owner), operand)
                            .map(|kind| mark(operand, kind)),
                    );
                }
            }
        }
        Ok(marks)
    }

    /// The tags drawn on one rung of `owner` that are pointed out, each
    /// once, under the text the drawing carries for it.
    pub fn rung_roles(&self, owner: &str, rung: &Rung) -> Vec<RoleMark> {
        let mut marks: Vec<RoleMark> = Vec::new();
        for operand in operands(rung) {
            if !marks
                .iter()
                .any(|known| known.tag.eq_ignore_ascii_case(operand))
            {
                marks.extend(
                    self.shown_kind(Some(owner), operand)
                        .map(|kind| mark(operand, kind)),
                );
            }
        }
        marks
    }

    /// What the tag declared as `name` in `program` (`None` at controller
    /// scope) is pointed out as.
    pub fn declared_role(&self, program: Option<&str>, name: &str) -> Option<RoleMark> {
        let kind = self
            .roles
            .shown()
            .get(&(program.map(str::to_string), name.to_string()))
            .copied()?;
        Some(mark(name, kind))
    }

    /// Every tag pointed out so far, with the program that declares it
    /// (`None` at controller scope): kind by kind, by name within a kind.
    pub(crate) fn pointed_out(&self) -> Vec<(Option<String>, String, Kind)> {
        let mut shown: Vec<(Option<String>, String, Kind)> = self
            .roles
            .shown()
            .iter()
            .map(|((program, name), kind)| (program.clone(), name.clone(), *kind))
            .collect();
        shown.sort_by(|a, b| {
            place(a.2)
                .cmp(&place(b.2))
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.0.cmp(&b.0))
        });
        shown
    }

    /// The index entry of a tag by the program that declares it.
    pub(crate) fn declared_entry(&self, program: Option<&str>, name: &str) -> Option<&TagEntry> {
        match program {
            Some(program) => self.index().lookup_in(program, name),
            None => self.index().lookup(name),
        }
    }

    /// What a view lists for one tag pointed out.
    pub(crate) fn role_row(&self, program: Option<String>, name: String, kind: Kind) -> RoleRow {
        let entry = self.declared_entry(program.as_deref(), &name);
        let declaration = entry.and_then(|entry| entry.declaration.as_ref());
        RoleRow {
            kind: kind.key(),
            label: kind.label(),
            scope: entry
                .map(|entry| self.scope_words(entry))
                .unwrap_or_default(),
            data_type: declaration.map(|d| d.data_type.clone()).unwrap_or_default(),
            description: declaration
                .and_then(|d| d.description.clone())
                .unwrap_or_default(),
            uses: entry.map_or(0, |entry| to_u32(entry.references.len())),
            reference: match &program {
                Some(program) => format!("\\{program}.{name}"),
                None => name.clone(),
            },
            name,
        }
    }

    /// Every tag the model points out, and the counts by kind: so far,
    /// while the state is `working`.
    pub fn roles_view(&self) -> RolesView {
        let progress = self.role_progress();
        let labelled = match self.roles.end.get() {
            Some(End::NoModel | End::Stopped) => {
                return RolesView {
                    state: self.roles.state(),
                    done: progress.done,
                    total: progress.total,
                    ..RolesView::default()
                };
            }
            Some(End::Labelled(labelled)) => Some(labelled),
            None => None,
        };
        let shown = self.pointed_out();
        let count = |kind: Kind| to_u32(shown.iter().filter(|(_, _, of)| *of == kind).count());
        let counts = RoleCounts {
            trip: count(Kind::Trip),
            condition: count(Kind::Condition),
            bypass: count(Kind::Bypass),
        };
        let kinds = Kind::ALL
            .map(|kind| RoleKind {
                kind: kind.key(),
                heading: kind.heading(),
                count: count(kind),
            })
            .to_vec();
        let more = to_u32(shown.len().saturating_sub(MAX_ROLE_ROWS));
        let rows = shown
            .into_iter()
            .take(MAX_ROLE_ROWS)
            .map(|(program, name, kind)| self.role_row(program, name, kind))
            .collect();
        RolesView {
            state: self.roles.state(),
            done: progress.done,
            total: progress.total,
            model: labelled
                .map(|labelled| labelled.model.clone())
                .unwrap_or_default(),
            note: labelled.and_then(|labelled| labelled.note.clone()),
            declared: self.roles.declared.load(Ordering::Relaxed),
            labelled: labelled.map_or(progress.done, |labelled| to_u32(labelled.labelled)),
            counts,
            kinds,
            rows,
            more,
        }
    }
}

/// Adds a mark, keeping one a tag.
fn add_mark(marks: &mut Vec<(Kind, RoleMark)>, kind: Kind, tag: &str) {
    if !marks
        .iter()
        .any(|(_, known)| known.tag.eq_ignore_ascii_case(tag))
    {
        marks.push((kind, mark(tag, kind)));
    }
}

impl Comparison {
    /// The pointed-out tags a logic change names: the tags on the rungs it
    /// changed, old and new, and the names on the text lines it changed.
    fn change_marks(&self, change: &Change) -> Vec<RoleMark> {
        let mut marks = Vec::new();
        if change.category != Category::Logic {
            return Vec::new();
        }
        let owner = change.location.program.as_deref();
        for pair in &change.rungs {
            for (document, side) in [(&self.old, &pair.old), (&self.new, &pair.new)] {
                for operand in side.iter().flat_map(|side| operands(&side.rung)) {
                    if let Some(kind) = document.shown_kind(owner, operand) {
                        add_mark(&mut marks, kind, operand);
                    }
                }
            }
        }
        for pair in &change.lines {
            if pair.old.as_ref().map(|line| &line.text) == pair.new.as_ref().map(|line| &line.text)
            {
                continue;
            }
            for (document, line) in [(&self.old, &pair.old), (&self.new, &pair.new)] {
                for word in line.iter().flat_map(|line| words(&line.text)) {
                    if let Some(kind) = document.shown_kind(owner, word) {
                        add_mark(&mut marks, kind, word);
                    }
                }
            }
        }
        marks.sort_by(|a, b| {
            place(a.0)
                .cmp(&place(b.0))
                .then_with(|| a.1.tag.cmp(&b.1.tag))
        });
        marks.into_iter().map(|(_, mark)| mark).collect()
    }

    /// The changes that touch protective logic, by the tags pointed out so
    /// far: `working` until both files are labelled.
    pub fn roles(&self) -> CompareRoles {
        // A comparison is as far as the side that is least far: without
        // roles when either side is, working until both are ready.
        let states = [&self.old, &self.new].map(|document| document.roles.state());
        let state = ["none", "stopped", "working"]
            .into_iter()
            .find(|state| states.contains(state))
            .unwrap_or("ready");
        if state == "none" || state == "stopped" {
            return CompareRoles {
                state,
                changes: Vec::new(),
            };
        }
        let changes = self
            .diff
            .changes
            .iter()
            .enumerate()
            .filter_map(|(index, change)| {
                let mut marks = self.change_marks(change);
                let more = to_u32(marks.len().saturating_sub(MAX_CHANGE_MARKS));
                marks.truncate(MAX_CHANGE_MARKS);
                (!marks.is_empty()).then(|| ChangeRoles {
                    index: to_u32(index),
                    marks,
                    more,
                })
            })
            .collect();
        CompareRoles { state, changes }
    }
}
