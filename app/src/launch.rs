//! What the command line asked for.
//!
//! `rung-app [file|folder]` opens it; `rung-app old new` compares the two.
//! `--check` opens what was given, waits for the page to draw it, prints one
//! line saying what was drawn and exits: a way to test an installed app
//! without leaving it running. `--check --choose` also makes three of the
//! choices the app keeps, through the page's own code, and leaves them in
//! the settings: started again, the report says whether they were found.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The parsed command line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Launch {
    /// One path to open, or two to compare.
    pub paths: Vec<PathBuf>,
    /// Open, report, exit.
    pub check: bool,
    /// With `check`: use the person's settings as the app does, make three
    /// choices the way the page's buttons do, and leave them made.
    pub choose: bool,
    /// Set when the arguments make no sense: the message to show.
    pub problem: Option<String>,
}

impl Launch {
    /// Reads arguments (without the program name). Relative paths are taken
    /// from `cwd`. Options the app does not know are ignored: a system may
    /// add its own when it starts an app. A word that starts with `-` and
    /// is the name of something in `cwd` is that file, not an option.
    pub fn parse(args: &[OsString], cwd: &Path) -> Self {
        let mut launch = Launch::default();
        let mut only_paths = false;
        for arg in args {
            let text = arg.to_string_lossy();
            if !only_paths && text == "--" {
                only_paths = true;
            } else if !only_paths && text == "--check" {
                launch.check = true;
            } else if !only_paths && text == "--choose" {
                launch.choose = true;
            } else if !only_paths && text.starts_with('-') && !cwd.join(arg).exists() {
                continue;
            } else if !text.is_empty() {
                let path = Path::new(arg);
                launch.paths.push(if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    cwd.join(path)
                });
            }
        }
        launch.settle();
        launch
    }

    /// Adds paths that came after the app was started and before its page
    /// asked what to open: files double-clicked on macOS, or selected
    /// together on Windows, where each starts the app once.
    pub fn add(&mut self, paths: Vec<PathBuf>) {
        if self.problem.is_some() {
            return;
        }
        for path in paths {
            if !self.paths.contains(&path) {
                self.paths.push(path);
            }
        }
        self.settle();
    }

    fn settle(&mut self) {
        if self.paths.len() > 2 {
            self.problem = Some(ONE_OR_TWO.to_string());
            self.paths.clear();
        }
    }
}

/// What is said when more than two files are named.
const ONE_OR_TWO: &str = "Give one file to view, or two files to compare.";

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Launch {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        Launch::parse(&args, Path::new("/work"))
    }

    #[test]
    fn one_path_opens_and_two_compare() {
        assert_eq!(parse(&[]), Launch::default());
        assert_eq!(parse(&["a.L5X"]).paths, vec![PathBuf::from("/work/a.L5X")]);
        assert_eq!(
            parse(&["/x/a.L5X", "b.L5X"]).paths,
            vec![PathBuf::from("/x/a.L5X"), PathBuf::from("/work/b.L5X")]
        );
    }

    #[test]
    fn paths_that_come_later_join_the_ones_named() {
        let mut launch = parse(&["a.L5X"]);
        launch.add(vec![
            PathBuf::from("/work/a.L5X"),
            PathBuf::from("/x/b c.L5X"),
        ]);
        assert_eq!(
            launch.paths,
            vec![PathBuf::from("/work/a.L5X"), PathBuf::from("/x/b c.L5X")],
            "the same file once, then the other"
        );
        launch.add(vec![PathBuf::from("/x/d.L5X")]);
        assert!(launch.paths.is_empty());
        assert!(launch.problem.is_some());
        launch.add(vec![PathBuf::from("/x/e.L5X")]);
        assert!(launch.paths.is_empty(), "the problem stays");
    }

    #[test]
    fn three_paths_are_a_problem_not_a_guess() {
        let launch = parse(&["a", "b", "c"]);
        assert!(launch.paths.is_empty());
        assert!(launch.problem.is_some());
    }

    #[test]
    fn unknown_options_are_ignored_and_a_dash_file_can_still_be_named() {
        let launch = parse(&["-psn_0_12345", "--check", "a.L5X"]);
        assert!(launch.check);
        assert!(!launch.choose);
        assert!(parse(&["--check", "--choose", "a.L5X"]).choose);
        assert_eq!(launch.paths, vec![PathBuf::from("/work/a.L5X")]);
        assert_eq!(
            parse(&["--", "-odd.L5X"]).paths,
            vec![PathBuf::from("/work/-odd.L5X")]
        );
    }

    #[test]
    fn a_file_whose_name_starts_with_a_dash_is_a_file() {
        let folder = std::env::temp_dir().join(format!("rung-launch-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("-odd.L5X"), b"").unwrap();
        let args: Vec<OsString> = ["-odd.L5X", "-psn_0_12345", "--check"]
            .iter()
            .map(OsString::from)
            .collect();
        let launch = Launch::parse(&args, &folder);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            launch.paths,
            vec![folder.join("-odd.L5X")],
            "the file is opened and the option is not"
        );
        assert!(launch.check);
    }
}
