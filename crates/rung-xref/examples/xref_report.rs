//! Prints the whole cross-reference of a project as a plain report.
//!
//! Reads the JSON that `rung open <file> --json` writes (or a bare model in
//! JSON) from a file or from standard input:
//!
//! ```text
//! rung open plant.L5X --json | cargo run -p rung-xref --example xref_report
//! ```
//!
//! A way to look over what the index makes of a real file. Everything read
//! from the file is printed with control characters replaced, since this
//! goes to a terminal.

use rung_model::Project;
use rung_xref::{build, TagSummary};
use std::io::Read;

fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn list(title: &str, tags: &[TagSummary]) {
    println!("\n{title}: {}", tags.len());
    for tag in tags {
        let note = tag
            .note
            .as_deref()
            .map(|n| format!("  ({n})"))
            .unwrap_or_default();
        println!(
            "  {} [{}] {}{}",
            clean(&tag.name),
            clean(&tag.scope.to_string()),
            clean(&tag.data_type),
            clean(&note)
        );
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut text = String::new();
    match std::env::args().nth(1) {
        Some(path) => text = std::fs::read_to_string(path)?,
        None => {
            std::io::stdin().read_to_string(&mut text)?;
        }
    }
    let value: serde_json::Value = serde_json::from_str(&text)?;
    let model = value.get("project").cloned().unwrap_or(value);
    let project: Project = serde_json::from_value(model)?;
    let index = build(&project);

    println!("{} tags", index.len());
    for entry in index.tags() {
        let declared = match &entry.declaration {
            Some(d) => format!("{} [{}]", clean(&d.data_type), clean(&d.scope.to_string())),
            None => "not declared".to_string(),
        };
        println!("\n{}  {declared}", clean(&entry.name));
        for reference in &entry.references {
            println!(
                "  {:<45} {:<10} {:<6} {}",
                clean(&reference.location.to_string()),
                format!("{:?}", reference.access).to_lowercase(),
                clean(&reference.instruction),
                clean(&reference.operand)
            );
        }
        for place in &entry.unread_mentions {
            println!(
                "  {:<45} named in content that was not read",
                clean(&place.to_string())
            );
        }
    }

    let usage = index.usage();
    list("Unused", &usage.unused);
    list("Read and never written", &usage.never_written);
    list(
        "Named only in unread content",
        &usage.mentioned_only_in_unread,
    );
    list("Used and not declared", &usage.undeclared);
    println!(
        "\nNot read as logic: {} routines, {} rungs ({} protected){}",
        usage.unread.routines,
        usage.unread.rungs,
        usage.unread.protected,
        if usage.partial {
            "; the file is a partial export"
        } else {
            ""
        }
    );

    let graph = index.call_graph();
    println!("\nCalls: {}", graph.calls.len());
    for call in &graph.calls {
        println!(
            "  {:<45} {:?} {} -> {}/{}",
            clean(&call.from.to_string()),
            call.kind,
            clean(&call.name),
            clean(call.program.as_deref().unwrap_or("?")),
            clean(call.routine.as_deref().unwrap_or("?"))
        );
    }
    println!("\nRoutines nothing calls: {}", graph.uncalled().len());
    for node in graph.uncalled() {
        println!("  {} / {}", clean(&node.program), clean(&node.routine));
    }
    for diagnostic in index.diagnostics() {
        println!("\n{}", clean(&diagnostic.to_string()));
    }
    Ok(())
}
