//! Argument parsing and the command table.

use crate::CliError;
use rung_session::paper::Paper;
use std::ffi::OsString;
use std::path::PathBuf;

/// Options every command accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Global {
    /// Machine-readable output on stdout.
    pub json: bool,
    /// ASCII drawing characters only.
    pub ascii: bool,
    /// No colour, whatever the terminal supports.
    pub no_color: bool,
    /// Wrap drawings at this many columns (`--width`).
    pub width: Option<usize>,
}

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// Print help, for everything or for one command.
    Help(Option<String>),
    /// Print the version.
    Version,
    /// Show a file or folder in the desktop app, or summarise it here.
    Open { path: PathBuf, no_app: bool },
    /// List routines, or draw one.
    Show {
        path: PathBuf,
        routine: Option<String>,
    },
    /// Compare two files.
    Diff {
        old: PathBuf,
        new: PathBuf,
        html: Option<PathBuf>,
        report: Option<PathBuf>,
        in_place: bool,
        anyway: bool,
        paper: Paper,
    },
    /// Save a routine, or every routine, as a PDF to print.
    Print {
        path: PathBuf,
        routine: Option<String>,
        pdf: PathBuf,
        xref: bool,
        paper: Paper,
    },
    /// Save the tag list as a workbook or as CSV.
    Tags { path: PathBuf, tables: Tables },
    /// Where a tag is used.
    Xref { path: PathBuf, tag: String },
    /// Save a file as one HTML page.
    Export { path: PathBuf, html: PathBuf },
    /// What a model says each tag is for.
    Roles { path: PathBuf, tables: Tables },
    /// Check this installation.
    Doctor,
}

/// Where to save a table, in each form asked for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Tables {
    /// As comma-separated text (`--csv`).
    pub csv: Option<PathBuf>,
    /// As an Excel workbook (`--xlsx`).
    pub xlsx: Option<PathBuf>,
}

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Invocation {
    /// Options every command accepts.
    pub global: Global,
    /// What to do.
    pub command: Command,
}

/// One row of the command table.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CommandSpec {
    /// The word typed after `rung`.
    pub name: &'static str,
    /// Usage line.
    pub usage: &'static str,
    /// One line for the command list.
    pub summary: &'static str,
    /// A few more lines for `rung help <command>`.
    pub detail: &'static str,
}

/// Every command, in the order help lists them.
pub(crate) const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "open",
        usage: "rung open <file|folder> [--no-app]",
        summary: "Open a controller program, or say what is in it",
        detail: "Prints the controller, its programs and routines, counts, the logic\nfingerprint, and everything the reader could not read.\nTyped at a terminal with the Rung desktop app installed, opens the file in\nthe app instead. --no-app, --json, or output that is not a terminal always\ngive the summary. The RUNG_APP variable names the app, or is \"off\".",
    },
    CommandSpec {
        name: "show",
        usage: "rung show <file|folder> [routine]",
        summary: "Draw the rungs of a routine in the terminal",
        detail: "Without a routine, lists the routines. A routine is named as Routine or\nProgram/Routine.\n--width N wraps wide rungs at N columns; in a terminal the terminal's own\nwidth is used when the COLUMNS variable gives it.",
    },
    CommandSpec {
        name: "diff",
        usage: "rung diff <old> <new> [--report out.pdf] [--html out.html] [--in-place] [--anyway] [--paper a4|letter]",
        summary: "Say and draw what changed between two files",
        detail: "Each change is a sentence, the exact terms, and the rungs old against new.\n--report writes the change report as a PDF: both files with their dates,\nthe counts, and every change drawn. --paper sets its paper; A4 when left out.\n--html writes the comparison as one self-contained page.\n--in-place draws old and new in one rung instead of side by side.\nTwo different programs are named as such and their changes are not listed;\n--anyway lists them.\nExits with 1 when the logic differs, 0 when it is the same.",
    },
    CommandSpec {
        name: "print",
        usage: "rung print <file|folder> --pdf out.pdf [--routine name] [--xref] [--paper a4|letter]",
        summary: "Save a routine, or every routine, as a PDF to print",
        detail: "Rungs are drawn and text is listed with line numbers. A routine is named\nas Routine or Program/Routine; without --routine every routine is printed.\n--xref follows each rung with its tags and where else each is written and\nread. --paper sets the paper; A4 when left out.",
    },
    CommandSpec {
        name: "tags",
        usage: "rung tags <file|folder> [--xlsx out.xlsx] [--csv out.csv]",
        summary: "Save the tag list as a workbook or as CSV",
        detail: "One row a tag: name, data type, where it is declared, description, and\nhow many times logic uses it. The workbook has a second sheet with the\nfile's own facts.",
    },
    CommandSpec {
        name: "xref",
        usage: "rung xref <file|folder> <tag>",
        summary: "Show where a tag is used and what writes it",
        detail: "Exits with 1 when the tag is not found.",
    },
    CommandSpec {
        name: "export",
        usage: "rung export <file|folder> --html out.html",
        summary: "Save the whole program as one HTML page",
        detail: "The page is self-contained: no scripts from the file, nothing loaded from\nanywhere.",
    },
    CommandSpec {
        name: "roles",
        usage: "rung roles <file|folder> [--xlsx out.xlsx] [--csv out.csv]",
        summary: "List the tags a model points out as protective",
        detail: "A small model reads how each tag is named and used and points out the tags\nthat protect or stop equipment, each as a Trip, an Interlock or a Bypass. It\nruns on this computer. What it points out is a suggestion, not the vendor's\ndata. --json gives every tag it read with its probability of being\nprotective, whether it is shown, and the kind of the ones shown (trip,\ncondition for an Interlock, or bypass). --xlsx and --csv save the tags\npointed out as a table, each with where it is used. The weights come with\nthe Rung desktop app; the RUNG_ROLES variable names another file.",
    },
    CommandSpec {
        name: "doctor",
        usage: "rung doctor",
        summary: "Check this installation and list the formats it reads",
        detail: "",
    },
];

/// The table row for a command name.
pub(crate) fn spec(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|c| c.name == name)
}

fn usage_error(message: impl Into<String>, next: &str) -> CliError {
    CliError::new("usage", message).next(next)
}

/// Edit distance, for "did you mean".
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { previous } else { previous + 1 };
            previous = row[j + 1];
            row[j + 1] = cost.min(row[j] + 1).min(previous + 1);
        }
    }
    row[b.len()]
}

fn closest_command(word: &str) -> Option<&'static str> {
    COMMANDS
        .iter()
        .map(|c| (distance(&word.to_ascii_lowercase(), c.name), c.name))
        .filter(|(d, _)| *d <= 2)
        .min_by_key(|(d, _)| *d)
        .map(|(_, name)| name)
}

/// The narrowest and widest drawing `--width` accepts.
const WIDTH_RANGE: std::ops::RangeInclusive<usize> = 40..=2000;

fn width(text: &str) -> Result<usize, CliError> {
    match text.parse::<usize>() {
        Ok(columns) if WIDTH_RANGE.contains(&columns) => Ok(columns),
        _ => Err(usage_error(
            format!(
                "--width needs a number of columns from {} to {}",
                WIDTH_RANGE.start(),
                WIDTH_RANGE.end()
            ),
            "rung help show",
        )),
    }
}

/// An option that takes a value: its name, what the value is, and the
/// commands it applies to.
struct ValueOption {
    name: &'static str,
    needs: &'static str,
    commands: &'static [&'static str],
}

const VALUE_OPTIONS: &[ValueOption] = &[
    ValueOption {
        name: "--html",
        needs: "a file name",
        commands: &["diff", "export"],
    },
    ValueOption {
        name: "--report",
        needs: "a file name",
        commands: &["diff"],
    },
    ValueOption {
        name: "--pdf",
        needs: "a file name",
        commands: &["print"],
    },
    ValueOption {
        name: "--routine",
        needs: "the name of a routine",
        commands: &["print"],
    },
    ValueOption {
        name: "--paper",
        needs: "a4 or letter",
        commands: &["diff", "print"],
    },
    ValueOption {
        name: "--csv",
        needs: "a file name",
        commands: &["tags", "roles"],
    },
    ValueOption {
        name: "--xlsx",
        needs: "a file name",
        commands: &["tags", "roles"],
    },
];

/// The options that are set or not, with the one command each applies to.
const FLAGS: &[(&str, &str)] = &[
    ("--in-place", "diff"),
    ("--anyway", "diff"),
    ("--no-app", "open"),
    ("--xref", "print"),
];

fn paper(value: Option<&OsString>) -> Result<Paper, CliError> {
    match value
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .as_deref()
    {
        None | Some("a4") => Ok(Paper::A4),
        Some("letter") => Ok(Paper::Letter),
        Some(_) => Err(usage_error("--paper needs a4 or letter", "rung help print")),
    }
}

/// Parses the arguments after the program name.
///
/// Options may come before or after the command. `--` ends the options, so a
/// file whose name starts with `-` can still be named.
pub(crate) fn parse(args: &[OsString]) -> Result<Invocation, CliError> {
    let mut global = Global::default();
    let mut positional: Vec<OsString> = Vec::new();
    let mut values: Vec<(&'static ValueOption, OsString)> = Vec::new();
    let mut flags: Vec<&'static str> = Vec::new();
    let mut help = false;
    let mut version = false;
    let mut options_ended = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        if options_ended || !text.starts_with('-') || text == "-" {
            positional.push(arg.clone());
            continue;
        }
        let (name, joined) = match text.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (text.as_ref(), None),
        };
        if let Some(option) = VALUE_OPTIONS.iter().find(|option| option.name == name) {
            let missing = || {
                usage_error(
                    format!("{name} needs {}", option.needs),
                    &format!("rung help {}", option.commands[0]),
                )
            };
            let value = match joined {
                Some(value) => OsString::from(value),
                None => iter.next().ok_or_else(missing)?.clone(),
            };
            if value.is_empty() {
                return Err(missing());
            }
            values.retain(|(known, _)| known.name != option.name);
            values.push((option, value));
            continue;
        }
        if let Some((flag, _)) = FLAGS.iter().find(|(flag, _)| *flag == text) {
            flags.push(flag);
            continue;
        }
        match text.as_ref() {
            "--" => options_ended = true,
            "--json" => global.json = true,
            "--ascii" => global.ascii = true,
            "--no-color" => global.no_color = true,
            "-h" | "--help" => help = true,
            "-V" | "--version" => version = true,
            "--width" => match iter.next() {
                Some(value) => global.width = Some(width(&value.to_string_lossy())?),
                None => return Err(usage_error("--width needs a number of columns", "rung help show")),
            },
            other => match other.strip_prefix("--width=") {
                Some(value) => global.width = Some(width(value)?),
                None => {
                    return Err(usage_error(
                        format!("unknown option {other}. To name a file that starts with a dash, put -- before it."),
                        "rung help",
                    ))
                }
            },
        }
    }

    if version {
        return Ok(Invocation {
            global,
            command: Command::Version,
        });
    }
    let Some(first) = positional.first() else {
        return Ok(Invocation {
            global,
            command: Command::Help(None),
        });
    };
    let name = first.to_string_lossy().to_string();
    let rest = &positional[1..];

    if name == "help" {
        let topic = rest.first().map(|t| t.to_string_lossy().to_string());
        return Ok(Invocation {
            global,
            command: Command::Help(topic),
        });
    }
    let Some(spec) = spec(&name) else {
        let hint = match closest_command(&name) {
            Some(close) => format!("rung {close}"),
            None => "rung help".to_string(),
        };
        return Err(usage_error(
            format!("\"{name}\" is not a rung command"),
            &hint,
        ));
    };
    if help {
        return Ok(Invocation {
            global,
            command: Command::Help(Some(name)),
        });
    }

    let see_help = format!("rung help {}", spec.name);
    let misplaced = values
        .iter()
        .map(|(option, _)| (option.name, option.commands))
        .chain(
            FLAGS
                .iter()
                .filter(|(flag, _)| flags.contains(flag))
                .map(|(flag, command)| (*flag, std::slice::from_ref(command))),
        )
        .find(|(_, commands)| !commands.contains(&spec.name));
    if let Some((option, _)) = misplaced {
        return Err(usage_error(
            format!("{option} does not apply to rung {}", spec.name),
            &see_help,
        ));
    }
    let value = |name: &str| {
        values
            .iter()
            .find(|(option, _)| option.name == name)
            .map(|(_, value)| value)
    };
    let file = |name: &str| value(name).map(PathBuf::from);
    let flag = |name: &str| flags.contains(&name);
    let needs = |option: &str, example: &str| {
        usage_error(
            format!(
                "rung {} needs to know where to save: add {option} {example}",
                spec.name
            ),
            &see_help,
        )
    };
    let text = |index: usize| rest[index].to_string_lossy().to_string();
    let path = |index: usize| PathBuf::from(&rest[index]);

    let command = match (spec.name, rest.len()) {
        ("open", 1) => Command::Open {
            path: path(0),
            no_app: flag("--no-app"),
        },
        ("show", 1) => Command::Show {
            path: path(0),
            routine: None,
        },
        ("show", 2) => Command::Show {
            path: path(0),
            routine: Some(text(1)),
        },
        ("diff", 2) => Command::Diff {
            old: path(0),
            new: path(1),
            html: file("--html"),
            report: file("--report"),
            in_place: flag("--in-place"),
            anyway: flag("--anyway"),
            paper: paper(value("--paper"))?,
        },
        ("xref", 2) => Command::Xref {
            path: path(0),
            tag: text(1),
        },
        ("export", 1) => Command::Export {
            path: path(0),
            html: file("--html").ok_or_else(|| needs("--html", "out.html"))?,
        },
        ("print", 1) => Command::Print {
            path: path(0),
            routine: value("--routine").map(|name| name.to_string_lossy().to_string()),
            pdf: file("--pdf").ok_or_else(|| needs("--pdf", "out.pdf"))?,
            xref: flag("--xref"),
            paper: paper(value("--paper"))?,
        },
        ("tags", 1) => {
            let tables = Tables {
                csv: file("--csv"),
                xlsx: file("--xlsx"),
            };
            if tables == Tables::default() {
                return Err(needs("--xlsx", "out.xlsx"));
            }
            Command::Tags {
                path: path(0),
                tables,
            }
        }
        ("roles", 1) => Command::Roles {
            path: path(0),
            tables: Tables {
                csv: file("--csv"),
                xlsx: file("--xlsx"),
            },
        },
        ("doctor", 0) => Command::Doctor,
        _ => return Err(usage_error(format!("usage: {}", spec.usage), &see_help)),
    };
    Ok(Invocation { global, command })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(words: &[&str]) -> Result<Invocation, CliError> {
        let args: Vec<OsString> = words.iter().map(OsString::from).collect();
        parse(&args)
    }

    #[test]
    fn bare_command_is_help() {
        assert_eq!(parse_words(&[]).unwrap().command, Command::Help(None));
        assert_eq!(
            parse_words(&["help", "diff"]).unwrap().command,
            Command::Help(Some("diff".into()))
        );
        assert_eq!(
            parse_words(&["diff", "--help"]).unwrap().command,
            Command::Help(Some("diff".into()))
        );
        assert_eq!(parse_words(&["-V"]).unwrap().command, Command::Version);
    }

    #[test]
    fn options_go_anywhere() {
        let a = parse_words(&["--json", "open", "a.L5X"]).unwrap();
        let b = parse_words(&["open", "a.L5X", "--json"]).unwrap();
        assert_eq!(a, b);
        assert!(a.global.json && !a.global.ascii);
        let c = parse_words(&["show", "--ascii", "--no-color", "a.L5X", "Main"]).unwrap();
        assert!(c.global.ascii && c.global.no_color);
        assert_eq!(
            c.command,
            Command::Show {
                path: "a.L5X".into(),
                routine: Some("Main".into())
            }
        );
    }

    #[test]
    fn diff_options() {
        let d = parse_words(&["diff", "a", "b", "--html", "out.html", "--in-place"]).unwrap();
        assert_eq!(
            d.command,
            Command::Diff {
                old: "a".into(),
                new: "b".into(),
                html: Some("out.html".into()),
                report: None,
                in_place: true,
                anyway: false,
                paper: Paper::A4
            }
        );
        let r = parse_words(&["diff", "a", "b", "--report", "r.pdf", "--paper", "Letter"]).unwrap();
        assert_eq!(
            r.command,
            Command::Diff {
                old: "a".into(),
                new: "b".into(),
                html: None,
                report: Some("r.pdf".into()),
                in_place: false,
                anyway: false,
                paper: Paper::Letter
            }
        );
        assert!(parse_words(&["diff", "a", "b", "--paper", "a3"]).is_err());
        assert!(parse_words(&["show", "a", "--report", "r.pdf"]).is_err());
        let w = parse_words(&["show", "a", "--width", "100"]).unwrap();
        assert_eq!(w.global.width, Some(100));
        assert_eq!(
            parse_words(&["show", "a", "--width=80"])
                .unwrap()
                .global
                .width,
            Some(80)
        );
        assert!(parse_words(&["show", "a", "--width", "wide"]).is_err());
        assert!(parse_words(&["show", "a", "--width", "3"]).is_err());
        assert!(parse_words(&["show", "a", "--width"]).is_err());
        let e = parse_words(&["diff", "--html=o.html", "a", "b"]).unwrap();
        assert!(matches!(
            e.command,
            Command::Diff {
                html: Some(_),
                in_place: false,
                ..
            }
        ));
        assert!(parse_words(&["diff", "a", "b", "--html"]).is_err());
        assert!(parse_words(&["show", "a", "--html", "x"]).is_err());
        assert!(parse_words(&["open", "a", "--in-place"]).is_err());
        assert!(parse_words(&["show", "a", "--no-app"]).is_err());
        let plain = parse_words(&["open", "a"]).unwrap();
        let no_app = parse_words(&["open", "--no-app", "a"]).unwrap();
        assert_eq!(
            plain.command,
            Command::Open {
                path: "a".into(),
                no_app: false
            }
        );
        assert_eq!(
            no_app.command,
            Command::Open {
                path: "a".into(),
                no_app: true
            }
        );
    }

    #[test]
    fn print_and_table_options() {
        let p = parse_words(&[
            "print",
            "a.L5X",
            "--pdf",
            "o.pdf",
            "--routine",
            "Main",
            "--xref",
            "--paper=letter",
        ])
        .unwrap();
        assert_eq!(
            p.command,
            Command::Print {
                path: "a.L5X".into(),
                routine: Some("Main".into()),
                pdf: "o.pdf".into(),
                xref: true,
                paper: Paper::Letter
            }
        );
        let whole = parse_words(&["print", "a.L5X", "--pdf", "o.pdf"]).unwrap();
        assert_eq!(
            whole.command,
            Command::Print {
                path: "a.L5X".into(),
                routine: None,
                pdf: "o.pdf".into(),
                xref: false,
                paper: Paper::A4
            }
        );
        let error = parse_words(&["print", "a.L5X"]).unwrap_err();
        assert!(error.message.contains("--pdf out.pdf"), "{}", error.message);
        assert!(parse_words(&["print", "a.L5X", "--pdf"])
            .unwrap_err()
            .message
            .contains("--pdf needs a file name"));
        assert!(parse_words(&["diff", "a", "b", "--xref"]).is_err());

        let t = parse_words(&["tags", "a.L5X", "--csv", "t.csv", "--xlsx=t.xlsx"]).unwrap();
        assert_eq!(
            t.command,
            Command::Tags {
                path: "a.L5X".into(),
                tables: Tables {
                    csv: Some("t.csv".into()),
                    xlsx: Some("t.xlsx".into())
                }
            }
        );
        assert!(parse_words(&["tags", "a.L5X"])
            .unwrap_err()
            .message
            .contains("--xlsx out.xlsx"));
        let r = parse_words(&["roles", "a.L5X", "--xlsx", "r.xlsx"]).unwrap();
        assert_eq!(
            r.command,
            Command::Roles {
                path: "a.L5X".into(),
                tables: Tables {
                    csv: None,
                    xlsx: Some("r.xlsx".into())
                }
            }
        );
        assert_eq!(
            parse_words(&["roles", "a.L5X"]).unwrap().command,
            Command::Roles {
                path: "a.L5X".into(),
                tables: Tables::default()
            }
        );
        assert!(parse_words(&["open", "a.L5X", "--csv", "x.csv"]).is_err());
    }

    #[test]
    fn double_dash_allows_dash_names() {
        let s = parse_words(&["show", "--", "-odd.L5X"]).unwrap();
        assert_eq!(
            s.command,
            Command::Show {
                path: "-odd.L5X".into(),
                routine: None
            }
        );
        let error = parse_words(&["show", "-odd.L5X"]).unwrap_err();
        assert!(error.message.contains("put -- before it"));
    }

    #[test]
    fn wrong_usage_names_the_next_command() {
        let error = parse_words(&["diff", "only-one"]).unwrap_err();
        assert_eq!(error.kind, "usage");
        assert!(error.message.contains("rung diff <old> <new>"));
        assert_eq!(error.next.as_deref(), Some("rung help diff"));
        let error = parse_words(&["export", "a.L5X"]).unwrap_err();
        assert!(error.message.contains("--html out.html"));
        let error = parse_words(&["dif", "a", "b"]).unwrap_err();
        assert_eq!(error.next.as_deref(), Some("rung diff"));
        let error = parse_words(&["frobnicate"]).unwrap_err();
        assert_eq!(error.next.as_deref(), Some("rung help"));
        assert!(parse_words(&["doctor", "extra"]).is_err());
    }

    #[test]
    fn every_command_in_the_table_parses() {
        for spec in COMMANDS {
            let words: Vec<&str> = match spec.name {
                "open" => vec!["open", "f"],
                "show" => vec!["show", "f"],
                "diff" => vec!["diff", "a", "b"],
                "xref" => vec!["xref", "f", "t"],
                "export" => vec!["export", "f", "--html", "o"],
                "print" => vec!["print", "f", "--pdf", "o"],
                "tags" => vec!["tags", "f", "--csv", "o"],
                "roles" => vec!["roles", "f"],
                "doctor" => vec!["doctor"],
                other => panic!("no test for command {other}"),
            };
            assert!(parse_words(&words).is_ok(), "{}", spec.name);
            assert!(spec.usage.starts_with(&format!("rung {}", spec.name)));
        }
    }
}
