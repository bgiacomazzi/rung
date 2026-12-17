//! Recently opened files, kept in one small JSON file in the app's own
//! settings folder ([`crate::settings`]).

use crate::document::name_and_folder;
use crate::settings;
use crate::view::RecentView;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How many are kept.
pub const MAX_RECENT: usize = 12;

/// One entry: a file or folder, or two files that were compared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    /// One path to open, or two to compare (older first).
    pub paths: Vec<PathBuf>,
    /// Format and controller, in words.
    #[serde(default)]
    pub detail: String,
    /// Seconds since 1970.
    #[serde(default)]
    pub opened: u64,
}

#[derive(Debug, Default)]
pub struct RecentList {
    file: Option<PathBuf>,
    items: Vec<Recent>,
}

impl RecentList {
    /// Reads the list. A missing or damaged file gives an empty list.
    pub fn load(file: Option<PathBuf>) -> Self {
        let items = file
            .as_deref()
            .and_then(settings::read)
            .and_then(|bytes| serde_json::from_slice::<Vec<Recent>>(&bytes).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|item| matches!(item.paths.len(), 1 | 2))
            .take(MAX_RECENT)
            .collect();
        Self { file, items }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        // Losing the list is not worth an error in front of the person.
        if let Ok(json) = serde_json::to_vec_pretty(&self.items) {
            let _ = settings::replace(file, &json);
        }
    }

    /// Puts an entry at the top and saves.
    pub fn remember(&mut self, paths: &[&Path], detail: String, now: u64) {
        let paths: Vec<PathBuf> = paths.iter().map(|path| path.to_path_buf()).collect();
        self.items.retain(|item| item.paths != paths);
        self.items.insert(
            0,
            Recent {
                paths,
                detail,
                opened: now,
            },
        );
        self.items.truncate(MAX_RECENT);
        self.save();
    }

    /// The paths of one entry.
    pub fn paths(&self, index: u32) -> Option<Vec<PathBuf>> {
        self.items
            .get(index as usize)
            .map(|item| item.paths.clone())
    }

    /// Takes an entry out, for a file that is no longer there.
    pub fn forget(&mut self, index: u32) {
        if (index as usize) < self.items.len() {
            self.items.remove(index as usize);
            self.save();
        }
    }

    /// Empties the list and saves.
    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }

    /// The list as the welcome tab shows it.
    pub fn views(&self) -> Vec<RecentView> {
        self.items
            .iter()
            .map(|item| {
                let names: Vec<(String, String)> = item
                    .paths
                    .iter()
                    .map(|path| name_and_folder(path))
                    .collect();
                RecentView {
                    name: names
                        .iter()
                        .map(|(name, _)| name.as_str())
                        .collect::<Vec<_>>()
                        .join(" \u{2194} "),
                    detail: item.detail.clone(),
                    folder: names
                        .last()
                        .map(|(_, folder)| folder.clone())
                        .unwrap_or_default(),
                    opened: item.opened,
                }
            })
            .collect()
    }
}
