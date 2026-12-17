//! Comparing two projects: the change list.
//!
//! A change is a sentence and a drawing. [`diff`] returns a [`ProjectDiff`]
//! whose [`Change`]s each carry a plain sentence written by code from
//! templates (no model is involved), the exact instruction terms, and the
//! rungs aligned old against new with per-instruction marks, ready for
//! `rung-render` to draw side by side. [`merge`] turns an aligned pair into
//! one tree for the in-place drawing.
//!
//! What the comparison does, and where:
//!
//! | Step | Module |
//! |---|---|
//! | Rungs are aligned on their canonical line, the text the rung fingerprint is the SHA-256 of, so an inserted or deleted rung never marks later rungs as changed | `rungs`, `seq` |
//! | Replaced rungs are paired by similarity; a rung that only changed place is a move | `rungs` |
//! | Inside a changed rung every instruction is kept, added, removed or changed | `tree` |
//! | A tag renamed consistently everywhere is reported once | `rename` |
//! | Structured text is compared line by line | `lines` |
//! | Programs, routines, tags, data types, Add-On Instructions, tasks and modules are added, removed or changed | `walk`, `declare` |
//! | Sentences and exact terms | `sentence`, `names` |
//!
//! Timestamps and tag values are never in the model, so they are never
//! compared; [`ProjectDiff::left_out`] counts them.
//!
//! # Limits, stated plainly
//!
//! * The comparison works on the model only. It is as good as the reader
//!   that produced the model; reader diagnostics still apply.
//! * Sentences say what changed on the rung. They do not say what the plant
//!   will do differently, apart from what ladder logic itself makes certain
//!   (a contact in parallel is a bypass; a contact taken out of a series is
//!   one condition fewer).
//! * A move is found inside one routine. A rung moved to another routine is
//!   reported as removed there and added here.
//! * A rename is found for names made of letters, digits and `_`. A tag
//!   whose name needs quoting is reported rung by rung.
//! * Function block diagrams, sequential function charts and other opaque
//!   blocks are compared as text. Protected content stays closed: a change
//!   is reported, nothing is shown.
//! * Rung trees and tag members are walked recursively. Two files are
//!   held to the model's nesting limits first (`Project::check_depth`,
//!   which does not recurse) and are not compared when one is past them.

mod declare;
mod fanout;
pub mod identity;
mod level;
mod lines;
mod names;
mod rename;
mod rungs;
mod sentence;
mod seq;
mod structure;
mod tree;
mod types;
mod walk;

pub use types::*;

use rung_model::{Project, Rung, RungContent, MAX_NODE_DEPTH};

/// True: this crate does its job. The command line reads it.
pub const IMPLEMENTED: bool = true;

/// Compares two projects.
///
/// Rungs are aligned by fingerprint so that an inserted rung does not mark
/// later rungs as changed; instructions are aligned inside a changed rung; a
/// consistent tag rename is reported once; and a Rockwell v36 mnemonic rename
/// is no change at all, because the model's canonical mnemonics already make
/// such rungs equal.
///
/// [`ProjectDiff::identical`] is exactly "the two project fingerprints are
/// equal". Changes to comments and descriptions are listed with
/// [`Category::Documentation`] and never affect it.
pub fn diff(old: &Project, new: &Project, options: &DiffOptions) -> ProjectDiff {
    walk::run(old, new, options)
}

/// Compares two rungs from the inside, without looking at anything around
/// them: the pair with its marks, as [`diff`] would give it for a rung
/// edited in place.
///
/// Two rungs of which one nests deeper than the model allows are paired
/// without marks.
pub fn align_rungs(old: &Rung, new: &Rung) -> RungPair {
    let within = |rung: &Rung| {
        rung.logic()
            .is_none_or(|node| node.within_depth(MAX_NODE_DEPTH))
    };
    if !(within(old) && within(new)) {
        let side = |rung: &Rung| {
            Some(RungSide {
                rung: rung.clone(),
                marks: Vec::new(),
            })
        };
        return RungPair {
            kind: ChangeKind::Changed,
            old: side(old),
            new: side(new),
        };
    }
    walk::describe_pair(old, old, new, DiffOptions::default().context_lines).pair
}

/// The in-place view of an aligned pair: one tree holding both rungs.
///
/// `None` when a rung of the pair is not ladder (text and opaque rungs are
/// shown as lines, see [`Change::lines`]), nests deeper than the model
/// allows, or the pair is empty.
///
/// The tree is built from the two rungs as the pair holds them. Where a
/// change also involves a renamed tag, the in-place view marks the renamed
/// operand as changed as well.
pub fn merge(pair: &RungPair) -> Option<MergedRung> {
    let ladder = |side: &RungSide| match &side.rung.content {
        RungContent::Ladder(node) if node.within_depth(MAX_NODE_DEPTH) => Some(node.clone()),
        _ => None,
    };
    match (&pair.old, &pair.new) {
        (Some(old), Some(new)) => {
            let merged = tree::merge(&ladder(old)?, &ladder(new)?);
            Some(MergedRung {
                rung: Rung {
                    content: RungContent::Ladder(merged.tree),
                    ..new.rung.clone()
                },
                marks: merged.marks,
                changed_from: merged.changed_from,
            })
        }
        (None, Some(new)) => {
            let node = ladder(new)?;
            Some(MergedRung {
                marks: tree::mark_all(&node, MarkState::Added),
                rung: new.rung.clone(),
                changed_from: Vec::new(),
            })
        }
        (Some(old), None) => {
            let node = ladder(old)?;
            Some(MergedRung {
                marks: tree::mark_all(&node, MarkState::Removed),
                rung: old.rung.clone(),
                changed_from: Vec::new(),
            })
        }
        (None, None) => None,
    }
}
