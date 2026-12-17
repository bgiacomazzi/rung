//! Ladder bodies: from the PLCopen connection graph to rungs.
//!
//! PLCopen stores ladder as a drawing: elements with local ids and wires
//! between them. The model stores each rung as a tree of series and parallel
//! branches. The steps:
//!
//! 1. [`index`]: read every element and the wires ending on its pins.
//! 2. This module: split the elements into networks. CODESYS writes a marker
//!    element in front of each network; other tools write one free drawing,
//!    in which every connected group of elements (rails set aside) is a rung.
//! 3. to 5. [`circuit`] and [`reduce`]: build the tree, or say why not.
//! 6. [`netlist`]: a network that is not a series/parallel circuit is kept as
//!    text and never guessed at.

pub(crate) mod circuit;
mod emit;
pub(crate) mod index;
pub(crate) mod netlist;
mod nets;
pub(crate) mod reduce;

use crate::dom::{Ns, Xml};
use crate::outline;
use index::{Index, Kind};
use rung_model::{Diagnostic, Location, OpaqueBlock, OpaqueReason, RoutineBody, Rung};
use std::collections::{HashMap, HashSet};

/// One network before its logic is built.
#[derive(Debug, Default)]
struct Draft {
    /// Indexes into `Index::elements`, in file order.
    members: Vec<usize>,
    title: Option<String>,
    comments: Vec<String>,
}

/// The body of a ladder routine and, for free drawings, the comments that
/// float on the sheet without belonging to a rung.
pub(crate) struct Ladder {
    pub body: RoutineBody,
    pub floating_comments: Vec<String>,
}

/// Reads an `LD` element.
pub(crate) fn read(
    ns: Ns<'_>,
    ld: Xml<'_, '_>,
    location: &Location,
    diagnostics: &mut Vec<Diagnostic>,
) -> Ladder {
    let index = index::read(ns, ld);
    if let Some(problem) = &index.id_problem {
        diagnostics.push(Diagnostic::warning(
            "ladder-unrecognised",
            location.clone(),
            format!(
                "The wiring of this ladder routine cannot be followed because {problem}. The routine is kept and compared as text."
            ),
        ));
        let block = OpaqueBlock::new("LD", OpaqueReason::Unrecognised, &outline::of_children(ld));
        return Ladder {
            body: RoutineBody::Opaque(block),
            floating_comments: Vec::new(),
        };
    }

    let has_network_markers = index
        .elements
        .iter()
        .any(|e| matches!(e.kind, Kind::NetworkTitle { .. }));
    let (drafts, floating_comments) = if has_network_markers {
        (split_at_markers(&index), Vec::new())
    } else {
        split_by_wiring(&index)
    };

    let right_rail_feeders: HashSet<usize> = index
        .elements
        .iter()
        .filter(|element| matches!(element.kind, Kind::RightRail))
        .flat_map(|rail| rail.wires.iter())
        .filter_map(|wire| index.producer(wire))
        .collect();
    let feeds_right_rail = |element: usize| right_rail_feeders.contains(&element);

    let mut rungs = Vec::with_capacity(drafts.len());
    for (position, draft) in drafts.into_iter().enumerate() {
        let number = u32::try_from(position + 1).unwrap_or(u32::MAX);
        rungs.push(build_rung(
            &index,
            draft,
            number,
            &feeds_right_rail,
            location,
            diagnostics,
        ));
    }
    Ladder {
        body: RoutineBody::Rungs(rungs),
        floating_comments,
    }
}

/// CODESYS dialect: a `vendorElement` with element type `networktitle`
/// starts each network. The `comment` and `label` written just before the
/// marker belong to the network it starts. Rails are shared by the whole
/// body and belong to no network.
fn split_at_markers(index: &Index<'_, '_>) -> Vec<Draft> {
    let mut drafts: Vec<Draft> = Vec::new();
    let mut waiting_comments: Vec<String> = Vec::new();
    let mut waiting_labels: Vec<usize> = Vec::new();
    for element in &index.elements {
        match &element.kind {
            Kind::LeftRail | Kind::RightRail => {}
            Kind::Comment { text } => waiting_comments.extend(text.clone()),
            Kind::Label { .. } => waiting_labels.push(element.order),
            Kind::NetworkTitle { title } => drafts.push(Draft {
                members: std::mem::take(&mut waiting_labels),
                title: title.clone(),
                comments: std::mem::take(&mut waiting_comments),
            }),
            _ => {
                // Logic before the first marker is a network of its own. A
                // comment or label that no marker followed stays with the
                // network it was written in.
                if drafts.is_empty() {
                    drafts.push(Draft::default());
                }
                if let Some(draft) = drafts.last_mut() {
                    draft.comments.append(&mut waiting_comments);
                    draft.members.append(&mut waiting_labels);
                    draft.members.push(element.order);
                }
            }
        }
    }
    if !waiting_comments.is_empty() || !waiting_labels.is_empty() {
        if drafts.is_empty() {
            drafts.push(Draft::default());
        }
        if let Some(draft) = drafts.last_mut() {
            draft.comments.append(&mut waiting_comments);
            draft.members.append(&mut waiting_labels);
        }
    }
    drafts
}

/// Standard dialect: no markers. With the rails set aside, each group of
/// elements connected by wires is a rung. Rungs are ordered as drawn, top to
/// bottom then left to right, and in file order where the file gives no
/// positions. Comments are free boxes on the sheet and are returned apart.
fn split_by_wiring(index: &Index<'_, '_>) -> (Vec<Draft>, Vec<String>) {
    let mut comments = Vec::new();
    let count = index.elements.len();
    let mut group: Vec<usize> = (0..count).collect();
    fn find(group: &mut [usize], mut at: usize) -> usize {
        loop {
            let Some(parent) = group.get(at).copied() else {
                return at;
            };
            if parent == at {
                return at;
            }
            let grandparent = group.get(parent).copied().unwrap_or(parent);
            if let Some(slot) = group.get_mut(at) {
                *slot = grandparent;
            }
            at = grandparent;
        }
    }
    let in_a_rung = |kind: &Kind<'_>| {
        !matches!(
            kind,
            Kind::LeftRail | Kind::RightRail | Kind::Comment { .. }
        )
    };
    for element in &index.elements {
        if let Kind::Comment { text } = &element.kind {
            comments.extend(text.clone());
        }
        if !in_a_rung(&element.kind) {
            continue;
        }
        for wire in element.all_wires() {
            let Some(producer) = index.producer(wire) else {
                continue;
            };
            if !index
                .elements
                .get(producer)
                .is_some_and(|p| in_a_rung(&p.kind))
            {
                continue;
            }
            let (a, b) = (find(&mut group, element.order), find(&mut group, producer));
            if a != b {
                let (root, child) = if a < b { (a, b) } else { (b, a) };
                if let Some(slot) = group.get_mut(child) {
                    *slot = root;
                }
            }
        }
    }
    // Group members, remembering where each group is drawn.
    let mut drafts: Vec<(Draft, (i64, i64, usize))> = Vec::new();
    let mut draft_of_root: HashMap<usize, usize> = HashMap::new();
    for element in &index.elements {
        if !in_a_rung(&element.kind) {
            continue;
        }
        let root = find(&mut group, element.order);
        let place = (element.y, element.x, element.order);
        match draft_of_root.get(&root).and_then(|at| drafts.get_mut(*at)) {
            Some((draft, corner)) => {
                draft.members.push(element.order);
                *corner = (
                    corner.0.min(place.0),
                    corner.1.min(place.1),
                    corner.2.min(place.2),
                );
            }
            None => {
                draft_of_root.insert(root, drafts.len());
                drafts.push((
                    Draft {
                        members: vec![element.order],
                        ..Draft::default()
                    },
                    place,
                ));
            }
        }
    }
    drafts.sort_by_key(|(_, corner)| *corner);
    (
        drafts.into_iter().map(|(draft, _)| draft).collect(),
        comments,
    )
}

fn build_rung(
    index: &Index<'_, '_>,
    draft: Draft,
    number: u32,
    feeds_right_rail: &dyn Fn(usize) -> bool,
    location: &Location,
    diagnostics: &mut Vec<Diagnostic>,
) -> Rung {
    let here = location.clone().with_rung(number);
    let mut label: Option<String> = None;
    let mut logic = Vec::with_capacity(draft.members.len());
    let mut kept_as_text = Vec::with_capacity(draft.members.len());
    for member in &draft.members {
        let Some(element) = index.elements.get(*member) else {
            continue;
        };
        match &element.kind {
            Kind::Label { label: text } => {
                if label.is_none() {
                    label = Some((*text).to_string());
                } else {
                    diagnostics.push(Diagnostic::warning(
                        "ladder-extra-label",
                        here.clone(),
                        format!(
                            "This network has more than one label. Only the first is kept; \"{text}\" is left out."
                        ),
                    ));
                }
            }
            Kind::ParallelBranch { mode } => {
                // CODESYS repeats the branch wiring in this record. The
                // wiring itself is read from the elements; the mode has no
                // place in the model.
                diagnostics.push(Diagnostic::warning(
                    "ladder-branch-mode",
                    here.clone(),
                    format!(
                        "A parallel branch in this network carries the CODESYS evaluation mode \"{}\". The branch is drawn, but the mode is not kept, so a change to the mode alone is not detected.",
                        mode.unwrap_or("")
                    ),
                ));
                kept_as_text.push(*member);
            }
            _ => {
                logic.push(*member);
                kept_as_text.push(*member);
            }
        }
    }
    let mut rung = match circuit::build(index, &logic, feeds_right_rail) {
        Ok(node) => Rung::ladder(number, node),
        Err(failure) => {
            diagnostics.push(Diagnostic::warning(
                failure.code,
                here,
                format!(
                    "{} The network is kept and compared as text, not drawn.",
                    failure.message
                ),
            ));
            let text = netlist::write(index, &kept_as_text, false);
            Rung::opaque(number, OpaqueBlock::new("Graph", failure.reason, &text))
        }
    };
    rung.label = label.filter(|text| !text.is_empty());
    rung.title = draft.title;
    rung.comment = if draft.comments.is_empty() {
        None
    } else {
        Some(draft.comments.join("\n"))
    };
    rung
}
