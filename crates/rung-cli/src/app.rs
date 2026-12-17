//! Finding and starting the Rung desktop app, for `rung open`.
//!
//! The app is a separate program (see `app/` in this repository). `rung open`
//! hands the file to it when it is installed and the command was typed at a
//! terminal; otherwise the summary is printed as before.
//!
//! Where the app is looked for, in order:
//!
//! 1. The `RUNG_APP` variable: the path of the app, or `off` to say there is
//!    none.
//! 2. Beside the `rung` program itself.
//! 3. Where the installer for this system puts it.
//!
//! The macOS places are where a person drags an app from a disk image. The
//! Windows and Linux places are what the Tauri bundler's installers use by
//! default.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What the variable `RUNG_APP` is set to when there is to be no app.
pub(crate) const OFF: &str = "off";

/// The name of the app's program file on this system.
const PROGRAM: &str = if cfg!(windows) {
    "rung-app.exe"
} else {
    "rung-app"
};

/// What [`candidates`] needs to know about this process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Surroundings {
    /// The `RUNG_APP` variable, when set and not empty.
    pub rung_app: Option<OsString>,
    /// The folder the `rung` program is in.
    pub beside: Option<PathBuf>,
    /// The person's home folder.
    pub home: Option<PathBuf>,
    /// `LOCALAPPDATA` (Windows).
    pub local_app_data: Option<PathBuf>,
    /// `ProgramFiles` (Windows).
    pub program_files: Option<PathBuf>,
    /// The `RUNG_ROLES` variable, when set and not empty.
    pub rung_roles: Option<OsString>,
}

impl Surroundings {
    /// Reads them from this process.
    pub(crate) fn detect() -> Self {
        let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        Self {
            rung_app: var("RUNG_APP"),
            // The program as it is on disk, not a link to it: what comes
            // with it is beside the file, not beside the link.
            beside: std::env::current_exe()
                .ok()
                .map(|exe| exe.canonicalize().unwrap_or(exe))
                .and_then(|exe| exe.parent().map(Path::to_path_buf)),
            home: var("HOME").map(PathBuf::from),
            local_app_data: var("LOCALAPPDATA").map(PathBuf::from),
            program_files: var("ProgramFiles").map(PathBuf::from),
            rung_roles: var("RUNG_ROLES"),
        }
    }
}

/// The places the app is looked for to open a file in it, most specific
/// first. `RUNG_APP` set means only that place is tried, and `off` means
/// none is.
pub(crate) fn candidates(around: &Surroundings) -> Vec<PathBuf> {
    if around
        .rung_app
        .as_ref()
        .is_some_and(|named| named.as_os_str() == OFF)
    {
        return Vec::new();
    }
    installed(around)
}

/// The places the app may be installed, most specific first. `RUNG_APP=off`
/// says not to open the app; what is installed with it is still looked for.
pub(crate) fn installed(around: &Surroundings) -> Vec<PathBuf> {
    if let Some(named) = around
        .rung_app
        .as_ref()
        .filter(|named| named.as_os_str() != OFF)
    {
        return vec![PathBuf::from(named)];
    }
    let mut places = Vec::new();
    if let Some(beside) = &around.beside {
        if cfg!(target_os = "macos") {
            places.push(beside.join("Rung.app"));
        }
        places.push(beside.join(PROGRAM));
    }
    if cfg!(target_os = "macos") {
        places.push(PathBuf::from("/Applications/Rung.app"));
        if let Some(home) = &around.home {
            places.push(home.join("Applications/Rung.app"));
        }
    } else if cfg!(windows) {
        // The Tauri installers' default folders.
        if let Some(local) = &around.local_app_data {
            places.push(local.join("Rung").join(PROGRAM));
        }
        if let Some(program_files) = &around.program_files {
            places.push(program_files.join("Rung").join(PROGRAM));
        }
    } else {
        // Where the Tauri .deb and .rpm packages put the program.
        places.push(PathBuf::from("/usr/bin").join(PROGRAM));
    }
    places
}

fn is_bundle(app: &Path) -> bool {
    app.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

/// The installed app, if there is one.
pub(crate) fn find(around: &Surroundings) -> Option<PathBuf> {
    candidates(around).into_iter().find(|place| {
        if is_bundle(place) {
            place.is_dir()
        } else {
            place.is_file()
        }
    })
}

/// The program to run, and its arguments, to show `file` in the app.
///
/// A macOS bundle is started through `open`, as the system starts any app:
/// `-n` gives a window of its own even when the app is already running, and
/// what follows `--args` is handed to the app untouched. On
/// other systems, and for a bare program on macOS, the app is run directly.
/// `file` must be absolute: the app does not share this process's folder.
pub(crate) fn command_line(app: &Path, file: &Path) -> (PathBuf, Vec<OsString>) {
    if cfg!(target_os = "macos") && is_bundle(app) {
        let args = [
            "-n".into(),
            "-a".into(),
            app.into(),
            "--args".into(),
            "--".into(),
            file.into(),
        ];
        (PathBuf::from("/usr/bin/open"), args.to_vec())
    } else {
        (app.to_path_buf(), vec!["--".into(), file.into()])
    }
}

/// Starts the app on `file` and returns at once; the app outlives this
/// process. An error is why it could not be started, in words.
pub(crate) fn launch(app: &Path, file: &Path) -> Result<(), String> {
    let (program, args) = command_line(app, file);
    let mut command = Command::new(&program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|error| format!("{}: {error}", program.display()))?;
    if cfg!(target_os = "macos") && is_bundle(app) {
        // `open` returns as soon as the system has taken the request, and
        // says by its exit code whether it did.
        match child.wait() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!(
                "{} could not start it ({status})",
                program.display()
            )),
            Err(error) => Err(format!("{}: {error}", program.display())),
        }
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An absolute path on this system: `/a/b` needs a drive on Windows.
    fn abs(path: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_string()
        })
    }

    fn around() -> Surroundings {
        Surroundings {
            rung_app: None,
            beside: Some(abs("/opt/rung/bin")),
            home: Some(abs("/home/kim")),
            local_app_data: Some(abs("/local")),
            program_files: Some(abs("/programs")),
            rung_roles: None,
        }
    }

    #[test]
    fn the_variable_names_the_only_place_or_none() {
        let named = Surroundings {
            rung_app: Some("/x/Rung.app".into()),
            ..around()
        };
        assert_eq!(candidates(&named), [PathBuf::from("/x/Rung.app")]);
        let off = Surroundings {
            rung_app: Some(OFF.into()),
            ..around()
        };
        assert!(candidates(&off).is_empty());
        assert_eq!(find(&off), None);
    }

    #[test]
    fn beside_the_program_comes_before_the_installed_places() {
        let places = candidates(&around());
        assert!(places[0].starts_with(abs("/opt/rung/bin")), "{places:?}");
        assert!(places.len() >= 2);
        assert!(places.iter().all(|place| place.is_absolute()));
        assert!(candidates(&Surroundings::default())
            .iter()
            .all(|place| place.is_absolute()));
    }

    #[test]
    fn a_place_that_is_not_there_is_not_found() {
        let missing = Surroundings {
            rung_app: Some("/no/such/place/Rung.app".into()),
            ..around()
        };
        assert_eq!(find(&missing), None);
    }

    #[test]
    fn the_file_is_the_last_argument_and_cannot_be_read_as_an_option() {
        for app in ["/Applications/Rung.app", "/usr/bin/rung-app"] {
            let (program, args) = command_line(&abs(app), Path::new("/plant/--check.L5X"));
            assert!(program.is_absolute());
            assert_eq!(args.last().unwrap(), "/plant/--check.L5X");
            assert_eq!(args[args.len() - 2], "--");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_bundle_is_started_through_open() {
        let (program, args) =
            command_line(Path::new("/Applications/Rung.app"), Path::new("/a.L5X"));
        assert_eq!(program, Path::new("/usr/bin/open"));
        assert_eq!(
            args,
            [
                "-n",
                "-a",
                "/Applications/Rung.app",
                "--args",
                "--",
                "/a.L5X"
            ]
        );
    }
}
