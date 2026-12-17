//! The Rung desktop app.
//!
//! The window is one static page (`ui/`). Everything it shows comes from
//! the commands in [`commands`], which call the same library crates as the
//! `rung` command line. Drawings are made by `rung-render`; the page places
//! them and never draws a rung itself.
//!
//! What is open and what the page asks about it holds no window, and is a
//! crate of its own, `rung-session`, which the web build uses too:
//! [`document`] (one file and the questions the page asks about it),
//! [`tree`] (the project tree in the vendor's order), [`compare`], and the
//! commands themselves. What is here is what a desktop adds: reading from
//! disk ([`session`]), running the tag-role model on threads ([`roles`]),
//! the system dialogs ([`commands`]), [`recent`], what the person chose
//! and where the window was ([`preferences`], [`window`]), [`launch`], and
//! files the system hands over ([`outside`]).
//!
//! Security, in one place:
//!
//! * The page loads nothing from outside the app. Its
//!   Content-Security-Policy (`tauri.conf.json`) allows scripts and styles
//!   from the app itself only, no inline script or style, and no
//!   connections other than the channel to these commands.
//! * The window is allowed the commands in [`command_names::COMMANDS`] and to
//!   listen for events. It has no file system, shell, network or dialog
//!   permission of its own (`capabilities/main.json`).
//! * No command takes a path. Files come from the system dialog, a drop on
//!   the window, the command line, or the system when a program file is
//!   double-clicked ([`outside`]).
//! * File content reaches the page as text, or as SVG that `rung-render`
//!   has escaped. The page writes text with `textContent`.
//! * Nothing opens the network. The only files written are the two in
//!   the app's settings folder ([`settings`]: the list of recent files and
//!   the person's choices) and what the person saves through the system's
//!   dialog: a page, a change report, a routine to print, a table. A build
//!   for testing started with [`SAVE_FOLDER`] set saves into that folder
//!   without the dialog, and with [`settings::SETTINGS_FOLDER`] set keeps
//!   its settings there; the page can set neither, and a release build
//!   reads neither.
//! * The tag-role model ([`roles`]) runs in this process from a weights
//!   file inside the app. The file is read like any other untrusted file,
//!   and what the model says reaches the page as text marked as a model's.

pub mod check;
pub mod command_names;
pub mod commands;
pub mod launch;
pub mod outside;
pub mod preferences;
pub mod recent;
pub mod roles;
pub mod session;
pub mod settings;
pub mod window;

pub use rung_session::{clean, document, view};

use commands::{AppState, EVENT_DRAG};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{DragDropEvent, Emitter, Manager, RunEvent, Runtime, WindowEvent};

/// How long `--check` waits for the page before giving up.
const CHECK_TIMEOUT: Duration = Duration::from_secs(60);

/// Files dropped on the window are opened here, not by the page: the page
/// is told the result and never handles a path. A window that moved, changed
/// size or is about to close is looked at, to open the next one where it was.
fn on_window_event<R: Runtime>(window: &tauri::Window<R>, event: &WindowEvent) {
    let app = window.app_handle().clone();
    let event = match event {
        WindowEvent::DragDrop(event) => event,
        WindowEvent::CloseRequested { .. } => return window::remember(&app),
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => return window::changed(&app),
        _ => return,
    };
    match event {
        DragDropEvent::Enter { .. } => {
            let _ = app.emit(EVENT_DRAG, true);
        }
        DragDropEvent::Leave => {
            let _ = app.emit(EVENT_DRAG, false);
        }
        DragDropEvent::Drop { paths, .. } => {
            let _ = app.emit(EVENT_DRAG, false);
            let paths = paths.clone();
            // Reading may take a while; the window must stay responsive.
            std::thread::spawn(move || outside::open(&app, &paths));
        }
        _ => {}
    }
}

/// How the app is started.
#[derive(Debug, Default)]
pub struct Options {
    /// What the command line asked for.
    pub launch: launch::Launch,
    /// Where the list of recent files and the person's choices are kept
    /// ([`settings`]). `None` is the app's own settings folder; tests name
    /// a folder of their own, and in a build for testing
    /// [`settings::SETTINGS_FOLDER`] names one.
    pub settings_folder: Option<PathBuf>,
    /// The weights of the tag-role model. `None` is the file inside the
    /// app's resources; tests name a file of their own.
    pub roles_file: Option<PathBuf>,
    /// Who is asked where a file is saved. `None` is the system's save
    /// dialog; tests answer themselves, and in a build for testing
    /// [`SAVE_FOLDER`] names a folder.
    pub save_place: Option<commands::SavePlace>,
    /// Whether the app opens its window when it starts ([`window::open`]).
    /// Tests, which never start it, open the windows they need themselves.
    pub open_window: bool,
}

/// The environment variable that names a folder every save goes into,
/// under the name the dialog would have suggested, without the dialog: for
/// running a build for testing unattended. It is read once, when the app
/// starts. A release build has no such switch: there every save goes
/// through the system's dialog.
pub const SAVE_FOLDER: &str = "RUNG_SAVE_FOLDER";

/// Who answers a save in place of the dialog: in a build for testing
/// (`testing`) the folder [`SAVE_FOLDER`] names, which `named` reads. A
/// release build does not look.
fn save_place(
    testing: bool,
    named: impl FnOnce() -> Option<std::ffi::OsString>,
) -> Option<commands::SavePlace> {
    if !testing {
        return None;
    }
    named()
        .filter(|folder| !folder.is_empty())
        .map(|folder| commands::SavePlace::folder(folder.into()))
}

/// The app, ready to be built on a runtime: the real one in [`run`], Tauri's
/// mock runtime in the tests.
pub fn builder<R: Runtime>(builder: tauri::Builder<R>, options: Options) -> tauri::Builder<R> {
    let Options {
        launch,
        settings_folder,
        roles_file,
        save_place,
        open_window,
    } = options;
    let check = launch.check;
    let choose = check && launch.choose;
    let settings_named = settings_folder.is_some();
    let settings_file = |name: &str| settings_folder.as_ref().map(|folder| folder.join(name));
    // Under `--check`, what the page asks for is noted, to be printed if
    // the page never reports.
    let trace = check.then(|| std::sync::Arc::new(check::Trace::default()));
    let asked = trace.clone();
    let commands: Box<dyn Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync> =
        Box::new(tauri::generate_handler![
            commands::start,
            commands::recent,
            commands::clear_recent,
            commands::open_file,
            commands::open_folder,
            commands::compare_files,
            commands::open_recent,
            commands::open_listed,
            commands::routine,
            commands::rungs,
            commands::lines,
            commands::tags,
            commands::hover,
            commands::xref,
            commands::search,
            commands::change,
            commands::roles,
            commands::routine_roles,
            commands::compare_roles,
            commands::compare_anyway,
            commands::swap_sides,
            commands::facts,
            commands::compare_facts,
            commands::save,
            commands::close,
            commands::keep_preference,
            commands::print_page,
            commands::page_ready,
        ]);
    builder
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            session: Mutex::default(),
            recent: Mutex::new(recent::RecentList::load(settings_file(settings::RECENT_FILE))),
            preferences: Mutex::new(preferences::Preferences::load(settings_file(settings::PREFERENCES_FILE))),
            settling: window::Settling::default(),
            launch: Mutex::new(Some(launch)),
            arrivals: Mutex::default(),
            check,
            choose,
            roles_file,
            roles: std::sync::OnceLock::new(),
            save_place,
        })
        .setup(move |app| {
            // With no folder named, the settings are in the app's own,
            // which is known only now. A self-check neither reads the
            // person's settings nor leaves a trace in them: what it keeps
            // lasts while it runs. One asked to make choices is the test of
            // exactly that folder, and uses it.
            if !settings_named && (!check || choose) {
                if let Ok(folder) = app.path().app_config_dir() {
                    let state = app.state::<AppState>();
                    *state.recent() = recent::RecentList::load(Some(folder.join(settings::RECENT_FILE)));
                    *state.preferences() = preferences::Preferences::load(Some(folder.join(settings::PREFERENCES_FILE)));
                }
            }
            if open_window {
                window::open(app.handle())?;
            }
            if check {
                let app = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(CHECK_TIMEOUT);
                    eprintln!("rung-app --check: the page did not report within {} s", CHECK_TIMEOUT.as_secs());
                    if let Some(trace) = &trace {
                        eprintln!("rung-app --check: what the page asked for, with the seconds since the start: {}", trace.summary());
                    }
                    app.exit(1);
                    // Asking the app to exit goes through its event loop. With
                    // no desktop to draw on (a remote session on Windows) the
                    // loop may never turn, so do not wait on it for long.
                    std::thread::sleep(Duration::from_secs(3));
                    std::process::exit(1);
                });
            }
            Ok(())
        })
        .on_window_event(on_window_event)
        .invoke_handler(move |invoke| {
            if let Some(trace) = &asked {
                trace.note(invoke.message.command());
            }
            commands(invoke)
        })
}

/// Lets the page of a self-check run where nobody can see it.
///
/// A web view that is not visible (a locked screen, a session with no
/// desktop, a window behind others) is suspended by the system after a few
/// seconds: on macOS 14 and later its scripts stop until it is seen again.
/// A check that takes longer than that would never report. Only `--check` asks
/// for this; the app a person uses keeps the system's behaviour.
pub fn keep_the_check_running(config: &mut tauri::Config) {
    for window in &mut config.app.windows {
        window.background_throttling =
            Some(tauri::utils::config::BackgroundThrottlingPolicy::Disabled);
    }
}

/// Starts the app with the arguments of this process.
pub fn run() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    let save_place = save_place(cfg!(debug_assertions), || std::env::var_os(SAVE_FOLDER));
    let settings_folder = settings::folder_for_testing(cfg!(debug_assertions), || {
        std::env::var_os(settings::SETTINGS_FOLDER)
    });
    let options = Options {
        launch: launch::Launch::parse(&args, &cwd),
        settings_folder,
        roles_file: None,
        save_place,
        open_window: true,
    };
    let mut context = tauri::generate_context!();
    if options.launch.check {
        keep_the_check_running(context.config_mut());
    }
    let base = tauri::Builder::default();
    // A second copy started while the app runs hands its command line to
    // the running one and exits. A self-check always runs on its own. On
    // macOS the system itself keeps to one copy and sends it the files.
    #[cfg(not(target_os = "macos"))]
    let base = if options.launch.check {
        base
    } else {
        base.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            let args: Vec<std::ffi::OsString> = args.into_iter().skip(1).map(Into::into).collect();
            outside::started_again(
                app,
                launch::Launch::parse(&args, std::path::Path::new(&cwd)),
            );
        }))
    };
    let app = match builder(base, options).build(context) {
        Ok(app) => app,
        Err(error) => {
            eprintln!("rung-app: {error}");
            std::process::exit(1);
        }
    };
    app.run(|app, event| match event {
        // Quitting the app does not ask its window to close first, and not
        // every way of quitting asks the app: the Quit of the macOS menu and
        // the system's own request to quit end the loop without it.
        RunEvent::ExitRequested { .. } | RunEvent::Exit => window::remember(app),
        // Files double-clicked, or chosen under "Open with", on macOS.
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => outside::arrived(
            app,
            urls.iter()
                .filter_map(|url| url.to_file_path().ok())
                .collect(),
        ),
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::save_place;

    #[test]
    fn only_a_build_for_testing_takes_a_save_folder_from_its_environment() {
        assert!(save_place(true, || Some("saved".into())).is_some());
        assert!(save_place(true, || Some("".into())).is_none());
        assert!(save_place(true, || None).is_none());
        // A release build does not read the variable at all.
        assert!(save_place(false, || panic!(
            "a release build looked for the save folder"
        ))
        .is_none());
    }
}
