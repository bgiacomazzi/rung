//! The in-place view: an old and a new rung drawn as one.
//!
//! The merged tree comes from `rung_diff::merge`, which aligns the two rungs
//! the same way the comparison does: what is in both rungs is drawn once, an
//! added or removed element sits where it was, a replaced instruction sits on
//! a small branch with the old one above the new one, and a branch added
//! around an existing element keeps that element once.
//!
//! A pair with a rung that is text or an opaque block has no in-place
//! drawing; the caller falls back to the two sides.

use rung_diff::RungPair;

/// One rung holding both sides, with marks on the merged tree.
pub use rung_diff::MergedRung as Merged;

/// Merges the two sides of a rung pair for the in-place drawing.
///
/// `None` when there is nothing to merge into one ladder drawing: no side at
/// all, a side that is text or an opaque block, or a tree nested too deeply
/// to draw.
pub fn merge(pair: &RungPair) -> Option<Merged> {
    let too_deep = |side: &Option<rung_diff::RungSide>| {
        side.as_ref()
            .and_then(|side| side.rung.logic())
            .is_some_and(crate::layout::too_deep)
    };
    if too_deep(&pair.old) || too_deep(&pair.new) {
        return None;
    }
    rung_diff::merge(pair)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_diff::{align_rungs, ChangeKind, MarkState};
    use rung_model::{canonical, Instruction, Node, Rung, RungContent, Symbol};

    fn xic(tag: &str) -> Node {
        Instruction::new("XIC")
            .operand(tag)
            .with_symbol(Symbol::NO_CONTACT)
            .into()
    }

    fn ote(tag: &str) -> Node {
        Instruction::new("OTE")
            .operand(tag)
            .with_symbol(Symbol::COIL)
            .into()
    }

    fn merged(old: Node, new: Node) -> Merged {
        merge(&align_rungs(&Rung::ladder(7, old), &Rung::ladder(7, new))).unwrap()
    }

    fn text(merged: &Merged) -> String {
        canonical::node_text(merged.rung.logic().unwrap())
    }

    fn states(merged: &Merged) -> Vec<MarkState> {
        let mut states: Vec<MarkState> = merged.marks.iter().map(|mark| mark.state).collect();
        states.dedup();
        states
    }

    #[test]
    fn a_replaced_instruction_sits_on_a_branch_old_above_new() {
        let merged = merged(
            Node::series(vec![xic("hi"), ote("trip")]),
            Node::series(vec![
                xic("hi"),
                Instruction::new("TON").operand("delay").into(),
            ]),
        );
        assert_eq!(text(&merged), "XIC(hi) [OTE(trip),TON(delay)]");
        assert_eq!(states(&merged), vec![MarkState::Removed, MarkState::Added]);
    }

    #[test]
    fn a_branch_added_around_an_element_keeps_the_element_once() {
        let merged = merged(
            Node::series(vec![xic("seal"), ote("y")]),
            Node::series(vec![
                Node::parallel(vec![xic("seal"), xic("bypass")]),
                ote("y"),
            ]),
        );
        assert_eq!(text(&merged), "[XIC(seal),XIC(bypass)] OTE(y)");
        assert_eq!(states(&merged), vec![MarkState::Added]);
    }

    #[test]
    fn one_sided_pairs_are_marked_whole() {
        let rung = Rung::ladder(1, Node::series(vec![xic("a"), ote("y")]));
        let side = rung_diff::RungSide {
            rung,
            marks: Vec::new(),
        };
        let added = RungPair {
            kind: ChangeKind::Added,
            old: None,
            new: Some(side.clone()),
        };
        assert_eq!(states(&merge(&added).unwrap()), vec![MarkState::Added]);
        let removed = RungPair {
            kind: ChangeKind::Removed,
            old: Some(side),
            new: None,
        };
        assert_eq!(states(&merge(&removed).unwrap()), vec![MarkState::Removed]);
        assert!(merge(&RungPair {
            kind: ChangeKind::Changed,
            old: None,
            new: None
        })
        .is_none());
    }

    #[test]
    fn text_networks_are_not_merged() {
        let mut text = Rung::ladder(1, Node::wire());
        text.content = RungContent::Text {
            language: rung_model::Language::StructuredText,
            lines: vec!["a := 1;".into()],
        };
        let pair = RungPair {
            kind: ChangeKind::Changed,
            old: Some(rung_diff::RungSide {
                rung: text,
                marks: Vec::new(),
            }),
            new: Some(rung_diff::RungSide {
                rung: Rung::ladder(1, Node::wire()),
                marks: Vec::new(),
            }),
        };
        assert!(merge(&pair).is_none());
    }
}
