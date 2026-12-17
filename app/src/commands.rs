//! The commands the page can call. This list, the four events the page may
//! listen for, and nothing else is what the window is allowed
//! (`capabilities/main.json`).
//!
//! No command takes a path. A file is chosen in the system dialog, which
//! these commands open themselves, dropped on the window, or named on the
//! command line; after that the page refers to it by number. No command
//! runs a program, and the only file a command writes is the one the
//! person saves through the system's save dialog.

use crate::clean::{answer, Answer, Clean};
use crate::launch::Launch;
use crate::preferences::Preferences;
use crate::recent::RecentList;
use crate::roles::{self, RoleSource};
use crate::session::{self, guarded, Shared};
use crate::view::{
    ChangeDetail, CompareRoles, CompareView, HitView, HoverCard, Opened, RecentView, RoleMark,
    RolesView, RoutineView, RungView, Start, TagScope, TagTable, XrefView,
};
use rung_session::commands as shared;
use rung_session::facts::{Clock, Facts};
use rung_session::save::{self, Save};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, Runtime, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

/// Told to the page before a read that may take a while.
pub const EVENT_BUSY: &str = "rung:busy";
/// Told to the page when something dropped on the window has been opened.
pub const EVENT_OPENED: &str = "rung:opened";
/// Told to the page when something dropped on the window could not be opened.
pub const EVENT_FAILED: &str = "rung:failed";
/// Told to the page while files are held over the window.
pub const EVENT_DRAG: &str = "rung:drag";

/// Everything the app holds while it runs.
pub struct AppState {
    /// What is open.
    pub session: Shared,
    /// Recently opened files.
    pub recent: Mutex<RecentList>,
    /// What the person chose, and where the window was.
    pub preferences: Mutex<Preferences>,
    /// The write of the window's place that waits for it to stay still.
    pub settling: crate::window::Settling,
    /// What the command line asked for, until the page has taken it.
    pub launch: Mutex<Option<Launch>>,
    /// Paths handed over from outside the window while the app runs, held
    /// for a moment before they are opened ([`crate::outside`]).
    pub arrivals: Mutex<Vec<PathBuf>>,
    /// Started with `--check`: report what the page drew, then exit.
    pub check: bool,
    /// Started with `--check --choose`: the page's walk ends by making
    /// choices the app keeps.
    pub choose: bool,
    /// A weights file to use instead of the one in the app's resources.
    pub roles_file: Option<PathBuf>,
    /// The tag-role model, looked for the first time a file is labelled.
    pub roles: std::sync::OnceLock<RoleSource>,
    /// Who is asked where a file is saved, in place of the system's
    /// dialog. `None` is the dialog.
    pub save_place: Option<SavePlace>,
}

/// An answer to "where is this file saved?" that does not come from the
/// system's save dialog. It is given the name suggested for the file and
/// gives the path to write, or `None` as a closed dialog does.
///
/// It is set where the app is started ([`crate::Options`]) and nowhere
/// else: no command takes it, so the page cannot say where a file goes.
pub struct SavePlace(Box<Place>);

/// From the name suggested for a file to the path it is written at.
type Place = dyn Fn(&str) -> Option<PathBuf> + Send + Sync;

impl SavePlace {
    /// `place` answers every save.
    pub fn new(place: impl Fn(&str) -> Option<PathBuf> + Send + Sync + 'static) -> Self {
        Self(Box::new(place))
    }

    /// Every save goes into `folder` under the name suggested for it.
    pub fn folder(folder: PathBuf) -> Self {
        Self::new(move |suggested| {
            Path::new(suggested)
                .file_name()
                .map(|name| folder.join(name))
        })
    }
}

impl std::fmt::Debug for SavePlace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SavePlace")
    }
}

impl AppState {
    /// Where the tag-role model comes from: the file the options name, or
    /// the one in the app's resources.
    fn role_source<R: Runtime>(&self, app: &AppHandle<R>) -> &RoleSource {
        self.roles.get_or_init(|| {
            let file = self.roles_file.clone().or_else(|| {
                app.path()
                    .resource_dir()
                    .ok()
                    .map(|folder| folder.join(roles::RESOURCE))
            });
            RoleSource::new(file.filter(|file| file.is_file()))
        })
    }

    pub(crate) fn arrivals(&self) -> std::sync::MutexGuard<'_, Vec<PathBuf>> {
        self.arrivals
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn recent(&self) -> std::sync::MutexGuard<'_, RecentList> {
        self.recent
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn preferences(&self) -> std::sync::MutexGuard<'_, Preferences> {
        self.preferences
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Starts labelling the tags of what was just opened, on a thread of its
/// own: the file is on screen first and its roles fill in after. A file
/// already labelled, or being labelled, is left alone.
fn label_in_background<R: Runtime>(app: &AppHandle<R>, opened: &Opened) {
    let ids: Vec<u32> = match opened {
        Opened::Document { document } => vec![document.id],
        Opened::Comparison { comparison } => vec![comparison.old.doc, comparison.new.doc],
        Opened::Listing { .. } | Opened::Cancelled => return,
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let source = state.role_source(&app);
        for id in ids {
            let Ok(document) = session::document(&state.session, id) else {
                continue;
            };
            let still_open = || session::document(&state.session, id).is_ok();
            let done = guarded("labelling the tags", || {
                roles::label(&document, source, &still_open);
                Ok(())
            });
            if done.is_err() {
                document.roles().stop();
            }
        }
    });
}

/// Passes on what a command opened, having started the labelling of it.
fn labelled<R: Runtime>(
    app: &AppHandle<R>,
    opened: Result<Opened, String>,
) -> Result<Opened, String> {
    if let Ok(opened) = &opened {
        label_in_background(app, opened);
    }
    opened
}

/// Opens one path or compares two, and remembers what was opened.
pub fn open_and_remember<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    paths: &[PathBuf],
) -> Result<Opened, String> {
    let names: Vec<String> = paths
        .iter()
        .map(|path| crate::document::name_and_folder(path).0)
        .collect();
    let _ = app.emit(EVENT_BUSY, Clean(session::reading(&names)));
    let opened = labelled(app, session::open_paths(&state.session, paths))?;
    if let Some((paths, detail)) = session::recent_detail(&state.session, &opened) {
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        state.recent().remember(&paths, detail, now());
    }
    Ok(opened)
}

fn pick_file<R: Runtime>(window: &WebviewWindow<R>, title: &str) -> Option<PathBuf> {
    window
        .dialog()
        .file()
        .set_parent(window)
        .set_title(title)
        .blocking_pick_file()?
        .into_path()
        .ok()
}

/// What the page needs when it starts, and what only the desktop's
/// self-check asks of it.
#[derive(Debug, serde::Serialize)]
pub struct AppStart {
    #[serde(flatten)]
    start: Start,
    /// The walk of a self-check ends by making choices the app keeps.
    choose: bool,
}

/// Called once by the page when it has loaded.
#[tauri::command(async)]
pub fn start<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Clean<AppStart> {
    Clean({
        let launch = state
            .launch
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
            .unwrap_or_default();
        let (opened, problem) = match (launch.problem, launch.paths.is_empty()) {
            (Some(problem), _) => (None, Some(problem)),
            (None, true) => (None, None),
            (None, false) => match open_and_remember(&app, &state, &launch.paths) {
                Ok(opened) => (Some(opened), None),
                Err(problem) => (None, Some(problem)),
            },
        };
        if state.check && opened.is_none() {
            eprintln!(
                "rung-app --check: {}",
                problem.as_deref().unwrap_or("no file was given")
            );
            app.exit(2);
        }
        AppStart {
            start: Start {
                version: env!("CARGO_PKG_VERSION"),
                recent: state.recent().views(),
                opened,
                problem,
                check: state.check,
            },
            choose: state.choose,
        }
    })
}

/// The list of recent files.
#[tauri::command(async)]
pub fn recent(state: State<'_, AppState>) -> Clean<Vec<RecentView>> {
    Clean(state.recent().views())
}

/// Empties the list of recent files.
#[tauri::command(async)]
pub fn clear_recent(state: State<'_, AppState>) -> Clean<Vec<RecentView>> {
    Clean({
        state.recent().clear();
        Vec::new()
    })
}

/// Shows the system dialog and opens the chosen file.
#[tauri::command(async)]
pub fn open_file<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Answer<Opened> {
    answer({
        match pick_file(&window, "Open a controller program") {
            Some(path) => open_and_remember(&app, &state, &[path]),
            None => Ok(Opened::Cancelled),
        }
    })
}

/// Shows the system dialog and opens the chosen folder: a project folder,
/// or a folder of controller programs to list.
#[tauri::command(async)]
pub fn open_folder<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Answer<Opened> {
    answer({
        let picked = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Open a project folder, or a folder of controller programs")
            .blocking_pick_folder()
            .and_then(|folder| folder.into_path().ok());
        match picked {
            Some(path) => open_and_remember(&app, &state, &[path]),
            None => Ok(Opened::Cancelled),
        }
    })
}

/// Shows the system dialog twice, for the older and the newer file, and
/// compares them.
#[tauri::command(async)]
pub fn compare_files<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
) -> Answer<Opened> {
    answer((|| -> Result<Opened, String> {
        let Some(old) = pick_file(&window, "Compare: choose the older file") else {
            return Ok(Opened::Cancelled);
        };
        let Some(new) = pick_file(&window, "Compare: choose the newer file") else {
            return Ok(Opened::Cancelled);
        };
        let names = [&old, &new].map(|path| crate::document::name_and_folder(path).0);
        let _ = app.emit(
            EVENT_BUSY,
            Clean(format!("Comparing {} and {}", names[0], names[1])),
        );
        let opened = labelled(&app, session::compare_paths(&state.session, &old, &new))?;
        state
            .recent()
            .remember(&[&old, &new], "Comparison".to_string(), now());
        Ok(opened)
    })())
}

/// Opens an entry of the list of recent files.
#[tauri::command(async)]
pub fn open_recent<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    index: u32,
) -> Answer<Opened> {
    answer((|| -> Result<Opened, String> {
        let paths = state
            .recent()
            .paths(index)
            .ok_or_else(|| "That entry is no longer in the list.".to_string())?;
        // A program inside an archive is there as long as the archive is.
        if let Some(missing) = paths
            .iter()
            .find(|path| rung_formats::read_from(path).is_none())
        {
            state.recent().forget(index);
            let (name, folder) = crate::document::name_and_folder(missing);
            return Err(format!(
                "{name} is no longer in {folder}. It was taken off the list."
            ));
        }
        match paths.as_slice() {
            [old, new] => {
                let _ = app.emit(EVENT_BUSY, Clean("Comparing".to_string()));
                let opened = labelled(&app, session::compare_paths(&state.session, old, new))?;
                state
                    .recent()
                    .remember(&[old, new], "Comparison".to_string(), now());
                Ok(opened)
            }
            _ => open_and_remember(&app, &state, &paths),
        }
    })())
}

/// Opens one file of a folder listing.
#[tauri::command(async)]
pub fn open_listed<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    listing: u32,
    index: u32,
) -> Answer<Opened> {
    answer((|| -> Result<Opened, String> {
        let path = session::listed_path(&state.session, listing, index)?;
        open_and_remember(&app, &state, &[path])
    })())
}

/// A routine's heading and size.
#[tauri::command(async)]
pub fn routine(state: State<'_, AppState>, doc: u32, routine: u32) -> Answer<RoutineView> {
    answer(shared::routine(&state.session, doc, routine))
}

/// Some rungs of a routine, drawn by `rung-render`.
#[tauri::command(async)]
pub fn rungs(
    state: State<'_, AppState>,
    doc: u32,
    routine: u32,
    start: u32,
    count: u32,
) -> Answer<Vec<RungView>> {
    answer(shared::rungs(&state.session, doc, routine, start, count))
}

/// Some lines of a text routine.
#[tauri::command(async)]
pub fn lines(
    state: State<'_, AppState>,
    doc: u32,
    routine: u32,
    start: u32,
    count: u32,
) -> Answer<Vec<String>> {
    answer(shared::lines(&state.session, doc, routine, start, count))
}

/// A page of a tag table.
#[tauri::command(async)]
pub fn tags(
    state: State<'_, AppState>,
    doc: u32,
    scope: TagScope,
    start: u32,
    count: u32,
) -> Answer<TagTable> {
    answer(shared::tags(&state.session, doc, scope, start, count))
}

/// The hover card of a tag (`kind` is `tag`) or of a routine named on a
/// rung (`name`).
#[tauri::command(async)]
pub fn hover(
    state: State<'_, AppState>,
    doc: u32,
    routine: Option<u32>,
    kind: String,
    text: String,
) -> Answer<Option<HoverCard>> {
    answer(shared::hover(&state.session, doc, routine, &kind, &text))
}

/// Every use of a tag.
#[tauri::command(async)]
pub fn xref(
    state: State<'_, AppState>,
    doc: u32,
    routine: Option<u32>,
    tag: String,
) -> Answer<XrefView> {
    answer(shared::xref(&state.session, doc, routine, &tag))
}

/// Search over tags, names, comments, logic and text.
#[tauri::command(async)]
pub fn search(
    state: State<'_, AppState>,
    doc: u32,
    query: String,
    limit: u32,
) -> Answer<Vec<HitView>> {
    answer(shared::search(&state.session, doc, &query, limit))
}

/// One change of a comparison, drawn by `rung-render`.
#[tauri::command(async)]
pub fn change(
    state: State<'_, AppState>,
    comparison: u32,
    index: u32,
    in_place: bool,
    anyway: Option<bool>,
) -> Answer<ChangeDetail> {
    answer(shared::change(
        &state.session,
        comparison,
        index,
        in_place,
        anyway == Some(true),
    ))
}

/// The comparison with the changes of two different programs listed.
#[tauri::command(async)]
pub fn compare_anyway(state: State<'_, AppState>, comparison: u32) -> Answer<CompareView> {
    answer(shared::compare_anyway(&state.session, comparison))
}

/// The same comparison with old and new the other way round.
#[tauri::command(async)]
pub fn swap_sides<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    comparison: u32,
) -> Answer<Opened> {
    answer({
        let _ = app.emit(EVENT_BUSY, Clean(session::COMPARING_SWAPPED.to_string()));
        labelled(&app, shared::swap_sides(&state.session, comparison))
    })
}

/// The protective tags of a file, as the tag-role model sees them, or how
/// far the model is. With `wait`, the answer is held back a moment while
/// the tags are still being labelled.
#[tauri::command(async)]
pub fn roles(state: State<'_, AppState>, doc: u32, wait: Option<bool>) -> Answer<RolesView> {
    answer((|| -> Result<RolesView, String> {
        if wait == Some(true) {
            let document = session::document(&state.session, doc)?;
            roles::wait(&[&document]);
        }
        shared::roles(&state.session, doc)
    })())
}

/// The roles of the tags drawn in one routine.
#[tauri::command(async)]
pub fn routine_roles(state: State<'_, AppState>, doc: u32, routine: u32) -> Answer<Vec<RoleMark>> {
    answer(shared::routine_roles(&state.session, doc, routine))
}

/// The changes of a comparison that touch protective logic. With `wait`,
/// as for [`roles`].
#[tauri::command(async)]
pub fn compare_roles(
    state: State<'_, AppState>,
    comparison: u32,
    wait: Option<bool>,
    anyway: Option<bool>,
) -> Answer<CompareRoles> {
    answer((|| -> Result<CompareRoles, String> {
        if wait == Some(true) {
            let open = session::comparison(&state.session, comparison)?;
            roles::wait(&[&open.old, &open.new]);
        }
        shared::compare_roles(&state.session, comparison, anyway == Some(true))
    })())
}

/// What a file says about itself and what the computer says about the
/// file, with times on the page's clock.
#[tauri::command(async)]
pub fn facts(state: State<'_, AppState>, doc: u32, clock: Clock) -> Answer<Facts> {
    answer(shared::facts(&state.session, doc, clock))
}

/// The facts of the two files of a comparison: old, then new.
#[tauri::command(async)]
pub fn compare_facts(
    state: State<'_, AppState>,
    comparison: u32,
    clock: Clock,
) -> Answer<[Facts; 2]> {
    answer(shared::compare_facts(&state.session, comparison, clock))
}

/// What the save dialog calls the kind of file with this extension.
fn kind_of_file(extension: &str) -> &'static str {
    match extension {
        "pdf" => "PDF document",
        "xlsx" => "Excel workbook",
        "csv" => "CSV file",
        "html" => "HTML page",
        _ => "File",
    }
}

/// Why the file `name` is not saved at `to`, when that is a file that is
/// open or lies in a folder that is open as a project. The command line
/// refuses the same, in the same words but for who read the file.
fn open_there(name: &str, to: &Path, open: &Path) -> Option<String> {
    Some(match rung_formats::written_over(to, open)? {
        rung_formats::Over::TheFile => format!("{name} is open here and is not written over."),
        rung_formats::Over::Inside(folder) => {
            let (folder, _) = crate::document::name_and_folder(&folder);
            format!("{name} is in {folder}, which is open here, and is not written.")
        }
    })
}

/// Saves what the page asks for (a change report, a routine to print, a
/// table, a self-contained page) where the person says in the system's
/// save dialog. The dialog comes first, under the name the file will have:
/// a large file takes a while to make, and is not made for a dialog that
/// is then closed. Gives the name it was saved under, or nothing when the
/// dialog was closed.
#[tauri::command(async)]
pub fn save<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    state: State<'_, AppState>,
    what: Save,
    clock: Clock,
) -> Answer<Option<String>> {
    answer((|| -> Result<Option<String>, String> {
        let suggested = save::file_name(&state.session, what)?;
        let extension = Path::new(&suggested)
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        let picked = match &state.save_place {
            Some(place) => (place.0)(&suggested),
            None => window
                .dialog()
                .file()
                .set_parent(&window)
                .set_title("Save")
                .set_file_name(&suggested)
                .add_filter(kind_of_file(extension), &[extension])
                .blocking_save_file()
                .and_then(|path| path.into_path().ok()),
        };
        let Some(path) = picked else { return Ok(None) };
        let (name, _) = crate::document::name_and_folder(&path);
        if let Some(refusal) = session::sources(&state.session)
            .iter()
            .find_map(|open| open_there(&name, &path, open))
        {
            return Err(refusal);
        }
        let _ = app.emit(EVENT_BUSY, Clean(format!("Saving {name}")));
        let saved = save::save(&state.session, what, &clock)?;
        std::fs::write(&path, saved.bytes)
            .map_err(|error| format!("Cannot save {name}: {error}."))?;
        Ok(Some(name))
    })())
}

/// Closes what the page no longer shows: the folder listing with this
/// number, or without one everything that is open.
#[tauri::command(async)]
pub fn close(state: State<'_, AppState>, listing: Option<u32>) -> Answer<()> {
    answer(shared::close(&state.session, listing))
}

/// Keeps one of the page's choices for the next start: a short plain
/// `word` under one of the names in [`crate::preferences::NAMES`].
#[tauri::command(async)]
pub fn keep_preference(state: State<'_, AppState>, name: String, word: String) -> Answer<()> {
    answer(state.preferences().keep(&name, &word))
}

/// Opens the system's print dialog for the page as it is.
#[tauri::command(async)]
pub fn print_page<R: Runtime>(window: WebviewWindow<R>) -> Answer<()> {
    answer(
        window
            .print()
            .map_err(|error| format!("Cannot print: {error}.")),
    )
}

/// What the page says it has on screen once it has drawn what was opened.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drawn {
    /// `routine`, `tags`, `compare`, `listing` or `welcome`.
    pub view: String,
    /// Rows in the tree.
    pub tree_rows: u32,
    /// Rungs and changes on screen as SVG.
    pub drawings: u32,
    /// Text lines on screen.
    pub lines: u32,
    /// Under `--check`: what each step of the page's walk through itself found.
    #[serde(default)]
    pub steps: Vec<String>,
    /// Script errors and anything the content policy blocked.
    #[serde(default)]
    pub errors: Vec<String>,
}

/// Called by the page when the first view is on screen. It matters only
/// under `--check`, where the report is printed and the app exits: with 0
/// when the page met no error, with 1 otherwise.
#[tauri::command(async)]
pub fn page_ready<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, drawn: Drawn) {
    if state.check {
        println!(
            "{}",
            rung_safe::escape::json_line(&serde_json::to_string(&drawn).unwrap_or_default())
        );
        app.exit(if drawn.errors.is_empty() { 0 } else { 1 });
    }
}
