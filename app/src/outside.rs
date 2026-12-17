//! Files handed to the app from outside its window: a program file that
//! was double-clicked, or chosen under "Open with".
//!
//! How they come:
//!
//! * When the app is not running, the system starts it. On Windows and
//!   Linux the paths are its arguments ([`crate::launch`]); on macOS the
//!   system sends them in an event once the app is up.
//! * When the app is running, on Windows and Linux the system starts a
//!   second copy with the path. That copy hands its arguments to the
//!   running one and exits (the single-instance plugin, set up in
//!   [`crate::run`]). On macOS the system sends the running app the event.
//!
//! Either way the paths end up in [`arrived`], and from there they are
//! opened the way a drop on the window is: one file to view, two to
//! compare. The page is told the result and never handles a path.
//!
//! Two files selected together and opened may come as two arrivals a
//! moment apart: Windows starts the program once for each file. So paths
//! are gathered for a moment before they are opened.

use crate::commands::{self, AppState, EVENT_FAILED, EVENT_OPENED};
use crate::launch::Launch;
use rung_session::clean::Clean;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// How long after a path arrives another one is taken as selected with it.
pub const GATHER: Duration = Duration::from_millis(250);

/// Opens `paths` and tells the page: what a drop on the window does.
/// Reading may take a while, so this is called off the window's thread.
pub fn open<R: Runtime>(app: &AppHandle<R>, paths: &[PathBuf]) {
    let state = app.state::<AppState>();
    match commands::open_and_remember(app, &state, paths) {
        Ok(opened) => {
            let _ = app.emit(EVENT_OPENED, Clean(opened));
        }
        Err(problem) => {
            let _ = app.emit(EVENT_FAILED, Clean(problem));
        }
    }
}

/// Brings the window to the front: the person asked for the app.
fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(crate::window::MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Adds `paths` to `held`, leaving out one that is already there: a file
/// double-clicked twice is one file.
fn hold(held: &mut Vec<PathBuf>, paths: Vec<PathBuf>) {
    for path in paths {
        if !held.contains(&path) {
            held.push(path);
        }
    }
}

/// Paths the system handed over. With none, the app was only asked for.
pub fn arrived<R: Runtime>(app: &AppHandle<R>, paths: Vec<PathBuf>) {
    show(app);
    if paths.is_empty() {
        return;
    }
    let state = app.state::<AppState>();
    // The page has not asked what to open yet: these are opened with what
    // the command line named.
    if let Some(launch) = state
        .launch
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
    {
        launch.add(paths);
        return;
    }
    let held_before = {
        let mut held = state.arrivals();
        let before = held.len();
        hold(&mut held, paths);
        before
    };
    // A thread is already waiting for more; it will take these too.
    if held_before > 0 {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let mut seen = 0;
        loop {
            let held = state.arrivals().len();
            if held == seen {
                break;
            }
            seen = held;
            std::thread::sleep(GATHER);
        }
        let paths = std::mem::take(&mut *state.arrivals());
        open(&app, &paths);
    });
}

/// A second copy of the app was started and handed over its command line.
pub fn started_again<R: Runtime>(app: &AppHandle<R>, launch: Launch) {
    match launch.problem {
        Some(problem) => {
            show(app);
            let _ = app.emit(EVENT_FAILED, Clean(problem));
        }
        None => arrived(app, launch.paths),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_held_once() {
        let mut held = vec![PathBuf::from("/a.L5X")];
        hold(
            &mut held,
            vec![
                PathBuf::from("/a.L5X"),
                PathBuf::from("/b.L5X"),
                PathBuf::from("/b.L5X"),
            ],
        );
        assert_eq!(held, [PathBuf::from("/a.L5X"), PathBuf::from("/b.L5X")]);
    }
}
