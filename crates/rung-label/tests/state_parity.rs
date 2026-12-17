//! Card to state, and a state cut to a token budget, compared with what
//! the code that builds the training records gives (it is not part of this
//! repository).
//!
//! `tests/data/fit_expected.jsonl` holds what the training code's own `fit`
//! gives for the cards in `tests/data/fit_cards.txt` (cards of the made-up
//! project as card version 2 wrote them: cutting a state does not depend on
//! the card version), counted with the small hand-written vocabulary.

use rung_label::{fit, state, Cut, Tokenizer};
use std::path::{Path, PathBuf};

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn states_are_made_and_cut_as_expected() {
    let vocabulary = read(&data().join("synthetic_vocab.json"));
    let tokenizer =
        Tokenizer::from_reader(vocabulary.as_bytes()).unwrap_or_else(|error| panic!("{error}"));
    let cards = read(&data().join("fit_cards.txt"));
    let cards: Vec<&str> = cards
        .strip_suffix('\n')
        .unwrap_or(&cards)
        .split("\n-----\n")
        .collect();

    let mut seen = Vec::new();
    for line in read(&data().join("fit_expected.jsonl")).lines() {
        let row: serde_json::Value =
            serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line}"));
        let card = usize::try_from(row["card"].as_u64().unwrap_or(u64::MAX))
            .ok()
            .and_then(|n| cards.get(n));
        let card = card.unwrap_or_else(|| panic!("no such card: {line}"));
        let limit = usize::try_from(row["limit"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX);
        let (fitted, cut) = fit(&state(card), |text| tokenizer.encode(text).len(), limit);
        let cut = match cut {
            Cut::None => "none",
            Cut::Blocks => "blocks",
            Cut::Lines => "lines",
            Cut::Tokens => "tokens",
        };
        assert_eq!(
            (fitted.as_str(), cut),
            (
                row["fitted"].as_str().unwrap_or(""),
                row["cut"].as_str().unwrap_or("")
            )
        );
        assert!(tokenizer.encode(&fitted).len() <= limit);
        seen.push(cut);
    }
    for cut in ["none", "blocks", "lines", "tokens"] {
        assert!(seen.contains(&cut), "no expected row is cut by {cut}");
    }
}
