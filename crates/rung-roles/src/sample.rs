//! A made-up model for tests: a weights file a few kilobytes long whose
//! numbers were set by hand, not trained.
//!
//! It reads a tag's name and nothing else. A name with the word `trip`,
//! `bypass`, `interlock` or `permissive` in it gets that class, surely; a
//! name with two of them gets one of the two at about even odds; any other
//! name gets `other`. That is enough to see that each tag receives its own
//! answer and that a tag the model does not point out is left alone.
//!
//! How: the name sits at tokens 5 to 10 of the input. The position
//! embedding marks those places, the one attention head of the one block
//! lets `[Q_ROLE]` look at them alone, and the class head reads which of the
//! four word embeddings it saw.

use crate::weights::{encode, FORMAT};
use crate::CLASSES;
use rung_label::{CARD_VERSION, SPECIALS};

/// The name the sample model gives itself.
pub const NAME: &str = "sample";

/// The cut the sample settings show from.
pub const SHOW_FROM: f32 = 0.9;

/// The settings file that goes with the sample weights.
pub fn settings() -> String {
    settings_showing_from(SHOW_FROM)
}

/// The same settings with another cut.
pub fn settings_showing_from(cut: f32) -> String {
    serde_json::json!({
        "name": NAME,
        "outputs": { "classes": CLASSES },
        "display_cut": cut,
        "strict_cut": cut.max(0.95),
    })
    .to_string()
}

const WORDS: [&str; 4] = ["permissive", "interlock", "trip", "bypass"];
const WIDTH: usize = 8;
const POSITIONS: usize = 96;
/// The dimension that marks `[Q_ROLE]`, and the one that marks a place where a name is.
const ASKS: usize = 4;
const NAME_PLACE: usize = 5;
const NAME_PLACES: std::ops::RangeInclusive<usize> = 5..=10;

struct Table {
    rows: usize,
    cols: usize,
    numbers: Vec<f32>,
}

impl Table {
    fn zeros(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            numbers: vec![0.0; rows * cols],
        }
    }

    fn set(mut self, row: usize, col: usize, value: f32) -> Self {
        self.numbers[row * self.cols + col] = value;
        self
    }
}

/// The sample weights file. `card_version` is the one this build writes.
pub fn weights() -> Vec<u8> {
    weights_for_cards(CARD_VERSION)
}

/// The same file, saying it was trained on another version of the card text.
pub fn weights_for_cards(card_version: u32) -> Vec<u8> {
    let mut tokens: Vec<&str> = SPECIALS.to_vec();
    tokens.extend(["tag", ":"]);
    let first_word = tokens.len();
    tokens.extend(WORDS);
    let question = SPECIALS
        .iter()
        .position(|token| *token == "[Q_ROLE]")
        .unwrap_or(0);

    let mut emb = Table::zeros(tokens.len(), WIDTH).set(question, ASKS, 4.0);
    for word in 0..WORDS.len() {
        emb = emb.set(first_word + word, word, 1.0);
    }
    let mut pos = Table::zeros(POSITIONS, WIDTH);
    for place in NAME_PLACES {
        pos = pos.set(place, NAME_PLACE, 4.0);
    }
    // Query: am I the question. Key: am I part of the name. Value: which word am I.
    let mut qkv = Table::zeros(3 * WIDTH, WIDTH)
        .set(0, ASKS, 3.0 * (WIDTH as f32).sqrt())
        .set(WIDTH, NAME_PLACE, 1.0);
    let mut o = Table::zeros(WIDTH, WIDTH);
    let mut role = Table::zeros(CLASSES.len(), WIDTH);
    // A word's class scores how far its own word stands above the four
    // together; `other` scores a constant that wins when none does.
    let mut role_bias = vec![0.0; CLASSES.len()];
    let place_of = |name: &str| CLASSES.iter().position(|class| *class == name).unwrap_or(0);
    for (word, name) in WORDS.iter().enumerate() {
        qkv = qkv.set(2 * WIDTH + word, word, 40.0);
        o = o.set(word, word, 1.0);
        for other in 0..WORDS.len() {
            role = role.set(
                place_of(name),
                other,
                if other == word { 75.0 } else { -25.0 },
            );
        }
    }
    role_bias[place_of("other")] = 10.0;

    let ones = || vec![1.0; WIDTH];
    let zeros = |length: usize| vec![0.0; length];
    let mut tensors: Vec<(String, Vec<usize>, Vec<f32>)> = Vec::new();
    let mut table = |name: &str, table: Table| {
        tensors.push((
            name.to_string(),
            vec![table.rows, table.cols],
            table.numbers,
        ))
    };
    table("emb.weight", emb);
    table("pos.weight", pos);
    table("blocks.0.qkv.weight", qkv);
    table("blocks.0.o.weight", o);
    table("blocks.0.ff.0.weight", Table::zeros(4 * WIDTH, WIDTH));
    table("blocks.0.ff.2.weight", Table::zeros(WIDTH, 4 * WIDTH));
    table("role.weight", role);
    table("protective.weight", Table::zeros(1, WIDTH));
    let mut row = |name: &str, numbers: Vec<f32>| {
        tensors.push((name.to_string(), vec![numbers.len()], numbers))
    };
    for norm in ["blocks.0.ln1", "blocks.0.ln2", "norm"] {
        row(&format!("{norm}.weight"), ones());
        row(&format!("{norm}.bias"), zeros(WIDTH));
    }
    row("blocks.0.qkv.bias", zeros(3 * WIDTH));
    row("blocks.0.o.bias", zeros(WIDTH));
    row("blocks.0.ff.0.bias", zeros(4 * WIDTH));
    row("blocks.0.ff.2.bias", zeros(WIDTH));
    row("role.bias", role_bias);
    row("protective.bias", zeros(1));

    let list = |items: &[&str]| serde_json::to_string(items).unwrap_or_default();
    encode(
        &[
            ("format", FORMAT.to_string()),
            ("name", NAME.to_string()),
            ("card_version", card_version.to_string()),
            ("heads", "1".to_string()),
            ("roles", list(&CLASSES)),
            ("tokens", list(&tokens)),
        ],
        &tensors,
    )
}
