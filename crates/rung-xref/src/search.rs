//! Ranked search over names, descriptions, comments, logic and text.
//!
//! Every searchable thing is one [`Doc`] with its text folded to lower case
//! once, when the index is built. A search folds the query, tests each
//! document with plain substring search and keeps the best. There is no
//! inverted index: a project of tens of thousands of rungs is a few
//! megabytes of text, which a linear pass covers in milliseconds, and
//! substring matching is what finds `Mtr` in `P101_Mtr_Run`.

use crate::index::Index;
use crate::names::fold;
use crate::types::{HitField, HitKind, SearchHit, SearchOptions};
use rung_model::Location;

/// The most query words looked at; the rest are ignored.
const MAX_TERMS: usize = 8;
/// How many places one word is tried in one text before settling for
/// "somewhere inside".
const MAX_PLACES: usize = 16;

const EXACT: u32 = 100;
const PREFIX: u32 = 80;
const WORD_START: u32 = 60;
const INSIDE: u32 = 40;

/// One searchable thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Doc {
    pub kind: HitKind,
    pub location: Location,
    pub text: String,
    pub detail: Option<String>,
    folded: String,
    folded_detail: Option<String>,
}

impl Doc {
    pub(crate) fn new(kind: HitKind, location: Location, text: &str, detail: Option<&str>) -> Self {
        let detail = detail.filter(|d| !d.trim().is_empty());
        Self {
            kind,
            location,
            text: text.to_string(),
            detail: detail.map(str::to_string),
            folded: fold(text),
            folded_detail: detail.map(fold),
        }
    }
}

/// How well one word matches one text: the whole of it, its start, the
/// start of a word in it, or somewhere inside. 0 for no match.
fn word_score(folded: &str, original: &str, term: &str) -> u32 {
    if folded == term {
        return EXACT;
    }
    if folded.starts_with(term) {
        return PREFIX;
    }
    let mut found = false;
    for (at, _) in folded.match_indices(term).take(MAX_PLACES) {
        found = true;
        if starts_word(folded, original, at) {
            return WORD_START;
        }
    }
    if found {
        INSIDE
    } else {
        0
    }
}

/// True when position `at` begins a word: after anything that is not a
/// letter or digit (`P101_Run`, `Motor.Run`), or at a capital after a small
/// letter (`MotorRun`).
fn starts_word(folded: &str, original: &str, at: usize) -> bool {
    let Some(before) = folded.get(..at).and_then(|head| head.chars().next_back()) else {
        return true;
    };
    if !before.is_alphanumeric() {
        return true;
    }
    // The original has the capitals. Folding keeps byte positions for all
    // but a few characters; when it did not, skip the test.
    if folded.len() != original.len() {
        return false;
    }
    let previous = original.get(..at).and_then(|head| head.chars().next_back());
    let current = original.get(at..).and_then(|tail| tail.chars().next());
    matches!((previous, current), (Some(p), Some(c)) if p.is_lowercase() && c.is_uppercase())
}

/// The base of a query word that looks like a member of a tag
/// (`timer1.dn`, `recipe[3]`).
fn base_of(term: &str) -> Option<&str> {
    let end = term.find(['.', '['])?;
    term.get(..end).filter(|base| !base.is_empty())
}

fn kind_weight(kind: HitKind) -> u32 {
    match kind {
        HitKind::Tag => 60,
        HitKind::Name => 50,
        HitKind::Comment => 20,
        HitKind::Text => 5,
        HitKind::Logic => 0,
    }
}

/// Scores a document, or `None` when a word of the query is missing from it.
fn score(doc: &Doc, terms: &[String], phrase: &str) -> Option<(u32, HitField)> {
    let mut total = 0u32;
    let mut in_text = false;
    let mut in_detail = false;
    for term in terms {
        let mut text = word_score(&doc.folded, &doc.text, term);
        if text == 0 && doc.kind == HitKind::Tag {
            // `Timer1.DN` finds the tag `Timer1`.
            if let Some(base) = base_of(term) {
                text = word_score(&doc.folded, &doc.text, base) * 9 / 10;
            }
        }
        let detail = match (&doc.folded_detail, &doc.detail) {
            (Some(folded), Some(original)) => word_score(folded, original, term) / 2,
            _ => 0,
        };
        if text == 0 && detail == 0 {
            return None;
        }
        if text >= detail {
            in_text = true;
            total += text;
        } else {
            in_detail = true;
            total += detail;
        }
    }
    let count = u32::try_from(terms.len()).unwrap_or(u32::MAX).max(1);
    let mut points = total * 10 / count + kind_weight(doc.kind);
    // Short texts first: `Run` before `Run_Permissive_Delay_Timer`.
    let length = u32::try_from(doc.folded.len()).unwrap_or(u32::MAX).min(64);
    points += (64 - length) / 4;
    if terms.len() > 1 && doc.folded.contains(phrase) {
        points += 50;
    }
    let field = match (in_text, in_detail) {
        (true, true) => HitField::Both,
        (false, true) => HitField::Detail,
        _ => HitField::Text,
    };
    Some((points, field))
}

impl Index {
    /// Finds `query` in tag names and descriptions, object names, rung
    /// comments, logic and text, without regard to case, best first.
    ///
    /// Every word of the query must be found. A whole-name match ranks above
    /// a match at the start, then at the start of a word (`run` in
    /// `Motor1_Run` or `MotorRun`), then anywhere inside; names rank above
    /// comments, comments above logic. At most [`DEFAULT_SEARCH_LIMIT`]
    /// hits; use [`Index::search_with`] for another limit.
    ///
    /// [`DEFAULT_SEARCH_LIMIT`]: crate::DEFAULT_SEARCH_LIMIT
    pub fn search(&self, query: &str) -> Vec<SearchHit> {
        self.search_with(query, &SearchOptions::default())
    }

    /// [`Index::search`] with a limit and a filter on what to look in.
    pub fn search_with(&self, query: &str, options: &SearchOptions) -> Vec<SearchHit> {
        let terms: Vec<String> = query.split_whitespace().take(MAX_TERMS).map(fold).collect();
        if terms.is_empty() || options.limit == 0 {
            return Vec::new();
        }
        let phrase = terms.join(" ");
        let wanted = |kind: HitKind| {
            options
                .kinds
                .as_ref()
                .is_none_or(|kinds| kinds.contains(&kind))
        };
        let mut found: Vec<(u32, HitField, usize)> = self
            .docs
            .iter()
            .enumerate()
            .filter(|(_, doc)| wanted(doc.kind))
            .filter_map(|(number, doc)| {
                score(doc, &terms, &phrase).map(|(points, field)| (points, field, number))
            })
            .collect();
        // Best first; equal scores keep project order.
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.2.cmp(&b.2)));
        found.truncate(options.limit);
        found
            .into_iter()
            .filter_map(|(points, field, number)| {
                let doc = self.docs.get(number)?;
                Some(SearchHit {
                    kind: doc.kind,
                    location: doc.location.clone(),
                    text: doc.text.clone(),
                    detail: doc.detail.clone(),
                    matched: field,
                    score: points,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_scores() {
        let s = |text: &str, term: &str| word_score(&fold(text), text, term);
        assert_eq!(s("Run", "run"), EXACT);
        assert_eq!(s("Run_Cmd", "run"), PREFIX);
        assert_eq!(s("Motor1_Run", "run"), WORD_START);
        assert_eq!(s("MotorRun", "run"), WORD_START);
        assert_eq!(s("Motor.Run", "run"), WORD_START);
        assert_eq!(s("Trunk", "run"), INSIDE);
        assert_eq!(s("Stop", "run"), 0);
        // The first place is inside a word, a later one starts a word.
        assert_eq!(s("Trunk_Run", "run"), WORD_START);
    }

    #[test]
    fn folding_that_changes_length_does_not_break_positions() {
        // U+0130 folds to two characters; positions no longer line up.
        let text = "İİİxRun";
        assert_eq!(word_score(&fold(text), text, "run"), INSIDE);
        assert!(word_score(&fold("ÄRGER_Run"), "ÄRGER_Run", "run") == WORD_START);
    }

    #[test]
    fn member_queries_find_the_base() {
        assert_eq!(base_of("timer1.dn"), Some("timer1"));
        assert_eq!(base_of("recipe[3].speed"), Some("recipe"));
        assert_eq!(base_of("plain"), None);
        assert_eq!(base_of(".dn"), None);
    }
}
