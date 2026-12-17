//! The app's own settings folder and the two small files in it: the list
//! of recent files ([`crate::recent`]) and what the person chose
//! ([`crate::preferences`]). They are the only files the app writes without
//! the person choosing where.

use std::path::{Path, PathBuf};

/// The list of recent files, in the settings folder.
pub const RECENT_FILE: &str = "recent.json";
/// What the person chose, in the settings folder.
pub const PREFERENCES_FILE: &str = "preferences.json";

/// A settings file is never read past this size.
const MAX_FILE_BYTES: u64 = 256 * 1024;

/// The environment variable that names a folder to keep the settings in,
/// in place of the app's own: for running a build for testing beside an
/// installed copy without touching the person's settings. A release build
/// has no such switch.
pub const SETTINGS_FOLDER: &str = "RUNG_SETTINGS_FOLDER";

/// The folder an environment variable names, in a build for testing
/// (`testing`); `named` reads the variable. A release build does not look.
pub fn folder_for_testing(
    testing: bool,
    named: impl FnOnce() -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    if !testing {
        return None;
    }
    named()
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
}

/// The content of a settings file; `None` when there is no such file or it
/// cannot be read.
pub fn read(file: &Path) -> Option<Vec<u8>> {
    rung_safe::fs::read_file(file, MAX_FILE_BYTES).ok()
}

/// Puts `bytes` in place of `file` in one step, making its folder first:
/// they are written beside it under another name, which is then renamed
/// onto it. The file is at every moment the old one or the new one, whole,
/// whatever stops the app. Losing a setting is not worth an error in front
/// of the person, so the caller may ignore one.
pub fn replace(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut beside = file.as_os_str().to_owned();
    beside.push(format!(".{}.part", std::process::id()));
    let beside = PathBuf::from(beside);
    let written = std::fs::write(&beside, bytes).and_then(|()| std::fs::rename(&beside, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::folder_for_testing;
    use std::path::PathBuf;

    #[test]
    fn only_a_build_for_testing_takes_a_folder_from_its_environment() {
        assert_eq!(
            folder_for_testing(true, || Some("kept".into())),
            Some(PathBuf::from("kept"))
        );
        assert_eq!(folder_for_testing(true, || Some("".into())), None);
        assert_eq!(folder_for_testing(true, || None), None);
        // A release build does not read the variable at all.
        assert_eq!(
            folder_for_testing(false, || panic!("a release build looked for the folder")),
            None
        );
    }
}
