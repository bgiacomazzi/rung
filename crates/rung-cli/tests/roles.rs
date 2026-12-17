//! `rung roles`, with the made-up model of `rung_roles::sample` standing in
//! for the trained one: it points out a tag whose name spells a protective
//! kind.

mod support;
// The CODESYS project builder; it brings a zip writer with it.
#[path = "../../rung-codesys/tests/support/mod.rs"]
mod codesys_support;

use support::{fixture, rung_with_env, sample_project, temp_dir, write_project};

/// The sample weights in a file of this test's own, with their settings
/// beside them.
fn weights(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("rung-roles-cli-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("tag-roles.safetensors");
    std::fs::write(&file, bytes).unwrap();
    std::fs::write(
        rung_roles::settings::beside(&file),
        rung_roles::sample::settings(),
    )
    .unwrap();
    file
}

fn minimal() -> String {
    fixture("handwritten/rockwell_minimal.L5X")
        .to_str()
        .unwrap()
        .to_string()
}

#[test]
fn lists_the_tags_the_model_points_out_each_marked_with_its_kind() {
    let file = weights("list", &rung_roles::sample::weights());
    let run = rung_with_env(
        &["roles", &minimal()],
        &[("RUNG_ROLES", file.to_str().unwrap())],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stdout.contains("model sample"), "{}", run.stdout);
    let bypass = run
        .stdout
        .lines()
        .find(|line| line.contains("Guard_Bypass_Key"))
        .expect("the bypass key is listed");
    assert_eq!(
        bypass.split_whitespace().collect::<Vec<_>>(),
        ["AI", "Bypass", "Guard_Bypass_Key"]
    );
    assert!(
        !run.stdout.contains("Start_PB"),
        "a tag that is not pointed out is not listed:\n{}",
        run.stdout
    );
    assert_eq!(run.stderr, "");
}

#[test]
fn the_tags_are_grouped_by_kind_with_a_blank_line_between_two_kinds() {
    let file = weights("grouped", &rung_roles::sample::weights());
    let dir = temp_dir("roles-grouped");
    let names = [
        "B_Trip",
        "A_Trip",
        "Door_Interlock",
        "Start_Permissive",
        "Key_Bypass",
        "Lamp",
    ];
    let mut project = sample_project("Out");
    project
        .controller
        .tags
        .extend(names.iter().map(|name| rung_model::Tag::new(*name, "BOOL")));
    let mut series: Vec<rung_model::Node> = names
        .iter()
        .map(|name| rung_model::Instruction::new("XIC").operand(*name).into())
        .collect();
    series.push(rung_model::Instruction::new("OTE").operand("Out").into());
    let rungs = vec![rung_model::Rung::ladder(
        0,
        rung_model::Node::series(series),
    )];
    project.controller.programs[0]
        .routines
        .push(rung_model::Routine::ladder("Kinds", rungs));
    let path = write_project(&dir, "kinds.json", &project);
    let run = rung_with_env(&["roles", &path], &[("RUNG_ROLES", file.to_str().unwrap())]);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let listed: Vec<&str> = run
        .stdout
        .lines()
        .skip_while(|line| !line.trim_start().starts_with("AI"))
        .take_while(|line| !line.starts_with("Next"))
        .collect();
    let words: Vec<String> = listed
        .iter()
        .map(|line| {
            line.split_whitespace()
                .skip(1)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    assert_eq!(
        words,
        [
            "Trip A_Trip",
            "Trip B_Trip",
            "",
            "Interlock Door_Interlock",
            "Interlock Start_Permissive",
            "",
            "Bypass Key_Bypass",
            ""
        ]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn json_says_of_each_tag_how_protective_it_is_and_whether_it_is_shown() {
    let file = weights("per-tag", &rung_roles::sample::weights());
    let run = rung_with_env(
        &["roles", &minimal(), "--json"],
        &[("RUNG_ROLES", file.to_str().unwrap())],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let json = run.json();
    assert_eq!(json["command"], "roles");
    assert_eq!(json["model"]["name"], "sample");
    assert_eq!(json["model"]["fits_cards"], true);
    assert_eq!(json["shown_from"].as_f64(), Some(0.9));
    assert_eq!(
        json["kinds"],
        serde_json::json!(["trip", "condition", "bypass"])
    );
    let roles = json["roles"].as_array().expect("roles");
    assert_eq!(roles.len() as u64, json["tags"].as_u64().unwrap());
    for role in roles {
        assert!(
            (0.0..=1.0).contains(&role["protective"].as_f64().unwrap()),
            "{role}"
        );
        assert_eq!(
            role["shown"] == true,
            role["kind"].is_string(),
            "only a tag that is shown has a kind: {role}"
        );
    }
    let shown = roles.iter().filter(|role| role["shown"] == true).count();
    assert_eq!(json["shown"].as_u64(), Some(shown as u64));
    assert!(
        shown > 0 && shown < roles.len(),
        "some tags are pointed out and some are not"
    );
    let key = roles
        .iter()
        .find(|role| role["name"] == "Guard_Bypass_Key")
        .expect("the bypass key");
    assert_eq!(
        (&key["kind"], &key["shown"], &key["program"]),
        (
            &serde_json::json!("bypass"),
            &serde_json::json!(true),
            &serde_json::Value::Null
        )
    );
}

#[test]
fn json_gives_every_tag_pointed_out_as_a_model_label() {
    let file = weights("json", &rung_roles::sample::weights());
    let run = rung_with_env(
        &["roles", &minimal(), "--json"],
        &[("RUNG_ROLES", file.to_str().unwrap())],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let json = run.json();
    let labels = json["labels"]["labels"].as_array().expect("labels");
    assert_eq!(labels.len() as u64, json["shown"].as_u64().unwrap());
    let key = labels
        .iter()
        .find(|label| label["target"]["name"] == "Guard_Bypass_Key")
        .expect("the bypass key");
    assert_eq!(key["label"], "bypass");
    assert_eq!(key["source"]["kind"], "model");
    assert_eq!(key["source"]["name"], "rung-roles/sample");
    assert!(key["source"]["confidence"].as_u64().unwrap() >= 900);
}

#[test]
fn a_model_trained_on_other_card_text_is_said_to_be_one() {
    let file = weights("older", &rung_roles::sample::weights_for_cards(2));
    let run = rung_with_env(
        &["roles", &minimal()],
        &[("RUNG_ROLES", file.to_str().unwrap())],
    );
    assert_eq!(run.code, 2, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("Model trained on tag text version 2. This build writes version 3."),
        "{}",
        run.stderr
    );
    assert!(run.stdout.is_empty(), "{}", run.stdout);
}

#[test]
fn without_weights_the_error_names_where_they_come_from() {
    let run = rung_with_env(
        &["roles", &minimal(), "--json"],
        &[("RUNG_ROLES", "/no/such/weights"), ("RUNG_APP", "off")],
    );
    assert_eq!(run.code, 2);
    assert_eq!(run.json()["error"]["kind"], "no-weights");
    assert!(
        run.stderr.contains("RUNG_ROLES") && run.stderr.contains("Next: rung doctor"),
        "{}",
        run.stderr
    );
}

#[test]
fn damaged_weights_are_an_error_and_not_a_crash() {
    let mut bytes = rung_roles::sample::weights();
    bytes.truncate(bytes.len() / 2);
    let file = weights("damaged", &bytes);
    let run = rung_with_env(
        &["roles", &minimal()],
        &[("RUNG_ROLES", file.to_str().unwrap())],
    );
    assert_eq!(run.code, 2, "{}", run.stderr);
    assert!(run.stderr.contains("damaged"), "{}", run.stderr);
}

#[test]
fn doctor_says_where_the_weights_are() {
    let file = weights("doctor", &rung_roles::sample::weights());
    let found = rung_with_env(&["doctor"], &[("RUNG_ROLES", file.to_str().unwrap())]);
    assert!(
        found.stdout.contains("Tag roles") && found.stdout.contains("tag-roles.safetensors"),
        "{}",
        found.stdout
    );
    let missing = rung_with_env(&["doctor", "--json"], &[("RUNG_ROLES", "/no/such/weights")]);
    assert!(missing.json()["roles"].is_null());
}

/// The command goes through the neutral model, so every reader's files are
/// labelled the same way. One file or folder of each format: the model is
/// given the tags that logic uses, and a file with none is an empty list.
#[test]
fn files_of_every_format_are_labelled() {
    let weights_file = weights("formats", &rung_roles::sample::weights());
    let dir = temp_dir("roles-formats");
    let path = |file: std::path::PathBuf| file.to_str().unwrap().to_string();

    // Formats with no fixture file are built here, as their readers' own tests do.
    let tia = dir.join("Line4");
    std::fs::create_dir_all(tia.join("System")).unwrap();
    std::fs::write(tia.join("Line4.ap17"), b"<Project/>").unwrap();
    std::fs::write(
        tia.join("System").join("PEData.plf"),
        rung_tia::object::testobjects::file(),
    )
    .unwrap();
    let codesys = dir.join("line.project");
    std::fs::write(&codesys, codesys_support::sample().zip()).unwrap();
    let archive = dir.join("line.projectarchive");
    std::fs::write(
        &archive,
        codesys_support::pack(&[("line.project".to_string(), codesys_support::sample().zip())]),
    )
    .unwrap();
    let mut with_trip = sample_project("Overload_Trip");
    with_trip
        .controller
        .tags
        .push(rung_model::Tag::new("Overload_Trip", "BOOL"));
    let json = write_project(&dir, "trip.json", &with_trip);

    // (reader, file, whether logic in it uses a declared tag)
    let cases = [
        (
            "rockwell-l5x",
            path(fixture("handwritten/rockwell_minimal.L5X")),
            true,
        ),
        (
            "rockwell-l5x",
            path(fixture("third_party/rockwell/minimal.L5X")),
            false,
        ),
        (
            "rockwell-acd",
            path(fixture("third_party/acd/logixdb/Test.ACD")),
            true,
        ),
        (
            "rockwell-acd",
            path(fixture(
                "third_party/acd/studio5000emulator/ConveyorDemo.ACD",
            )),
            true,
        ),
        (
            "plcopen-xml",
            path(fixture("handwritten/plcopen_minimal.xml")),
            true,
        ),
        (
            "plcopen-xml",
            path(fixture("handwritten/plcopen_codesys_dialect.xml")),
            true,
        ),
        (
            "twincat",
            path(fixture("handwritten/twincat_minimal")),
            true,
        ),
        (
            "twincat",
            path(fixture("third_party/twincat/tcunit/TcUnit/TcUnit")),
            true,
        ),
        (
            "siemens",
            path(fixture("handwritten/siemens_minimal")),
            true,
        ),
        (
            "siemens",
            path(fixture("third_party/siemens/practicalseries/CON100")),
            true,
        ),
        // The project built here holds no blocks, so no logic uses a tag.
        ("tia", path(tia), false),
        ("codesys-project", path(codesys), true),
        ("codesys-project", path(archive), true),
        // Rung JSON keeps the reader its project names: the sample says "test".
        ("test", json, true),
    ];
    let env = [("RUNG_ROLES", weights_file.to_str().unwrap())];
    for (reader, file, has_tags) in &cases {
        let opened = rung_with_env(&["open", file, "--json", "--no-app"], &env);
        assert_eq!(opened.code, 0, "{file}: {}", opened.stderr);
        assert_eq!(
            opened.json()["project"]["source"]["reader"],
            *reader,
            "{file}"
        );

        let run = rung_with_env(&["roles", file, "--json"], &env);
        assert_eq!(run.code, 0, "{file}: {}", run.stderr);
        assert!(!run.stderr.contains("panicked"), "{file}: {}", run.stderr);
        let json = run.json();
        let labels = json["labels"]["labels"]
            .as_array()
            .unwrap_or_else(|| panic!("{file}: no labels"));
        let tags = json["tags"].as_u64().unwrap();
        assert_eq!(
            json["roles"].as_array().map(Vec::len),
            Some(tags as usize),
            "{file}"
        );
        assert_eq!(tags > 0, *has_tags, "{file}: {tags} tags labelled");
        assert_eq!(
            labels.len() as u64,
            json["shown"].as_u64().unwrap(),
            "{file}"
        );
        assert!(labels.len() as u64 <= tags, "{file}");
        for label in labels {
            assert_eq!(label["source"]["kind"], "model", "{file}: {label}");
            assert!(
                !label["target"]["name"].as_str().unwrap_or("").is_empty(),
                "{file}: {label}"
            );
        }

        let words = rung_with_env(&["roles", file], &env);
        assert_eq!(words.code, 0, "{file}: {}", words.stderr);
        assert!(
            words.stdout.contains("model sample"),
            "{file}: {}",
            words.stdout
        );
        assert_eq!(
            words.stdout.contains("No tags read."),
            !has_tags,
            "{file}: {}",
            words.stdout
        );
        // Both forms say how many tags the model read, of how many the
        // file declares.
        let declared = json["declared"]
            .as_u64()
            .unwrap_or_else(|| panic!("{file}: no count of declared tags"));
        assert!(tags <= declared, "{file}: {tags} read of {declared}");
        let counted = format!(" {tags} of {declared} tag");
        assert!(
            words.stdout.contains(&counted),
            "{file}: no `{counted}` in {}",
            words.stdout
        );
    }
    // The made-up model reads names: the one protective name written above is found.
    let trip = rung_with_env(&["roles", &cases[cases.len() - 1].1], &env);
    assert!(
        trip.stdout
            .lines()
            .any(|line| line.split_whitespace().collect::<Vec<_>>()
                == ["AI", "Trip", "Overload_Trip"]),
        "{}",
        trip.stdout
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
