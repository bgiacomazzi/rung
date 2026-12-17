//! Prints the cards of one project as JSON lines, one line a tag.
//!
//! ```text
//! cargo run --release -p rung-label --example cards -- <file or folder> [project id]
//! cargo run --release -p rung-label --example cards -- --project <json> [project id]
//! ```
//!
//! The first form opens a program file with the readers. The second takes
//! what `rung open --json` printed (`-` for standard input), so that a
//! project read once can be kept and its cards made from the copy.
//!
//! A training pipeline builds its cards with this and with nothing else:
//! the text a model is trained on is then written by the code that writes
//! it where the model is used.
//!
//! Each line: `id`, `program` (absent at controller scope), `name`, `type`,
//! `uses` (how many the card counts), `card` (the text) and `places`: for
//! each use, in the card's order, `[program, routine, rung, line, access,
//! operand, member]`. The first line is a header: `card_version`,
//! `convention`, and `cards`.

use rung_label::{Cards, CARD_VERSION};
use rung_model::Project;
use serde_json::{json, Value};
use std::io::{Read, Write};

fn project_from_json(source: &str) -> Result<Project, String> {
    let mut text = String::new();
    if source == "-" {
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|error| error.to_string())?;
    } else {
        text = std::fs::read_to_string(source).map_err(|error| format!("{source}: {error}"))?;
    }
    let mut value: Value =
        serde_json::from_str(&text).map_err(|error| format!("{source}: {error}"))?;
    let project = match value.get_mut("project") {
        Some(project) => project.take(),
        None => value,
    };
    serde_json::from_value(project).map_err(|error| format!("{source}: {error}"))
}

fn run() -> Result<(), String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (project, id) = match words
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--project", source] => (project_from_json(source)?, ""),
        ["--project", source, id] => (project_from_json(source)?, *id),
        [path] | [path, _] if !path.starts_with("--") => {
            let project = rung_formats::open(
                std::path::Path::new(path),
                &rung_formats::ReadOptions::default(),
            )
            .map_err(|error| format!("{path}: {error}"))?;
            (project, words.get(1).map(String::as_str).unwrap_or(""))
        }
        _ => return Err(
            "usage: cards <file or folder> [project id] | cards --project <json or -> [project id]"
                .to_string(),
        ),
    };

    let cards = Cards::new(&project, id);
    let filed = rung_xref::build(&project);
    let all = cards.all();
    let out = std::io::stdout();
    let mut out = std::io::BufWriter::new(out.lock());
    let write = |out: &mut dyn Write, value: Value| {
        writeln!(out, "{value}").map_err(|error| error.to_string())
    };
    write(
        &mut out,
        json!({ "card_version": CARD_VERSION, "convention": project.source.convention, "cards": all.len() }),
    )?;
    for (tag, card) in all {
        // The entry the card was made from: the first declared in the
        // tag's scope under its name, as written.
        let entry = filed.entries().iter().find(|entry| {
            entry
                .declaration
                .as_ref()
                .is_some_and(|d| d.scope.program == tag.program && d.name == tag.name)
        });
        let places: Vec<Value> = entry
            .map(|entry| entry.references.as_slice())
            .unwrap_or(&[])
            .iter()
            .map(|r| {
                json!([
                    r.location.program,
                    r.location.routine,
                    r.location.rung,
                    r.location.line,
                    r.access,
                    r.operand,
                    r.member
                ])
            })
            .collect();
        let id = card
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("id: "))
            .unwrap_or("");
        write(
            &mut out,
            json!({
                "id": id,
                "program": tag.program,
                "name": tag.name,
                "type": entry.and_then(|e| e.declaration.as_ref()).map(|d| d.data_type.as_str()),
                "uses": places.len(),
                "card": card,
                "places": places,
            }),
        )?;
    }
    out.flush().map_err(|error| error.to_string())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("cards: {error}");
        std::process::exit(1);
    }
}
