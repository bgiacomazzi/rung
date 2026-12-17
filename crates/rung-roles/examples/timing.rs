//! Times the labelling of a project, the way the app and `rung roles` do it.
//!
//! ```text
//! cargo run --release -p rung-roles --example timing -- <weights> <project> [threads]
//! ```
//!
//! Prints how many tags were put to the model, how many are pointed out and
//! the seconds it took. `threads` is 0, or left out, to let the model choose.

use rung_formats::ReadOptions;
use rung_roles::RoleModel;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [weights, project, rest @ ..] = args.as_slice() else {
        return Err("usage: timing <weights> <project> [threads]".into());
    };
    let threads: usize = rest.first().map_or(Ok(0), |text| text.parse())?;
    let model = RoleModel::read(Path::new(weights))?;
    let project = rung_formats::open(Path::new(project), &ReadOptions::default())?;
    let started = std::time::Instant::now();
    let roles = model.label(&project, threads, &|_, _| true);
    let seconds = started.elapsed().as_secs_f64();
    let shown = roles.iter().filter(|role| role.shown).count();
    println!(
        "{} tags, {shown} pointed out, {seconds:.2} s, threads {threads}",
        roles.len()
    );
    Ok(())
}
