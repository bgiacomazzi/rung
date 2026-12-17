//! The command layer as a host that holds its files in memory uses it: a
//! browser. Files and folders must open as they do from disk, every command
//! must answer by name, and labelling by cards must end where labelling in
//! one process does.

use rung_formats::ReadOptions;
use rung_roles::RoleModel;
use rung_session::commands::{self, dispatch, FOR_THE_LABELLING, FOR_THE_PAGE};
use rung_session::held::{self, HeldFile, HeldFolder};
use rung_session::roles::{self, Answers, Card};
use rung_session::session::{self, Shared};
use rung_session::view::{DocumentView, Opened};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn held_file(path: &Path) -> HeldFile {
    HeldFile {
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        bytes: std::fs::read(path).unwrap(),
        modified: None,
    }
}

fn held_folder(path: &Path) -> HeldFolder {
    let limits = rung_safe::fs::WalkLimits {
        max_files: 20_000,
        max_depth: 32,
    };
    let files = rung_safe::fs::walk(path, &limits)
        .unwrap()
        .into_iter()
        .map(|entry| (entry.relative, std::fs::read(&entry.path).unwrap()))
        .collect();
    HeldFolder {
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        files,
    }
}

fn document(opened: Result<Opened, String>) -> DocumentView {
    match opened {
        Ok(Opened::Document { document }) => document,
        other => panic!("not a document: {other:?}"),
    }
}

fn motor(shared: &Shared) -> DocumentView {
    document(held::open_file(
        shared,
        &held_file(&repo().join("examples/motor_before.L5X")),
    ))
}

/// Every single-file fixture, and the folders that are projects.
fn fixtures() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let fixtures = repo().join("tests/fixtures");
    let mut files = vec![
        repo().join("examples/motor_before.L5X"),
        fixtures.join("handwritten/rockwell_minimal.L5X"),
        fixtures.join("handwritten/plcopen_minimal.xml"),
        fixtures.join("handwritten/plcopen_codesys_dialect.xml"),
        fixtures.join("third_party/plcopen/suifei_v201-project.xml"),
        fixtures.join("third_party/acd/studio5000emulator/ConveyorDemo.ACD"),
        fixtures.join("third_party/acd/logixdb/Test.ACD"),
        fixtures.join("third_party/acd/logixdb/Test.L5X"),
    ];
    for entry in std::fs::read_dir(fixtures.join("malformed")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            files.push(path);
        }
    }
    let folders = vec![
        fixtures.join("handwritten/siemens_minimal"),
        fixtures.join("handwritten/twincat_minimal"),
        fixtures.join("third_party/twincat/tcunit/TcUnit/TcUnit"),
        fixtures.join("third_party/siemens/practicalseries/CON100"),
    ];
    (files, folders)
}

#[test]
fn what_is_held_in_memory_opens_as_it_does_from_disk() {
    let (files, folders) = fixtures();
    let options = ReadOptions::default();
    let mut opened = 0;
    for path in files {
        let shared = Shared::default();
        let from_disk = rung_formats::open(&path, &options);
        match (held::open_file(&shared, &held_file(&path)), from_disk) {
            (Ok(Opened::Document { document }), Ok(project)) => {
                let held = session::document(&shared, document.id).unwrap();
                assert_eq!(
                    held.project.fingerprint(),
                    project.fingerprint(),
                    "{}",
                    path.display()
                );
                assert_eq!(
                    document.file_name,
                    path.file_name().unwrap().to_string_lossy()
                );
                opened += 1;
            }
            (Err(sentence), Err(_)) => {
                assert!(sentence.ends_with('.'), "{}: {sentence}", path.display())
            }
            (held, disk) => panic!(
                "{}: in memory {held:?}, from disk {:?}",
                path.display(),
                disk.map(|_| "a project")
            ),
        }
    }
    for path in folders {
        let shared = Shared::default();
        let project = rung_formats::open(&path, &options).unwrap();
        let view = document(held::open_folder(&shared, &held_folder(&path)));
        let held = session::document(&shared, view.id).unwrap();
        assert_eq!(
            held.project.fingerprint(),
            project.fingerprint(),
            "{}",
            path.display()
        );
        opened += 1;
    }
    assert!(opened >= 10, "only {opened} fixtures opened");
}

#[test]
fn one_file_is_viewed_two_are_compared_older_first_and_no_other_number_is_taken() {
    let shared = Shared::default();
    // The files say when each was last modified. Neither the order given nor
    // when the file system last wrote them matters: the newer program is
    // given the older time here.
    let before = HeldFile {
        modified: Some(2_000),
        ..held_file(&repo().join("examples/motor_before.L5X"))
    };
    let after = HeldFile {
        modified: Some(1_000),
        ..held_file(&repo().join("examples/motor_after.L5X"))
    };
    for given in [
        [after.clone(), before.clone()],
        [before.clone(), after.clone()],
    ] {
        let Ok(Opened::Comparison { comparison }) = held::open_files(&shared, &given) else {
            panic!("not a comparison")
        };
        assert_eq!(comparison.old.file_name, "motor_before.L5X");
        assert_eq!(comparison.new.file_name, "motor_after.L5X");
        assert!(!comparison.changes.is_empty());
        assert_eq!(comparison.relation, "same");
        assert!(comparison.identity[1].starts_with(
            "The older file was modified 2026-11-30 15:19, the newer modified 2026-12-01"
        ));
    }
    assert_eq!(
        held::open_files(&shared, &[]).unwrap_err(),
        session::ONE_OR_TWO
    );
    assert_eq!(
        held::open_files(&shared, &[before.clone(), after, before]).unwrap_err(),
        session::ONE_OR_TWO
    );
}

#[test]
fn two_different_programs_are_named_and_files_of_two_kinds_are_not_compared() {
    let shared = Shared::default();
    let motor = held_file(&repo().join("examples/motor_before.L5X"));
    let reclaim = held_file(&repo().join("web/sample/Reclaim_Line.L5X"));
    let Ok(Opened::Comparison { comparison }) =
        held::open_files(&shared, &[motor.clone(), reclaim])
    else {
        panic!("not a comparison")
    };
    assert_eq!(
        (comparison.relation, comparison.comparable),
        ("unrelated", false)
    );
    assert!(
        comparison.identity[0].starts_with("Two different programs: named "),
        "{:?}",
        comparison.identity
    );
    assert_eq!(
        comparison.identity.len(),
        1,
        "which is the older is not said of two different programs"
    );
    // The changes are sent to the page when it asks for them.
    assert!(comparison.changes.is_empty() && comparison.held_back.is_some());
    let asked = commands::compare_anyway(&shared, comparison.id).unwrap();
    assert!(!asked.changes.is_empty() && asked.held_back.is_none());

    let iec = held_file(&repo().join("crates/rung-plcopen/tests/fixtures/codesys_dialect.xml"));
    let Ok(Opened::Comparison { comparison }) = held::open_files(&shared, &[motor, iec]) else {
        panic!("not a comparison")
    };
    assert_eq!(
        (comparison.relation, comparison.comparable),
        ("other_vendor", false)
    );
    assert_eq!(comparison.identity, ["These files are for two kinds of controller (Rockwell and IEC 61131-3). They are not compared."]);
    assert!(
        comparison.changes.is_empty() && comparison.summary.is_empty() && comparison.note.is_none()
    );
}

#[test]
fn the_change_report_starts_with_what_the_files_are_to_each_other() {
    let shared = Shared::default();
    let files = [
        held_file(&repo().join("examples/motor_before.L5X")),
        held_file(&repo().join("examples/motor_after.L5X")),
    ];
    let Ok(Opened::Comparison { comparison }) = held::open_files(&shared, &files) else {
        panic!("not a comparison")
    };
    let held = session::comparison(&shared, comparison.id).unwrap();
    let clock = rung_session::facts::Clock {
        now_ms: 1_796_654_100_000,
        offset_minutes: 0,
    };
    let report = rung_session::report::document(
        &held,
        rung_render::DiffLayout::SideBySide,
        false,
        rung_session::paper::Paper::A4,
        &clock,
    )
    .unwrap();
    let said = format!("{:?}", report.blocks);
    let (verdict, order, counts) = (
        said.find("Two versions of one program: ").unwrap(),
        said.find("The older file was modified ").unwrap(),
        said.find(&comparison.summary).unwrap(),
    );
    assert!(verdict < order && order < counts);
}

#[test]
fn a_held_folder_of_programs_is_listed_and_a_listed_file_opens() {
    let shared = Shared::default();
    let folder = held_folder(&repo().join("examples"));
    let Ok(Opened::Listing { listing }) = held::open_folder(&shared, &folder) else {
        panic!("not a listing")
    };
    assert_eq!(listing.folder, "examples");
    let names: Vec<&str> = listing
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(names, ["motor_after.L5X", "motor_before.L5X"]);
    let view = document(held::open_listed(&shared, &folder, listing.id, 1));
    assert_eq!(
        (view.file_name.as_str(), view.folder.as_str()),
        ("motor_before.L5X", "examples")
    );
    assert!(held::open_listed(&shared, &folder, listing.id, 2).is_err());
    assert!(
        held::open_listed(&shared, &folder, listing.id + 1, 0).is_err(),
        "a listing that is not the open one"
    );

    let empty = HeldFolder {
        name: "notes".to_string(),
        files: vec![("readme.txt".to_string(), b"hello".to_vec())],
    };
    assert_eq!(
        held::open_folder(&shared, &empty).unwrap_err(),
        "No controller programs were found in notes."
    );
}

#[test]
fn what_is_too_much_to_hold_is_refused_before_it_is_read() {
    let options = ReadOptions::default();
    assert!(held::admit("plant.ACD", 1, 40_000_000).is_ok());
    let large = held::admit("plant.ACD", 1, options.max_file_bytes + 1).unwrap_err();
    assert!(large.starts_with("plant.ACD is larger than"), "{large}");
    let many = held::admit("plant", options.max_files + 1, 10).unwrap_err();
    assert!(many.starts_with("This folder holds more than"), "{many}");
}

fn ask(shared: &Shared, command: &str, args: Value) -> Result<Value, String> {
    let answer =
        dispatch(shared, command, &args).unwrap_or_else(|| panic!("{command} is not answered"));
    answer.map(|text| serde_json::from_str(&text).unwrap())
}

#[test]
fn every_command_listed_is_answered_by_name_with_the_pages_arguments() {
    let shared = Shared::default();
    let doc = motor(&shared).id;
    let before = held_file(&repo().join("examples/motor_before.L5X"));
    let after = held_file(&repo().join("examples/motor_after.L5X"));
    let Ok(Opened::Comparison { comparison }) = held::compare_files(&shared, &before, &after)
    else {
        panic!()
    };
    let asked = [
        ("routine", json!({ "doc": doc, "routine": 0 })),
        (
            "rungs",
            json!({ "doc": doc, "routine": 0, "start": 0, "count": 500 }),
        ),
        (
            "lines",
            json!({ "doc": doc, "routine": 2, "start": 0, "count": 10 }),
        ),
        (
            "tags",
            json!({ "doc": doc, "scope": { "kind": "controller" }, "start": 0, "count": 50 }),
        ),
        (
            "hover",
            json!({ "doc": doc, "routine": 1, "kind": "tag", "text": "Motor1_Run_Cmd" }),
        ),
        (
            "xref",
            json!({ "doc": doc, "routine": null, "tag": "Motor1_Run_Cmd" }),
        ),
        (
            "search",
            json!({ "doc": doc, "query": "Motor", "limit": 20 }),
        ),
        (
            "change",
            json!({ "comparison": comparison.id, "index": 0, "inPlace": true }),
        ),
        ("roles", json!({ "doc": doc })),
        ("routine_roles", json!({ "doc": doc, "routine": 1 })),
        ("compare_roles", json!({ "comparison": comparison.id })),
        ("compare_anyway", json!({ "comparison": comparison.id })),
        ("role_cards", json!({ "doc": doc })),
        (
            "role_answers",
            json!({ "doc": doc, "done": 1, "total": 2, "shown": [] }),
        ),
        (
            "roles_done",
            json!({ "doc": doc, "model": "sample", "note": null, "labelled": 2 }),
        ),
        ("roles_none", json!({ "doc": comparison.old.doc })),
        ("roles_stopped", json!({ "doc": comparison.new.doc })),
        (
            "facts",
            json!({ "doc": doc, "clock": { "nowMs": 1_796_655_300_000u64, "offsetMinutes": -300 } }),
        ),
        (
            "compare_facts",
            json!({ "comparison": comparison.id, "clock": { "nowMs": 0, "offsetMinutes": 0 } }),
        ),
        ("swap_sides", json!({ "comparison": comparison.id })),
        ("close", json!({})),
    ];
    let names: Vec<&str> = asked.iter().map(|(name, _)| *name).collect();
    for listed in FOR_THE_PAGE.iter().chain(FOR_THE_LABELLING) {
        assert!(
            names.contains(listed),
            "{listed} is listed and not tried here"
        );
    }
    assert_eq!(names.len(), FOR_THE_PAGE.len() + FOR_THE_LABELLING.len());
    for (command, args) in asked {
        let answer =
            ask(&shared, command, args).unwrap_or_else(|problem| panic!("{command}: {problem}"));
        match command {
            "rungs" => assert!(
                answer[0]["svg"].as_str().unwrap().starts_with("<svg"),
                "{answer}"
            ),
            "hover" => assert_eq!(answer["name"], json!("Motor1_Run_Cmd")),
            "xref" => assert!(!answer["rows"].as_array().unwrap().is_empty()),
            "search" => assert!(!answer.as_array().unwrap().is_empty()),
            "facts" => assert_eq!(
                answer["rows"][0],
                json!({ "label": "File", "value": "motor_before.L5X", "origin": null, "source": null })
            ),
            "compare_facts" => assert_eq!(answer[1]["rows"][0]["value"], json!("motor_after.L5X")),
            "swap_sides" => assert_eq!(
                answer["comparison"]["old"]["fileName"],
                json!("motor_after.L5X")
            ),
            _ => {}
        }
    }
    assert!(
        dispatch(&shared, "open_file", &json!({})).is_none(),
        "opening is each host's own"
    );
    assert!(dispatch(&shared, "no_such_command", &json!({})).is_none());
}

#[test]
fn a_request_the_page_could_not_have_made_gets_a_sentence() {
    let shared = Shared::default();
    let doc = motor(&shared).id;
    for (command, args) in [
        ("rungs", json!({ "doc": doc })),
        (
            "rungs",
            json!({ "doc": "7", "routine": 0, "start": 0, "count": 1 }),
        ),
        (
            "rungs",
            json!({ "doc": doc + 1, "routine": 0, "start": 0, "count": 1 }),
        ),
        (
            "rungs",
            json!({ "doc": doc, "routine": 99, "start": 0, "count": 1 }),
        ),
        (
            "tags",
            json!({ "doc": doc, "scope": { "kind": "nowhere" }, "start": 0, "count": 1 }),
        ),
        (
            "search",
            json!({ "doc": doc, "query": "x".repeat(5_000), "limit": 1 }),
        ),
        (
            "role_answers",
            json!({ "doc": doc, "done": 1, "total": 1, "shown": [{ "program": null, "name": "A", "kind": "other" }] }),
        ),
        // A tag the file does not have, and a name longer than any tag's.
        (
            "role_answers",
            json!({ "doc": doc, "done": 1, "total": 1, "shown": [{ "program": null, "name": "Not_A_Tag_Of_This_File", "kind": "trip" }] }),
        ),
        (
            "role_answers",
            json!({ "doc": doc, "done": 1, "total": 1, "shown": [{ "program": null, "name": "x".repeat(5_000), "kind": "trip" }] }),
        ),
        (
            "change",
            json!({ "comparison": 1, "index": 0, "inPlace": false }),
        ),
    ] {
        let problem = ask(&shared, command, args.clone()).expect_err(command);
        assert!(problem.ends_with('.'), "{command} {args}: {problem}");
    }
}

#[test]
fn an_answer_by_name_is_cleaned_like_every_other() {
    let shared = Shared::default();
    let source = std::fs::read_to_string(repo().join("examples/motor_before.L5X")).unwrap();
    let hostile = source.replace("Motor_Demo", "Motor\u{202e}_Demo");
    assert_ne!(hostile, source);
    let file = HeldFile {
        name: "motor.L5X".to_string(),
        bytes: hostile.into_bytes(),
        modified: None,
    };
    let doc = document(held::open_file(&shared, &file)).id;
    let text = dispatch(&shared, "routine", &json!({ "doc": doc, "routine": 0 }))
        .unwrap()
        .unwrap();
    assert!(!text.contains('\u{202e}'), "{text}");
    assert_eq!(
        commands::reply::<u32>(Err("Cannot read a\u{202e}b.L5X.".to_string())).unwrap_err(),
        "Cannot read ab.L5X."
    );
}

fn sample_model() -> RoleModel {
    RoleModel::from_bytes(
        &rung_roles::sample::weights(),
        &rung_roles::sample::settings(),
    )
    .unwrap()
}

/// A host with workers of its own takes a file's cards, puts them to the
/// model a few at a time, and gives back what it says. That must point out
/// what the model points out when it labels the project itself.
#[test]
fn labelling_by_cards_points_out_what_the_model_does_in_one_go() {
    let model = sample_model();
    let mut pointed_out = 0;
    for path in [
        repo().join("examples/motor_before.L5X"),
        repo().join("tests/fixtures/handwritten/rockwell_minimal.L5X"),
        repo().join("tests/fixtures/third_party/acd/studio5000emulator/ConveyorDemo.ACD"),
    ] {
        let shared = Shared::default();
        let doc = document(held::open_file(&shared, &held_file(&path))).id;
        assert_eq!(
            ask(&shared, "roles", json!({ "doc": doc })).unwrap()["state"],
            json!("working")
        );

        let cards: Vec<Card> =
            serde_json::from_value(ask(&shared, "role_cards", json!({ "doc": doc })).unwrap())
                .unwrap();
        assert_eq!(
            ask(&shared, "role_cards", json!({ "doc": doc })).unwrap(),
            Value::Null,
            "a file is labelled once"
        );
        let (total, mut done, mut labelled) = (cards.len(), 0, 0);
        for deal in cards.chunks(3) {
            let Answers {
                labelled: answered,
                shown,
            } = roles::answers(&model, deal.to_vec());
            done += deal.len();
            labelled += answered;
            ask(
                &shared,
                "role_answers",
                json!({ "doc": doc, "done": done, "total": total, "shown": shown }),
            )
            .unwrap();
            let so_far = ask(&shared, "roles", json!({ "doc": doc })).unwrap();
            assert_eq!(
                (&so_far["state"], &so_far["done"], &so_far["total"]),
                (&json!("working"), &json!(done), &json!(total))
            );
        }
        ask(&shared, "roles_done", json!({ "doc": doc, "model": model.name(), "note": roles::note(&model), "labelled": labelled })).unwrap();

        let view = ask(&shared, "roles", json!({ "doc": doc })).unwrap();
        assert_eq!(
            (&view["state"], &view["model"], &view["labelled"]),
            (&json!("ready"), &json!("sample"), &json!(total))
        );
        let project = &session::document(&shared, doc).unwrap().project;
        // Beside what was read stands how many tags the file declares.
        let declared = rung_label::Cards::new(project, "").tags().len();
        assert!(
            total <= declared && declared > 0,
            "{total} read of {declared}"
        );
        assert_eq!(view["declared"], json!(declared));
        let mut expected: Vec<(String, &str)> = model
            .label(project, 1, &|_, _| true)
            .into_iter()
            .filter(|role| role.shown)
            .map(|role| (role.tag.name, role.kind.key()))
            .collect();
        let mut listed: Vec<(String, &str)> = view["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["name"].as_str().unwrap().to_string(),
                    row["kind"].as_str().unwrap(),
                )
            })
            .collect();
        expected.sort();
        listed.sort();
        assert_eq!(listed, expected, "{}", path.display());
        pointed_out += listed.len();
    }
    assert!(pointed_out > 0, "the made-up model pointed nothing out");
}

#[test]
fn a_model_trained_on_other_card_text_answers_no_card() {
    let older_cards = rung_roles::sample::weights_for_cards(rung_label::CARD_VERSION - 1);
    let older = RoleModel::from_bytes(&older_cards, &rung_roles::sample::settings()).unwrap();
    let shared = Shared::default();
    let doc = motor(&shared).id;
    ask(&shared, "roles", json!({ "doc": doc })).unwrap();
    let cards: Vec<Card> =
        serde_json::from_value(ask(&shared, "role_cards", json!({ "doc": doc })).unwrap()).unwrap();
    assert!(roles::answers(&sample_model(), cards.clone()).labelled > 0);

    let Answers { labelled, shown } = roles::answers(&older, cards);
    assert_eq!((labelled, shown.len()), (0, 0));
    assert_eq!(
        roles::note(&older),
        Some(rung_roles::versions_differ(rung_label::CARD_VERSION - 1))
    );
}

#[test]
fn without_a_model_a_file_settles_on_no_roles() {
    let shared = Shared::default();
    let doc = motor(&shared).id;
    assert!(ask(&shared, "role_cards", json!({ "doc": doc }))
        .unwrap()
        .is_array());
    ask(&shared, "roles_none", json!({ "doc": doc })).unwrap();
    assert_eq!(
        ask(&shared, "roles", json!({ "doc": doc })).unwrap()["state"],
        json!("none")
    );
}

/// A model that loads and then stops part of the way is not a build
/// without a model, and what it had pointed out by then is not shown as
/// the file's protective tags.
#[test]
fn a_labelling_that_stops_part_of_the_way_says_so_and_shows_nothing() {
    let model = sample_model();
    let shared = Shared::default();
    let before = held_file(&repo().join("examples/motor_before.L5X"));
    let after = held_file(&repo().join("examples/motor_after.L5X"));
    let Ok(Opened::Comparison { comparison }) = held::compare_files(&shared, &before, &after)
    else {
        panic!()
    };
    let doc = comparison.old.doc;
    let cards: Vec<Card> =
        serde_json::from_value(ask(&shared, "role_cards", json!({ "doc": doc })).unwrap()).unwrap();
    let Answers { shown, .. } = roles::answers(&model, cards.clone());
    assert!(!shown.is_empty(), "the made-up model pointed nothing out");
    ask(
        &shared,
        "role_answers",
        json!({ "doc": doc, "done": cards.len(), "total": cards.len() * 2, "shown": shown }),
    )
    .unwrap();
    assert!(
        !ask(&shared, "roles", json!({ "doc": doc })).unwrap()["rows"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    ask(&shared, "roles_stopped", json!({ "doc": doc })).unwrap();
    let view = ask(&shared, "roles", json!({ "doc": doc })).unwrap();
    assert_eq!(
        (&view["state"], view["rows"].as_array().unwrap().len()),
        (&json!("stopped"), 0)
    );
    for routine in 0..3 {
        assert_eq!(
            ask(
                &shared,
                "routine_roles",
                json!({ "doc": doc, "routine": routine })
            )
            .unwrap(),
            json!([])
        );
    }
    assert_eq!(
        ask(
            &shared,
            "compare_roles",
            json!({ "comparison": comparison.id })
        )
        .unwrap()["state"],
        json!("stopped")
    );
    // Once settled it stays settled.
    ask(
        &shared,
        "roles_done",
        json!({ "doc": doc, "model": "sample", "note": null, "labelled": 1 }),
    )
    .unwrap();
    assert_eq!(
        ask(&shared, "roles", json!({ "doc": doc })).unwrap()["state"],
        json!("stopped")
    );
}

/// A tag is listed as protective only with a use to show. The model's
/// reader and the cross-reference do not read every reference alike, and
/// the uses a view lists are the cross-reference's.
#[test]
fn a_tag_pointed_out_is_listed_only_with_a_use_the_cross_reference_has() {
    use rung_model::{Convention, Program, Project, Routine, SourceFormat, Tag};
    // `Ret_Val` is a tag of the block and, in the call, the name of a
    // parameter of the block that is called.
    let mut project = Project::new(SourceFormat::SiemensSimaticMl, Convention::Siemens, "test");
    let mut block = Program::new("Check");
    block.tags = ["Ret_Val", "Result"]
        .map(|name| Tag::new(name, "Int"))
        .to_vec();
    block.routines = vec![Routine::structured_text(
        "Check",
        "\"Read\"(RET_VAL := #Result);",
    )];
    project.controller.programs.push(block);
    let shared = Shared::default();
    let read = session::Read {
        path: PathBuf::from("plant.xml"),
        written: None,
        project,
    };
    let doc = document(session::show_document(&shared, read)).id;

    let cards: Vec<Card> =
        serde_json::from_value(ask(&shared, "role_cards", json!({ "doc": doc })).unwrap()).unwrap();
    let shown: Vec<Value> = cards
        .iter()
        .map(|card| json!({ "program": card.program, "name": card.name, "kind": "trip" }))
        .collect();
    ask(
        &shared,
        "role_answers",
        json!({ "doc": doc, "done": cards.len(), "total": cards.len(), "shown": shown }),
    )
    .unwrap();
    ask(
        &shared,
        "roles_done",
        json!({ "doc": doc, "model": "sample", "note": null, "labelled": cards.len() }),
    )
    .unwrap();

    let view = ask(&shared, "roles", json!({ "doc": doc })).unwrap();
    let rows: Vec<(&str, u64)> = view["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["name"].as_str().unwrap(), row["uses"].as_u64().unwrap()))
        .collect();
    assert_eq!(rows, [("Result", 1)]);
}

/// What the page no longer shows is no longer held: a closed file's number
/// is refused, a number is never given out twice, and a file opened from a
/// folder listing takes the listing's place as it does on the page.
#[test]
fn closing_drops_what_was_open_and_its_numbers_are_not_answered_again() {
    let shared = Shared::default();
    let doc = motor(&shared).id;
    let before = held_file(&repo().join("examples/motor_before.L5X"));
    let after = held_file(&repo().join("examples/motor_after.L5X"));
    let Ok(Opened::Comparison { comparison }) = held::compare_files(&shared, &before, &after)
    else {
        panic!()
    };
    let held_document = std::sync::Arc::downgrade(&session::document(&shared, doc).unwrap());
    let held_side =
        std::sync::Arc::downgrade(&session::document(&shared, comparison.old.doc).unwrap());
    assert!(held_document.upgrade().is_some() && held_side.upgrade().is_some());

    ask(&shared, "close", json!({})).unwrap();
    assert!(
        held_document.upgrade().is_none(),
        "the closed file is still in memory"
    );
    assert!(
        held_side.upgrade().is_none(),
        "the closed comparison is still in memory"
    );
    for (command, args) in [
        (
            "rungs",
            json!({ "doc": doc, "routine": 0, "start": 0, "count": 1 }),
        ),
        ("roles", json!({ "doc": comparison.new.doc })),
        (
            "role_answers",
            json!({ "doc": doc, "done": 1, "total": 1, "shown": [] }),
        ),
        (
            "change",
            json!({ "comparison": comparison.id, "index": 0, "inPlace": false }),
        ),
    ] {
        assert!(
            ask(&shared, command, args)
                .unwrap_err()
                .ends_with("is no longer open."),
            "{command}"
        );
    }
    assert!(
        motor(&shared).id > comparison.id,
        "a number was given out twice"
    );

    // A folder listing: closed by its number, and replaced by a file opened from it.
    let folder = held_folder(&repo().join("examples"));
    let Ok(Opened::Listing { listing }) = held::open_folder(&shared, &folder) else {
        panic!("not a listing")
    };
    assert!(session::has_listing(&shared));
    ask(&shared, "close", json!({ "listing": listing.id + 1 })).unwrap();
    assert!(
        session::has_listing(&shared),
        "another listing's number closed this one"
    );
    ask(&shared, "close", json!({ "listing": listing.id })).unwrap();
    assert!(!session::has_listing(&shared));
    let Ok(Opened::Listing { listing }) = held::open_folder(&shared, &folder) else {
        panic!("not a listing")
    };
    document(held::open_listed(&shared, &folder, listing.id, 0));
    assert!(
        !session::has_listing(&shared),
        "the listing outlived the file opened from it"
    );
}
