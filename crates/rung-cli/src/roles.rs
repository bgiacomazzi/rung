//! `rung roles`: the tags of a program that the tag-role model points out
//! as protecting or stopping equipment.
//!
//! The model runs here, on this computer, from one weights file. Where the
//! file is looked for, in order:
//!
//! 1. The `RUNG_ROLES` variable: the path of the file, and nothing else is tried.
//! 2. Beside the `rung` program: in its folder, in `roles` under it, and,
//!    for a program inside a macOS bundle, in the bundle's resources.
//! 3. Inside the desktop app, in each place the app may be installed
//!    (`crate::app`), whether or not `RUNG_APP` says to open it.
//!
//! The model's settings file sits beside the weights wherever they are.
//!
//! Only the tags the model points out are listed ([`rung_roles::TagRole::shown`]),
//! each marked `AI` with its kind in the words of [`rung_roles::Kind::label`].
//! `--json` gives every tag the model read with its probability of being
//! protective and whether it is shown, and the kind of the ones shown.
//! Both say how many tags the model read, of how many the file declares
//! ([`rung_roles::reading`]).

use crate::app::{installed, Surroundings};
use crate::args::Tables;
use crate::commands::{next_line, typed};
use crate::term::{Env, Printer};
use crate::{CliError, EXIT_OK, JSON_VERSION};
use rung_model::Project;
use rung_render::words::plural;
use rung_roles::{Kind, RoleModel, TagRole};
use serde_json::json;
use std::path::{Path, PathBuf};

/// The weights file's name wherever it is installed.
pub(crate) const FILE_NAME: &str = "tag-roles.safetensors";

/// The places the weights may be, most specific first.
pub(crate) fn places(around: &Surroundings) -> Vec<PathBuf> {
    if let Some(named) = &around.rung_roles {
        return vec![PathBuf::from(named)];
    }
    let mut places: Vec<PathBuf> = Vec::new();
    if let Some(beside) = &around.beside {
        places.push(beside.join(FILE_NAME));
        places.push(beside.join("roles").join(FILE_NAME));
        // A program in `Contents/MacOS` of a bundle.
        if let Some(contents) = beside.parent().filter(|_| beside.ends_with("MacOS")) {
            places.push(contents.join("Resources/roles").join(FILE_NAME));
        }
    }
    for app in installed(around) {
        let is_bundle = app
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("app"));
        if is_bundle {
            places.push(app.join("Contents/Resources/roles").join(FILE_NAME));
        } else if let Some(folder) = app.parent() {
            places.push(folder.join("roles").join(FILE_NAME));
        }
    }
    places
}

/// The installed weights file, if there is one.
pub(crate) fn find(around: &Surroundings) -> Option<PathBuf> {
    places(around).into_iter().find(|place| place.is_file())
}

fn tag_words(role: &TagRole) -> String {
    match &role.tag.program {
        Some(program) => format!("{program} / {}", role.tag.name),
        None => role.tag.name.clone(),
    }
}

/// Runs the command on a project that has been read.
///
/// With somewhere to save a table (`tables`), the tags pointed out are
/// written there and not listed.
pub(crate) fn run(
    project: Project,
    path: &Path,
    tables: &Tables,
    env: &Env,
    printer: &mut Printer<'_>,
) -> Result<i32, CliError> {
    let Some(file) = &env.roles else {
        return Err(CliError::new(
            "no-weights",
            "the tag-role model's weights were not found. They come with the Rung desktop app; \
             the RUNG_ROLES variable can name the file.",
        )
        .next("rung doctor"));
    };
    let model = RoleModel::read(file).map_err(|error| {
        CliError::new("weights", format!("{}: {error}.", file.display())).next("rung doctor")
    })?;
    if !model.fits_cards() {
        return Err(CliError::new(
            "weights-version",
            format!(
                "{}: {}",
                file.display(),
                rung_roles::versions_differ(model.card_version())
            ),
        )
        .next("rung doctor"));
    }
    if *tables != Tables::default() {
        return crate::out::protection(path, project, &model, tables, printer);
    }
    let started = std::time::Instant::now();
    let reading = rung_roles::reading(&project);
    let mut roles = model.label_states(&reading.states, 0, &|_, _| true);
    // As in the app and the tables: a tag is pointed out only with a use
    // the cross-reference has, which is what `rung xref` lists for it.
    let index = rung_xref::build(&project);
    for role in &mut roles {
        role.shown = role.shown && rung_session::roles::has_use(&index, &role.tag);
    }
    let seconds = started.elapsed().as_secs_f64();
    let mut shown: Vec<&TagRole> = roles.iter().filter(|role| role.shown).collect();

    if printer.style.json {
        let rounded = |value: f32, places: f64| (f64::from(value) * places).round() / places;
        let per_tag: Vec<serde_json::Value> = roles
            .iter()
            .map(|role| {
                json!({
                    "program": role.tag.program,
                    "name": role.tag.name,
                    "protective": rounded(role.protective, 1e3),
                    "shown": role.shown,
                    "kind": role.shown.then(|| role.kind.key()),
                })
            })
            .collect();
        printer.json(&json!({
            "version": JSON_VERSION,
            "command": "roles",
            "file": path.display().to_string(),
            "model": { "name": model.name(), "card_version": model.card_version(), "fits_cards": model.fits_cards() },
            "kinds": Kind::ALL.map(Kind::key),
            "shown_from": rounded(model.settings().show_from, 1e5),
            "declared": reading.declared,
            "tags": roles.len(),
            "shown": shown.len(),
            "roles": per_tag,
            "seconds": (seconds * 1000.0).round() / 1000.0,
            "labels": model.labels(&roles),
        }));
        return Ok(EXIT_OK);
    }

    let dot = printer.style.dot();
    printer.heading(&format!("Protection in {}", path.display()));
    // How many tags the model read, of how many the file declares: few
    // pointed out in a file of which little was read is seen as that.
    printer.line(&format!(
        "  model {} {dot} {} of {} read {dot} {:.1} s on this computer",
        model.name(),
        roles.len(),
        plural(reading.declared, "tag", "tags"),
        seconds
    ));
    printer.blank();
    if roles.is_empty() {
        printer.line("  No tags read.");
    } else if shown.is_empty() {
        printer.line("  No protective tags found.");
    }
    let place = |kind: Kind| Kind::ALL.iter().position(|listed| *listed == kind);
    shown.sort_by(|a, b| {
        place(a.kind)
            .cmp(&place(b.kind))
            .then(b.protective.total_cmp(&a.protective))
            .then_with(|| tag_words(a).cmp(&tag_words(b)))
    });
    let label_width = Kind::ALL
        .iter()
        .map(|kind| kind.label().len())
        .max()
        .unwrap_or(0);
    for (index, role) in shown.iter().enumerate() {
        if index > 0 && shown[index - 1].kind != role.kind {
            printer.blank();
        }
        printer.line(&format!(
            "  AI  {:<label_width$}  {}",
            role.kind.label(),
            tag_words(role)
        ));
    }
    printer.blank();
    next_line(
        typed("rung xref", &[&path.display().to_string()], "<tag>"),
        printer,
    );
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_is_the_only_place_when_set() {
        let around = Surroundings {
            rung_roles: Some("/x/w.safetensors".into()),
            beside: Some("/opt/bin".into()),
            ..Surroundings::default()
        };
        assert_eq!(places(&around), [PathBuf::from("/x/w.safetensors")]);
    }

    #[test]
    fn beside_the_program_comes_first_then_inside_the_app() {
        let around = Surroundings {
            rung_app: Some("/x/Rung.app".into()),
            beside: Some("/opt/bin".into()),
            ..Surroundings::default()
        };
        let expected = [
            Path::new("/opt/bin").join(FILE_NAME),
            Path::new("/opt/bin/roles").join(FILE_NAME),
            Path::new("/x/Rung.app/Contents/Resources/roles").join(FILE_NAME),
        ];
        assert_eq!(places(&around), expected);
        let bare = Surroundings {
            rung_app: Some("/x/bin/rung-app".into()),
            ..Surroundings::default()
        };
        assert_eq!(places(&bare), [Path::new("/x/bin/roles").join(FILE_NAME)]);
        assert_eq!(
            find(&Surroundings {
                rung_roles: Some("/no/such/file".into()),
                ..Surroundings::default()
            }),
            None
        );
    }

    #[test]
    fn not_opening_the_app_does_not_hide_what_comes_with_it() {
        let off = Surroundings {
            rung_app: Some("off".into()),
            beside: Some("/opt/rung".into()),
            ..Surroundings::default()
        };
        let asked = Surroundings {
            rung_app: None,
            ..off.clone()
        };
        assert!(crate::app::candidates(&off).is_empty());
        assert_eq!(places(&off), places(&asked));
        assert!(places(&off).len() > 2, "{:?}", places(&off));
    }

    #[test]
    fn a_program_inside_a_bundle_finds_the_bundles_weights() {
        let around = Surroundings {
            rung_app: Some("off".into()),
            beside: Some("/Applications/Rung.app/Contents/MacOS".into()),
            ..Surroundings::default()
        };
        assert!(places(&around).contains(
            &Path::new("/Applications/Rung.app/Contents/Resources/roles").join(FILE_NAME)
        ));
    }
}
