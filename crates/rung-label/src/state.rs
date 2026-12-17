//! From a card to the text a model reads (its "state").
//!
//! Two steps, both as the code that trains the model builds its records
//! (that code is not part of this repository):
//!
//! 1. [`state`] drops the `id:` and `controller:` lines, so a model cannot
//!    key on a project or on a controller name.
//! 2. [`fit`] shortens a state that is over a token budget by dropping whole
//!    usage places from the end, and rewrites the `shown:` line to say how
//!    many are left. Tokens are counted by whoever calls: the budget belongs
//!    to a model, not to the card.

/// Lines of a card that a model is not shown.
const HIDDEN: [&str; 2] = ["id:", "controller:"];

/// The model input for a card: the card without its hidden lines.
pub fn state(card: &str) -> String {
    let lines: Vec<&str> = lines_of(card.trim_matches('\n'))
        .into_iter()
        .filter(|line| !HIDDEN.iter().any(|h| line.starts_with(h)))
        .collect();
    lines.join("\n")
}

/// How [`fit`] made a state fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// It fitted as it was.
    None,
    /// Whole usage places were dropped from the end.
    Blocks,
    /// The header and the first usage place were still too long: lines of
    /// that place were dropped from the end.
    Lines,
    /// Still too long: the text was cut from the end, 3 % at a time.
    Tokens,
}

/// `state` made to fit `limit` tokens as `count` counts them.
///
/// `count` must never count more for a shorter text made by this function
/// (dropping places, lines or characters from the end); every tokenizer
/// that counts tokens of the whole text does.
pub fn fit(state: &str, count: impl Fn(&str) -> usize, limit: usize) -> (String, Cut) {
    if count(state) <= limit {
        return (state.to_string(), Cut::None);
    }
    let (header, blocks) = split_blocks(state);
    // The most places that fit, by bisection.
    let (mut low, mut high) = (0, blocks.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        if count(&join(&header, blocks.get(..middle).unwrap_or(&[]))) <= limit {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    if low > 0 {
        return (join(&header, blocks.get(..low).unwrap_or(&[])), Cut::Blocks);
    }
    let first = join(&header, blocks.get(..1).unwrap_or(&[]));
    let mut lines = lines_of(&first);
    while lines.len() > header.len() + 1 && count(&lines.join("\n")) > limit {
        lines.pop();
    }
    let mut text = lines.join("\n");
    if count(&text) <= limit {
        return (text, Cut::Lines);
    }
    while !text.is_empty() && count(&text) > limit {
        let keep = (text.chars().count() as f64 * 0.97) as usize;
        text = text.chars().take(keep).collect();
    }
    (text, Cut::Tokens)
}

/// How many usage places a state shows.
pub fn places_shown(state: &str) -> usize {
    split_blocks(state).1.len()
}

/// The header lines of a state and its usage places, each with its lines.
fn split_blocks(state: &str) -> (Vec<&str>, Vec<Vec<&str>>) {
    let mut header = Vec::new();
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    for line in lines_of(state) {
        if starts_block(line) {
            blocks.push(vec![line]);
        } else if let Some(block) = blocks.last_mut() {
            block.push(line);
        } else {
            header.push(line);
        }
    }
    (header, blocks)
}

/// The header and these places as one text, the `shown:` line corrected.
fn join(header: &[&str], blocks: &[Vec<&str>]) -> String {
    let mut lines: Vec<String> = header
        .iter()
        .map(|line| match places_total(line) {
            Some(total) => format!("shown: {} of {total} places", blocks.len()),
            None => (*line).to_string(),
        })
        .collect();
    lines.extend(blocks.iter().flatten().map(|line| (*line).to_string()));
    lines.join("\n")
}

/// True for the first line of a usage place: `[reads] Program / Routine rung 3`.
fn starts_block(line: &str) -> bool {
    let Some((mark, _)) = line
        .strip_prefix('[')
        .and_then(|rest| rest.split_once("] "))
    else {
        return false;
    };
    !mark.is_empty()
        && mark
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '+' || c == ' ')
}

/// The total of a `shown: N of M places` line, as written.
fn places_total(line: &str) -> Option<&str> {
    let (shown, total) = line
        .strip_prefix("shown: ")?
        .strip_suffix(" places")?
        .split_once(" of ")?;
    let is_number = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    (is_number(shown) && is_number(total)).then_some(total)
}

/// Splits where Python's `str.splitlines` does. A card only ever holds
/// `\n`, the rest is for text that did not come from [`card`](crate::card).
fn lines_of(text: &str) -> Vec<&str> {
    let is_break = |c: char| {
        matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if !is_break(c) {
            continue;
        }
        lines.push(text.get(start..at).unwrap_or(""));
        start = at + c.len_utf8();
        if c == '\r' && chars.peek().is_some_and(|(_, next)| *next == '\n') {
            chars.next();
            start += 1;
        }
    }
    if start < text.len() {
        lines.push(text.get(start..).unwrap_or(""));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: &str = "id: 0123456789ab/controller/Run\ntag: Run\nscope: controller\ncontroller: Line4 (1756-L83E)\ntype: BOOL\ndescription: (none)\nuses in logic: 3, in 3 rungs or lines\nread: XIC 2\nwritten: OTE 1\nshown: 3 of 3 places\n[writes] Main / Motor rung 0\n    comment: seal in\n    XIC(Start) OTE(Run)\n[reads] Main / Motor rung 1\n    XIC(Run) OTE(Lamp)\n[reads] Main / Motor rung 2\n    XIC(Run) TON(T1,?,?)";

    fn words(text: &str) -> usize {
        text.split_whitespace().count()
    }

    #[test]
    fn the_state_has_no_id_and_no_controller_line() {
        let state = state(CARD);
        assert!(state.starts_with("tag: Run\nscope: controller\ntype: BOOL\n"));
        assert!(!state.contains("0123456789ab") && !state.contains("Line4"));
        assert_eq!(places_shown(&state), 3);
        assert_eq!(super::state("\n\nid: x\ntag: A\n\n"), "tag: A");
    }

    #[test]
    fn a_state_that_fits_is_left_alone() {
        let state = state(CARD);
        assert_eq!(fit(&state, words, 1000), (state.clone(), Cut::None));
    }

    #[test]
    fn whole_places_go_first_and_the_shown_line_follows() {
        let state = state(CARD);
        let all = words(&state);
        let (cut, how) = fit(&state, words, all - 1);
        assert_eq!(how, Cut::Blocks);
        assert_eq!(places_shown(&cut), 2);
        assert!(cut.contains("shown: 2 of 3 places") && !cut.contains("TON"));
        let (cut, how) = fit(&state, words, all - 9);
        assert_eq!((places_shown(&cut), how), (1, Cut::Blocks));
        assert!(cut.ends_with("XIC(Start) OTE(Run)"));
    }

    #[test]
    fn then_lines_then_the_text_itself() {
        let state = state(CARD);
        let header = words(state.split("\n[").next().unwrap_or(""));
        let (cut, how) = fit(&state, words, header + 9);
        assert_eq!(how, Cut::Lines);
        assert!(cut.ends_with("    comment: seal in"), "{cut}");
        let (cut, how) = fit(&state, words, 4);
        assert_eq!(how, Cut::Tokens);
        assert!(words(&cut) <= 4 && state.starts_with(&cut));
        assert_eq!(fit(&state, |_| 9, 4), (String::new(), Cut::Tokens));
    }

    #[test]
    fn lines_split_as_python_splits_them() {
        assert_eq!(lines_of("a\r\nb\rc\u{2028}d\n"), vec!["a", "b", "c", "d"]);
        assert_eq!(lines_of(""), Vec::<&str>::new());
        assert_eq!(lines_of("\n\na"), vec!["", "", "a"]);
    }
}
