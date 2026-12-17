//! Reading files and walking folders with limits.

use crate::SafeError;
use std::io::Read;
use std::path::{Path, PathBuf};

fn io_error(path: &Path, error: &std::io::Error) -> SafeError {
    SafeError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    }
}

/// Reads a whole file, refusing one larger than `max_bytes`.
///
/// The size is checked before reading and again while reading, so a file
/// that grows, or a device that never ends, still stops at the limit.
pub fn read_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, SafeError> {
    let file = std::fs::File::open(path).map_err(|e| io_error(path, &e))?;
    let metadata = file.metadata().map_err(|e| io_error(path, &e))?;
    if metadata.len() > max_bytes {
        return Err(SafeError::TooLarge {
            what: "file",
            limit: max_bytes,
        });
    }
    let mut bytes = Vec::with_capacity(metadata.len().min(max_bytes) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| io_error(path, &e))?;
    if bytes.len() as u64 > max_bytes {
        return Err(SafeError::TooLarge {
            what: "file",
            limit: max_bytes,
        });
    }
    Ok(bytes)
}

/// Limits for [`walk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkLimits {
    /// Most files returned.
    pub max_files: usize,
    /// Deepest folder nesting below the root; 0 lists only the root's own files.
    pub max_depth: usize,
}

impl Default for WalkLimits {
    fn default() -> Self {
        Self {
            max_files: 20_000,
            max_depth: 32,
        }
    }
}

/// One file found by [`walk`] or [`Folder::walk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkEntry {
    /// Full path. Empty for a file held in memory: read it with [`Folder::read`].
    pub path: PathBuf,
    /// Path below the root with `/` separators, as it should be shown.
    pub relative: String,
    /// Size in bytes.
    pub size: u64,
}

/// Lists the regular files under `root`, sorted by relative path.
///
/// Symbolic links are not followed and not listed, so a link inside a project
/// folder cannot pull in files from elsewhere or make the walk loop. Folders
/// deeper than the depth limit are an error rather than silently skipped.
pub fn walk(root: &Path, limits: &WalkLimits) -> Result<Vec<WalkEntry>, SafeError> {
    let mut entries = Vec::new();
    let mut pending: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    while let Some((dir, prefix, depth)) = pending.pop() {
        let listing = std::fs::read_dir(&dir).map_err(|e| io_error(&dir, &e))?;
        for item in listing {
            let item = item.map_err(|e| io_error(&dir, &e))?;
            let file_type = item.file_type().map_err(|e| io_error(&item.path(), &e))?;
            let name = item.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                if depth >= limits.max_depth {
                    return Err(SafeError::TooDeep {
                        limit: limits.max_depth,
                    });
                }
                pending.push((item.path(), relative, depth + 1));
            } else if file_type.is_file() {
                if entries.len() >= limits.max_files {
                    return Err(SafeError::TooManyMembers {
                        limit: limits.max_files,
                    });
                }
                let size = item
                    .metadata()
                    .map_err(|e| io_error(&item.path(), &e))?
                    .len();
                entries.push(WalkEntry {
                    path: item.path(),
                    relative,
                    size,
                });
            }
        }
    }
    entries.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok(entries)
}

/// A name as it may be printed: at most 80 characters, control characters
/// written as escapes.
fn shown(name: &str) -> String {
    name.chars()
        .take(80)
        .flat_map(char::escape_default)
        .collect()
}

/// The path of the file `relative` (with `/` separators) below `root`.
///
/// `relative` may come from a file, so it is held to the folder: every part
/// must be one plain name (not empty, not `.` or `..`, not a root or a drive,
/// with no separator of the platform inside it), and no part may be a
/// symbolic link, which is how [`walk`] treats links too. `root` itself is
/// the caller's choice and may be a link.
fn below(root: &Path, relative: &str) -> Result<PathBuf, SafeError> {
    use std::path::Component;
    let outside = || SafeError::OutsideRoot {
        path: shown(relative),
    };
    let mut full = root.to_path_buf();
    for part in relative.split('/') {
        let mut components = Path::new(part).components();
        let plain = matches!((components.next(), components.next()), (Some(Component::Normal(name)), None) if name == part);
        if !plain {
            return Err(outside());
        }
        full.push(part);
        let metadata = std::fs::symlink_metadata(&full).map_err(|e| io_error(&full, &e))?;
        if metadata.file_type().is_symlink() {
            return Err(outside());
        }
    }
    Ok(full)
}

/// A folder to read a project from: one on disk, or the files of an
/// archive held in memory. A reader that works through this reads both the
/// same way.
#[derive(Debug, Clone, Copy)]
pub enum Folder<'a> {
    /// A folder on disk.
    Disk(&'a Path),
    /// Files in memory, as [`zip::Archive::read_all`](crate::zip::Archive::read_all)
    /// hands them back: names with `/` separators, sorted by name.
    Memory {
        /// What to call the folder (the archive's name without its extension).
        name: &'a str,
        /// Name and content of every file.
        files: &'a [(String, Vec<u8>)],
    },
}

impl<'a> Folder<'a> {
    /// The folder's own name, without the path to it.
    pub fn name(&self) -> &'a str {
        match self {
            Folder::Disk(path) => path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(""),
            Folder::Memory { name, .. } => name,
        }
    }

    /// Lists the files, sorted by relative path, within the same limits as [`walk`].
    pub fn walk(&self, limits: &WalkLimits) -> Result<Vec<WalkEntry>, SafeError> {
        let files = match self {
            Folder::Disk(path) => return walk(path, limits),
            Folder::Memory { files, .. } => files,
        };
        if files.len() > limits.max_files {
            return Err(SafeError::TooManyMembers {
                limit: limits.max_files,
            });
        }
        let mut entries = Vec::with_capacity(files.len());
        for (relative, bytes) in files.iter() {
            if relative.matches('/').count() > limits.max_depth {
                return Err(SafeError::TooDeep {
                    limit: limits.max_depth,
                });
            }
            entries.push(WalkEntry {
                path: PathBuf::new(),
                relative: relative.clone(),
                size: bytes.len() as u64,
            });
        }
        entries.sort_by(|a, b| a.relative.cmp(&b.relative));
        Ok(entries)
    }

    /// The content of the file at `relative` (a path below the folder, with
    /// `/` separators), refusing one larger than `max_bytes`. A path that
    /// climbs out of the folder, starts at a root or passes through a
    /// symbolic link is refused with [`SafeError::OutsideRoot`].
    pub fn read_relative(&self, relative: &str, max_bytes: u64) -> Result<Vec<u8>, SafeError> {
        match self {
            Folder::Disk(root) => read_file(&below(root, relative)?, max_bytes),
            Folder::Memory { files, .. } => {
                let found = match files.binary_search_by(|(name, _)| name.as_str().cmp(relative)) {
                    Ok(index) => Some(&files[index]),
                    // The list should be sorted; look the slow way before giving up.
                    Err(_) => files.iter().find(|(name, _)| name == relative),
                };
                let Some((_, bytes)) = found else {
                    return Err(SafeError::Io {
                        path: relative.to_string(),
                        message: "no such file".to_string(),
                    });
                };
                if bytes.len() as u64 > max_bytes {
                    return Err(SafeError::TooLarge {
                        what: "file",
                        limit: max_bytes,
                    });
                }
                Ok(bytes.clone())
            }
        }
    }

    /// The content of a file that [`walk`](Self::walk) listed.
    pub fn read(&self, entry: &WalkEntry, max_bytes: u64) -> Result<Vec<u8>, SafeError> {
        match self {
            Folder::Disk(_) => read_file(&entry.path, max_bytes),
            Folder::Memory { .. } => self.read_relative(&entry.relative, max_bytes),
        }
    }
}

/// The extension of a file named by a `/`-separated path, in lower case and
/// without the dot. A name that only starts with a dot has none.
pub fn extension(relative: &str) -> String {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// The folder of a file named by a `/`-separated path; empty at the top.
pub fn parent(relative: &str) -> &str {
    relative.rsplit_once('/').map_or("", |(folder, _)| folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_and_parent_of_a_path() {
        assert_eq!(extension("POUs/MAIN.TcPOU"), "tcpou");
        assert_eq!(extension("a.b/c"), "");
        assert_eq!(extension(".hidden"), "");
        assert_eq!(parent("a/b/c.x"), "a/b");
        assert_eq!(parent("c.x"), "");
    }

    #[test]
    fn a_folder_in_memory_is_walked_and_read_like_one_on_disk() {
        let files = vec![
            ("POUs/MAIN.TcPOU".to_string(), b"x".to_vec()),
            ("b.txt".to_string(), b"bb".to_vec()),
        ];
        let folder = Folder::Memory {
            name: "Line4",
            files: &files,
        };
        assert_eq!(folder.name(), "Line4");
        let found = folder.walk(&WalkLimits::default()).unwrap();
        let names: Vec<&str> = found.iter().map(|e| e.relative.as_str()).collect();
        assert_eq!(names, vec!["POUs/MAIN.TcPOU", "b.txt"]);
        assert_eq!(folder.read(&found[1], 2).unwrap(), b"bb");
        assert_eq!(
            folder.read(&found[1], 1).unwrap_err(),
            SafeError::TooLarge {
                what: "file",
                limit: 1
            }
        );
        assert_eq!(folder.read_relative("POUs/MAIN.TcPOU", 10).unwrap(), b"x");
        assert!(matches!(
            folder.read_relative("../b.txt", 10),
            Err(SafeError::Io { .. })
        ));
        assert_eq!(
            folder
                .walk(&WalkLimits {
                    max_files: 1,
                    max_depth: 32
                })
                .unwrap_err(),
            SafeError::TooManyMembers { limit: 1 }
        );
        assert_eq!(
            folder
                .walk(&WalkLimits {
                    max_files: 10,
                    max_depth: 0
                })
                .unwrap_err(),
            SafeError::TooDeep { limit: 0 }
        );
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rung-safe-fs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn read_file_respects_the_cap() {
        let dir = temp_dir("read");
        let path = dir.join("a.bin");
        std::fs::write(&path, vec![1u8; 100]).unwrap();
        assert_eq!(read_file(&path, 100).unwrap().len(), 100);
        assert_eq!(
            read_file(&path, 99).unwrap_err(),
            SafeError::TooLarge {
                what: "file",
                limit: 99
            }
        );
        assert!(matches!(
            read_file(&dir.join("missing"), 10),
            Err(SafeError::Io { .. })
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn walk_is_sorted_and_bounded() {
        let dir = temp_dir("walk");
        std::fs::create_dir_all(dir.join("POUs/sub")).unwrap();
        std::fs::write(dir.join("b.txt"), b"bb").unwrap();
        std::fs::write(dir.join("POUs/MAIN.TcPOU"), b"x").unwrap();
        std::fs::write(dir.join("POUs/sub/deep.TcPOU"), b"x").unwrap();
        let found = walk(&dir, &WalkLimits::default()).unwrap();
        let names: Vec<&str> = found.iter().map(|e| e.relative.as_str()).collect();
        assert_eq!(
            names,
            vec!["POUs/MAIN.TcPOU", "POUs/sub/deep.TcPOU", "b.txt"]
        );
        assert_eq!(found[2].size, 2);
        assert_eq!(
            walk(
                &dir,
                &WalkLimits {
                    max_files: 2,
                    max_depth: 32
                }
            )
            .unwrap_err(),
            SafeError::TooManyMembers { limit: 2 }
        );
        assert_eq!(
            walk(
                &dir,
                &WalkLimits {
                    max_files: 10,
                    max_depth: 1
                }
            )
            .unwrap_err(),
            SafeError::TooDeep { limit: 1 }
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn walk_does_not_follow_symlinks() {
        let dir = temp_dir("walk-link");
        let outside = temp_dir("walk-link-outside");
        std::fs::write(outside.join("secret.txt"), b"s").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), dir.join("file-link")).unwrap();
        std::fs::write(dir.join("real.txt"), b"r").unwrap();
        let found = walk(&dir, &WalkLimits::default()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].relative, "real.txt");
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn a_relative_path_cannot_leave_a_folder_on_disk() {
        let outer = temp_dir("contain");
        let dir = outer.join("project");
        std::fs::create_dir_all(dir.join("System")).unwrap();
        std::fs::write(outer.join("secret.txt"), b"s").unwrap();
        std::fs::write(dir.join("System/data.bin"), b"d").unwrap();
        let folder = Folder::Disk(&dir);
        assert_eq!(folder.read_relative("System/data.bin", 10).unwrap(), b"d");
        let absolute = outer
            .join("secret.txt")
            .to_string_lossy()
            .replace('\\', "/");
        for hostile in [
            "../secret.txt",
            "System/../../secret.txt",
            "System/./data.bin",
            "System//data.bin",
            "/etc/hosts",
            "",
            ".",
            "..",
            &absolute,
        ] {
            let answer = folder.read_relative(hostile, 10);
            assert!(
                matches!(answer, Err(SafeError::OutsideRoot { .. })),
                "{hostile:?} gave {answer:?}"
            );
        }
        assert!(matches!(
            folder.read_relative("System/missing.bin", 10),
            Err(SafeError::Io { .. })
        ));
        std::fs::remove_dir_all(&outer).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_relative_path_does_not_pass_through_a_symlink() {
        let dir = temp_dir("contain-link");
        let outside = temp_dir("contain-link-outside");
        std::fs::write(outside.join("secret.txt"), b"s").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), dir.join("file-link")).unwrap();
        let folder = Folder::Disk(&dir);
        for hostile in ["link/secret.txt", "file-link"] {
            let answer = folder.read_relative(hostile, 10);
            assert!(
                matches!(answer, Err(SafeError::OutsideRoot { .. })),
                "{hostile:?} gave {answer:?}"
            );
        }
        // The folder itself may be reached through a link: that is the caller's choice.
        let through = Folder::Disk(&dir.join("link"));
        assert_eq!(through.read_relative("secret.txt", 10).unwrap(), b"s");
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }
}
