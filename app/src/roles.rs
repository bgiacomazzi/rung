//! Tag roles in the desktop app: the model runs here, in this process, on
//! the processor, from one weights file that ships inside the app with its
//! settings file. Nothing leaves the computer.
//!
//! A file opens without waiting for the model. Its tags are labelled on
//! threads of their own afterwards. What the model says is kept, and turned
//! into what a view may show, by `rung-session` ([`rung_session::roles`]).

pub use rung_session::roles::*;

use crate::document::Document;
use rung_roles::RoleModel;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The weights file inside the app's resources.
pub const RESOURCE: &str = "roles/tag-roles.safetensors";

/// The model, loaded the first time a file is labelled.
pub struct RoleSource {
    file: Option<PathBuf>,
    model: OnceLock<Option<RoleModel>>,
}

impl RoleSource {
    /// A source that reads `file`; `None` when this build has no weights.
    pub fn new(file: Option<PathBuf>) -> Self {
        Self {
            file,
            model: OnceLock::new(),
        }
    }

    /// The model, or `None` when there are no weights or they do not load.
    /// A file that does not load is reported once, on standard error: the
    /// app works without roles.
    pub fn model(&self) -> Option<&RoleModel> {
        self.model
            .get_or_init(|| {
                let file = self.file.as_ref()?;
                match RoleModel::read(file) {
                    Ok(model) => Some(model),
                    Err(error) => {
                        eprintln!(
                            "rung-app: tag roles are off: {}",
                            rung_safe::escape::terminal_line(&error.to_string())
                        );
                        None
                    }
                }
            })
            .as_ref()
    }
}

/// Labels a document's tags, keeping each tag the model points out as soon
/// as its answer is there. Stops early when `still_open` says the document
/// was closed. Does nothing when the document is labelled already, or is
/// being labelled.
pub fn label(document: &Document, source: &RoleSource, still_open: &(dyn Fn() -> bool + Sync)) {
    label_with(document, source.model(), still_open);
}

/// The longest a command waits for labelling before it answers "working".
const LONGEST_WAIT: std::time::Duration = std::time::Duration::from_millis(1_500);

/// Waits until the documents are labelled, though not longer than
/// [`LONGEST_WAIT`]. The page asks, waits here and asks again, so it gets
/// the tags pointed out a batch at a time, as far as the labelling is at
/// each asking, without a timer of its own: a web view that is hidden slows
/// its timers down to a crawl.
pub fn wait(documents: &[&Document]) {
    let until = std::time::Instant::now() + LONGEST_WAIT;
    while std::time::Instant::now() < until
        && !documents
            .iter()
            .all(|document| document.role_progress().ready)
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
