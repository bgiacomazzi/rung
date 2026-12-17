//! Prints what the model answers, one JSON line a card, to compare with
//! what the training code's model answers.
//!
//! ```text
//! cargo run --release -p rung-roles --example answers -- <weights> <project>...
//! cargo run --release -p rung-roles --example answers -- <weights> --states <states.jsonl>
//! ```
//!
//! With project files, the cards are the ones this build writes for them.
//! With `--states`, each line of the file is `{"id": ..., "state": ...}`.
//! Each line out holds the id, the state, the token ids and the logits.

use rung_formats::ReadOptions;
use rung_label::{state, Cards};
use rung_roles::RoleModel;
use std::io::{BufRead, Write};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (weights, rest) = args
        .split_first()
        .ok_or("usage: answers <weights> <project>... | --states <file>")?;
    let model = RoleModel::read(Path::new(weights))?;
    let mut states: Vec<(String, String)> = Vec::new();
    if let [flag, file] = rest {
        if flag == "--states" {
            for line in std::io::BufReader::new(std::fs::File::open(file)?).lines() {
                let row: serde_json::Value = serde_json::from_str(&line?)?;
                let text = |key: &str| row[key].as_str().unwrap_or_default().to_string();
                states.push((text("id"), text("state")));
            }
        }
    }
    if states.is_empty() {
        for file in rest {
            let project = rung_formats::open(Path::new(file), &ReadOptions::default())?;
            for (tag, card) in Cards::new(&project, "").all() {
                let scope = tag.program.as_deref().unwrap_or("controller");
                states.push((format!("{file}/{scope}/{}", tag.name), state(&card)));
            }
        }
    }
    let started = std::time::Instant::now();
    let mut out = std::io::stdout().lock();
    let mut scratch = rung_roles::Scratch::default();
    for (id, state) in &states {
        let ids = model.ids(state);
        let answer = model
            .answer_in(state, &mut scratch)
            .ok_or("the model gave no answer")?;
        let line = serde_json::json!({ "id": id, "state": state, "ids": ids, "role": answer.role, "protective": answer.protective });
        writeln!(out, "{line}")?;
    }
    eprintln!(
        "{} cards in {:.2} s on one thread",
        states.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
