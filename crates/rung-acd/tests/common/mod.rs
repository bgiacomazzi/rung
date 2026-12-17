//! Shared by the tests that read real project files.
#![allow(dead_code)]

use rung_acd::RoutineListing;
use rung_model::reader::{ReadOptions, Reader, Source};
use rung_model::{Project, RoutineBody, RungContent};
use rung_safe::xml::{decode, parse, XmlLimits};
use std::path::{Path, PathBuf};

/// Fixtures committed to the repository.
pub(crate) fn fixture(relative: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(relative);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Sample files that may not be redistributed are read from a folder named by
/// `RUNG_ACD_SAMPLES` when it is set; the tests that use them say so and
/// pass without doing anything when it is not, or when the file is not there.
pub(crate) fn local_sample(relative: &str) -> Option<Vec<u8>> {
    let Some(root) = std::env::var_os("RUNG_ACD_SAMPLES").map(PathBuf::from) else {
        eprintln!("skipped: RUNG_ACD_SAMPLES is not set");
        return None;
    };
    match std::fs::read(root.join(relative)) {
        Ok(bytes) => Some(bytes),
        Err(_) => {
            eprintln!("skipped: {relative} is not under RUNG_ACD_SAMPLES");
            None
        }
    }
}

pub(crate) fn read_acd(bytes: &[u8]) -> Project {
    let source = Source::File {
        name: "project.ACD",
        bytes,
    };
    rung_acd::AcdReader
        .read(&source, &ReadOptions::default())
        .expect("the ACD reads")
}

pub(crate) fn read_l5x(bytes: &[u8]) -> Project {
    let source = Source::File {
        name: "project.L5X",
        bytes,
    };
    rung_rockwell::L5xReader
        .read(&source, &ReadOptions::default())
        .expect("the L5X reads")
}

pub(crate) fn listings(bytes: &[u8]) -> Vec<RoutineListing> {
    rung_acd::routine_listings(bytes, &ReadOptions::default()).expect("the ACD reads")
}

/// The logic text of every routine in an L5X export, taken straight from the
/// XML so that the comparison does not lean on the L5X reader.
pub(crate) fn export_listings(l5x: &[u8]) -> Vec<RoutineListing> {
    let limits = XmlLimits::default();
    let text = decode(l5x, &limits).expect("the export decodes");
    let document = parse(&text, &limits).expect("the export parses");
    let content = |node: rung_safe::xml::roxmltree::Node<'_, '_>| -> String {
        let joined: String = node.children().filter_map(|child| child.text()).collect();
        joined.trim_matches(['\r', '\n']).to_string()
    };
    let mut out = Vec::new();
    for routine in document.descendants().filter(|n| n.has_tag_name("Routine")) {
        let owner = routine
            .ancestors()
            .find(|n| n.has_tag_name("Program") || n.has_tag_name("AddOnInstructionDefinition"))
            .expect("a routine has an owner");
        let mut listing = RoutineListing {
            owner: owner.attribute("Name").unwrap_or_default().to_string(),
            in_add_on: owner.has_tag_name("AddOnInstructionDefinition"),
            routine: routine.attribute("Name").unwrap_or_default().to_string(),
            kind: routine.attribute("Type").unwrap_or_default().to_string(),
            ..RoutineListing::default()
        };
        for body in routine.children() {
            if body.has_tag_name("RLLContent") {
                for rung in body.children().filter(|n| n.has_tag_name("Rung")) {
                    let text = rung
                        .children()
                        .find(|n| n.has_tag_name("Text"))
                        .map(content);
                    listing
                        .rungs
                        .push(text.unwrap_or_default().trim().to_string());
                }
            } else if body.has_tag_name("STContent") && listing.lines.is_empty() {
                for line in body.children().filter(|n| n.has_tag_name("Line")) {
                    listing.lines.push(content(line).trim_end().to_string());
                }
            }
        }
        out.push(listing);
    }
    out.sort_by_cached_key(|l| {
        (
            l.in_add_on,
            l.owner.to_lowercase(),
            l.routine.to_lowercase(),
        )
    });
    out
}

/// What a file holds, in counts.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub programs: usize,
    pub add_ons: usize,
    pub routines: usize,
    pub rungs: usize,
    pub rungs_as_ladder: usize,
    pub rung_comments: usize,
    pub st_lines: usize,
    pub opaque_routines: usize,
    pub controller_tags: usize,
    pub program_tags: usize,
    pub data_types: usize,
    pub tasks: usize,
    pub modules: usize,
}

pub(crate) fn counts(project: &Project) -> Counts {
    let controller = &project.controller;
    let mut counts = Counts {
        programs: controller.programs.len(),
        add_ons: controller.add_ons.len(),
        controller_tags: controller.tags.len(),
        program_tags: controller.programs.iter().map(|p| p.tags.len()).sum(),
        data_types: controller.data_types.len(),
        tasks: controller.tasks.len(),
        modules: controller.modules.len(),
        ..Counts::default()
    };
    let routines = controller
        .programs
        .iter()
        .flat_map(|p| &p.routines)
        .chain(controller.add_ons.iter().flat_map(|a| &a.routines));
    for routine in routines {
        counts.routines += 1;
        match &routine.body {
            RoutineBody::Rungs(rungs) => {
                counts.rungs += rungs.len();
                counts.rungs_as_ladder += rungs
                    .iter()
                    .filter(|r| matches!(r.content, RungContent::Ladder(_)))
                    .count();
                counts.rung_comments += rungs.iter().filter(|r| r.comment.is_some()).count();
            }
            RoutineBody::Text(lines) => counts.st_lines += lines.len(),
            RoutineBody::Opaque(_) => counts.opaque_routines += 1,
            RoutineBody::Empty => {}
        }
    }
    counts
}

pub(crate) fn codes(project: &Project) -> Vec<&str> {
    project
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}
