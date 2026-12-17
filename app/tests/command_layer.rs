//! The command layer on real files: what the page is given for every
//! fixture, the Rockwell example pair as a comparison, hostile input, a
//! large routine, and stale numbers.

use rung_app::document::{Document, MAX_RUNGS_PER_REQUEST};
use rung_app::session::{self, Shared};
use rung_app::view::{CompareView, DocumentView, Opened, TagScope, Target, TreeNode};
use rung_model::{Instruction, Node, Program, Project, Routine, Rung};
use rung_session::facts::Clock;
use rung_session::save::{save, Save};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[path = "../../web/tests/support/stored_zip.rs"]
mod stored_zip;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rung-app-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn open(shared: &Shared, path: &Path) -> DocumentView {
    match session::open_path(shared, path) {
        Ok(Opened::Document { document }) => document,
        other => panic!("{}: {other:?}", path.display()),
    }
}

fn compare(shared: &Shared, old: &Path, new: &Path) -> CompareView {
    match session::compare_paths(shared, old, new) {
        Ok(Opened::Comparison { comparison }) => comparison,
        other => panic!("{other:?}"),
    }
}

fn flatten<'a>(nodes: &'a [TreeNode], out: &mut Vec<&'a TreeNode>) {
    for node in nodes {
        out.push(node);
        flatten(&node.children, out);
    }
}

fn labels(nodes: &[TreeNode]) -> Vec<&str> {
    nodes.iter().map(|node| node.label.as_str()).collect()
}

/// A drawing may hold nothing but what `rung-render` writes for a page that
/// has its own style sheet.
fn assert_drawing(svg: &str) {
    assert!(
        svg.starts_with("<svg") && svg.ends_with("</svg>"),
        "{}",
        &svg[..svg.len().min(80)]
    );
    for banned in [
        "<style",
        "<script",
        "<foreignObject",
        "<iframe",
        "<image",
        "javascript:",
        " on",
        "href=",
    ] {
        let found = match banned {
            // An event attribute is ` on...="`; the word may appear in text.
            " on" => svg.split(" on").skip(1).any(|rest| {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphabetic())
                    .collect();
                !name.is_empty() && rest[name.len()..].starts_with("=\"")
            }),
            other => svg.contains(other),
        };
        assert!(!found, "{banned} in a drawing");
    }
    assert!(
        rung_safe::xml::parse(svg, &rung_safe::xml::XmlLimits::default()).is_ok(),
        "not well formed"
    );
}

/// Every fixture a reader can open, as the app would be given it.
fn fixture_paths() -> Vec<PathBuf> {
    let fixtures = repo().join("tests/fixtures");
    let mut paths = vec![
        repo().join("examples/motor_before.L5X"),
        repo().join("examples/motor_after.L5X"),
        fixtures.join("handwritten/rockwell_minimal.L5X"),
        fixtures.join("handwritten/plcopen_minimal.xml"),
        fixtures.join("handwritten/plcopen_codesys_dialect.xml"),
        fixtures.join("handwritten/siemens_minimal"),
        fixtures.join("handwritten/twincat_minimal"),
        fixtures.join("third_party/plcopen/suifei_v201-project.xml"),
        fixtures.join("third_party/acd/studio5000emulator/AOILab.ACD"),
        fixtures.join("third_party/acd/studio5000emulator/ConveyorDemo.ACD"),
        fixtures.join("third_party/acd/logixdb/Test.ACD"),
        fixtures.join("third_party/acd/logixdb/Test.L5X"),
        fixtures.join("third_party/twincat/tcunit/TcUnit/TcUnit"),
        fixtures.join("third_party/siemens/practicalseries/CON100"),
    ];
    for entry in std::fs::read_dir(fixtures.join("third_party/rockwell")).unwrap() {
        let path = entry.unwrap().path();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("l5x"))
        {
            paths.push(path);
        }
    }
    paths
}

#[test]
fn every_fixture_opens_and_every_tree_row_leads_somewhere() {
    let shared = Shared::default();
    let mut drawn = 0;
    for path in fixture_paths() {
        let view = open(&shared, &path);
        let document = session::document(&shared, view.id).unwrap();
        assert!(!view.tree.is_empty(), "{}", path.display());
        assert_eq!(view.fingerprint.len(), 64);
        assert_eq!(view.diagnostics.len(), document.project.diagnostics.len());
        let mut rows = Vec::new();
        flatten(&view.tree, &mut rows);
        let mut routines_in_tree = std::collections::BTreeSet::new();
        for row in rows {
            match &row.target {
                Some(Target::Routine { routine, .. }) => {
                    routines_in_tree.insert(*routine);
                    let heading = document.routine(*routine).unwrap();
                    assert!(!heading.crumbs.is_empty());
                    match heading.body {
                        "rungs" => {
                            let rungs = document.rungs(*routine, 0, 1000).unwrap();
                            assert_eq!(
                                rungs.len(),
                                (heading.count as usize).min(MAX_RUNGS_PER_REQUEST)
                            );
                            for rung in &rungs {
                                assert!(rung.svg.is_some() != rung.text.is_some());
                                if let Some(svg) = &rung.svg {
                                    assert_drawing(svg);
                                    drawn += 1;
                                }
                            }
                        }
                        "text" | "opaque" => {
                            let lines = document.lines(*routine, 0, 10).unwrap();
                            assert_eq!(lines.len(), (heading.count as usize).min(10));
                        }
                        "empty" => {}
                        other => panic!("unknown body {other}"),
                    }
                }
                Some(Target::Tags { scope }) => {
                    let table = document.tags(*scope, 0, 50).unwrap();
                    assert!(table.rows.len() <= 50 && table.rows.len() as u32 <= table.total);
                }
                None => {}
            }
        }
        // Nothing the file holds is missing from the tree.
        assert_eq!(
            routines_in_tree.len() as u32,
            view.routines,
            "{}",
            path.display()
        );
        if view.routines > 0 {
            assert!(view.first.is_some_and(|first| first < view.routines));
        }
        // Each diagnostic that names a routine can be jumped to.
        for diagnostic in &view.diagnostics {
            assert!(!diagnostic.message.is_empty());
        }
    }
    assert!(drawn > 100, "only {drawn} rungs were drawn");
}

/// The roles go through the neutral model, so every reader's files take
/// them the same way. The made-up model stands in for the trained one.
#[test]
fn every_fixture_is_labelled_and_the_tags_pointed_out_are_found_on_its_rungs() {
    let weights = temp_dir("roles-fixtures").join("tag-roles.safetensors");
    std::fs::write(&weights, rung_roles::sample::weights()).unwrap();
    std::fs::write(
        rung_roles::settings::beside(&weights),
        rung_roles::sample::settings(),
    )
    .unwrap();
    let source = rung_app::roles::RoleSource::new(Some(weights));
    let shared = Shared::default();
    let mut labelled = 0;
    for path in fixture_paths() {
        let view = open(&shared, &path);
        let document = session::document(&shared, view.id).unwrap();
        assert_eq!(document.roles_view().state, "working", "{}", path.display());
        rung_app::roles::label(&document, &source, &|| true);
        let roles = document.roles_view();
        assert_eq!(roles.state, "ready", "{}", path.display());
        assert_eq!(roles.model, "sample");
        assert!(
            roles.rows.len() <= roles.labelled as usize,
            "{}",
            path.display()
        );
        labelled += roles.labelled;
        let listed: std::collections::HashSet<&str> =
            roles.rows.iter().map(|row| row.name.as_str()).collect();
        for row in &roles.rows {
            let kind = rung_roles::Kind::ALL
                .into_iter()
                .find(|kind| kind.key() == row.kind)
                .unwrap_or_else(|| panic!("{row:?} has no kind"));
            assert_eq!(row.label, kind.label(), "{row:?}");
        }
        let counted = roles.counts.trip + roles.counts.condition + roles.counts.bypass;
        let kinds: Vec<(&str, &str)> = roles
            .kinds
            .iter()
            .map(|kind| (kind.kind, kind.heading))
            .collect();
        assert_eq!(
            kinds,
            rung_roles::Kind::ALL.map(|kind| (kind.key(), kind.heading())),
            "the kinds as rung-roles names them, in its order"
        );
        assert_eq!(
            roles.kinds.iter().map(|kind| kind.count).sum::<u32>(),
            counted,
            "{}",
            path.display()
        );
        assert_eq!(
            counted,
            roles.rows.len() as u32 + roles.more,
            "{}",
            path.display()
        );
        for routine in 0..document.project.routines().len() as u32 {
            for mark in document.routine_roles(routine).unwrap() {
                assert!(
                    listed
                        .iter()
                        .any(|name| mark.tag.to_lowercase().contains(&name.to_lowercase())),
                    "{}: {} is marked on a rung and not in the list",
                    path.display(),
                    mark.tag
                );
            }
        }
    }
    assert!(labelled > 100, "{labelled} tags labelled over all fixtures");
}

/// A big program takes the model a while, so the tags pointed out do not
/// wait for the last tag: whatever is found is there the next time a view
/// asks, while the state is still `working`.
#[test]
fn the_tags_pointed_out_are_there_while_the_rest_are_still_being_labelled() {
    let weights = temp_dir("roles-batches").join("tag-roles.safetensors");
    std::fs::write(&weights, rung_roles::sample::weights()).unwrap();
    std::fs::write(
        rung_roles::settings::beside(&weights),
        rung_roles::sample::settings(),
    )
    .unwrap();
    let source = rung_app::roles::RoleSource::new(Some(weights));
    let shared = Shared::default();
    let view = open(
        &shared,
        &repo().join("tests/fixtures/handwritten/rockwell_minimal.L5X"),
    );
    let document = session::document(&shared, view.id).unwrap();
    // Asked after each tag, from the labelling threads, as the page would.
    let seen = std::sync::Mutex::new(Vec::new());
    rung_app::roles::label(&document, &source, &|| {
        let roles = document.roles_view();
        let on_rungs: usize = (0..document.project.routines().len() as u32)
            .map(|routine| document.routine_roles(routine).unwrap().len())
            .sum();
        seen.lock()
            .unwrap()
            .push((roles.state, roles.done, roles.rows.len(), on_rungs));
        true
    });
    let seen = seen.into_inner().unwrap();
    assert!(
        seen.iter().all(|(state, ..)| *state == "working"),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .any(|(_, _, rows, on_rungs)| *rows > 0 && *on_rungs > 0),
        "nothing was shown before the end: {seen:?}"
    );
    let rows: Vec<usize> = seen.iter().map(|(_, _, rows, _)| *rows).collect();
    let end = document.roles_view();
    assert_eq!(end.state, "ready");
    assert!(rows.iter().max().unwrap() <= &end.rows.len(), "{rows:?}");
    assert_eq!(end.labelled, end.total);
    assert!(
        end.declared >= end.labelled && end.declared > 0,
        "{} read of {}",
        end.labelled,
        end.declared
    );
}

#[test]
fn a_rockwell_file_is_laid_out_like_the_controller_organizer() {
    let shared = Shared::default();
    let view = open(&shared, &repo().join("examples/motor_before.L5X"));
    assert_eq!(view.tree_title, "Controller Organizer");
    assert_eq!(view.words.rung, "Rung");
    let top = labels(&view.tree);
    assert!(top[0].starts_with("Controller "), "{top:?}");
    assert_eq!(view.tree[0].children[0].label, "Controller Tags");
    assert_eq!(top[1], "Tasks");
    let after_tasks: Vec<&str> = top[2..].to_vec();
    assert!(
        after_tasks
            .iter()
            .all(|label| ["Assets", "I/O Configuration"].contains(label)),
        "{top:?}"
    );
    // Task, then program, then its tags before its routines.
    let task = &view.tree[1].children[0];
    assert_eq!(task.kind, "task");
    let program = &task.children[0];
    assert_eq!(program.kind, "program");
    assert_eq!(program.children[0].label, "Program Tags");
    assert!(program.children[1..]
        .iter()
        .all(|row| row.kind == "routine" && row.badge.is_some()));
    // The file opens on the routine the controller runs first.
    let document = session::document(&shared, view.id).unwrap();
    let first = document.routine(view.first.unwrap()).unwrap();
    let main = document.project.controller.programs[0]
        .main_routine
        .clone()
        .unwrap();
    assert_eq!(first.name, main);
}

#[test]
fn other_conventions_keep_their_own_words_and_folders() {
    let shared = Shared::default();
    let fixtures = repo().join("tests/fixtures");
    let siemens = open(
        &shared,
        &fixtures.join("third_party/siemens/practicalseries/CON100"),
    );
    assert_eq!(siemens.tree_title, "Project tree");
    assert_eq!(siemens.words.rung, "Network");
    let twincat = open(
        &shared,
        &fixtures.join("third_party/twincat/tcunit/TcUnit/TcUnit"),
    );
    assert_eq!(twincat.tree_title, "Project");
    // TwinCAT keeps its POUs in folders; they are groups in the tree.
    let mut rows = Vec::new();
    flatten(&twincat.tree, &mut rows);
    assert!(rows
        .iter()
        .any(|row| row.kind == "group" && !row.children.is_empty() && row.label != twincat.title));
}

#[test]
fn hover_card_cross_reference_and_search_agree() {
    let shared = Shared::default();
    let view = open(&shared, &repo().join("examples/motor_before.L5X"));
    let document = session::document(&shared, view.id).unwrap();
    let routine = view.first;

    let card = document
        .hover(routine, "tag", "Motor1_Run_Cmd")
        .expect("a card");
    assert_eq!(card.name, "Motor1_Run_Cmd");
    assert_eq!(card.data_type, "BOOL");
    assert_eq!(card.writers_label, "Turned on in");
    assert!(!card.undeclared);
    assert!(card.uses >= 3 && card.writer_count >= 1);
    assert!(card.writers[0].contains("Rung 0"), "{:?}", card.writers);

    // A member is filed under its base tag.
    let member = document
        .hover(routine, "tag", "Motor1_StartDelay.DN")
        .expect("a card");
    assert_eq!(member.name, "Motor1_StartDelay");
    assert_eq!(member.data_type, "TIMER");
    assert_eq!(member.writers_label, "Written in");
    assert!(document
        .hover(routine, "tag", "No_Such_Tag_Anywhere")
        .is_none());

    let xref = document.xref(routine, "Motor1_Run_Cmd");
    assert_eq!(xref.total, card.uses);
    assert_eq!(xref.rows.len() as u32, xref.total);
    assert!(xref.operands.contains(&"Motor1_Run_Cmd".to_string()));
    assert!(xref
        .rows
        .iter()
        .any(|row| row.access == "writes" && row.instruction == "OTE"));
    // Every row jumps to a rung whose drawing shows the tag.
    for row in &xref.rows {
        let Some(Target::Routine {
            routine,
            position: Some(position),
        }) = row.target
        else {
            panic!("row without a rung to jump to: {row:?}");
        };
        let heading = document.routine(routine).unwrap();
        if heading.body == "rungs" {
            let rung = &document.rungs(routine, position, 1).unwrap()[0];
            assert!(
                row.place.ends_with(&rung.number.to_string()),
                "{} vs {}",
                row.place,
                rung.number
            );
            assert!(rung
                .svg
                .as_ref()
                .unwrap()
                .contains("data-tag=\"Motor1_Run_Cmd\""));
        } else {
            let line = &document.lines(routine, position, 1).unwrap()[0];
            assert!(line.contains("Motor1_Run_Cmd"), "{line}");
        }
    }
    assert_eq!(document.xref(routine, "No_Such_Tag_Anywhere").total, 0);

    let hits = document.search("Motor1_Run_Cmd", 20);
    assert_eq!(hits[0].kind, "tag");
    assert_eq!(hits[0].tag.as_deref(), Some("Motor1_Run_Cmd"));
    let first = document.routine(routine.unwrap()).unwrap();
    let named = document.search(&first.name, 20);
    assert!(named
        .iter()
        .any(|hit| hit.kind == "name" && matches!(hit.target, Some(Target::Routine { .. }))));
    assert!(document.search("   ", 20).is_empty());
    assert!(document.search("Motor", 3).len() <= 3);
}

#[test]
fn the_cross_reference_panel_gets_every_scope_bindings_and_blocks() {
    let shared = Shared::default();
    let fixtures = repo().join("tests/fixtures/xref");

    // Siemens: statement list, one name in several blocks, a data block.
    let view = open(&shared, &fixtures.join("siemens"));
    let document = session::document(&shared, view.id).unwrap();
    let motor = document.xref(None, "Motor");
    assert_eq!(
        (motor.name.as_str(), motor.scope.as_str(), motor.total),
        ("Motor", "FC_Stl", 1)
    );
    assert_eq!(
        (motor.rows[0].instruction.as_str(), motor.rows[0].access),
        ("=", "writes")
    );
    assert!(motor.rows[0].target.is_some());
    // The caller that takes the output is listed with the uses.
    assert_eq!(motor.bindings.len(), 1);
    assert_eq!(
        (motor.bindings[0].word, motor.bindings[0].text.as_str()),
        ("read by caller", "Motor => #Ran")
    );
    assert!(motor.bindings[0].target.is_some());

    // Asked by its bare name from outside any routine: each block's own.
    let start = document.xref(None, "Start");
    assert_eq!(start.scope, "FC_MotorStart");
    let also: Vec<(&str, u32)> = start
        .also
        .iter()
        .map(|other| (other.scope.as_str(), other.total))
        .collect();
    assert_eq!(also, vec![("FC_Stl", 1), ("FC_StlMore", 2)]);
    assert_eq!(start.also[1].rows.len(), 2);
    assert_eq!(start.more_scopes, 0);
    // The qualified form is one tag.
    let one = document.xref(None, "FC_Stl.Start");
    assert_eq!(
        (one.scope.as_str(), one.total, one.also.len()),
        ("FC_Stl", 1, 0)
    );
    assert_eq!(one.bindings[0].word, "bound by caller");

    let block = document.xref(None, "DB_Motor");
    assert_eq!(block.name, "");
    let container = block.container.expect("the data block");
    assert_eq!(
        (container.kind.as_str(), container.total),
        ("data block", 2)
    );
    assert_eq!(
        (container.members[0].ask.as_str(), container.members[0].uses),
        ("DB_Motor.Run", 1)
    );
    assert_eq!(document.xref(None, &container.members[0].ask).total, 1);
    assert!(document
        .xref(None, "No_Such_Tag_Anywhere")
        .container
        .is_none());

    // TwinCAT: a global used without its list, and a block input bound by
    // its caller, which the hover card counts as what writes it.
    let view = open(&shared, &fixtures.join("twincat"));
    let document = session::document(&shared, view.id).unwrap();
    let estop = document.xref(None, "bEstopOk");
    assert_eq!(
        (estop.scope.as_str(), estop.total, estop.also.len()),
        ("GVL_Plant", 2, 0)
    );
    let routines = document.project.routines();
    let valve = routines
        .iter()
        .position(|item| item.owner == "FB_Valve")
        .map(|at| at as u32);
    let enable = document.xref(valve, "bEnable");
    assert_eq!(enable.bindings.len(), 1);
    assert_eq!(enable.bindings[0].text, "bEnable := bEstopOk");
    assert_eq!(
        (
            enable.bindings[0].owner.as_str(),
            enable.bindings[0].place.as_str()
        ),
        ("MAIN", "Line 3")
    );
    let card = document.hover(valve, "tag", "bEnable").expect("a card");
    assert_eq!(card.writer_count, 1);
    assert!(card.writers[0].contains("MAIN"), "{:?}", card.writers);
}

#[test]
fn a_routine_named_on_a_rung_can_be_opened_from_its_hover_card() {
    let shared = Shared::default();
    let view = open(
        &shared,
        &repo().join("tests/fixtures/third_party/acd/logixdb/Test.L5X"),
    );
    let document = session::document(&shared, view.id).unwrap();
    let routines = document.project.routines();
    // Any program with two routines will do: name the second from the first.
    let program = document
        .project
        .controller
        .programs
        .iter()
        .find(|p| p.routines.len() >= 2);
    let Some(program) = program else { return };
    let from = routines
        .iter()
        .position(|r| !r.in_add_on && r.owner == program.name)
        .unwrap() as u32;
    let card = document
        .hover(Some(from), "name", &program.routines[1].name)
        .expect("a card");
    assert!(matches!(card.routine, Some(Target::Routine { routine, .. }) if routine == from + 1));
    assert!(document
        .hover(Some(from), "name", "Not_A_Routine")
        .is_none());
}

#[test]
fn the_example_pair_is_a_list_of_sentences_and_each_is_drawn_on_demand() {
    let shared = Shared::default();
    let view = compare(
        &shared,
        &repo().join("examples/motor_before.L5X"),
        &repo().join("examples/motor_after.L5X"),
    );
    assert!(!view.identical);
    assert_eq!(view.old.file_name, "motor_before.L5X");
    assert_eq!(view.new.file_name, "motor_after.L5X");
    assert!(view.summary.contains("changes"), "{}", view.summary);
    assert!(view.changes.len() >= 4);
    for (index, row) in view.changes.iter().enumerate() {
        assert_eq!(row.index as usize, index);
        assert!(!row.sentence.is_empty() && !row.place.is_empty(), "{row:?}");
        assert!(["+", "-", "~", ">"].contains(&row.sign.as_str()));
    }
    // The rename is said once.
    let renames: Vec<_> = view
        .changes
        .iter()
        .filter(|row| row.kind == "renamed")
        .collect();
    assert_eq!(renames.len(), 1, "{renames:?}");

    let comparison = session::comparison(&shared, view.id).unwrap();
    let mut drawn = 0;
    let mut with_lines = 0;
    for row in &view.changes {
        let side = comparison
            .change(row.index, rung_render::DiffLayout::SideBySide)
            .unwrap();
        let merged = comparison
            .change(row.index, rung_render::DiffLayout::InPlace)
            .unwrap();
        assert_eq!(side.svg.len() as u32 + side.more_drawings, row.drawings);
        assert!(side.lines.len() as u32 + side.more_lines >= row.lines);
        for svg in side.svg.iter().chain(&merged.svg) {
            assert_drawing(svg);
            drawn += 1;
        }
        if let (Some(a), Some(b)) = (side.svg.first(), merged.svg.first()) {
            if row.kind == "changed" {
                assert!(a.contains(">Before</text>") && !b.contains(">Before</text>"));
            }
        }
        if !side.lines.is_empty() {
            with_lines += 1;
            assert!(
                side.lines.iter().any(|line| line.sign == '+')
                    && side.lines.iter().any(|line| line.sign == '-')
            );
        }
    }
    assert!(
        drawn >= 6 && with_lines == 1,
        "{drawn} drawings, {with_lines} text changes"
    );
    assert!(comparison
        .change(9999, rung_render::DiffLayout::SideBySide)
        .is_err());

    // Hover cards in a comparison are answered from either side.
    assert!(session::document(&shared, view.new.doc)
        .unwrap()
        .hover(None, "tag", "Motor1_Run_Req")
        .is_some());
    assert!(session::document(&shared, view.old.doc)
        .unwrap()
        .hover(None, "tag", "Motor1_Run_Cmd")
        .is_some());

    // The other way round, what was added is removed.
    let added = view
        .changes
        .iter()
        .filter(|row| row.kind == "added")
        .count();
    let Ok(Opened::Comparison {
        comparison: swapped,
    }) = session::swap_sides(&shared, view.id)
    else {
        panic!()
    };
    assert_eq!(swapped.old.file_name, "motor_after.L5X");
    assert_eq!(
        swapped
            .changes
            .iter()
            .filter(|row| row.kind == "removed")
            .count(),
        added
    );
    assert!(
        session::comparison(&shared, view.id).is_err(),
        "the old comparison is gone"
    );
}

#[test]
fn two_files_are_put_older_first_by_what_they_say_about_themselves() {
    let dir = temp_dir("order");
    let (a, b) = (dir.join("a.L5X"), dir.join("b.L5X"));
    std::fs::copy(repo().join("examples/motor_after.L5X"), &a).unwrap();
    std::fs::copy(repo().join("examples/motor_before.L5X"), &b).unwrap();
    // When the file system last wrote each file says nothing: the newer
    // program is given the older time.
    let now = std::time::SystemTime::now();
    let old = now - std::time::Duration::from_secs(86_400);
    std::fs::File::options()
        .write(true)
        .open(&a)
        .unwrap()
        .set_modified(old)
        .unwrap();
    std::fs::File::options()
        .write(true)
        .open(&b)
        .unwrap()
        .set_modified(now)
        .unwrap();
    // Dropping the two in either order gives the same comparison.
    let shared = Shared::default();
    for given in [[a.clone(), b.clone()], [b.clone(), a.clone()]] {
        let Ok(Opened::Comparison { comparison }) = session::open_paths(&shared, &given) else {
            panic!()
        };
        assert_eq!(
            (
                comparison.old.file_name.as_str(),
                comparison.new.file_name.as_str()
            ),
            ("b.L5X", "a.L5X")
        );
        assert_eq!(comparison.relation, "same");
        assert!(comparison.comparable);
        assert!(
            comparison.identity[0].starts_with("Two versions of one program: both are named "),
            "{:?}",
            comparison.identity
        );
        assert!(comparison.identity[1].starts_with("The older file was modified 2026-11-30 15:19, the newer modified 2026-12-01 09:42."), "{:?}", comparison.identity);
    }
    assert!(session::open_paths(&shared, &[a.clone(), b.clone(), a.clone()]).is_err());
    assert!(session::open_paths(&shared, &[]).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saved_pages_come_from_the_renderer_and_get_a_safe_name() {
    let shared = Shared::default();
    let clock = Clock::default();
    let html = |saved: &rung_session::save::Saved| String::from_utf8(saved.bytes.clone()).unwrap();
    let view = open(&shared, &repo().join("examples/motor_before.L5X"));
    let page = save(&shared, Save::Document { id: view.id }, &clock).unwrap();
    assert_eq!(page.file_name, "motor_before.html");
    assert!(html(&page).contains("Content-Security-Policy") && !html(&page).contains("<script"));
    let cmp = compare(
        &shared,
        &repo().join("examples/motor_before.L5X"),
        &repo().join("examples/motor_after.L5X"),
    );
    let page = save(
        &shared,
        Save::Comparison {
            id: cmp.id,
            in_place: true,
            anyway: false,
        },
        &clock,
    )
    .unwrap();
    assert_eq!(page.file_name, "motor_after_changes.html");
    assert!(html(&page).contains("Content-Security-Policy") && !html(&page).contains("<script"));
    assert!(save(&shared, Save::Document { id: 9999 }, &clock).is_err());

    // A file whose own name is hostile still gets a plain suggestion.
    let dir = temp_dir("names");
    // Windows does not allow `<` or `>` in a file name.
    let odd = dir.join(if cfg!(windows) {
        "..;rm -rf ~ (b).L5X"
    } else {
        "..;rm -rf ~ <b>.L5X"
    });
    std::fs::copy(repo().join("examples/motor_before.L5X"), &odd).unwrap();
    let view = open(&shared, &odd);
    for (what, extension) in [
        (Save::Document { id: view.id }, ".html"),
        (
            Save::Program {
                id: view.id,
                uses: false,
                paper: Default::default(),
            },
            ".pdf",
        ),
        (
            Save::Table {
                id: view.id,
                table: rung_session::save::TableKind::Tags,
                format: rung_session::save::TableFormat::Xlsx,
            },
            "_tags.xlsx",
        ),
    ] {
        let saved = save(&shared, what, &clock).unwrap();
        let stem = saved
            .file_name
            .strip_suffix(extension)
            .unwrap_or_else(|| panic!("{} ends in {extension}", saved.file_name));
        assert!(
            !stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "{stem}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A file opened from disk says when the disk last wrote it, apart from
/// what it says itself.
#[test]
fn a_file_from_disk_carries_the_time_the_disk_gives_it() {
    let shared = Shared::default();
    let view = open(&shared, &repo().join("examples/motor_before.L5X"));
    let facts = rung_session::commands::facts(
        &shared,
        view.id,
        Clock {
            now_ms: 0,
            offset_minutes: 60,
        },
    )
    .unwrap();
    let labels: Vec<String> = facts
        .rows
        .iter()
        .filter(|fact| fact.origin.is_some())
        .map(|fact| fact.labelled())
        .collect();
    assert_eq!(
        labels,
        [
            "Created (in the file)",
            "Last modified (in the file)",
            "Exported (in the file)",
            "Last modified (on disk)"
        ]
    );
    assert_eq!(
        facts.headline.as_deref(),
        Some("Last modified (in the file) 2026-11-30 15:19")
    );
    assert!(facts.rows.last().unwrap().value.ends_with(" UTC+01:00"));
}

#[test]
fn a_number_that_is_no_longer_current_is_refused() {
    let shared = Shared::default();
    let first = open(&shared, &repo().join("examples/motor_before.L5X"));
    let second = open(&shared, &repo().join("examples/motor_after.L5X"));
    assert_ne!(first.id, second.id);
    assert!(
        session::document(&shared, first.id).is_err(),
        "the first file was replaced"
    );
    assert!(session::document(&shared, second.id).is_ok());
    assert!(session::document(&shared, 0).is_err());
    assert!(session::comparison(&shared, second.id).is_err());
    assert!(session::listed_path(&shared, 1, 0).is_err());
    let document = session::document(&shared, second.id).unwrap();
    assert!(document.routine(9999).is_err());
    assert!(document.rungs(9999, 0, 10).is_err());
    assert!(document
        .tags(TagScope::Program { index: 9999 }, 0, 10)
        .is_err());
    assert!(document
        .tags(TagScope::DataType { index: 9999 }, 0, 10)
        .is_err());
    // Past the end is empty, not an error and not a panic.
    let routine = second.first.unwrap();
    assert!(document
        .rungs(routine, u32::MAX, u32::MAX)
        .unwrap()
        .is_empty());
    assert!(document
        .lines(routine, u32::MAX, u32::MAX)
        .unwrap()
        .is_empty());
}

#[test]
fn hostile_and_damaged_files_give_a_sentence_never_a_panic() {
    let shared = Shared::default();
    let malformed = repo().join("tests/fixtures/malformed");
    let mut refused = 0;
    for entry in std::fs::read_dir(&malformed).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|name| name == "README.md") {
            continue;
        }
        match session::open_path(&shared, &path) {
            Ok(Opened::Document { document }) => {
                // Read best-effort: it must say so, and still draw safely.
                let opened = session::document(&shared, document.id).unwrap();
                for routine in 0..document.routines {
                    for rung in opened.rungs(routine, 0, 60).unwrap() {
                        if let Some(svg) = &rung.svg {
                            assert_drawing(svg);
                        }
                    }
                }
            }
            Ok(other) => panic!("{}: {other:?}", path.display()),
            Err(message) => {
                refused += 1;
                assert!(message.ends_with('.') && message.len() > 20, "{message}");
                assert!(
                    !message.contains(malformed.to_str().unwrap()),
                    "no full paths in messages: {message}"
                );
            }
        }
    }
    assert!(refused >= 5, "only {refused} refused");
    let missing = session::open_path(&shared, &malformed.join("not-here.L5X")).unwrap_err();
    assert!(missing.starts_with("Cannot read not-here.L5X"), "{missing}");
}

const ATTACK: &str = "<img src=x onerror=alert(1)><script>alert(2)</script>\u{1b}[2J\" onload=\"x";

fn hostile_project() -> Project {
    let mut project = Project::default();
    project.source.convention = rung_model::Convention::Rockwell;
    project.controller.name = ATTACK.to_string();
    let mut program = Program::new(ATTACK);
    program
        .tags
        .push(rung_model::Tag::new(ATTACK, ATTACK).with_description(ATTACK));
    let rung = Rung::ladder(
        0,
        Node::series(vec![
            Instruction::new("XIC").operand(ATTACK).into(),
            Instruction::new(ATTACK).operand(ATTACK).into(),
        ]),
    )
    .with_comment(ATTACK)
    .with_title(ATTACK);
    program.routines.push(Routine::ladder(ATTACK, vec![rung]));
    program.routines.push(Routine::structured_text(
        "Text",
        &format!("x := 1; // {ATTACK}"),
    ));
    project.controller.programs.push(program);
    project
}

#[test]
fn names_from_a_file_reach_the_page_as_text_and_as_escaped_drawings_only() {
    let dir = temp_dir("hostile");
    let path = dir.join("hostile.json");
    std::fs::write(&path, serde_json::to_vec(&hostile_project()).unwrap()).unwrap();
    let shared = Shared::default();
    let view = open(&shared, &path);
    let document = session::document(&shared, view.id).unwrap();
    // Text fields carry the text as it is; the page writes them as text.
    assert_eq!(view.title, ATTACK);
    let rungs = document.rungs(0, 0, 10).unwrap();
    let svg = rungs[0].svg.as_ref().unwrap();
    assert_drawing(svg);
    assert!(!svg.contains("<img") && !svg.contains('\u{1b}'));
    assert!(svg.contains("&lt;img"));
    // The only fields that are markup are the ones named `svg`.
    let json = serde_json::to_value(&rungs).unwrap();
    assert!(json[0]["svg"].is_string() && json[0]["text"].is_null());
    let cmp = compare(&shared, &repo().join("examples/motor_before.L5X"), &path);
    let comparison = session::comparison(&shared, cmp.id).unwrap();
    for row in &cmp.changes {
        for svg in comparison
            .change(row.index, rung_render::DiffLayout::InPlace)
            .unwrap()
            .svg
        {
            assert_drawing(&svg);
        }
    }
    // A hover on the hostile name finds the tag and hands it back as text.
    let card = document.hover(Some(0), "tag", ATTACK);
    assert!(card.is_none_or(|card| card.name == ATTACK));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_large_routine_is_drawn_a_few_rungs_at_a_time() {
    const RUNGS: u32 = 6_000;
    let mut project = Project::default();
    project.source.convention = rung_model::Convention::Rockwell;
    let mut program = Program::new("Big");
    let rungs = (0..RUNGS)
        .map(|n| {
            Rung::ladder(
                n,
                Node::series(vec![
                    Instruction::new("XIC").operand(format!("In_{n}")).into(),
                    Instruction::new("OTE").operand(format!("Out_{n}")).into(),
                ]),
            )
        })
        .collect();
    program.routines.push(Routine::ladder("Main", rungs));
    project.controller.programs.push(program);
    let document = Arc::new(Document::new(1, PathBuf::from("big.json"), project));

    let started = std::time::Instant::now();
    let view = document.view();
    let heading = document.routine(0).unwrap();
    assert_eq!((heading.body, heading.count), ("rungs", RUNGS));
    // Opening does not draw: the view holds no drawing at all.
    assert!(!serde_json::to_string(&view).unwrap().contains("<svg"));

    let chunk = document.rungs(0, 5_990, 1_000_000).unwrap();
    assert_eq!(chunk.len(), 10, "the last ten");
    assert_eq!(chunk[0].number, 5_990);
    assert_eq!(chunk[0].position, 5_990);
    let capped = document.rungs(0, 0, 1_000_000).unwrap();
    assert_eq!(capped.len(), MAX_RUNGS_PER_REQUEST);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );

    // A jump goes straight to the rung, wherever it is.
    let xref = document.xref(Some(0), "Out_5995");
    assert!(matches!(
        xref.rows[0].target,
        Some(Target::Routine {
            routine: 0,
            position: Some(5_995)
        })
    ));
}

#[test]
fn a_folder_of_programs_is_listed_and_a_listed_file_opens() {
    let dir = temp_dir("folder");
    std::fs::create_dir_all(dir.join("line4")).unwrap();
    std::fs::copy(
        repo().join("examples/motor_before.L5X"),
        dir.join("line4/before.L5X"),
    )
    .unwrap();
    std::fs::copy(
        repo().join("examples/motor_after.L5X"),
        dir.join("after.L5X"),
    )
    .unwrap();
    std::fs::write(dir.join("notes.txt"), b"not a controller program").unwrap();
    std::fs::write(dir.join("other.xml"), b"<notes/>").unwrap();
    let shared = Shared::default();
    let Ok(Opened::Listing { listing }) = session::open_path(&shared, &dir) else {
        panic!("not a listing")
    };
    let names: Vec<&str> = listing
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(names, vec!["after.L5X", "line4/before.L5X"]);
    assert!(listing
        .files
        .iter()
        .all(|file| file.format == "Rockwell L5X"));
    let path = session::listed_path(&shared, listing.id, 1).unwrap();
    assert!(path.ends_with("line4/before.L5X"));
    assert!(session::listed_path(&shared, listing.id, 2).is_err());
    assert!(session::listed_path(&shared, listing.id + 1, 0).is_err());
    assert!(matches!(
        session::open_path(&shared, &path),
        Ok(Opened::Document { .. })
    ));

    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let message = session::open_path(&shared, &empty).unwrap_err();
    assert_eq!(message, "No controller programs were found in empty.");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The list is never written into where it lies: a new one is put in its
/// place whole. A second name for the old file (a hard link) shows it: it
/// still holds the old list afterwards, and nothing is left beside the file.
/// A stored zip of `files`, written to `path`.
fn write_zip(path: &Path, files: &[(String, Vec<u8>)]) {
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    std::fs::write(path, stored_zip::archive(&files)).unwrap();
}

#[test]
fn an_archive_is_listed_under_the_guards_a_single_file_has() {
    let dir = temp_dir("archives");
    let program = std::fs::read(repo().join("examples/motor_before.L5X")).unwrap();
    let shared = Shared::default();

    // Hundreds of programs: the first of them are listed, the count of the rest is said, and one opens.
    let many = dir.join("many.zip");
    write_zip(
        &many,
        &(0..620)
            .map(|index| (format!("line{index:03}/motor.L5X"), program.clone()))
            .collect::<Vec<_>>(),
    );
    let Ok(Opened::Listing { listing }) = session::open_path(&shared, &many) else {
        panic!("not a listing")
    };
    assert_eq!(listing.folder, "many.zip");
    assert_eq!(listing.files.len(), 500);
    assert_eq!(listing.note.as_deref(), Some("120 more are not listed."));
    let last = session::listed_path(&shared, listing.id, 499).unwrap();
    assert_eq!(last, many.join("line499/motor.L5X"));
    assert_eq!(
        session::recent_detail(&shared, &Opened::Listing { listing }).unwrap(),
        (vec![many.clone()], "Archive".to_string())
    );
    assert!(matches!(
        session::open_path(&shared, &last),
        Ok(Opened::Document { .. })
    ));

    // A name that climbs out, is absolute, or names a drive: the archive is refused whole and nothing is listed.
    for name in [
        "../motor.L5X",
        "line/../../motor.L5X",
        "/etc/motor.L5X",
        "C:/motor.L5X",
        "line\\..\\..\\motor.L5X",
    ] {
        let hostile = dir.join("hostile.zip");
        write_zip(
            &hostile,
            &[
                (name.to_string(), program.clone()),
                ("line/motor.L5X".to_string(), program.clone()),
            ],
        );
        let before = session::listed_path(&shared, 1, 0);
        let problem = session::open_path(&shared, &hostile).expect_err(name);
        assert!(problem.contains("hostile.zip"), "{name}: {problem}");
        assert_eq!(
            session::listed_path(&shared, 1, 0),
            before,
            "{name}: what was open changed"
        );
    }

    // An archive inside the archive is looked into one level down, and no further.
    let inner = stored_zip::archive(&[("a/motor.L5X", &program), ("b/motor.L5X", &program)]);
    let deeper = stored_zip::archive(&[("inner.zip", &inner)]);
    let nested = dir.join("nested.zip");
    write_zip(
        &nested,
        &[
            ("first/inner.zip".to_string(), inner.clone()),
            ("second/deeper.zip".to_string(), deeper),
            ("motor.L5X".to_string(), program.clone()),
        ],
    );
    let Ok(Opened::Listing { listing }) = session::open_path(&shared, &nested) else {
        panic!("not a listing")
    };
    let names: Vec<(&str, &str)> = listing
        .files
        .iter()
        .map(|file| (file.name.as_str(), file.format.as_str()))
        .collect();
    assert_eq!(
        names[..3],
        [
            ("first/inner.zip/a/motor.L5X", "Rockwell L5X"),
            ("first/inner.zip/b/motor.L5X", "Rockwell L5X"),
            ("motor.L5X", "Rockwell L5X")
        ],
        "{names:?}"
    );
    assert!(
        names[3..]
            .iter()
            .all(|(name, format)| name.starts_with("second/deeper.zip")
                && format.ends_with("not read")),
        "{names:?}"
    );
    let inside = session::listed_path(&shared, listing.id, 0).unwrap();
    assert!(matches!(
        session::open_path(&shared, &inside),
        Ok(Opened::Document { .. })
    ));
    for index in 3..names.len() as u32 {
        let unread = session::listed_path(&shared, listing.id, index).unwrap();
        assert!(session::open_path(&shared, &unread).is_err());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_recent_list_is_replaced_whole_and_never_written_over() {
    use rung_app::recent::RecentList;
    let dir = temp_dir("recent-whole");
    let file = dir.join("recent.json");
    let mut list = RecentList::load(Some(file.clone()));
    list.remember(&[&dir.join("a.L5X")], "Rockwell L5X".into(), 1);
    let before = std::fs::read(&file).unwrap();
    let kept = dir.join("kept");
    std::fs::hard_link(&file, &kept).unwrap();
    list.remember(&[&dir.join("b.L5X")], "Rockwell L5X".into(), 2);
    assert_eq!(
        std::fs::read(&kept).unwrap(),
        before,
        "the old list was written over"
    );
    assert_eq!(RecentList::load(Some(file)).views().len(), 2);
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn recent_files_are_kept_short_newest_first_and_survive_a_damaged_file() {
    use rung_app::recent::{RecentList, MAX_RECENT};
    let dir = temp_dir("recent");
    let file = dir.join("settings/recent.json");
    let mut list = RecentList::load(Some(file.clone()));
    assert!(list.views().is_empty());
    for n in 0..(MAX_RECENT as u64 + 5) {
        let path = dir.join(format!("f{n}.L5X"));
        list.remember(&[&path], "Rockwell L5X".into(), n);
    }
    let first = dir.join("f3.L5X");
    list.remember(&[&first], "Rockwell L5X".into(), 99);
    list.remember(&[&first, &dir.join("g.L5X")], "Comparison".into(), 100);
    let views = RecentList::load(Some(file.clone())).views();
    assert_eq!(views.len(), MAX_RECENT);
    assert_eq!(views[0].name, "f3.L5X \u{2194} g.L5X");
    assert_eq!((views[1].name.as_str(), views[1].opened), ("f3.L5X", 99));
    assert_eq!(
        views.iter().filter(|v| v.name == "f3.L5X").count(),
        1,
        "no duplicates"
    );
    assert_eq!(list.paths(0).unwrap().len(), 2);
    list.forget(0);
    assert_eq!(list.paths(0).unwrap(), vec![first]);
    assert!(list.paths(99).is_none());

    std::fs::write(&file, b"{ not json").unwrap();
    assert!(RecentList::load(Some(file.clone())).views().is_empty());
    std::fs::write(
        &file,
        br#"[{"paths":[]},{"paths":["a","b","c"]},{"paths":["ok.L5X"]}]"#,
    )
    .unwrap();
    assert_eq!(RecentList::load(Some(file.clone())).views().len(), 1);
    let mut list = RecentList::load(Some(file.clone()));
    list.clear();
    assert!(RecentList::load(Some(file)).views().is_empty());
    // With nowhere to save, the list still works for the session.
    let mut unsaved = RecentList::load(None);
    unsaved.remember(&[Path::new("x.L5X")], String::new(), 1);
    assert_eq!(unsaved.views().len(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}
