//! The tokenizer compared, id for id, with the model's training code.
//!
//! The expected ids are those of the training code's tokenizer.

use rung_label::{state, Tokenizer, MAX_LEN, QUESTION_TOKENS};
use std::fs::File;
use std::path::{Path, PathBuf};

const SEPARATOR: &str = "\n-----\n";

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

fn tokenizer(path: &Path) -> Tokenizer {
    let file = File::open(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    Tokenizer::from_reader(file).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// One line of an expected-encodings file.
struct Expected {
    text: String,
    ids: Vec<u32>,
    packed: Vec<u32>,
}

fn expected(path: &Path) -> Vec<Expected> {
    let ids = |row: &serde_json::Value, key: &str| -> Vec<u32> {
        let list = row[key]
            .as_array()
            .unwrap_or_else(|| panic!("{}: no {key}", path.display()));
        list.iter()
            .map(|id| {
                id.as_u64()
                    .and_then(|id| u32::try_from(id).ok())
                    .unwrap_or(u32::MAX)
            })
            .collect()
    };
    let lines =
        std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    lines
        .lines()
        .map(|line| {
            let row: serde_json::Value =
                serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line}"));
            Expected {
                text: row["text"].as_str().unwrap_or_default().to_string(),
                ids: ids(&row, "ids"),
                packed: ids(&row, "packed"),
            }
        })
        .collect()
}

/// Number of rows whose ids or packed input differ, each one printed.
fn differences(tokenizer: &Tokenizer, rows: &[Expected]) -> usize {
    let mut differ = 0;
    for row in rows {
        let ids = tokenizer.encode(&row.text);
        let packed = tokenizer.pack(&row.text, MAX_LEN);
        if ids != row.ids || packed != row.packed {
            differ += 1;
            println!(
                "differs: {:?}\n  expected {:?}\n  found    {:?}",
                row.text, row.ids, ids
            );
        }
    }
    differ
}

#[test]
fn hand_written_texts_encode_to_the_expected_ids() {
    let tokenizer = tokenizer(&data().join("synthetic_vocab.json"));
    let rows = expected(&data().join("synthetic_encodings.jsonl"));
    let texts: Vec<String> = serde_json::from_str(
        &std::fs::read_to_string(data().join("synthetic_texts.json"))
            .unwrap_or_else(|error| panic!("{error}")),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        rows.iter().map(|row| row.text.as_str()).collect::<Vec<_>>(),
        texts,
        "regenerate the encodings"
    );
    assert_eq!(differences(&tokenizer, &rows), 0);
    assert!(
        rows.iter()
            .any(|row| row.ids.len() + QUESTION_TOKENS.len() > MAX_LEN),
        "one text must be cut"
    );
    assert!(
        rows.iter().any(|row| row.ids.contains(&rung_label::UNK)),
        "one text must hold an unknown word"
    );
}

/// Every committed expected card, in the order an encodings file lists
/// them.
fn expected_cards() -> Vec<String> {
    fn files_under(folder: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        // Folders are walked after the files beside them, both by name.
        entries.sort();
        let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) =
            entries.into_iter().partition(|path| path.is_dir());
        out.extend(
            files
                .into_iter()
                .filter(|path| path.extension().is_some_and(|e| e == "cards")),
        );
        for folder in folders {
            files_under(&folder, out);
        }
    }
    let mut files = Vec::new();
    files_under(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/label_cards"),
        &mut files,
    );
    files_under(&data().join("projects"), &mut files);
    let mut cards = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let text = text.strip_suffix('\n').unwrap_or(&text);
        cards.extend(
            text.split(SEPARATOR)
                .filter(|card| !card.is_empty())
                .map(str::to_string),
        );
    }
    cards
}

/// With the model's own vocabulary, which comes with the weights and is not
/// in this repository. Point `RUNG_LABEL_VOCAB` at the vocabulary and
/// `RUNG_LABEL_ENCODINGS` at the expected encodings made with it, then run
/// `cargo test -p rung-label -- --ignored`.
#[test]
#[ignore = "needs the model vocabulary: set RUNG_LABEL_VOCAB and RUNG_LABEL_ENCODINGS"]
fn every_fixture_state_encodes_to_the_expected_ids() {
    let variable =
        |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name}")));
    let tokenizer = tokenizer(&variable("RUNG_LABEL_VOCAB"));
    let rows = expected(&variable("RUNG_LABEL_ENCODINGS"));

    // The states themselves: card to state, as the training records do it.
    let states: Vec<String> = expected_cards().iter().map(|card| state(card)).collect();
    assert_eq!(
        states.len(),
        rows.len(),
        "the encodings were made from other cards: regenerate them"
    );
    let other_states = states
        .iter()
        .zip(&rows)
        .filter(|(state, row)| **state != row.text)
        .count();

    let differ = differences(&tokenizer, &rows);
    let tokens: usize = rows.iter().map(|row| row.ids.len()).sum();
    let cut = rows
        .iter()
        .filter(|row| row.ids.len() + QUESTION_TOKENS.len() > MAX_LEN)
        .count();
    println!(
        "{} states, {tokens} tokens, {cut} cut at {MAX_LEN}, vocabulary of {}: {other_states} states differ, {differ} encodings differ",
        rows.len(),
        tokenizer.vocabulary_size()
    );
    assert_eq!((other_states, differ), (0, 0));
}
