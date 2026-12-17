//! Text helpers that behave as the Python that defined the card does.
//!
//! The card text was fixed by a Python program, and the model was trained on
//! what that program wrote. Lengths and cuts are therefore counted in
//! characters (Unicode scalar values), never in bytes, and "white space"
//! means what Python's `str.strip` means.

use rung_model::text::nfc;

/// True for the characters Python's `str.isspace` accepts: Unicode white
/// space and the four separators U+001C to U+001F.
pub(crate) fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Python's `str.strip()`.
pub(crate) fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// Python's `str.lower()`.
pub(crate) fn lower(text: &str) -> String {
    text.to_lowercase()
}

/// The first `count` characters of `text`.
pub(crate) fn head(text: &str, count: usize) -> &str {
    match text.char_indices().nth(count) {
        Some((end, _)) => text.get(..end).unwrap_or(text),
        None => text,
    }
}

/// Control and format characters, private use and line separators: what
/// must never reach a card line. Each becomes a space.
fn is_unsafe(c: char) -> bool {
    matches!(
        u32::from(c),
        0x00..=0x1f
            | 0x7f..=0x9f
            | 0xad
            | 0x600..=0x605
            | 0x61c
            | 0x6dd
            | 0x70f
            | 0x180e
            | 0x200b..=0x200f
            | 0x2028..=0x202e
            | 0x2060..=0x206f
            | 0xd800..=0xf8ff
            | 0xfeff
            | 0xfff9..=0xfffb
            | 0xe0000..=0xe0fff
            | 0xf0000..=0x10ffff
    )
}

/// File text made safe for one line of a card: NFC, no control or format
/// characters, white space collapsed to single spaces, ends trimmed.
pub(crate) fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for c in nfc(text).chars() {
        if is_unsafe(c) || c.is_whitespace() {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(c);
        }
    }
    out
}

/// [`clean`], then cut at `limit` characters with `…` where it was cut.
pub(crate) fn clean_to(text: &str, limit: usize) -> String {
    let cleaned = clean(text);
    if cleaned.chars().count() <= limit {
        return cleaned;
    }
    let mut cut = head(&cleaned, limit).trim_end().to_string();
    cut.push('…');
    cut
}

/// [`clean_to`] of an optional field; `None` when nothing is left.
pub(crate) fn clean_some(text: Option<&str>, limit: usize) -> Option<String> {
    let cleaned = clean_to(text.unwrap_or(""), limit);
    (!cleaned.is_empty()).then_some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaning_collapses_and_trims() {
        assert_eq!(clean("  a \t\r\n b\u{0}\u{200b}c  "), "a b c");
        assert_eq!(clean("\u{1}"), "");
        assert_eq!(clean("Cafe\u{301}"), "Caf\u{e9}");
        assert_eq!(clean("a\u{a0}\u{3000}b"), "a b");
    }

    #[test]
    fn cutting_counts_characters_and_drops_the_space_before_the_mark() {
        assert_eq!(clean_to("héllo wörld", 6), "héllo…");
        assert_eq!(clean_to("héllo", 5), "héllo");
        assert_eq!(clean_some(Some(" \u{7f} "), 10), None);
    }

    #[test]
    fn slices_count_characters() {
        assert_eq!(head("héllo", 2), "hé");
        assert_eq!(strip("\u{1c} x \u{1f}"), "x");
    }
}
