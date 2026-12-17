//! Names from files as file names, and keeping paths inside a folder.
//!
//! A routine called `..\..\Windows\System32\x` or `CON` or `-rf` must never
//! become a path. Callers that write one file per routine, program or tag
//! build every path component with [`slug`] (or a [`SlugSet`] when several
//! names share a folder) and check the result with [`contained_path`].

use crate::SafeError;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

/// Longest slug, in characters (all ASCII).
pub const MAX_SLUG_LEN: usize = 64;

fn short_hash(name: &str) -> String {
    let digest = Sha256::digest(name.as_bytes());
    digest
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// True for names Windows reserves for devices, in any letter case: `CON`,
/// `PRN`, `AUX`, `NUL`, `COM0` to `COM9`, `LPT0` to `LPT9`.
pub fn is_windows_reserved(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let bytes = upper.as_bytes();
    bytes.len() == 4
        && (upper.starts_with("COM") || upper.starts_with("LPT"))
        && bytes[3].is_ascii_digit()
}

/// A file-name-safe form of any name.
///
/// * ASCII letters, digits and `_` are kept; every other character becomes `_`.
/// * An empty name becomes `_`.
/// * A Windows reserved device name gets a leading `_`.
/// * A result longer than [`MAX_SLUG_LEN`] is cut and ends in `_` and eight
///   hexadecimal characters of the SHA-256 of the original name.
///
/// The result never contains a path separator, a dot, a leading `-`, or
/// anything outside `[A-Za-z0-9_]`. Different names can give the same slug
/// (`a b` and `a_b`, or `Run` and `RUN` on a case-folding file system); use
/// [`SlugSet`] where that matters.
pub fn slug(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        out.push('_');
    }
    if is_windows_reserved(&out) {
        out.insert(0, '_');
    }
    if out.len() > MAX_SLUG_LEN {
        out.truncate(MAX_SLUG_LEN - 9);
        out.push('_');
        out.push_str(&short_hash(name));
    }
    out
}

/// Hands out slugs that are unique within one folder, also on file systems
/// that fold case (Windows, macOS).
///
/// The first name to ask for a slug gets the plain one. A later name whose
/// slug is already taken (ignoring case) gets `_` and eight hexadecimal
/// characters of the SHA-256 of its full name appended. Assign names in a
/// fixed order (sorted) if the result must be the same on every run.
#[derive(Debug, Clone, Default)]
pub struct SlugSet {
    used: BTreeSet<String>,
}

impl SlugSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// A slug for `name` that no earlier call returned, in any letter case.
    pub fn assign(&mut self, name: &str) -> String {
        let plain = slug(name);
        if self.used.insert(plain.to_ascii_lowercase()) {
            return plain;
        }
        let mut base = plain;
        base.truncate(MAX_SLUG_LEN - 9);
        let mut candidate = format!("{base}_{}", short_hash(name));
        let mut round: u32 = 0;
        // Only reached again if two different names share slug and hash prefix.
        while !self.used.insert(candidate.to_ascii_lowercase()) {
            round += 1;
            base.truncate(MAX_SLUG_LEN - 18);
            candidate = format!("{base}_{}_{:08x}", short_hash(name), round);
        }
        candidate
    }
}

/// True when `part` is acceptable as one path component made by this crate:
/// `[A-Za-z0-9_]` plus `.` and `-` inside it (for an extension), not empty,
/// not starting with `.` or `-`, not ending with `.`, no `..`, at most 255
/// bytes, and not a Windows reserved name before the first dot.
pub fn is_safe_component(part: &str) -> bool {
    if part.is_empty() || part.len() > 255 {
        return false;
    }
    if part.starts_with('.') || part.starts_with('-') || part.ends_with('.') || part.contains("..")
    {
        return false;
    }
    if !part
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
    {
        return false;
    }
    let stem = part.split('.').next().unwrap_or("");
    !is_windows_reserved(stem)
}

/// `root` joined with `parts`, after checking that every part is a safe
/// component and that the result is inside `root`.
///
/// `root` must exist. The check is done twice: on the names themselves (no
/// separators, no `..`, see [`is_safe_component`]) and on the file system
/// (the deepest existing folder on the way is resolved, so a symbolic link
/// planted inside `root` cannot lead out of it).
pub fn contained_path(root: &Path, parts: &[&str]) -> Result<PathBuf, SafeError> {
    let mut path = root.to_path_buf();
    for part in parts {
        if !is_safe_component(part) {
            return Err(SafeError::BadName {
                name: crate::escape::terminal_line(part),
            });
        }
        path.push(part);
    }
    ensure_inside(root, &path)?;
    Ok(path)
}

/// Checks that `candidate` is inside `root` once symbolic links are resolved.
///
/// `root` must exist; `candidate` need not. A candidate with a `..` or a
/// root or prefix component after `root` is refused outright.
pub fn ensure_inside(root: &Path, candidate: &Path) -> Result<(), SafeError> {
    let outside = || SafeError::OutsideRoot {
        path: crate::escape::terminal_line(&candidate.display().to_string()),
    };
    let real_root = root.canonicalize().map_err(|error| SafeError::Io {
        path: root.display().to_string(),
        message: error.to_string(),
    })?;
    let relative = candidate.strip_prefix(root).map_err(|_| outside())?;
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(outside());
    }
    // Resolve the deepest ancestor that exists; the rest is plain names.
    let mut existing = candidate.to_path_buf();
    loop {
        match existing.symlink_metadata() {
            Ok(_) => break,
            Err(_) => {
                if !existing.pop() {
                    return Err(outside());
                }
            }
        }
    }
    let real_existing = existing.canonicalize().map_err(|_| outside())?;
    if real_existing.starts_with(&real_root) {
        Ok(())
    } else {
        Err(outside())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_names_pass_through() {
        assert_eq!(slug("Motor_Control"), "Motor_Control");
        assert_eq!(slug("R201"), "R201");
    }

    #[test]
    fn hostile_names_become_harmless() {
        assert_eq!(slug("../../etc/passwd"), "______etc_passwd");
        assert_eq!(slug("..\\..\\Windows\\System32"), "______Windows_System32");
        assert_eq!(slug("-rf"), "_rf");
        assert_eq!(slug(".git"), "_git");
        assert_eq!(slug(""), "_");
        assert_eq!(slug("a b/c:d*e?f\"g<h>i|j\0k"), "a_b_c_d_e_f_g_h_i_j_k");
        assert_eq!(slug("Größe"), "Gr__e");
        assert_eq!(slug("C:\\x"), "C__x");
        for hostile in ["../x", "/abs", "a/b", "a\\b", "..", ".", "~", "x\ny", "-x"] {
            let s = slug(hostile);
            assert!(is_safe_component(&s), "{hostile:?} gave {s:?}");
        }
    }

    #[test]
    fn windows_reserved_names() {
        for name in [
            "CON", "con", "PRN", "AUX", "NUL", "nul", "COM1", "com9", "LPT1", "LPT0",
        ] {
            assert!(is_windows_reserved(name), "{name}");
            assert_eq!(slug(name), format!("_{name}"));
        }
        for name in ["CONSOLE", "COM", "COM10", "LPTX", "NULL"] {
            assert!(!is_windows_reserved(name), "{name}");
        }
    }

    #[test]
    fn long_names_are_cut_and_stay_distinct() {
        let a = "A".repeat(200);
        let b = format!("{}B", "A".repeat(199));
        assert_eq!(slug(&a).len(), MAX_SLUG_LEN);
        assert_eq!(slug(&b).len(), MAX_SLUG_LEN);
        assert_ne!(slug(&a), slug(&b));
        assert_eq!(slug(&"x".repeat(MAX_SLUG_LEN)), "x".repeat(MAX_SLUG_LEN));
    }

    #[test]
    fn case_fold_collisions_get_a_suffix() {
        let mut set = SlugSet::new();
        let first = set.assign("Run");
        let second = set.assign("RUN");
        let third = set.assign("run");
        let fourth = set.assign("a b");
        let fifth = set.assign("a_b");
        assert_eq!(first, "Run");
        assert!(second.starts_with("RUN_") && second.len() == 12, "{second}");
        assert!(third.starts_with("run_"));
        assert_eq!(fourth, "a_b");
        assert!(fifth.starts_with("a_b_"));
        let all = [first, second, third, fourth, fifth];
        let folded: BTreeSet<String> = all.iter().map(|s| s.to_lowercase()).collect();
        assert_eq!(folded.len(), all.len());
        // The same name asked twice is also kept apart: two objects, two files.
        assert_ne!(set.assign("Run"), "Run");
    }

    #[test]
    fn components_are_checked() {
        for good in ["Motor_Control.txt", "a-b", "x", "v1.2.txt"] {
            assert!(is_safe_component(good), "{good}");
        }
        for bad in [
            "", ".", "..", "a/b", "a\\b", ".hidden", "-x", "x.", "a..b", "CON", "con.txt", "a b",
            "é", "a:b",
        ] {
            assert!(!is_safe_component(bad), "{bad}");
        }
        assert!(!is_safe_component(&"x".repeat(256)));
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rung-safe-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn contained_paths_stay_inside() {
        let root = temp_dir("contain");
        let ok = contained_path(&root, &["controllers", "PLC1", "Main.txt"]).unwrap();
        assert!(ok.starts_with(&root));
        for parts in [
            vec![".."],
            vec!["a", "..", "b"],
            vec!["a/b"],
            vec!["/etc"],
            vec!["CON"],
            vec![""],
        ] {
            assert!(
                matches!(
                    contained_path(&root, &parts),
                    Err(SafeError::BadName { .. })
                ),
                "{parts:?}"
            );
        }
        assert!(ensure_inside(&root, &root.join("a").join("..").join("..").join("x")).is_err());
        assert!(ensure_inside(&root, Path::new("/etc/passwd")).is_err());
        assert!(ensure_inside(&root.join("missing"), &root.join("missing").join("x")).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_cannot_lead_out() {
        let root = temp_dir("symlink-root");
        let outside = temp_dir("symlink-outside");
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        let error = contained_path(&root, &["link", "file.txt"]).unwrap_err();
        assert!(matches!(error, SafeError::OutsideRoot { .. }), "{error:?}");
        std::fs::create_dir(root.join("real")).unwrap();
        assert!(contained_path(&root, &["real", "file.txt"]).is_ok());
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }
}
