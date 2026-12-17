//! Aligning two sequences: the longest run of items that appear in both, in
//! the same order.
//!
//! This is the one alignment routine in the crate. Rungs are aligned with it
//! (on their canonical lines), so are the children of a series or parallel
//! node, text lines, and the tokens of two rungs when their similarity is
//! scored.
//!
//! The method is Myers' O(ND) difference algorithm in its linear-space form,
//! after two cheap steps that make typical PLC edits nearly free: the common
//! head and tail are trimmed, and items that do not occur on the other side
//! at all are set aside, because they can never be matched. Repeated
//! identical items (the same rung many times in a routine) are handled like
//! any others; nothing is treated as junk.

use std::collections::HashMap;
use std::hash::Hash;

/// Search depth at which one block is given up on. A block that still has
/// more than twice this many differences between items that both sides share
/// is reported as replaced rather than searched further, which bounds the
/// time spent on hostile input.
const MAX_DEPTH: isize = 4_000;

/// Pairs `(old index, new index)` of items that are equal and in the same
/// order on both sides, ascending.
///
/// Where several pairings are as good, which one is found depends on the
/// direction of the search. The search therefore always runs from the side
/// that sorts first, so that comparing two files the other way round finds
/// the same pairs.
pub(crate) fn matches<T: Eq + Hash + Ord>(old: &[T], new: &[T]) -> Vec<(usize, usize)> {
    if new < old {
        return matches(new, old).into_iter().map(|(j, i)| (i, j)).collect();
    }
    let mut ids: HashMap<&T, u32> = HashMap::new();
    let mut id_of = |item| {
        let next = ids.len() as u32;
        *ids.entry(item).or_insert(next)
    };
    let a: Vec<u32> = old.iter().map(&mut id_of).collect();
    let b: Vec<u32> = new.iter().map(&mut id_of).collect();
    matches_ids(&a, &b)
}

/// [`matches`] for items already turned into numbers.
pub(crate) fn matches_ids(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();

    let mut head = 0;
    while head < a.len() && head < b.len() && a[head] == b[head] {
        out.push((head, head));
        head += 1;
    }
    let (mut a_end, mut b_end) = (a.len(), b.len());
    let mut tail = Vec::new();
    while a_end > head && b_end > head && a[a_end - 1] == b[b_end - 1] {
        a_end -= 1;
        b_end -= 1;
        tail.push((a_end, b_end));
    }

    // Only items present on both sides can be matched.
    let (a_mid, b_mid) = (&a[head..a_end], &b[head..b_end]);
    if !a_mid.is_empty() && !b_mid.is_empty() {
        let top = a_mid.iter().chain(b_mid).copied().max().unwrap_or(0) as usize;
        let mut seen = vec![0u8; top + 1];
        for &id in a_mid {
            seen[id as usize] |= 1;
        }
        for &id in b_mid {
            seen[id as usize] |= 2;
        }
        let shared = |ids: &[u32]| -> (Vec<u32>, Vec<usize>) {
            let mut kept = Vec::new();
            let mut at = Vec::new();
            for (index, &id) in ids.iter().enumerate() {
                if seen[id as usize] == 3 {
                    kept.push(id);
                    at.push(head + index);
                }
            }
            (kept, at)
        };
        let (a_kept, a_at) = shared(a_mid);
        let (b_kept, b_at) = shared(b_mid);
        for (i, j) in myers(&a_kept, &b_kept) {
            out.push((a_at[i], b_at[j]));
        }
    }

    out.extend(tail.into_iter().rev());
    out
}

/// Length of the longest common subsequence.
pub(crate) fn common_len(a: &[u32], b: &[u32]) -> usize {
    matches_ids(a, b).len()
}

/// Linear-space Myers. Returns matched pairs, ascending.
fn myers(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut forward = Vec::new();
    let mut backward = Vec::new();
    // Blocks still to solve, as (a start, a end, b start, b end). A list
    // instead of recursion: a long input must not be able to overflow the stack.
    let mut blocks = vec![(0usize, a.len(), 0usize, b.len())];
    while let Some((mut a0, mut a1, mut b0, mut b1)) = blocks.pop() {
        while a0 < a1 && b0 < b1 && a[a0] == b[b0] {
            out.push((a0, b0));
            a0 += 1;
            b0 += 1;
        }
        while a0 < a1 && b0 < b1 && a[a1 - 1] == b[b1 - 1] {
            a1 -= 1;
            b1 -= 1;
            out.push((a1, b1));
        }
        if a0 == a1 || b0 == b1 {
            continue;
        }
        let (n, m) = (a1 - a0, b1 - b0);
        let Some((x, y)) = split_point(&a[a0..a1], &b[b0..b1], &mut forward, &mut backward) else {
            continue; // given up: this block stays unmatched
        };
        // A split that does not make both halves smaller would loop for ever.
        if x > n || y > m || (x == 0 && y == 0) || (x == n && y == m) {
            continue;
        }
        blocks.push((a0, a0 + x, b0, b0 + y));
        blocks.push((a0 + x, a1, b0 + y, b1));
    }
    out.sort_unstable();
    // Belt and braces: whatever happened above, only hand back pairs that are
    // equal and strictly ascending on both sides.
    let mut checked: Vec<(usize, usize)> = Vec::with_capacity(out.len());
    for (i, j) in out {
        let ascending = checked.last().is_none_or(|&(pi, pj)| i > pi && j > pj);
        if ascending && a.get(i) == b.get(j) {
            checked.push((i, j));
        }
    }
    checked
}

/// A point on a shortest edit path from the start to the end of the edit
/// graph of `a` and `b`, near the middle of that path (Myers' "middle snake").
fn split_point(
    a: &[u32],
    b: &[u32],
    forward: &mut Vec<isize>,
    backward: &mut Vec<isize>,
) -> Option<(usize, usize)> {
    let n = a.len() as isize;
    let m = b.len() as isize;
    let delta = n - m;
    let odd = delta & 1 != 0;
    let max = (n + m + 1) / 2;
    let offset = max + 1;
    let size = (2 * max + 3) as usize;
    forward.clear();
    forward.resize(size, 0);
    backward.clear();
    backward.resize(size, 0);
    let at = |k: isize| (offset + k) as usize;

    for d in 0..=max {
        if d > MAX_DEPTH {
            return None;
        }
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && forward[at(k - 1)] < forward[at(k + 1)]) {
                forward[at(k + 1)]
            } else {
                forward[at(k - 1)] + 1
            };
            let mut y = x - k;
            let (x0, y0) = (x, y);
            while x < n && y < m && x >= 0 && y >= 0 && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            forward[at(k)] = x;
            let mirrored = delta - k;
            if odd && mirrored > -d && mirrored < d && x + backward[at(mirrored)] >= n {
                return point(x0, y0);
            }
            k += 2;
        }
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && backward[at(k - 1)] < backward[at(k + 1)]) {
                backward[at(k + 1)]
            } else {
                backward[at(k - 1)] + 1
            };
            let mut y = x - k;
            while x < n
                && y < m
                && x >= 0
                && y >= 0
                && a[(n - 1 - x) as usize] == b[(m - 1 - y) as usize]
            {
                x += 1;
                y += 1;
            }
            backward[at(k)] = x;
            let mirrored = delta - k;
            if !odd && mirrored >= -d && mirrored <= d && x + forward[at(mirrored)] >= n {
                return point(n - x, m - y);
            }
            k += 2;
        }
    }
    None
}

fn point(x: isize, y: isize) -> Option<(usize, usize)> {
    if x < 0 || y < 0 {
        return None;
    }
    Some((x as usize, y as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The textbook table method, for checking the fast one.
    fn table_len(a: &[u32], b: &[u32]) -> usize {
        let mut row = vec![0usize; b.len() + 1];
        for &x in a {
            let mut diagonal = 0;
            for (j, &y) in b.iter().enumerate() {
                let above = row[j + 1];
                row[j + 1] = if x == y {
                    diagonal + 1
                } else {
                    above.max(row[j])
                };
                diagonal = above;
            }
        }
        row[b.len()]
    }

    /// A small fixed pseudo-random sequence (xorshift), so the test needs no crate.
    fn noise(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    fn assert_valid(a: &[u32], b: &[u32], pairs: &[(usize, usize)]) {
        for window in pairs.windows(2) {
            assert!(
                window[0].0 < window[1].0 && window[0].1 < window[1].1,
                "not ascending"
            );
        }
        for &(i, j) in pairs {
            assert_eq!(a[i], b[j]);
        }
    }

    #[test]
    fn simple_cases() {
        assert_eq!(
            matches(&["a", "b", "c"], &["a", "b", "c"]),
            vec![(0, 0), (1, 1), (2, 2)]
        );
        assert_eq!(
            matches(&["a", "b", "c"], &["a", "x", "b", "c"]),
            vec![(0, 0), (1, 2), (2, 3)]
        );
        assert_eq!(matches(&["a", "b", "c"], &["a", "c"]), vec![(0, 0), (2, 1)]);
        assert_eq!(matches::<&str>(&[], &["a"]), vec![]);
        assert_eq!(matches(&["a"], &["b"]), vec![]);
    }

    #[test]
    fn agrees_with_the_table_method_on_random_input() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for round in 0..3000 {
            let alphabet = 1 + (noise(&mut seed) % 6) as u32;
            let len_a = (noise(&mut seed) % 40) as usize;
            // Every so often make the lengths very unequal.
            let len_b = if round % 7 == 0 {
                (noise(&mut seed) % 3) as usize
            } else {
                (noise(&mut seed) % 40) as usize
            };
            let a: Vec<u32> = (0..len_a)
                .map(|_| (noise(&mut seed) % alphabet as u64) as u32)
                .collect();
            let b: Vec<u32> = (0..len_b)
                .map(|_| (noise(&mut seed) % alphabet as u64) as u32)
                .collect();
            let pairs = matches_ids(&a, &b);
            assert_valid(&a, &b, &pairs);
            assert_eq!(pairs.len(), table_len(&a, &b), "a={a:?} b={b:?}");
        }
    }

    #[test]
    fn repeated_items_are_not_junk() {
        // 2,000 rungs alternating between two values, with one inserted.
        let a: Vec<u32> = (0..2000).map(|i| i % 2).collect();
        let mut b = a.clone();
        b.insert(1001, 7);
        let pairs = matches_ids(&a, &b);
        assert_valid(&a, &b, &pairs);
        assert_eq!(pairs.len(), 2000);
    }

    #[test]
    fn shifted_alternation_is_still_minimal() {
        let a: Vec<u32> = (0..3000).map(|i| i % 2).collect();
        let b: Vec<u32> = (0..3000).map(|i| (i + 1) % 2).collect();
        let pairs = matches_ids(&a, &b);
        assert_valid(&a, &b, &pairs);
        assert_eq!(pairs.len(), 2999);
    }

    #[test]
    fn nothing_in_common_is_quick() {
        let a: Vec<u32> = (0..50_000).collect();
        let b: Vec<u32> = (50_000..100_000).collect();
        assert!(matches_ids(&a, &b).is_empty());
    }
}
