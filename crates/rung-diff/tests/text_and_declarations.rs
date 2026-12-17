//! Structured text, and everything that is not a rung: programs, routines,
//! tags, data types, Add-On Instructions, tasks, modules, the controller.

mod support;

use rung_diff::{Category, ChangeKind, DiffOptions, Subject};
use rung_model::{
    AddOn, DataType, Language, Module, OpaqueBlock, OpaqueReason, Program, ProgramKind, Routine,
    Tag, TagUsage, Task,
};
use support::*;

const OLD_ST: &str = "\
(* speed scaling *)
IF Enable THEN
  Out := In * 2;
END_IF;
Count := Count + 1;
A := 1;
B := 2;
C := 3;
D := 4;
E := 5;
F := 6;
G := 7;
Done := TRUE;
";

#[test]
fn a_changed_line_with_context() {
    let new_st = OLD_ST.replace("In * 2", "In * 3");
    let result = compare(&text_project(OLD_ST), &text_project(&new_st));
    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Changed);
    assert_eq!(change.subject, Subject::Lines);
    assert_eq!(change.category, Category::Logic);
    assert_eq!(change.sentence, "Line 3 changed.");
    assert_eq!(change.terms, vec!["- Out := In * 2;", "+ Out := In * 3;"]);
    assert_eq!(change.location.to_string(), "Main / ST / line 3");
    // Two lines before (there are only two), the line, three after.
    assert_eq!(change.lines.len(), 6);
    assert_eq!(
        change.lines[2].old.as_ref().map(|l| l.text.as_str()),
        Some("  Out := In * 2;")
    );
    assert_eq!(
        change.lines[2]
            .new
            .as_ref()
            .map(|l| (l.number, l.text.as_str())),
        Some((3, "  Out := In * 3;"))
    );
    assert_eq!(change.lines[0].old, change.lines[0].new);
}

#[test]
fn an_inserted_line_does_not_mark_the_lines_after_it() {
    let new_st = OLD_ST.replace(
        "Count := Count + 1;\n",
        "Count := Count + 1;\nTotal := Total + Out;\n",
    );
    let result = compare(&text_project(OLD_ST), &text_project(&new_st));
    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Added);
    assert_eq!(change.sentence, "Line 6 was added.");
    assert_eq!(change.terms, vec!["+ Total := Total + Out;"]);
    let added: Vec<_> = change
        .lines
        .iter()
        .filter(|pair| pair.old.is_none())
        .collect();
    assert_eq!(added.len(), 1);
}

#[test]
fn far_apart_edits_are_separate_changes() {
    let new_st = OLD_ST
        .replace("IF Enable THEN", "IF Enable AND Ready THEN")
        .replace("Done := TRUE;\n", "");
    let result = compare(&text_project(OLD_ST), &text_project(&new_st));
    assert_eq!(
        sentences(&result),
        vec!["Line 2 changed.", "Line 13 was removed."]
    );
    assert_eq!(result.changes[1].kind, ChangeKind::Removed);

    let no_context = DiffOptions {
        context_lines: 0,
        ..DiffOptions::default()
    };
    let bare = rung_diff::diff(&text_project(OLD_ST), &text_project(&new_st), &no_context);
    assert_eq!(bare.changes[0].lines.len(), 1);
}

#[test]
fn line_endings_and_trailing_spaces_are_not_changes() {
    let windows = OLD_ST.replace('\n', "  \r\n");
    let result = compare(&text_project(OLD_ST), &text_project(&windows));
    assert!(result.identical && result.changes.is_empty());
}

#[test]
fn routines_added_removed_and_changed_in_kind() {
    let old = project_with(vec![
        Routine::ladder("Keep", rungs(vec![series(vec![xic("A"), ote("B")])])),
        Routine::ladder(
            "Old_One",
            rungs(vec![
                series(vec![xic("C"), ote("D")]),
                series(vec![xic("E"), ote("F")]),
            ]),
        ),
        Routine::structured_text("Calc", "x := 1;\n"),
    ]);
    let new = project_with(vec![
        Routine::ladder("Keep", rungs(vec![series(vec![xic("A"), ote("B")])])),
        Routine::structured_text("New_One", "y := 2;\nz := 3;\n"),
        Routine::ladder("Calc", rungs(vec![series(vec![xic("X"), ote("Y")])])),
    ]);
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "Routine New_One (2 lines) was added to Main.",
            "Routine Calc changed from structured text to ladder.",
            "The body of routine Calc was replaced by one of another kind.",
            "Routine Old_One (2 rungs) was removed from Main.",
        ]
    );
    assert_eq!(result.changes[0].kind, ChangeKind::Added);
    assert_eq!(result.changes[0].lines.len(), 2);
    assert_eq!(result.changes[0].terms, vec!["+ y := 2;", "+ z := 3;"]);
    assert_eq!(result.changes[3].rungs.len(), 2);
    assert_eq!(
        result.changes[3].terms,
        vec!["- XIC(C) OTE(D)", "- XIC(E) OTE(F)"]
    );
    assert_eq!(result.unchanged_rungs, 1);
}

#[test]
fn an_opaque_routine_is_compared_as_text_and_a_protected_one_stays_closed() {
    let fbd = |text: &str| {
        Routine::opaque(
            "Loop",
            Language::FunctionBlock,
            OpaqueBlock::new("FBD", OpaqueReason::Unsupported, text),
        )
    };
    let old = project_with(vec![fbd("block PID in=PV sp=SP\nblock OUT in=PID")]);
    let new = project_with(vec![fbd("block PID in=PV sp=SP2\nblock OUT in=PID")]);
    let result = compare(&old, &new);
    let change = only(&result);
    assert_eq!(change.subject, Subject::Routine);
    assert_eq!(
        change.sentence,
        "Function block diagram routine Loop changed; it is not drawn and is compared as text."
    );
    assert_eq!(
        change.terms,
        vec!["- block PID in=PV sp=SP", "+ block PID in=PV sp=SP2"]
    );
    assert_eq!(change.lines.len(), 2);

    let locked = |id: &str| {
        Routine::opaque(
            "Secret",
            Language::Ladder,
            OpaqueBlock::new("EncodedData", OpaqueReason::Protected, id),
        )
    };
    let result = compare(
        &project_with(vec![locked("id-1")]),
        &project_with(vec![locked("id-2")]),
    );
    let change = only(&result);
    assert_eq!(
        change.sentence,
        "Protected routine Secret changed; its content stays closed."
    );
    assert!(change.terms.is_empty() && change.lines.is_empty());
}

#[test]
fn tag_declarations_added_removed_changed() {
    let mut old = ladder_project(vec![series(vec![xic("A"), ote("B")])]);
    let mut new = old.clone();
    old.controller.tags = vec![
        Tag::new("Speed", "INT"),
        Tag::new("Gone", "BOOL"),
        Tag::new("Limit", "DINT"),
    ];
    let mut limit = Tag::new("Limit", "DINT");
    limit.initial_value = Some("90".to_string());
    limit.constant = true;
    old.controller.tags[2].initial_value = Some("80".to_string());
    old.controller.tags[2].constant = true;
    new.controller.tags = vec![
        Tag::new("Speed", "DINT").with_description("Line speed"),
        limit,
        Tag::new("Fresh", "TIMER"),
    ];

    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "Tag Speed changed type from INT to DINT.",
            "The description of tag Speed was added.",
            "The initial value of tag Limit changed from 80 to 90.",
            "Tag Fresh (TIMER) was added.",
            "Tag Gone (BOOL) was removed.",
        ]
    );
    let retyped = &result.changes[0];
    assert_eq!(
        (retyped.kind, retyped.subject, retyped.category),
        (ChangeKind::Changed, Subject::Tag, Category::Declaration)
    );
    assert_eq!(
        retyped.terms,
        vec!["- tag Speed type=INT", "+ tag Speed type=DINT"]
    );
    assert_eq!(retyped.location.to_string(), "Speed");
    assert_eq!(result.changes[1].category, Category::Documentation);
    assert_eq!(result.changes[3].terms, vec!["+ tag Fresh type=TIMER"]);
    assert_eq!(result.unchanged_rungs, 1);
}

#[test]
fn a_description_alone_is_documentation() {
    let mut old = ladder_project(vec![series(vec![xic("A"), ote("B")])]);
    old.controller.tags = vec![Tag::new("Speed", "INT")];
    let mut new = old.clone();
    new.controller.tags[0].description = Some("Line speed".to_string());
    let result = compare(&old, &new);
    assert!(result.identical);
    assert_eq!(only(&result).category, Category::Documentation);
}

#[test]
fn program_tags_say_where_they_are() {
    let mut old = ladder_project(vec![series(vec![xic("A"), ote("B")])]);
    let mut new = old.clone();
    old.controller.programs[0].tags = vec![Tag::new("Local1", "BOOL")];
    new.controller.programs[0].tags = vec![
        Tag::new("Local1", "BOOL"),
        Tag::new("Local2", "DINT").with_usage(TagUsage::Local),
    ];
    let result = compare(&old, &new);
    let change = only(&result);
    assert_eq!(change.sentence, "Tag Local2 (DINT) was added in Main.");
    assert_eq!(change.location.to_string(), "Main / Local2");
}

#[test]
fn data_types_added_removed_changed() {
    let udt = |members: &[(&str, &str)]| DataType {
        name: "UDT_Valve".to_string(),
        members: members
            .iter()
            .map(|(name, data_type)| Tag::new(*name, *data_type))
            .collect(),
        ..DataType::default()
    };
    let mut old = ladder_project(vec![]);
    let mut new = old.clone();
    old.controller.data_types = vec![
        udt(&[("Open", "BOOL"), ("Pos", "INT"), ("Old", "BOOL")]),
        DataType {
            name: "UDT_Gone".into(),
            ..DataType::default()
        },
    ];
    new.controller.data_types = vec![
        udt(&[("Open", "BOOL"), ("Pos", "REAL"), ("Fault", "BOOL")]),
        DataType {
            name: "UDT_New".into(),
            ..DataType::default()
        },
    ];
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "Data type UDT_Valve changed: member Pos changed; member Fault was added; member Old was removed.",
            "Data type UDT_New was added with 0 members.",
            "Data type UDT_Gone was removed.",
        ]
    );
    let changed = &result.changes[0];
    assert_eq!(
        (changed.subject, changed.category),
        (Subject::DataType, Category::Declaration)
    );
    assert_eq!(
        changed.terms,
        vec![
            "- member Pos type=INT",
            "+ member Pos type=REAL",
            "- member Old type=BOOL",
            "+ member Fault type=BOOL"
        ]
    );
}

#[test]
fn add_on_instructions_added_removed_changed() {
    let aoi = |revision: &str, parameters: &[&str], tree: rung_model::Node| AddOn {
        name: "Valve".to_string(),
        revision: Some(revision.to_string()),
        parameters: parameters
            .iter()
            .map(|name| Tag::new(*name, "BOOL").with_usage(TagUsage::Input))
            .collect(),
        routines: vec![Routine::ladder("Logic", rungs(vec![tree]))],
        ..AddOn::default()
    };
    let mut old = ladder_project(vec![]);
    let mut new = old.clone();
    old.controller.add_ons = vec![aoi("1.0", &["Cmd"], series(vec![xic("Cmd"), ote("Out")]))];
    new.controller.add_ons = vec![
        aoi(
            "1.1",
            &["Cmd", "Interlock"],
            series(vec![xic("Cmd"), xic("Interlock"), ote("Out")]),
        ),
        AddOn {
            name: "Motor".to_string(),
            ..AddOn::default()
        },
    ];
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "Add-On Instruction Valve changed: parameter Interlock was added.",
            "XIC Interlock was added in series, which adds a condition to the rung.",
            "Add-On Instruction Motor was added.",
        ]
    );
    assert_eq!(result.changes[0].subject, Subject::AddOn);
    assert_eq!(
        result.changes[0].terms,
        vec![
            "- aoi Valve revision=1.0",
            "+ aoi Valve revision=1.1",
            "+ param Interlock type=BOOL usage=input"
        ]
    );
    assert_eq!(
        result.changes[1].location.to_string(),
        "Valve / Logic / rung 0"
    );

    let result = compare(&new, &old);
    assert!(sentences(&result).contains(&"Add-On Instruction Motor was removed."));
}

#[test]
fn programs_added_removed_and_their_settings() {
    let mut old = ladder_project(vec![series(vec![xic("A"), ote("B")])]);
    let mut new = old.clone();
    new.controller.programs[0].main_routine = Some("R".to_string());
    let mut block = Program::new("FB_Valve");
    block.kind = ProgramKind::FunctionBlock;
    block
        .routines
        .push(Routine::structured_text("FB_Valve", "q := i;\n"));
    new.controller.programs.push(block);
    old.controller.programs.push(Program::new("Legacy"));
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "The main routine of program Main changed from nothing to R.",
            "Function block FB_Valve was added with 1 routine.",
            "Program Legacy was removed.",
        ]
    );
    assert_eq!(result.changes[0].category, Category::Configuration);
    assert_eq!(
        result.changes[1].terms,
        vec![
            "+ program FB_Valve kind=function-block",
            "+ routine FB_Valve"
        ]
    );
    assert_eq!(result.unchanged_rungs, 1);
}

#[test]
fn a_declaration_kept_as_text_is_compared_by_line() {
    let mut old = ladder_project(vec![]);
    old.controller.programs[0].declaration = Some("VAR\n  a : BOOL;\nEND_VAR\n".to_string());
    let mut new = old.clone();
    new.controller.programs[0].declaration =
        Some("VAR\n  a : BOOL;\n  b : INT;\nEND_VAR\n".to_string());
    let result = compare(&old, &new);
    let change = only(&result);
    assert_eq!(change.sentence, "The declaration of program Main changed.");
    assert_eq!(change.category, Category::Declaration);
    assert_eq!(change.terms, vec!["+ b : INT;"]);
}

#[test]
fn tasks_modules_and_the_controller() {
    let mut old = ladder_project(vec![]);
    old.controller.revision = Some("33.11".to_string());
    old.controller.tasks = vec![Task {
        name: "Fast".into(),
        rate: Some("10".into()),
        programs: vec!["Main".into()],
        ..Task::default()
    }];
    old.controller.modules = vec![Module {
        name: "Rack1".into(),
        catalog_number: Some("1756-IB16".into()),
        ..Module::default()
    }];
    let mut new = old.clone();
    new.controller.revision = Some("36.00".to_string());
    new.controller.tasks[0].rate = Some("20".to_string());
    new.controller.tasks.push(Task {
        name: "Slow".into(),
        ..Task::default()
    });
    new.controller.modules[0].inhibited = true;
    new.controller.modules.push(Module {
        name: "Drive1".into(),
        catalog_number: Some("PowerFlex 525".into()),
        ..Module::default()
    });
    let result = compare(&old, &new);
    assert_eq!(
        sentences(&result),
        vec![
            "The controller revision changed from 33.11 to 36.00.",
            "The rate of task Fast changed from 10 to 20.",
            "Task Slow was added.",
            "Module Rack1 was inhibited.",
            "Module Drive1 (PowerFlex 525) was added.",
        ]
    );
    assert!(result
        .changes
        .iter()
        .all(|change| change.category == Category::Configuration));
    let subjects: Vec<Subject> = result.changes.iter().map(|change| change.subject).collect();
    assert_eq!(
        subjects,
        vec![
            Subject::Controller,
            Subject::Task,
            Subject::Task,
            Subject::Module,
            Subject::Module
        ]
    );
}

#[test]
fn safety_is_carried_onto_the_change() {
    let mut old = ladder_project(vec![series(vec![xic("EStop_OK"), ote("Safe_Run")])]);
    old.controller.programs[0].safety = true;
    old.controller.programs[0].routines[0].safety = true;
    let mut new = old.clone();
    new.controller.programs[0].routines[0] = {
        let mut routine = Routine::ladder(
            "R",
            rungs(vec![series(vec![
                parallel(vec![xic("EStop_OK"), xic("Override")]),
                ote("Safe_Run"),
            ])]),
        );
        routine.safety = true;
        routine
    };
    let result = compare(&old, &new);
    let change = only(&result);
    assert!(change.safety);
    assert!(change.sentence.contains("which is a bypass"));

    let plain = compare(
        &ladder_project(vec![series(vec![xic("A"), ote("B")])]),
        &ladder_project(vec![series(vec![xic("A"), ote("C")])]),
    );
    assert!(!only(&plain).safety);
}

#[test]
fn the_left_out_line_counts_both_files() {
    let mut old = ladder_project(vec![series(vec![xic("A"), ote("B")])]);
    let mut new = old.clone();
    assert_eq!(compare(&old, &new).left_out_line(), None);
    assert!(compare(&old, &new).left_out().is_empty());
    old.source.omitted.tag_values = 300;
    new.source.omitted.tag_values = 18;
    new.source.omitted.timestamps = 2;
    let result = compare(&old, &new);
    assert!(
        result.identical,
        "what is left out never makes two files differ"
    );
    assert_eq!(result.left_out().tag_values, 318);
    assert_eq!(
        result.left_out_line().as_deref(),
        Some("Left out: 318 tag values, 2 timestamps.")
    );
}
