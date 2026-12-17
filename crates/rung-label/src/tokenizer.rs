//! The tokenizer of the small tag-role model: state text to token ids.
//!
//! Two steps, both plain loops over characters, as the model's training
//! code has them:
//!
//! 1. Words. A newline is the token `[NL]`. Any other character at or below
//!    U+0020, and the underscore, separate words and are dropped. A run of
//!    ASCII letters is cut where the case changes (`MotorRunCmd` is
//!    `motor run cmd`, `PIDLoop` is `pid loop`) and lower-cased. A run of
//!    ASCII digits is one word. Every other character is a word by itself.
//! 2. Pieces (WordPiece). For each word, the longest vocabulary entry that
//!    is a prefix of what is left; pieces after the first are looked up with
//!    `##` in front. A word with a part that has no entry, or longer than
//!    [`MAX_WORD`] characters, is `[UNK]` as a whole.
//!
//! The vocabulary is a JSON file, `{"tokens": [...]}`, where a token's id is
//! its position. It comes with the model weights and is not part of this
//! repository; it is read from wherever the caller keeps it.

use std::collections::HashMap;
use std::fmt;
use std::io::Read;

/// The tokens every vocabulary starts with, in this order.
pub const SPECIALS: [&str; 6] = ["[PAD]", "[UNK]", "[CLS]", "[Q_ROLE]", "[Q_PROT]", "[NL]"];
/// Padding.
pub const PAD: u32 = 0;
/// A word the vocabulary cannot spell.
pub const UNK: u32 = 1;
/// Start of the input.
pub const CLS: u32 = 2;
/// Where the model's answer to "what role" is read.
pub const Q_ROLE: u32 = 3;
/// Where the model's answer to "protective or not" is read.
pub const Q_PROT: u32 = 4;
/// A line end.
pub const NL: u32 = 5;
/// What the model input starts with, before the state's own tokens.
pub const QUESTION_TOKENS: [u32; 3] = [CLS, Q_ROLE, Q_PROT];
/// The mark on a piece that continues a word.
pub const CONTINUES: &str = "##";
/// The longest word, in characters, that is looked up at all.
pub const MAX_WORD: usize = 64;
/// A length to pack to, question tokens included, when no model sets one.
/// The model that reads the ids sets the limit: `rung-roles` packs to the
/// number of positions in its weights file, 512 for `tag-roles-3`.
pub const MAX_LEN: usize = 768;

/// The largest vocabulary file that is read.
const MAX_VOCABULARY_BYTES: u64 = 16 * 1024 * 1024;

/// Why a vocabulary could not be loaded.
#[derive(Debug)]
pub enum VocabularyError {
    /// The file could not be read.
    Io(std::io::Error),
    /// The file is larger than any vocabulary this tokenizer is meant for.
    TooLarge,
    /// The file is not the JSON this tokenizer reads.
    Json(serde_json::Error),
    /// The JSON is not a vocabulary for this tokenizer; the text says why.
    Unsupported(String),
}

impl fmt::Display for VocabularyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VocabularyError::Io(error) => write!(f, "the vocabulary could not be read: {error}"),
            VocabularyError::TooLarge => {
                write!(
                    f,
                    "the vocabulary is larger than {MAX_VOCABULARY_BYTES} bytes"
                )
            }
            VocabularyError::Json(error) => write!(f, "the vocabulary is not valid JSON: {error}"),
            VocabularyError::Unsupported(why) => {
                write!(f, "not a vocabulary for this tokenizer: {why}")
            }
        }
    }
}

impl std::error::Error for VocabularyError {}

/// One word of step 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word<'a> {
    Newline,
    /// A single character, or a run of digits, as written.
    Verbatim(&'a str),
    /// A run of ASCII letters, to be lower-cased.
    Letters(&'a str),
}

/// Step 1: cuts text into words.
fn words(text: &str) -> Vec<Word<'_>> {
    let bytes = text.as_bytes();
    let lower = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_lowercase);
    let upper = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_uppercase);
    let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let mut end = start + c.len_utf8();
        if c == '\n' {
            out.push(Word::Newline);
        } else if c <= ' ' || c == '_' {
            // A separator.
        } else if c.is_ascii_alphabetic() {
            // Cut before an upper-case letter that follows a lower-case one
            // or is followed by one.
            while (lower(end) || upper(end)) && !(upper(end) && (lower(end - 1) || lower(end + 1)))
            {
                end += 1;
                chars.next();
            }
            out.push(Word::Letters(text.get(start..end).unwrap_or("")));
        } else if c.is_ascii_digit() {
            while digit(end) {
                end += 1;
                chars.next();
            }
            out.push(Word::Verbatim(text.get(start..end).unwrap_or("")));
        } else {
            out.push(Word::Verbatim(text.get(start..end).unwrap_or("")));
        }
    }
    out
}

/// The tokenizer with its vocabulary loaded.
#[derive(Debug, Clone)]
pub struct Tokenizer {
    ids: HashMap<String, u32>,
    /// Length of the longest vocabulary entry, in characters.
    longest: usize,
    size: usize,
}

impl Tokenizer {
    /// A tokenizer over these tokens; a token's id is its position.
    ///
    /// The list must start with [`SPECIALS`]. Of two equal tokens the later
    /// position is used, as in the training code.
    pub fn new(tokens: Vec<String>) -> Result<Self, VocabularyError> {
        let starts_right =
            tokens.len() >= SPECIALS.len() && tokens.iter().zip(SPECIALS).all(|(a, b)| a == b);
        if !starts_right {
            return Err(VocabularyError::Unsupported(
                "the token list must start with [PAD] [UNK] [CLS] [Q_ROLE] [Q_PROT] [NL]"
                    .to_string(),
            ));
        }
        if u32::try_from(tokens.len()).is_err() {
            return Err(VocabularyError::Unsupported("too many tokens".to_string()));
        }
        let size = tokens.len();
        let longest = tokens
            .iter()
            .map(|token| token.chars().count())
            .max()
            .unwrap_or(0);
        let ids = tokens.into_iter().zip(0u32..).collect();
        Ok(Self { ids, longest, size })
    }

    /// Reads a vocabulary file: JSON with a `tokens` list. When the file
    /// also says how it is meant to be used (`specials`, `continues`,
    /// `max_word`), that must be what this tokenizer does.
    pub fn from_reader(reader: impl Read) -> Result<Self, VocabularyError> {
        let mut bytes = Vec::new();
        reader
            .take(MAX_VOCABULARY_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(VocabularyError::Io)?;
        if bytes.len() as u64 > MAX_VOCABULARY_BYTES {
            return Err(VocabularyError::TooLarge);
        }
        let file: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(VocabularyError::Json)?;
        let unsupported = |why: &str| VocabularyError::Unsupported(why.to_string());
        let expected = [
            ("specials", serde_json::json!(SPECIALS)),
            ("continues", serde_json::json!(CONTINUES)),
            ("max_word", serde_json::json!(MAX_WORD)),
        ];
        for (key, value) in expected {
            if file.get(key).is_some_and(|found| *found != value) {
                return Err(VocabularyError::Unsupported(format!(
                    "its `{key}` is not {value}"
                )));
            }
        }
        let tokens = file
            .get("tokens")
            .and_then(|tokens| tokens.as_array())
            .ok_or_else(|| unsupported("no `tokens` list"))?;
        let tokens: Option<Vec<String>> = tokens
            .iter()
            .map(|token| token.as_str().map(str::to_string))
            .collect();
        Self::new(tokens.ok_or_else(|| unsupported("a token that is not a string"))?)
    }

    /// Number of tokens in the vocabulary.
    pub fn vocabulary_size(&self) -> usize {
        self.size
    }

    /// Step 2 for one word.
    fn pieces(&self, word: &str, out: &mut Vec<u32>) {
        // Byte offset of every character, and of the end.
        let mut bounds: Vec<usize> = word.char_indices().map(|(at, _)| at).collect();
        bounds.push(word.len());
        let length = bounds.len() - 1;
        if length > MAX_WORD {
            out.push(UNK);
            return;
        }
        let first = out.len();
        let mut candidate = String::with_capacity(CONTINUES.len() + word.len());
        let mut start = 0;
        while start < length {
            let mut end = length.min(start + self.longest);
            let found = loop {
                if end == start {
                    break None;
                }
                candidate.clear();
                if start > 0 {
                    candidate.push_str(CONTINUES);
                }
                let (from, to) = (
                    bounds.get(start).copied().unwrap_or(0),
                    bounds.get(end).copied().unwrap_or(0),
                );
                candidate.push_str(word.get(from..to).unwrap_or(""));
                if let Some(id) = self.ids.get(candidate.as_str()) {
                    break Some(*id);
                }
                end -= 1;
            };
            let Some(id) = found else {
                out.truncate(first);
                out.push(UNK);
                return;
            };
            out.push(id);
            start = end;
        }
    }

    /// State text to ids, without the question tokens and without a limit.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        for word in words(text) {
            match word {
                Word::Newline => out.push(NL),
                Word::Verbatim(word) => self.pieces(word, &mut out),
                Word::Letters(word) => self.pieces(&word.to_ascii_lowercase(), &mut out),
            }
        }
        out
    }

    /// The model input for a state: [`QUESTION_TOKENS`], then the state's
    /// tokens, cut from the end at `max_len` ids (the longest input the
    /// model reads; [`MAX_LEN`] when there is no model to ask).
    pub fn pack(&self, state: &str, max_len: usize) -> Vec<u32> {
        let mut ids = QUESTION_TOKENS.to_vec();
        ids.extend(self.encode(state));
        ids.truncate(max_len);
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spelled(text: &str) -> Vec<String> {
        words(text)
            .into_iter()
            .map(|word| match word {
                Word::Newline => "[NL]".to_string(),
                Word::Verbatim(word) => word.to_string(),
                Word::Letters(word) => word.to_ascii_lowercase(),
            })
            .collect()
    }

    #[test]
    fn words_split_on_case_underscore_and_digits() {
        assert_eq!(
            spelled("XIC(Start_PB) OTE(Motor_Run)").join(" "),
            "xic ( start pb ) ote ( motor run )"
        );
        assert_eq!(
            spelled("MotorRunCmd PIDLoop XIC aB"),
            ["motor", "run", "cmd", "pid", "loop", "xic", "a", "b"]
        );
        assert_eq!(
            spelled("T12ab3\n_é…\t\u{1}x"),
            ["t", "12", "ab", "3", "[NL]", "é", "…", "x"]
        );
        assert_eq!(spelled("ABc"), ["a", "bc"]);
        assert!(spelled("").is_empty());
    }

    fn tokenizer(extra: &[&str]) -> Tokenizer {
        let tokens = SPECIALS
            .iter()
            .chain(extra)
            .map(|token| token.to_string())
            .collect();
        Tokenizer::new(tokens).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn pieces_are_the_longest_prefix_and_then_marked() {
        let tok = tokenizer(&["motor", "mot", "##or", "##s", "(", "1", "##2"]);
        assert_eq!(tok.encode("Motor"), [6]);
        assert_eq!(tok.encode("motors"), [6, 9]);
        assert_eq!(tok.encode("mots\n(12"), [7, 9, NL, 10, 11, 12]);
        // One part without an entry makes the whole word unknown.
        assert_eq!(tok.encode("motorx 1"), [UNK, 11]);
        assert_eq!(tok.encode(&"m".repeat(MAX_WORD + 1)), [UNK]);
    }

    #[test]
    fn packing_adds_the_question_tokens_and_cuts_at_the_limit() {
        let tok = tokenizer(&["a"]);
        assert_eq!(tok.pack("a a", 10), [CLS, Q_ROLE, Q_PROT, 6, 6]);
        assert_eq!(tok.pack("a a", 4), [CLS, Q_ROLE, Q_PROT, 6]);
        assert_eq!(tok.pack("a a", 2), [CLS, Q_ROLE]);
        assert!(tok.pack("", 0).is_empty());
    }

    #[test]
    fn a_vocabulary_is_checked_when_it_is_loaded() {
        let good = r###"{"format":"cardtok 1","continues":"##","max_word":64,"tokens":["[PAD]","[UNK]","[CLS]","[Q_ROLE]","[Q_PROT]","[NL]","a","a"]}"###;
        let tok = Tokenizer::from_reader(good.as_bytes()).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(tok.vocabulary_size(), 8);
        // Of two equal tokens the later one is used.
        assert_eq!(tok.encode("a"), [7]);
        for bad in [
            "",
            "[]",
            "{}",
            r#"{"tokens": "x"}"#,
            r#"{"tokens": ["[PAD]"]}"#,
            r#"{"tokens": ["[PAD]","[UNK]","[CLS]","[Q_ROLE]","[Q_PROT]","[NL]", 7]}"#,
            r#"{"tokens": ["[UNK]","[PAD]","[CLS]","[Q_ROLE]","[Q_PROT]","[NL]"]}"#,
            r#"{"max_word": 32, "tokens": ["[PAD]","[UNK]","[CLS]","[Q_ROLE]","[Q_PROT]","[NL]"]}"#,
            r#"{"continues": "@@", "tokens": ["[PAD]","[UNK]","[CLS]","[Q_ROLE]","[Q_PROT]","[NL]"]}"#,
        ] {
            assert!(Tokenizer::from_reader(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
