//! Rung in a browser.
//!
//! The page is the desktop app's page (`app/ui`). In place of the desktop's
//! Tauri commands it calls [`Core`], which answers the same commands from
//! the same code (`rung-session`). Files reach it as bytes the browser read
//! from what the person chose or dropped; nothing is sent anywhere, and
//! there is no server to send it to.
//!
//! [`Core`] runs in one worker, so reading a large file does not hold the
//! page up. The tag-role model runs in several more, each with a
//! [`Labeller`] of its own: the core hands out the cards
//! (`role_cards`), the page's script spreads them over the workers, and
//! what they answer comes back to the core (`role_answers`).
//!
//! The scripts that do this are in `page/`.

use rung_formats::ReadOptions;
use rung_roles::RoleModel;
use rung_safe::escape;
use rung_session::commands::{self, reply, Args};
use rung_session::document::name_and_folder;
use rung_session::facts::{Clock, Teller, Written};
use rung_session::held::{self, HeldFile, HeldFolder};
use rung_session::roles::{self, Card};
use rung_session::save::{self, Save};
use rung_session::session::{self, guarded, read_error, Read, Shared};
use rung_session::view::{Opened, Start};
use serde_json::Value;
use std::path::{Path, PathBuf};
use wasm_bindgen::prelude::*;

/// The commands [`Core::call`] answers itself. The rest are
/// `rung-session`'s ([`commands::dispatch`]).
pub const OWN_COMMANDS: &[&str] = &["start", "admit", "open_listed", "stopped"];

#[wasm_bindgen]
extern "C" {
    /// What the core is given of the page: an object with a `busy` function.
    pub type Page;

    /// Tells the page a line for its status bar, before a read that may
    /// take a while.
    #[wasm_bindgen(method)]
    fn busy(this: &Page, line: &str);
}

/// The files the page hands over, each added as its bytes are copied in.
#[wasm_bindgen]
#[derive(Default)]
pub struct Given {
    files: Vec<HeldFile>,
}

#[wasm_bindgen]
impl Given {
    /// No files yet.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Given {
        Given::default()
    }

    /// Adds a file: its name, or its path below the folder it came in with
    /// `/` separators; when it was last written, in milliseconds since
    /// 1970, if that is known; and its content.
    pub fn add(&mut self, name: String, modified: Option<f64>, bytes: Vec<u8>) {
        let modified = modified
            .filter(|at| at.is_finite() && *at >= 0.0)
            .map(|at| at as u64);
        self.files.push(HeldFile {
            name,
            bytes,
            modified,
        });
    }
}

/// A file made for the person to keep: the page offers it as a download.
#[wasm_bindgen]
pub struct Saved {
    file_name: String,
    bytes: Vec<u8>,
}

#[wasm_bindgen]
impl Saved {
    /// The name to suggest for the file.
    #[wasm_bindgen(getter, js_name = fileName)]
    pub fn file_name(&self) -> String {
        self.file_name.clone()
    }

    /// The file. It is handed over once: asking again gives nothing.
    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes)
    }
}

/// What a listing was made of: a folder, or an archive that holds more
/// than one controller program.
enum Listed {
    Folder(HeldFolder),
    Archive(HeldFile),
}

/// What is open in one page, with what a listing was made of.
///
/// A browser gives no way to read a folder or a file again, so what was
/// listed is kept to open a listed program from: as long as the listing is
/// open, and no longer.
#[derive(Default)]
pub struct Held {
    session: Shared,
    listed: Option<Listed>,
}

/// Reads one file, or with `inside` the program at that path in the
/// archive it is: one project, or the list of the several an archive holds.
fn read(file: &HeldFile, inside: Option<&str>) -> Result<rung_formats::Opened, String> {
    let path = inside.map_or_else(
        || PathBuf::from(&file.name),
        |inside| Path::new(&file.name).join(inside),
    );
    guarded("reading the file", || {
        rung_formats::read_bytes_any(&file.name, &file.bytes, inside, &ReadOptions::default())
            .map_err(|error| read_error(&path, &error))
    })
}

impl Held {
    /// Lets go of the folder when its listing is no longer open: a file
    /// was opened in its place, or it was closed.
    fn keep_only_what_is_listed(&mut self) {
        if !session::has_listing(&self.session) {
            self.listed = None;
        }
    }

    /// Opens one file, or compares two with the older first. One archive
    /// that holds more than one controller program gives the list of them,
    /// and is kept to open the one chosen from.
    pub fn open_files(&mut self, mut files: Vec<HeldFile>) -> Result<Opened, String> {
        let opened = if files.len() == 1 {
            self.open_file(files.remove(0))
        } else {
            held::open_files(&self.session, &files)
        };
        self.keep_only_what_is_listed();
        opened
    }

    fn open_file(&mut self, file: HeldFile) -> Result<Opened, String> {
        let path = PathBuf::from(&file.name);
        match read(&file, None)? {
            rung_formats::Opened::Project(project) => {
                let written = file.modified.map(|at_ms| Written {
                    at_ms,
                    teller: Teller::Browser,
                });
                session::show_document(
                    &self.session,
                    Read {
                        path,
                        written,
                        project: *project,
                    },
                )
            }
            rung_formats::Opened::Several(contents) => {
                let opened = session::show_archive(&self.session, path, contents, false)?;
                self.listed = Some(Listed::Archive(file));
                Ok(opened)
            }
        }
    }

    /// Opens a folder: a project, or a list of the controller programs in
    /// it. A folder that does not open leaves what was open as it was.
    pub fn open_folder(&mut self, folder: HeldFolder) -> Result<Opened, String> {
        let opened = held::open_folder(&self.session, &folder);
        if matches!(opened, Ok(Opened::Listing { .. })) {
            self.listed = Some(Listed::Folder(folder));
        }
        self.keep_only_what_is_listed();
        opened
    }

    /// The path, below the listed folder or inside the listed archive, of
    /// the file `index` of the listing with this number.
    pub fn listed_path(&self, listing: u32, index: u32) -> Result<std::path::PathBuf, String> {
        session::listed_path(&self.session, listing, index)
    }

    /// Opens one file of the listing with this number.
    pub fn open_listed(&mut self, listing: u32, index: u32) -> Result<Opened, String> {
        let opened = match &self.listed {
            None => Err("That folder listing is no longer open.".to_string()),
            Some(Listed::Folder(folder)) => {
                held::open_listed(&self.session, folder, listing, index)
            }
            Some(Listed::Archive(archive)) => self.listed_path(listing, index).and_then(|inside| {
                let project = match read(archive, Some(&inside.to_string_lossy()))? {
                    rung_formats::Opened::Project(project) => *project,
                    rung_formats::Opened::Several(contents) => {
                        return Err(read_error(&inside, &contents.error()))
                    }
                };
                session::show_document(
                    &self.session,
                    Read {
                        path: Path::new(&archive.name).join(inside),
                        written: None,
                        project,
                    },
                )
            }),
        };
        self.keep_only_what_is_listed();
        opened
    }

    /// Answers one of `rung-session`'s commands by name
    /// ([`commands::dispatch`]); `None` for a name that is not one.
    pub fn dispatch(&mut self, command: &str, args: &Value) -> Option<Result<String, String>> {
        let answer = commands::dispatch(&self.session, command, args);
        self.keep_only_what_is_listed();
        answer
    }

    /// How many bytes of what was listed are held.
    pub fn listed_bytes(&self) -> usize {
        match &self.listed {
            None => 0,
            Some(Listed::Folder(folder)) => folder.files.iter().map(|(_, bytes)| bytes.len()).sum(),
            Some(Listed::Archive(archive)) => archive.bytes.len(),
        }
    }
}

/// What is open in one page, and the commands the page calls about it.
#[wasm_bindgen]
pub struct Core {
    held: Held,
    page: Page,
}

#[wasm_bindgen]
impl Core {
    /// A core with nothing open.
    #[wasm_bindgen(constructor)]
    pub fn new(page: Page) -> Core {
        Core {
            held: Held::default(),
            page,
        }
    }

    fn tell_busy(&self, line: String) {
        self.page.busy(&escape::terminal(&line));
    }

    /// Opens one file, or compares two with the older first.
    pub fn open_files(&mut self, given: Given) -> Result<String, String> {
        let names: Vec<String> = given.files.iter().map(|file| file.name.clone()).collect();
        self.tell_busy(session::reading(&names));
        reply(self.held.open_files(given.files))
    }

    /// Opens the folder called `name`: a project, or a list of the
    /// controller programs in it.
    pub fn open_folder(&mut self, name: String, given: Given) -> Result<String, String> {
        self.tell_busy(session::reading(std::slice::from_ref(&name)));
        let files = given
            .files
            .into_iter()
            .map(|file| (file.name, file.bytes))
            .collect();
        reply(self.held.open_folder(HeldFolder { name, files }))
    }

    /// Makes the file `what` asks for (a change report, a routine to print,
    /// a table, a self-contained page) from what is open, dated by `clock`.
    /// Both are JSON text, as the desktop app's `save` command takes them.
    pub fn save(&self, what: &str, clock: &str) -> Result<Saved, String> {
        let unusable = |_| "The page asked to save without saying what.".to_string();
        let what: Save = serde_json::from_str(what).map_err(unusable)?;
        let clock: Clock = serde_json::from_str(clock).map_err(unusable)?;
        let saved = save::save(&self.held.session, what, &clock)
            .map_err(|problem| escape::terminal(&problem))?;
        Ok(Saved {
            file_name: saved.file_name,
            bytes: saved.bytes,
        })
    }

    /// Answers the command called `command` with `args`, a JSON object, as
    /// JSON text: the commands of the desktop app that need no file dialog.
    pub fn call(&mut self, command: &str, args: &str) -> Result<String, String> {
        let args: Value = serde_json::from_str(args)
            .map_err(|_| "The page sent arguments that are not JSON.".to_string())?;
        let a = Args::new(command, &args);
        match command {
            "start" => reply(Ok(Start {
                version: env!("CARGO_PKG_VERSION"),
                recent: Vec::new(),
                opened: None,
                problem: None,
                check: false,
            })),
            "admit" => reply((|| {
                held::admit(&a.get::<String>("name")?, a.get("files")?, a.get("bytes")?)
            })()),
            "open_listed" => reply((|| {
                let (listing, index) = (a.get("listing")?, a.get("index")?);
                let below = self.held.listed_path(listing, index)?;
                self.tell_busy(session::reading(&[name_and_folder(&below).0]));
                self.held.open_listed(listing, index)
            })()),
            "stopped" => reply((|| Ok(session::stopped(&a.get::<String>("what")?)))()),
            _ => self.held.dispatch(command, &args).unwrap_or_else(|| {
                Err(format!(
                    "{} is not a command.",
                    escape::terminal_line(command)
                ))
            }),
        }
    }
}

/// The tag-role model in one worker.
#[wasm_bindgen]
pub struct Labeller {
    model: RoleModel,
}

#[wasm_bindgen]
impl Labeller {
    /// Loads the weights file and the text of the settings file that came
    /// with it. Both are read as untrusted input.
    #[wasm_bindgen(constructor)]
    pub fn new(weights: &[u8], settings: &str) -> Result<Labeller, String> {
        RoleModel::from_bytes(weights, settings)
            .map(|model| Labeller { model })
            .map_err(|error| error.to_string())
    }

    /// The model's name.
    pub fn name(&self) -> String {
        self.model.name().to_string()
    }

    /// A caution about the model, when there is one.
    pub fn note(&self) -> Option<String> {
        roles::note(&self.model)
    }

    /// Puts some cards (the JSON `role_cards` gave) to the model, and
    /// gives what it says as JSON for `role_answers`.
    pub fn answers(&self, cards: &str) -> Result<String, String> {
        let cards: Vec<Card> = serde_json::from_str(cards)
            .map_err(|_| "The page sent cards that are not JSON.".to_string())?;
        reply(Ok(roles::answers(&self.model, cards)))
    }
}
