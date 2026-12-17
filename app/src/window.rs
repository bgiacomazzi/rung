//! The app's one window: opened where the person left it, and looked at
//! whenever it moves or changes size, and when it closes, so that it can be
//! again ([`crate::preferences`]).

use crate::commands::AppState;
use crate::preferences::{Screen, WindowPlace};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, Runtime, WebviewWindow, WebviewWindowBuilder,
};

/// The window's name in the configuration and in the capability file.
pub const MAIN: &str = "main";

fn screens<R: Runtime>(window: &WebviewWindow<R>) -> Vec<Screen> {
    window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|monitor| Screen {
            x: monitor.position().x,
            y: monitor.position().y,
            width: monitor.size().width,
            height: monitor.size().height,
            scale: monitor.scale_factor(),
        })
        .collect()
}

/// Opens the window the configuration describes, with the page given the
/// person's choices before its scripts run, at the size and in the place
/// it had the last time. A place that is no longer on a screen is not
/// used: the window opens where the system puts a new one.
pub fn open<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<WebviewWindow<R>> {
    let state = app.state::<AppState>();
    let (script, place, maximized) = {
        let preferences = state.preferences();
        (
            preferences.script(),
            preferences.window(),
            preferences.maximized(),
        )
    };
    let described = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN)
        .ok_or(tauri::Error::WindowNotFound)?;
    // It is shown once it is in its place, so it is not seen to jump there.
    let window = WebviewWindowBuilder::from_config(app, described)?
        .initialization_script(script)
        .visible(false)
        .build()?;
    let screens = screens(&window);
    if let Some(place) = place
        .filter(|place| place.is_on(&screens))
        .map(|place| place.within(&screens))
    {
        let least = (
            described.min_width.unwrap_or(0.0),
            described.min_height.unwrap_or(0.0),
        );
        window.set_size(LogicalSize::new(
            f64::from(place.width).max(least.0),
            f64::from(place.height).max(least.1),
        ))?;
        window.set_position(PhysicalPosition::new(place.x, place.y))?;
    }
    if maximized {
        window.maximize()?;
    }
    window.show()?;
    // Where it opened is where it is, until it is moved: written like a move.
    changed(app);
    Ok(window)
}

/// Where the window is now; `None` while it is filling the screen or is
/// put away, when its size and place are not the ones to come back to.
fn place<R: Runtime>(window: &WebviewWindow<R>, maximized: bool) -> Option<WindowPlace> {
    if maximized
        || window.is_minimized().unwrap_or(false)
        || window.is_fullscreen().unwrap_or(false)
    {
        return None;
    }
    let size = window
        .inner_size()
        .ok()?
        .to_logical::<f64>(window.scale_factor().ok()?);
    let corner = window.outer_position().ok()?;
    Some(WindowPlace {
        width: size.width.round() as u32,
        height: size.height.round() as u32,
        x: corner.x,
        y: corner.y,
    })
}

/// How long the window stays as it is before its place is written: a drag
/// sends a change many times a second, and one write after it is enough.
pub const SETTLED: Duration = Duration::from_millis(400);

/// When the window's place is to be written, while a write is waiting for
/// the window to stay as it is.
#[derive(Debug, Default)]
pub struct Settling(Mutex<Option<Instant>>);

impl Settling {
    /// Puts the write off until [`SETTLED`] from now. True when none was
    /// waiting, and the caller has to start the wait.
    fn put_off(&self) -> bool {
        let mut due = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        due.replace(Instant::now() + SETTLED).is_none()
    }

    /// How long is left to wait; `None` when the time has come, and then
    /// no write is waiting any more.
    fn left(&self) -> Option<Duration> {
        let mut due = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let left = due
            .and_then(|due| due.checked_duration_since(Instant::now()))
            .filter(|left| !left.is_zero());
        if left.is_none() {
            *due = None;
        }
        left
    }
}

/// Notes where the window is. A window the system no longer answers for
/// (it is gone, or going) changes nothing.
fn note<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    let Ok(maximized) = window.is_maximized() else {
        return;
    };
    let place = place(&window, maximized);
    app.state::<AppState>()
        .preferences()
        .place_window(place, maximized);
}

/// The window was moved or its size changed: its place is noted, and
/// written once it has stayed as it is for [`SETTLED`]. However the app
/// ends after that, with or without a word to it, the place is in the file.
pub fn changed<R: Runtime>(app: &AppHandle<R>) {
    note(app);
    if !app.state::<AppState>().settling.put_off() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        while let Some(left) = state.settling.left() {
            std::thread::sleep(left);
        }
        state.preferences().save();
    });
}

/// Notes where the window is and saves it, for the next start. Called when
/// the window is about to close and when the app is about to end, by
/// whichever of the ways the system has of ending it; a call that finds no
/// window writes what was noted before.
pub fn remember<R: Runtime>(app: &AppHandle<R>) {
    note(app);
    app.state::<AppState>().preferences().save();
}
