//! The made-up model, through the whole path: project, cards, tokens,
//! forward pass, the tags pointed out.

use rung_formats::ReadOptions;
use rung_model::{
    Instruction, LabelSource, LabelTarget, Node, Program, Project, Routine, Rung, Tag,
};
use rung_roles::{sample, Kind, RoleModel, TagRole};
use std::path::Path;

fn model() -> RoleModel {
    RoleModel::from_bytes(&sample::weights(), &sample::settings()).expect("the sample model loads")
}

/// One rung that reads every name and writes `Run`.
fn project(names: &[&str]) -> Project {
    let mut series: Vec<Node> = names
        .iter()
        .map(|name| Instruction::new("XIC").operand(*name).into())
        .collect();
    series.push(Instruction::new("OTE").operand("Run").into());
    let mut project = Project::default();
    project.controller.tags = names
        .iter()
        .chain(&["Run", "Spare_Trip"])
        .map(|name| Tag::new(*name, "BOOL"))
        .collect();
    let mut program = Program::new("Main");
    program.routines.push(Routine::ladder(
        "Logic",
        vec![Rung::ladder(0, Node::series(series))],
    ));
    project.controller.programs.push(program);
    project
}

fn role<'a>(roles: &'a [TagRole], name: &str) -> &'a TagRole {
    roles
        .iter()
        .find(|role| role.tag.name == name)
        .unwrap_or_else(|| panic!("no role for {name}"))
}

#[test]
fn each_tag_gets_the_kind_its_own_name_asks_for() {
    let names = [
        "WetWell_HiHi_Trip",
        "Start_PB",
        "Guard_Bypass_Key",
        "Seal_Interlock",
        "P1_Permissive",
        "TRIP_RESET",
    ];
    let project = project(&names);
    for threads in [1, 3] {
        let roles = model().label(&project, threads, &|_, _| true);
        let got: Vec<(&str, Option<Kind>)> = roles
            .iter()
            .map(|role| (role.tag.name.as_str(), role.shown.then_some(role.kind)))
            .collect();
        let expected = [
            ("WetWell_HiHi_Trip", Some(Kind::Trip)),
            ("Start_PB", None),
            ("Guard_Bypass_Key", Some(Kind::Bypass)),
            ("Seal_Interlock", Some(Kind::Condition)),
            ("P1_Permissive", Some(Kind::Condition)),
            ("TRIP_RESET", Some(Kind::Trip)),
            ("Run", None),
        ];
        assert_eq!(got, expected, "with {threads} threads");
        for found in &roles {
            assert!(
                if found.shown {
                    found.protective > 0.99
                } else {
                    found.protective < 0.01
                },
                "{found:?}"
            );
        }
    }
}

/// The model reads the tags whose uses their cards show. The rest are
/// counted, so that a view can say how many of a file's tags were read: a
/// tag no logic uses, and a tag that logic reaches in a spelling the card
/// reader does not follow (here the quoted name of a Siemens program).
#[test]
fn the_tags_declared_are_counted_beside_the_tags_read() {
    let mut project = project(&["Start_PB", "\"Guard_Trip\""]);
    project.controller.tags.push(Tag::new("Guard_Trip", "BOOL"));
    let reading = rung_roles::reading(&project);
    let read: Vec<&str> = reading
        .states
        .iter()
        .map(|(tag, _)| tag.name.as_str())
        .collect();
    assert_eq!(read, ["Start_PB", "Run"]);
    // Start_PB, the quoted name as a tag of its own, Run, Spare_Trip, Guard_Trip.
    assert_eq!(reading.declared, 5);
    assert_eq!(rung_roles::states(&project), reading.states);
    let roles = model().label_states(&reading.states, 1, &|_, _| true);
    assert_eq!(roles, model().label(&project, 1, &|_, _| true));
    assert_eq!(roles.len(), reading.states.len());
}

/// Memory kept from one tag to the next changes no answer: long cards and
/// short ones in turn, each answered in memory the one before worked in,
/// give the numbers they give alone, to the last bit.
#[test]
fn an_answer_does_not_depend_on_the_memory_it_is_worked_out_in() {
    let model = model();
    let long = format!(
        "tag: Guard_Bypass_Key\nscope: controller\n{}",
        "used: XIC 1\n".repeat(60)
    );
    let states = [
        "tag: WetWell_HiHi_Trip\nscope: controller\ntype: BOOL",
        long.as_str(),
        "tag: Start_PB",
        "",
        long.as_str(),
        "tag: Seal_Interlock\nscope: program Main\ntype: BOOL",
        "tag: [PAD] Trip [PAD]",
    ];
    let mut scratch = rung_roles::Scratch::default();
    let tag = rung_label::TagRef::controller("any");
    for round in 0..2 {
        for state in states {
            let alone = model.answer(state).expect("an answer");
            assert_eq!(
                model.answer_in(state, &mut scratch),
                Some(alone),
                "round {round}: {state:?}"
            );
            assert_eq!(
                model.role_in(&tag, state, &mut scratch),
                model.role(&tag, state),
                "round {round}: {state:?}"
            );
        }
    }
}

/// Every kind has words a view may show, and data names none with a space.
#[test]
fn every_kind_has_its_words() {
    for kind in Kind::ALL {
        assert!(!kind.label().is_empty() && !kind.heading().is_empty());
        assert!(
            kind.key().chars().all(|c| c.is_ascii_lowercase()),
            "{kind:?}"
        );
    }
    assert_eq!(Kind::Condition.label(), "Interlock");
}

#[test]
fn a_tag_no_logic_uses_is_not_put_to_the_model() {
    let roles = model().label(&project(&["A"]), 1, &|_, _| true);
    assert!(
        roles.iter().all(|role| role.tag.name != "Spare_Trip"),
        "{roles:?}"
    );
}

#[test]
fn a_tag_is_shown_from_the_cut_its_settings_give() {
    let project = project(&["Trip_Bypass", "Start_PB"]);
    let shown = |cut: f32| -> Vec<String> {
        let model = RoleModel::from_bytes(&sample::weights(), &sample::settings_showing_from(cut))
            .expect("the sample model loads");
        assert_eq!(model.settings().show_from, cut);
        model
            .label(&project, 1, &|_, _| true)
            .into_iter()
            .filter(|role| role.shown)
            .map(|role| role.tag.name)
            .collect()
    };
    assert_eq!(shown(0.5), ["Trip_Bypass"]);
    assert_eq!(shown(1e-6), ["Trip_Bypass", "Start_PB", "Run"]);
    let both = role(&model().label(&project, 1, &|_, _| true), "Trip_Bypass").clone();
    assert!(
        [Kind::Trip, Kind::Bypass].contains(&both.kind) && both.shown,
        "{both:?}"
    );
}

#[test]
fn labelling_reports_its_progress_and_stops_when_told() {
    let project = project(&["A", "B", "C", "D"]);
    let seen = std::sync::Mutex::new(Vec::new());
    let roles = model().label(&project, 1, &|done, of| {
        seen.lock().unwrap().push((done, of));
        true
    });
    assert_eq!(roles.len(), 5);
    assert_eq!(
        *seen.lock().unwrap(),
        [(1, 5), (2, 5), (3, 5), (4, 5), (5, 5)]
    );
    let stopped = model().label(&project, 1, &|done, _| done < 2);
    assert_eq!(stopped.len(), 2);
}

#[test]
fn each_answer_is_handed_over_before_its_tag_is_counted() {
    let project = project(&["A_Trip", "B", "C_Bypass"]);
    let handed = std::sync::Mutex::new(Vec::new());
    model().label_each(
        &project,
        2,
        &|place, role| {
            handed
                .lock()
                .unwrap()
                .push((place, role.tag.name, role.shown))
        },
        &|done, _| {
            assert!(
                handed.lock().unwrap().len() >= done,
                "tag {done} was counted before its answer was handed over"
            );
            true
        },
    );
    let mut handed = handed.into_inner().unwrap();
    handed.sort();
    let expected = [
        (0, "A_Trip", true),
        (1, "B", false),
        (2, "C_Bypass", true),
        (3, "Run", false),
    ];
    assert_eq!(
        handed,
        expected.map(|(place, name, shown)| (place, name.to_string(), shown))
    );
}

#[test]
fn the_tags_pointed_out_become_labels_marked_as_the_models() {
    let model = model();
    let roles = model.label(&project(&["Low_Level_Trip"]), 1, &|_, _| true);
    let labels = model.labels(&roles);
    assert_eq!(
        labels.len(),
        1,
        "a tag that is not pointed out gets no label"
    );
    let of = labels.of(&LabelTarget::Tag {
        program: None,
        name: "Low_Level_Trip".to_string(),
    });
    assert_eq!(of.len(), 1);
    assert_eq!(of[0].label, "trip");
    assert!(
        matches!(&of[0].source, LabelSource::Model { name, confidence } if name == "rung-roles/sample" && *confidence > 990)
    );
}

#[test]
fn the_model_says_which_card_text_it_was_trained_on() {
    assert!(model().fits_cards());
    let older = RoleModel::from_bytes(
        &sample::weights_for_cards(rung_label::CARD_VERSION - 1),
        &sample::settings(),
    )
    .unwrap();
    assert!(!older.fits_cards());
    assert_eq!(older.card_version(), rung_label::CARD_VERSION - 1);
    assert_eq!(older.name(), "sample");
}

#[test]
fn a_model_trained_on_other_card_text_labels_nothing() {
    let older = RoleModel::from_bytes(
        &sample::weights_for_cards(rung_label::CARD_VERSION - 1),
        &sample::settings(),
    )
    .unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/handwritten/rockwell_minimal.L5X");
    let project = rung_formats::open(&path, &ReadOptions::default()).unwrap();
    assert!(!model().label(&project, 1, &|_, _| true).is_empty());
    assert!(older.label(&project, 1, &|_, _| true).is_empty());
}

#[test]
fn every_launch_vendor_goes_through_the_same_model() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/handwritten");
    for file in [
        "rockwell_minimal.L5X",
        "plcopen_minimal.xml",
        "twincat_minimal",
        "siemens_minimal",
    ] {
        let project = rung_formats::open(&fixtures.join(file), &ReadOptions::default())
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        let roles = model().label(&project, 2, &|_, _| true);
        assert!(!roles.is_empty(), "{file}: no tag was labelled");
        assert!(
            roles
                .iter()
                .all(|role| (0.0..=1.0).contains(&role.protective)),
            "{file}"
        );
    }
}
