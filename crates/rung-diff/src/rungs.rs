//! Aligning the rungs of two versions of a routine.
//!
//! The method:
//!
//! 1. Rungs are aligned on their canonical line, the text a rung fingerprint
//!    is the SHA-256 of, so two rungs are "the same" here exactly when their
//!    fingerprints are equal. Numbers and comments play no part, which is
//!    why an inserted rung never marks the rungs after it as changed.
//! 2. Each stretch of old rungs replaced by new rungs is paired up in order
//!    by similarity: a pair is accepted when at least half of the two rungs'
//!    mnemonics and operands are common (three tenths when the stretch has as
//!    many new rungs as old ones, which is what editing rungs where they
//!    stand looks like). Unpaired rungs are plain removed or added. A very
//!    large stretch is paired by position instead.
//! 3. A rung outside the unchanged run whose exact content is on both sides
//!    is a move, found before step 2 so that two alike rungs that changed
//!    places are not read as two edited rungs. Where there is a choice of
//!    which rung "stayed", the one that kept its number stays.

use crate::seq;
use rung_model::{Rung, RungContent};
use std::collections::HashMap;

/// A pair of rungs is "the same rung, edited" at or above this similarity.
const PAIR_SIMILARITY: f32 = 0.5;

/// The bar when a stretch of rungs was replaced by exactly as many: rungs
/// edited where they stand, so less in common is asked for.
const IN_PLACE_SIMILARITY: f32 = 0.3;

/// Above this many (old x new) rungs in one replaced stretch, pair by position.
const BLOCK_LIMIT: usize = 10_000;

/// One step of the aligned form of two rung lists, in reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    /// The same rung on both sides: (old index, new index).
    Equal(usize, usize),
    /// An old rung edited into a new one.
    Pair(usize, usize),
    /// Only in the old routine.
    Remove(usize),
    /// Only in the new routine.
    Add(usize),
    /// The same rung at another place: (old index, new index). It sits where
    /// the rung now is.
    Move(usize, usize),
}

/// Turns the words of rungs into numbers, so rungs can be compared quickly.
#[derive(Default)]
struct Words {
    ids: HashMap<String, u32>,
}

impl Words {
    fn id(&mut self, word: &str) -> u32 {
        if let Some(&id) = self.ids.get(word) {
            return id;
        }
        let id = self.ids.len() as u32;
        self.ids.insert(word.to_string(), id);
        id
    }

    /// The mnemonics and operands of a rung, in drawing order.
    fn of(&mut self, rung: &Rung) -> Vec<u32> {
        let mut out = Vec::new();
        if let Some(label) = &rung.label {
            out.push(self.id(label));
        }
        match &rung.content {
            RungContent::Ladder(node) => {
                for instruction in node.instructions() {
                    out.push(self.id(&instruction.canonical_mnemonic().to_uppercase()));
                    if let Some(instance) = &instruction.instance {
                        out.push(self.id(instance));
                    }
                    for operand in &instruction.operands {
                        if let Some(text) = operand.text() {
                            out.push(self.id(text));
                        }
                    }
                }
            }
            RungContent::Text { lines, .. } => {
                for line in lines {
                    out.push(self.id(line.trim()));
                }
            }
            RungContent::Opaque(block) => {
                for line in block.text.lines() {
                    out.push(self.id(line.trim()));
                }
            }
        }
        out
    }
}

fn kind(rung: &Rung) -> u8 {
    match rung.content {
        RungContent::Ladder(_) => 0,
        RungContent::Text { .. } => 1,
        RungContent::Opaque(_) => 2,
    }
}

/// How alike two rungs are, 0 to 1: twice the words they share in order over
/// the words they have together.
fn similarity(a: &[u32], b: &[u32], needed: f32) -> f32 {
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    // A cheap upper bound first: words in common regardless of order.
    let mut counts: HashMap<u32, i32> = HashMap::new();
    for &word in a {
        *counts.entry(word).or_insert(0) += 1;
    }
    let mut bound = 0;
    for word in b {
        if let Some(count) = counts.get_mut(word) {
            if *count > 0 {
                *count -= 1;
                bound += 1;
            }
        }
    }
    if ((2 * bound) as f32 / total as f32) < needed {
        return 0.0;
    }
    (2 * seq::common_len(a, b)) as f32 / total as f32
}

/// Aligns two rung lists. `old_keys` and `new_keys` are the canonical lines;
/// `old` and `new` the rungs themselves, for scoring similarity.
pub(crate) fn align(
    old_keys: &[String],
    new_keys: &[String],
    old: &[&Rung],
    new: &[&Rung],
    detect_moves: bool,
) -> Vec<Op> {
    let anchors = seq::matches(old_keys, new_keys);
    // A rung outside the anchors whose exact content is on the other side
    // too has moved. It is taken out before the rest is paired up, or two
    // alike rungs that changed places would read as two edited rungs.
    let moves = if detect_moves {
        exact_moves(old_keys, new_keys, &anchors)
    } else {
        Vec::new()
    };
    let moved_old: std::collections::HashSet<usize> = moves.iter().map(|&(i, _)| i).collect();
    let moved_new: std::collections::HashSet<usize> = moves.iter().map(|&(_, j)| j).collect();

    let mut words = Words::default();
    let mut ops = Vec::new();
    let mut block = |olds: (usize, usize), news: (usize, usize), ops: &mut Vec<Op>| {
        let olds: Vec<usize> = (olds.0..olds.1)
            .filter(|i| !moved_old.contains(i))
            .collect();
        let news: Vec<usize> = (news.0..news.1)
            .filter(|j| !moved_new.contains(j))
            .collect();
        pair_block(old, new, &olds, &news, &mut words, ops);
    };
    let (mut i, mut j) = (0, 0);
    for (mi, mj) in anchors {
        block((i, mi), (j, mj), &mut ops);
        ops.push(Op::Equal(mi, mj));
        i = mi + 1;
        j = mj + 1;
    }
    block((i, old.len()), (j, new.len()), &mut ops);
    if detect_moves {
        place_moves(&moves, &mut ops);
        find_moves(old_keys, new_keys, &mut ops);
        keep_numbered_rungs_in_place(old, new, &mut ops);
    }
    ops
}

/// Rungs that are not anchors and have the same content on both sides, as
/// (old index, new index), earliest with earliest.
fn exact_moves(
    old_keys: &[String],
    new_keys: &[String],
    anchors: &[(usize, usize)],
) -> Vec<(usize, usize)> {
    let anchored_old: std::collections::HashSet<usize> = anchors.iter().map(|&(i, _)| i).collect();
    let anchored_new: std::collections::HashSet<usize> = anchors.iter().map(|&(_, j)| j).collect();
    let mut free: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, key) in old_keys.iter().enumerate().rev() {
        if !anchored_old.contains(&i) {
            free.entry(key.as_str()).or_default().push(i);
        }
    }
    let mut out = Vec::new();
    for (j, key) in new_keys.iter().enumerate() {
        if anchored_new.contains(&j) {
            continue;
        }
        if let Some(i) = free.get_mut(key.as_str()).and_then(Vec::pop) {
            out.push((i, j));
        }
    }
    out
}

/// The new-side index an op sits at, for the ops that have one.
fn new_index(op: &Op) -> Option<usize> {
    match *op {
        Op::Equal(_, j) | Op::Pair(_, j) | Op::Move(_, j) | Op::Add(j) => Some(j),
        Op::Remove(_) => None,
    }
}

/// Puts each move where the rung now is, in reading order of the new file.
/// `moves` is in order of new index.
fn place_moves(moves: &[(usize, usize)], ops: &mut Vec<Op>) {
    if moves.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(ops.len() + moves.len());
    let mut waiting = moves.iter().copied().peekable();
    for op in ops.drain(..) {
        if let Some(here) = new_index(&op) {
            while let Some((i, j)) = waiting.next_if(|&(_, j)| j < here) {
                out.push(Op::Move(i, j));
            }
        }
        out.push(op);
    }
    out.extend(waiting.map(|(i, j)| Op::Move(i, j)));
    *ops = out;
}

/// Pairs the old rungs at the indexes `olds` with the new rungs at `news`.
fn pair_block(
    old: &[&Rung],
    new: &[&Rung],
    olds: &[usize],
    news: &[usize],
    words: &mut Words,
    ops: &mut Vec<Op>,
) {
    let (rows, cols) = (olds.len(), news.len());
    if rows == 0 || cols == 0 {
        ops.extend(olds.iter().copied().map(Op::Remove));
        ops.extend(news.iter().copied().map(Op::Add));
        return;
    }
    let old_words: Vec<Vec<u32>> = olds
        .iter()
        .map(|&i| old.get(i).map(|r| words.of(r)).unwrap_or_default())
        .collect();
    let new_words: Vec<Vec<u32>> = news
        .iter()
        .map(|&j| new.get(j).map(|r| words.of(r)).unwrap_or_default())
        .collect();
    let needed = if rows == cols {
        IN_PLACE_SIMILARITY
    } else {
        PAIR_SIMILARITY
    };
    let score = |i: usize, j: usize| -> f32 {
        let (Some(a), Some(b)) = (old.get(olds[i]), new.get(news[j])) else {
            return 0.0;
        };
        if kind(a) != kind(b) {
            // A rung that is closed or unread in one file, in the place of
            // one that is not, is that rung: its content cannot say so.
            let closed = matches!(a.content, RungContent::Opaque(_))
                || matches!(b.content, RungContent::Opaque(_));
            return if closed && rows == cols && i == j {
                needed
            } else {
                0.0
            };
        }
        let value = similarity(&old_words[i], &new_words[j], needed);
        if value >= needed {
            value
        } else {
            0.0
        }
    };

    // Between two pairs the old rungs left over are listed before the new
    // ones, each side as one stretch: comparing the files the other way
    // round then gives the same stretches.
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    if rows.saturating_mul(cols) > BLOCK_LIMIT {
        let both = rows.min(cols);
        for k in 0..both {
            if score(k, k) > 0.0 {
                left_over(&mut removed, &mut added, ops);
                ops.push(Op::Pair(olds[k], news[k]));
            } else {
                removed.push(olds[k]);
                added.push(news[k]);
            }
        }
        removed.extend(&olds[both..]);
        added.extend(&news[both..]);
        left_over(&mut removed, &mut added, ops);
        return;
    }

    let mut scores = vec![0f32; rows * cols];
    for i in 0..rows {
        for j in 0..cols {
            scores[i * cols + j] = score(i, j);
        }
    }
    // best[i][j]: the best total similarity over old[i..] and new[j..].
    let width = cols + 1;
    let mut best = vec![0f32; (rows + 1) * width];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            let mut value = best[(i + 1) * width + j].max(best[i * width + j + 1]);
            if scores[i * cols + j] > 0.0 {
                value = value.max(scores[i * cols + j] + best[(i + 1) * width + j + 1]);
            }
            best[i * width + j] = value;
        }
    }
    // Walk the best pairing. When leaving out either side is as good, the
    // side is chosen by content: comparing the files the other way round
    // then gives the same pairs.
    let (mut i, mut j) = (0, 0);
    while i < rows && j < cols {
        let here = best[i * width + j];
        let paired = scores[i * cols + j];
        let (skip_old, skip_new) = (
            here == best[(i + 1) * width + j],
            here == best[i * width + j + 1],
        );
        if paired > 0.0 && here == paired + best[(i + 1) * width + j + 1] {
            left_over(&mut removed, &mut added, ops);
            ops.push(Op::Pair(olds[i], news[j]));
            i += 1;
            j += 1;
        } else if skip_old && !(skip_new && content_after(old, &olds[i..], new, &news[j..])) {
            removed.push(olds[i]);
            i += 1;
        } else {
            added.push(news[j]);
            j += 1;
        }
    }
    removed.extend(&olds[i..]);
    added.extend(&news[j..]);
    left_over(&mut removed, &mut added, ops);
}

/// Lists the rungs left over since the last pair: the old ones, then the new.
fn left_over(removed: &mut Vec<usize>, added: &mut Vec<usize>, ops: &mut Vec<Op>) {
    ops.extend(removed.drain(..).map(Op::Remove));
    ops.extend(added.drain(..).map(Op::Add));
}

/// True when the content of the old rungs at `olds` sorts after that of the
/// new rungs at `news`, read rung by rung up to the first that differs.
fn content_after(old: &[&Rung], olds: &[usize], new: &[&Rung], news: &[usize]) -> bool {
    let line = |rungs: &[&Rung], at: usize| rungs.get(at).map(|rung| rung.canonical_line());
    olds.iter()
        .map(|&at| line(old, at))
        .gt(news.iter().map(|&at| line(new, at)))
}

/// Turns a removed rung and an added rung with the same content into a move.
fn find_moves(old_keys: &[String], new_keys: &[String], ops: &mut Vec<Op>) {
    let mut removed: HashMap<&str, Vec<usize>> = HashMap::new();
    for op in ops.iter() {
        if let Op::Remove(i) = op {
            if let Some(key) = old_keys.get(*i) {
                removed.entry(key.as_str()).or_default().push(*i);
            }
        }
    }
    if removed.is_empty() {
        return;
    }
    // Earliest removed rung first for each content.
    for list in removed.values_mut() {
        list.reverse();
    }
    let mut moved_from: Vec<usize> = Vec::new();
    for op in ops.iter_mut() {
        if let Op::Add(j) = *op {
            let from = new_keys
                .get(j)
                .and_then(|key| removed.get_mut(key.as_str()))
                .and_then(Vec::pop);
            if let Some(i) = from {
                *op = Op::Move(i, j);
                moved_from.push(i);
            }
        }
    }
    if moved_from.is_empty() {
        return;
    }
    moved_from.sort_unstable();
    ops.retain(|op| !matches!(op, Op::Remove(i) if moved_from.binary_search(i).is_ok()));
}

/// Chooses which rungs to call moved when there is a choice.
///
/// When two rungs change places, either one can be the rung that "stayed"
/// and the alignment above picks without looking at numbers. A reader looks
/// at numbers: a rung that kept its number did not move, and "rung 3 moved to
/// rung 3" says nothing. So where a move has the same number on both sides
/// and exactly one unchanged rung jumped over it, the two swap roles: the
/// rung that kept its number is the unchanged one and the other is the move.
/// The count of moves stays the same.
fn keep_numbered_rungs_in_place(old: &[&Rung], new: &[&Rung], ops: &mut [Op]) {
    let number = |rungs: &[&Rung], at: usize| rungs.get(at).map(|rung| rung.number);
    for at in 0..ops.len() {
        let Op::Move(i, j) = ops[at] else { continue };
        if number(old, i).is_none() || number(old, i) != number(new, j) {
            continue;
        }
        // Unchanged rungs on the other side of this one in one file only.
        let mut crossing = ops.iter().enumerate().filter_map(|(index, op)| match *op {
            Op::Equal(a, b) if (a < i) != (b < j) => Some((index, a, b)),
            _ => None,
        });
        let (Some((index, a, b)), None) = (crossing.next(), crossing.next()) else {
            continue;
        };
        if number(old, a) == number(new, b) {
            continue;
        }
        // Edited pairs keep the order of the two files, so one that sits
        // across this rung means it cannot be the one that stayed.
        let blocked = ops
            .iter()
            .any(|op| matches!(*op, Op::Pair(a, b) if (a < i) != (b < j)));
        if blocked {
            continue;
        }
        ops[at] = Op::Equal(i, j);
        ops[index] = Op::Move(a, b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_model::{Instruction, Node};

    #[test]
    fn two_rungs_that_swap_are_both_moves_and_the_one_between_stays() {
        let texts = ["XIC k OTE k", "XIC a OTE b", "XIC c OTE d", "XIC e OTE f"];
        let numbered = |order: &[usize]| -> Vec<Rung> {
            order
                .iter()
                .enumerate()
                .map(|(number, &which)| Rung {
                    number: number as u32,
                    ..rung(texts[which])
                })
                .collect()
        };
        let (old, new) = (numbered(&[0, 1, 2, 3]), numbered(&[0, 3, 2, 1]));
        let old_keys: Vec<String> = old.iter().map(Rung::canonical_line).collect();
        let new_keys: Vec<String> = new.iter().map(Rung::canonical_line).collect();
        let old_refs: Vec<&Rung> = old.iter().collect();
        let new_refs: Vec<&Rung> = new.iter().collect();
        let ops = align(&old_keys, &new_keys, &old_refs, &new_refs, true);
        assert!(ops.contains(&Op::Equal(2, 2)), "{ops:?}");
        assert!(
            ops.contains(&Op::Move(1, 3)) && ops.contains(&Op::Move(3, 1)),
            "{ops:?}"
        );
        // No move has the same number on both sides.
        for op in &ops {
            if let Op::Move(i, j) = op {
                assert_ne!(old[*i].number, new[*j].number);
            }
        }
    }

    fn rung(text: &str) -> Rung {
        // "XIC a OTE b" -> a series of one-operand instructions.
        let parts: Vec<&str> = text.split_whitespace().collect();
        let nodes: Vec<Node> = parts
            .chunks(2)
            .map(|pair| Instruction::new(pair[0]).operand(pair[1]).into())
            .collect();
        Rung::ladder(0, Node::series(nodes))
    }

    fn run(old: &[&str], new: &[&str]) -> Vec<Op> {
        let old: Vec<Rung> = old.iter().map(|t| rung(t)).collect();
        let new: Vec<Rung> = new.iter().map(|t| rung(t)).collect();
        let old_keys: Vec<String> = old.iter().map(Rung::canonical_line).collect();
        let new_keys: Vec<String> = new.iter().map(Rung::canonical_line).collect();
        let old_refs: Vec<&Rung> = old.iter().collect();
        let new_refs: Vec<&Rung> = new.iter().collect();
        align(&old_keys, &new_keys, &old_refs, &new_refs, true)
    }

    #[test]
    fn an_inserted_rung_leaves_the_rest_equal() {
        let ops = run(
            &["XIC a OTE b", "XIC c OTE d"],
            &["XIC a OTE b", "XIC n OTE m", "XIC c OTE d"],
        );
        assert_eq!(ops, vec![Op::Equal(0, 0), Op::Add(1), Op::Equal(1, 2)]);
    }

    #[test]
    fn an_edited_rung_is_paired_and_an_unrelated_one_is_not() {
        let ops = run(&["XIC a XIC b OTE c"], &["XIC a XIC b XIC x OTE c"]);
        assert_eq!(ops, vec![Op::Pair(0, 0)]);
        let ops = run(&["XIC a XIC b OTE c"], &["TON t MOV q"]);
        assert_eq!(ops, vec![Op::Remove(0), Op::Add(0)]);
    }

    #[test]
    fn pairing_picks_the_most_alike_in_order() {
        let ops = run(
            &["XIC a XIC b OTE c", "XIC p XIC q OTE r"],
            &[
                "XIC zz OTE yy",
                "XIC a XIC b OTL c",
                "XIC p XIC q XIC s OTE r",
            ],
        );
        assert_eq!(ops, vec![Op::Add(0), Op::Pair(0, 1), Op::Pair(1, 2)]);
    }

    #[test]
    fn two_pairings_as_good_are_the_same_pairing_from_either_side() {
        // The first old rung is like the second new one and the second old
        // rung like the first new one, as much: only one pair can be kept.
        let old = ["XIC a XIC b OTE c", "TON p MOV q ADD r"];
        let new = ["TON p MOV q ADD s", "XIC a XIC b OTE d"];
        let pair = |ops: &[Op]| -> Vec<(usize, usize)> {
            ops.iter()
                .filter_map(|op| {
                    if let Op::Pair(i, j) = *op {
                        Some((i, j))
                    } else {
                        None
                    }
                })
                .collect()
        };
        let forward = pair(&run(&old, &new));
        let backward = pair(&run(&new, &old));
        assert_eq!(forward, vec![(0, 1)]);
        assert_eq!(backward, vec![(1, 0)]);
    }

    #[test]
    fn a_rung_that_changed_place_is_a_move() {
        let ops = run(
            &["XIC a OTE b", "XIC c OTE d", "XIC e OTE f"],
            &["XIC c OTE d", "XIC e OTE f", "XIC a OTE b"],
        );
        assert_eq!(ops, vec![Op::Equal(1, 0), Op::Equal(2, 1), Op::Move(0, 2)]);
    }

    #[test]
    fn a_huge_replaced_stretch_is_paired_by_position() {
        let old: Vec<String> = (0..150)
            .map(|n| format!("XIC a{n} XIC b{n} OTE c{n}"))
            .collect();
        let new: Vec<String> = (0..150)
            .map(|n| format!("XIC a{n} XIC b{n} OTE d{n}"))
            .collect();
        let old_refs: Vec<&str> = old.iter().map(String::as_str).collect();
        let new_refs: Vec<&str> = new.iter().map(String::as_str).collect();
        let ops = run(&old_refs, &new_refs);
        assert_eq!(ops.len(), 150);
        assert!(ops.iter().enumerate().all(|(n, op)| *op == Op::Pair(n, n)));
    }

    #[test]
    fn a_huge_stretch_with_nothing_alike_is_one_stretch_removed_and_one_added() {
        let old: Vec<String> = (0..150).map(|n| format!("XIC a{n} OTE b{n}")).collect();
        let new: Vec<String> = (0..120).map(|n| format!("TON t{n} MOV m{n}")).collect();
        let old_refs: Vec<&str> = old.iter().map(String::as_str).collect();
        let new_refs: Vec<&str> = new.iter().map(String::as_str).collect();
        let wanted: Vec<Op> = (0..150)
            .map(Op::Remove)
            .chain((0..120).map(Op::Add))
            .collect();
        assert_eq!(run(&old_refs, &new_refs), wanted);
        // The other way round: the same two stretches.
        let wanted: Vec<Op> = (0..120)
            .map(Op::Remove)
            .chain((0..150).map(Op::Add))
            .collect();
        assert_eq!(run(&new_refs, &old_refs), wanted);
    }
}
