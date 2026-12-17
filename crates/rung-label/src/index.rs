//! Where every declared tag is used: the cross-reference a card is built on.
//!
//! The uses are `rung-xref`'s. It reads the references of every format the
//! readers open: a Logix path, a Siemens `"Name"`, `#local` and
//! `"DB".Member`, a statement list, an IEC `GVL.Name`, a name qualified by
//! its program, a member of a function block instance. Its rules and limits
//! are in its own documentation; nothing is scanned a second time here.
//!
//! What this module adds is what a card prints of a use and the
//! cross-reference does not carry: the rung or text line the use sits in
//! (a [`Unit`]), found again in the project by the use's location, and the
//! instruction's canonical mnemonic, read off the rung.

use rung_model::{
    canonical, Access, Controller, Instruction, Location, Node, OperandValue, Project, Routine,
    RoutineBody, Rung, RungContent, Tag,
};
use rung_xref::{Reference, TagEntry};
use std::collections::{HashMap, HashSet};

/// How deep a rung's tree is searched for an instruction.
const MAX_WALK_DEPTH: usize = 200;

/// What kind of scope declares a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnerKind {
    Controller,
    Program,
    AddOn,
}

/// One use of a tag: a reference of the cross-reference, and where the
/// project holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Use<'p> {
    /// Number of the reference among the tag's references.
    pub reference: usize,
    /// Number of the [`Unit`] it sits in.
    pub unit: usize,
    /// The instruction's canonical mnemonic where the rung gives one. For
    /// text, and for an instruction not found again on its rung, `None`:
    /// the card then names the instruction as the reference does.
    pub canonical: Option<&'p str>,
}

/// One declared tag and every use of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry<'p> {
    pub tag: &'p Tag,
    /// The owner's name as written; `None` at controller scope.
    pub scope: Option<&'p str>,
    pub owner_kind: OwnerKind,
    /// The tag's number in the cross-reference; `None` for a second
    /// declaration of a name in one scope, which has no entry there.
    pub filed: Option<usize>,
    /// In the order of the cross-reference.
    pub uses: Vec<Use<'p>>,
}

/// What a unit holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitLogic<'p> {
    /// A ladder rung.
    Ladder(&'p Node),
    /// One line of text: all the lines, and which one (counted from 0).
    Text { lines: &'p [String], at: usize },
}

/// A place logic sits: one rung, or one line of a text routine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unit<'p> {
    pub program: &'p str,
    pub routine: &'p str,
    pub rung: Option<u32>,
    pub comment: Option<&'p str>,
    pub logic: UnitLogic<'p>,
}

/// A routine as a location names it: its owner and its own name.
type RoutineKey<'p> = (&'p str, &'p str);

/// Where the rungs and lines of the project are, by the names a location
/// carries. Names need not be unique: two programs may share a name, a
/// program two routines of one name, a routine two rungs of one number.
/// All of them are kept, in project order.
#[derive(Debug, Default)]
struct Places<'p> {
    /// Each routine with its owner's name, which the key holds too: a key
    /// found by a location's names does not outlive the location.
    routines: HashMap<RoutineKey<'p>, Vec<(&'p str, &'p Routine)>>,
    /// The rungs of each ladder routine by their number; the routine is
    /// told by where it stands in memory.
    rungs: HashMap<(*const Routine, u32), Vec<&'p Rung>>,
}

impl<'p> Places<'p> {
    fn new(controller: &'p Controller) -> Self {
        let mut places = Self::default();
        let add_ons = controller
            .add_ons
            .iter()
            .map(|a| (a.name.as_str(), &a.routines));
        let programs = controller
            .programs
            .iter()
            .map(|p| (p.name.as_str(), &p.routines));
        for (owner, routines) in add_ons.chain(programs) {
            for routine in routines {
                places
                    .routines
                    .entry((owner, routine.name.as_str()))
                    .or_default()
                    .push((owner, routine));
                if let RoutineBody::Rungs(rungs) = &routine.body {
                    for rung in rungs {
                        places
                            .rungs
                            .entry((std::ptr::from_ref(routine), rung.number))
                            .or_default()
                            .push(rung);
                    }
                }
            }
        }
        places
    }

    /// Every rung or line that a location names, in project order. Nearly
    /// always one.
    fn named(&self, location: &Location) -> Vec<Unit<'p>> {
        let Some(routines) = self.routines.get(&(
            location.program.as_deref().unwrap_or(""),
            location.routine.as_deref().unwrap_or(""),
        )) else {
            return Vec::new();
        };
        let mut units = Vec::new();
        for (owner, routine) in routines {
            let (program, name) = (*owner, routine.name.as_str());
            let text = |lines: &'p [String], rung: Option<u32>| {
                let at = (location.line? as usize).checked_sub(1)?;
                lines.get(at)?;
                // As version 2: a line of text carries no comment.
                Some(Unit {
                    program,
                    routine: name,
                    rung,
                    comment: None,
                    logic: UnitLogic::Text { lines, at },
                })
            };
            match (location.rung, &routine.body) {
                (None, RoutineBody::Text(lines)) => units.extend(text(lines, None)),
                (Some(number), RoutineBody::Rungs(_)) => {
                    let rungs = self
                        .rungs
                        .get(&(std::ptr::from_ref(*routine), number))
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    for found in rungs {
                        match &found.content {
                            RungContent::Ladder(node) if location.line.is_none() => {
                                units.push(Unit {
                                    program,
                                    routine: name,
                                    rung: Some(number),
                                    comment: found.comment.as_deref(),
                                    logic: UnitLogic::Ladder(node),
                                })
                            }
                            RungContent::Text { lines, .. } => {
                                units.extend(text(lines, Some(number)))
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        units
    }
}

/// True when the unit holds what the reference says it found: the
/// instruction at its place on the rung, or the text of its line. Asked
/// only to tell apart rungs or lines that one location names.
fn holds(unit: &Unit<'_>, reference: &Reference) -> bool {
    let context = reference.context.trim_end_matches('…');
    match unit.logic {
        UnitLogic::Ladder(node) => node
            .get(&reference.path)
            .and_then(|at| find_instruction(at, &reference.instruction, 0))
            .is_some_and(|found| {
                canonical::node_text(&Node::Instruction(found.clone())).starts_with(context)
            }),
        UnitLogic::Text { lines, at } => lines
            .get(at)
            .is_some_and(|line| line.trim().starts_with(context)),
    }
}

/// What a location says of where a unit is.
type Spot<'a> = (Option<&'a str>, Option<&'a str>, Option<u32>, Option<u32>);

fn spot(location: &Location) -> Spot<'_> {
    (
        location.program.as_deref(),
        location.routine.as_deref(),
        location.rung,
        location.line,
    )
}

/// A unit as a location names it: program, routine, rung, line counted
/// from 1, and which of the units so named.
type UnitKey = (
    Option<String>,
    Option<String>,
    Option<u32>,
    Option<u32>,
    usize,
);

/// Declared tags of one project and their uses.
#[derive(Debug)]
pub(crate) struct Index<'p> {
    /// Every declared tag: controller scope, then Add-On Instructions, then
    /// programs, each in file order. A name declared twice in one scope is
    /// kept once, the first time.
    pub entries: Vec<Entry<'p>>,
    /// The rungs and lines that some tag is used in, in the order the
    /// entries first use them.
    pub units: Vec<Unit<'p>>,
    /// The cross-reference the uses come from.
    pub filed: rung_xref::Index,
}

impl<'p> Index<'p> {
    pub(crate) fn new(project: &'p Project) -> Self {
        let controller = &project.controller;
        let filed = rung_xref::build(project);

        // The declared entries of the cross-reference by scope and name, as
        // written. It files a name once in a scope; so does this.
        let mut by_name: HashMap<(Option<&str>, &str), usize> = HashMap::new();
        for (number, entry) in filed.entries().iter().enumerate() {
            if let Some(declaration) = &entry.declaration {
                by_name
                    .entry((declaration.scope.program.as_deref(), entry.name.as_str()))
                    .or_insert(number);
            }
        }

        let places = Places::new(controller);
        let mut index = Self {
            entries: Vec::new(),
            units: Vec::new(),
            filed: rung_xref::Index::default(),
        };
        let mut unit_of: HashMap<UnitKey, usize> = HashMap::new();
        let mut taken = vec![false; filed.entries().len()];

        let controller_tags = controller
            .tags
            .iter()
            .map(|tag| (tag, None, OwnerKind::Controller));
        let add_on_tags = controller.add_ons.iter().flat_map(|add_on| {
            add_on
                .parameters
                .iter()
                .chain(&add_on.local_tags)
                .map(|tag| (tag, Some(add_on.name.as_str()), OwnerKind::AddOn))
        });
        let program_tags = controller.programs.iter().flat_map(|program| {
            program
                .tags
                .iter()
                .map(|tag| (tag, Some(program.name.as_str()), OwnerKind::Program))
        });
        for (tag, scope, owner_kind) in controller_tags.chain(add_on_tags).chain(program_tags) {
            let number = by_name.get(&(scope, tag.name.as_str())).copied();
            // A second tag of the same scope and name, or one whose name
            // differs from an earlier one only in letter case.
            let Some(number) = number.filter(|number| !taken.get(*number).copied().unwrap_or(true))
            else {
                continue;
            };
            if let Some(slot) = taken.get_mut(number) {
                *slot = true;
            }
            let mut uses = Vec::new();
            let references = filed
                .entries()
                .get(number)
                .map(|entry| entry.references.as_slice())
                .unwrap_or(&[]);
            // Where several units share a location, the one this tag's
            // last reference there was found in: its references come in
            // project order, so the next is in that unit or a later one.
            let mut reached: HashMap<Spot<'_>, usize> = HashMap::new();
            // What each of those units has given this tag already: a
            // rung holds one use of an operand by an instruction once.
            let mut given: HashSet<(Spot<'_>, usize, &[u32], &str, Access)> = HashSet::new();
            for (at, reference) in references.iter().enumerate() {
                let named = places.named(&reference.location);
                let which = match named.len() {
                    0 => continue,
                    1 => 0,
                    _ => {
                        let here = spot(&reference.location);
                        let from = reached.get(&here).copied().unwrap_or(0);
                        let this = |k: usize| {
                            (
                                here,
                                k,
                                reference.path.as_slice(),
                                reference.operand.as_str(),
                                reference.access,
                            )
                        };
                        let found = (from..named.len()).find(|k| {
                            !given.contains(&this(*k))
                                && named.get(*k).is_some_and(|unit| holds(unit, reference))
                        });
                        let which = found.unwrap_or(from);
                        reached.insert(here, which);
                        given.insert(this(which));
                        which
                    }
                };
                let Some(named) = named.get(which) else {
                    continue;
                };
                let location = &reference.location;
                let key = (
                    location.program.clone(),
                    location.routine.clone(),
                    location.rung,
                    location.line,
                    which,
                );
                let unit = *unit_of.entry(key).or_insert_with(|| {
                    index.units.push(*named);
                    index.units.len() - 1
                });
                let canonical = match named.logic {
                    UnitLogic::Ladder(node) => canonical_of(node, reference),
                    UnitLogic::Text { .. } => None,
                };
                uses.push(Use {
                    reference: at,
                    unit,
                    canonical,
                });
            }
            index.entries.push(Entry {
                tag,
                scope,
                owner_kind,
                filed: Some(number),
                uses,
            });
        }
        index.filed = filed;
        index
    }

    /// The cross-reference's entry of a tag.
    pub(crate) fn filed_entry(&self, entry: &Entry<'_>) -> Option<&TagEntry> {
        self.filed.entries().get(entry.filed?)
    }
}

/// The canonical mnemonic of the instruction a reference names: the one at
/// the reference's place on the rung, or, for an instruction on a sub-rung
/// wired into a box (which has the box's place), the first below it that is
/// written as the reference says. `None` when the instruction has none.
fn canonical_of<'p>(rung: &'p Node, reference: &Reference) -> Option<&'p str> {
    let at = rung.get(&reference.path)?;
    let found = find_instruction(at, &reference.instruction, 0)?;
    found.canonical.as_deref().filter(|name| !name.is_empty())
}

fn find_instruction<'p>(node: &'p Node, mnemonic: &str, depth: usize) -> Option<&'p Instruction> {
    if depth > MAX_WALK_DEPTH {
        return None;
    }
    match node {
        Node::Instruction(instruction) => {
            if instruction.mnemonic == mnemonic {
                return Some(instruction);
            }
            instruction
                .operands
                .iter()
                .find_map(|operand| match &operand.value {
                    OperandValue::Power(inner) => find_instruction(inner, mnemonic, depth + 1),
                    _ => None,
                })
        }
        Node::Series(children) | Node::Parallel(children) => children
            .iter()
            .find_map(|child| find_instruction(child, mnemonic, depth + 1)),
    }
}
