//! Checks against files that may not be redistributed. They live in
//! `tests/fixtures/local/siemens/`, which is git-ignored; when the folder is
//! not there these tests say so and pass without doing anything.

use rung_model::reader::{ReadOptions, Reader, Sniff, Source};
use rung_model::{Project, RungContent};
use rung_siemens::SiemensReader;
use std::path::{Path, PathBuf};

fn local(relative: &str) -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/local/siemens")
        .join(relative);
    if !path.exists() {
        eprintln!("skipped: {} is not there", path.display());
        return None;
    }
    Some(path)
}

fn read_folder(path: &Path) -> Project {
    SiemensReader
        .read(&Source::Folder { path }, &ReadOptions::default())
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn tally(project: &Project) -> (usize, usize, usize) {
    let (mut ladder, mut text, mut opaque) = (0, 0, 0);
    for routine in project.routines() {
        for rung in routine.routine.rungs() {
            match rung.content {
                RungContent::Ladder(_) => ladder += 1,
                RungContent::Text { .. } => text += 1,
                RungContent::Opaque(_) => opaque += 1,
            }
        }
    }
    (ladder, text, opaque)
}

#[test]
fn a_whole_v16_workspace_becomes_ladder_trees() {
    let Some(path) = local("practicalseries") else {
        return;
    };
    let Some(plc) = find_workspace(&path) else {
        return;
    };
    assert_eq!(
        SiemensReader.sniff(&Source::Folder { path: &plc }),
        Sniff::Yes
    );
    let project = read_folder(&plc);
    let (ladder, _, opaque) = tally(&project);
    assert!(ladder > 200, "{ladder} ladder networks");
    assert_eq!(opaque, 0, "{:?}", project.diagnostics);
    assert_eq!(project, read_folder(&plc));
}

#[test]
fn a_v21_export_reads_with_only_expected_notes() {
    let Some(path) = local("czarnak/SimaticML") else {
        return;
    };
    let project = read_folder(&path);
    let (ladder, _, _) = tally(&project);
    assert!(ladder > 0);
    for diagnostic in &project.diagnostics {
        assert!(
            [
                "opaque-graph",
                "opaque-fbd",
                "files-not-read",
                "scl-best-effort",
                "several-plcs"
            ]
            .contains(&diagnostic.code.as_str()),
            "{diagnostic:?}"
        );
    }
    let _ = project.fingerprint();
}

#[test]
fn a_v21_simatic_sd_folder_reads() {
    for folder in ["czarnak/SimaticSD", "czarnak/SimaticSD_s7dcl"] {
        let Some(path) = local(folder) else { continue };
        let project = read_folder(&path);
        assert!(!project.controller.programs.is_empty(), "{folder}");
        let _ = project.fingerprint();
    }
}

/// The first folder under `root` holding `.vci/workspace.vci.config`.
fn find_workspace(root: &Path) -> Option<PathBuf> {
    let mut pending = vec![(root.to_path_buf(), 0)];
    while let Some((folder, depth)) = pending.pop() {
        if folder.join(".vci/workspace.vci.config").is_file() {
            return Some(folder);
        }
        if depth < 4 {
            for entry in std::fs::read_dir(&folder).ok()?.flatten() {
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    pending.push((entry.path(), depth + 1));
                }
            }
        }
    }
    None
}
