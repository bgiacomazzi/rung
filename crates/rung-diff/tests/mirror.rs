//! Comparing two files the other way round says the same thing turned
//! round: the same rungs paired, the same instructions marked, the same
//! terms, the same safety.

mod support;

use rung_diff::{Change, ChangeKind, DiffOptions, MarkState, ProjectDiff, RungSide};
use rung_model::{Language, Node, Program, Project, Role, Routine, Rung, RungContent};
use support::*;

fn turned(kind: ChangeKind) -> ChangeKind {
    match kind {
        ChangeKind::Added => ChangeKind::Removed,
        ChangeKind::Removed => ChangeKind::Added,
        other => other,
    }
}

/// A rung as its canonical line, with the marks on it.
type Marked = (String, Vec<(Vec<u32>, MarkState)>);

/// One side of a pair: the rung, and its marks with their states turned
/// when asked.
fn side(side: &Option<RungSide>, turn: bool) -> Option<Marked> {
    let side = side.as_ref()?;
    let mut marks: Vec<(Vec<u32>, MarkState)> = side
        .marks
        .iter()
        .map(|mark| {
            let state = match mark.state {
                MarkState::Added if turn => MarkState::Removed,
                MarkState::Removed if turn => MarkState::Added,
                state => state,
            };
            (mark.path.clone(), state)
        })
        .collect();
    marks.sort_by(|a, b| a.0.cmp(&b.0));
    Some((side.rung.canonical_line(), marks))
}

/// A term as the words it is made of, its sign turned when asked.
fn term(term: &str, turn: bool) -> String {
    let (sign, body) = term.split_once(' ').unwrap_or(("", term));
    let sign = match sign {
        "+" if turn => "-",
        "-" if turn => "+",
        sign => sign,
    };
    let mut words: Vec<&str> = body
        .split_whitespace()
        .filter(|word| *word != "->")
        .collect();
    words.sort_unstable();
    format!("{sign} {}", words.join(" "))
}

/// What a change pairs and says, turned round when asked.
fn said(change: &Change, turn: bool) -> String {
    let kind = if turn {
        turned(change.kind)
    } else {
        change.kind
    };
    let named = matches!(change.kind, ChangeKind::Moved | ChangeKind::Renamed);
    let mut terms: Vec<String> = change
        .terms
        .iter()
        .map(|text| match text.split_once(" -> ") {
            Some((from, to)) if named && turn => format!("{to} -> {from}"),
            _ if named => text.clone(),
            _ => term(text, turn),
        })
        .collect();
    terms.sort_unstable();
    let mut pairs: Vec<String> = change
        .rungs
        .iter()
        .map(|pair| {
            let (old, new) = (side(&pair.old, turn), side(&pair.new, turn));
            format!("{:?}", if turn { (new, old) } else { (old, new) })
        })
        .collect();
    pairs.sort_unstable();
    format!(
        "{kind:?} {:?} {:?} safety={} {terms:?} {pairs:?}",
        change.subject, change.category, change.safety
    )
}

fn all_said(result: &ProjectDiff, turn: bool) -> Vec<String> {
    let mut out: Vec<String> = result
        .changes
        .iter()
        .map(|change| said(change, turn))
        .collect();
    out.sort_unstable();
    out
}

/// Compares both ways round and asks for the same answer.
fn mirrored(old: &Project, new: &Project) -> ProjectDiff {
    let forward = compare(old, new);
    let backward = compare(new, old);
    assert_eq!(all_said(&forward, false), all_said(&backward, true));
    forward
}

fn rung_pair(old: Node, new: Node) -> ProjectDiff {
    mirrored(&ladder_project(vec![old]), &ladder_project(vec![new]))
}

#[test]
fn a_branch_on_each_side_with_a_leg_found_on_the_other() {
    let old = series(vec![
        parallel(vec![xic("A"), xic("B")]),
        xic("C"),
        ote("Out"),
    ]);
    let new = series(vec![
        xic("A"),
        parallel(vec![xic("C"), xic("D")]),
        ote("Out"),
    ]);
    rung_pair(old, new);
}

#[test]
fn two_ways_to_pair_what_is_left_between_kept_instructions() {
    // Either the outputs pair up or the conditions do; not both.
    let old = series(vec![xic("K"), ote("X"), xic("A"), otl("Z")]);
    let new = series(vec![xic("K"), xic("B"), ote("Y"), otl("Z")]);
    rung_pair(old, new);
}

#[test]
fn an_operand_written_twice_counts_once_from_either_side() {
    let old = series(vec![
        xic("K"),
        boxed("ADD", Role::Action, &["P", "P", "Q"]),
        boxed("ADD", Role::Action, &["P", "R", "S"]),
        ote("Z"),
    ]);
    let new = series(vec![
        xic("K"),
        boxed("ADD", Role::Action, &["P", "T", "U"]),
        ote("Z"),
    ]);
    rung_pair(old, new);
}

#[test]
fn an_instruction_whose_first_operand_changed_is_named_the_same_from_either_side() {
    let old = series(vec![
        xic("K"),
        boxed("MOV", Role::Action, &["0", "Speed_A"]),
    ]);
    let new = series(vec![
        xic("K"),
        boxed("MOV", Role::Action, &["5", "Speed_B"]),
    ]);
    let result = rung_pair(old, new);
    assert_eq!(
        only(&result).terms,
        vec![
            "~ MOV source 0 -> 5",
            "~ MOV destination Speed_A -> Speed_B"
        ]
    );
}

#[test]
fn an_instruction_keeps_its_name_in_the_terms_when_its_first_operand_stayed() {
    let old = series(vec![
        xic("K"),
        boxed("MOV", Role::Action, &["Speed", "A", "X"]),
    ]);
    let new = series(vec![
        xic("K"),
        boxed("MOV", Role::Action, &["Speed", "B", "Y"]),
    ]);
    let result = rung_pair(old, new);
    assert!(
        only(&result)
            .terms
            .iter()
            .all(|term| term.starts_with("~ MOV Speed ")),
        "{:?}",
        only(&result).terms
    );
}

fn two_programs(routine_in_first: bool) -> Project {
    let trees = || {
        (0..4)
            .map(|n| series(vec![xic(&format!("In{n}")), ote(&format!("Out{n}"))]))
            .collect()
    };
    let mut project = project_with(vec![Routine::ladder("Keep", rungs(vec![xic("A")]))]);
    project.controller.programs[0].safety = true;
    let mut other = Program::new("Other");
    other
        .routines
        .push(Routine::ladder("Stay", rungs(vec![xic("B")])));
    project.controller.programs.push(other);
    let at = usize::from(!routine_in_first);
    project.controller.programs[at]
        .routines
        .push(Routine::ladder("Guard", rungs(trees())));
    project
}

#[test]
fn a_routine_moved_out_of_a_safety_program_is_a_safety_change_either_way() {
    let result = mirrored(&two_programs(true), &two_programs(false));
    let change = only(&result);
    assert_eq!(change.kind, ChangeKind::Moved);
    assert!(change.safety);
}

#[test]
fn comments_in_a_text_network_are_not_listed_when_documentation_is_not_asked_for() {
    let network = |text: &str| Rung {
        number: 1,
        content: RungContent::Text {
            language: Language::StructuredText,
            lines: text.lines().map(String::from).collect(),
        },
        ..Rung::default()
    };
    let code = "#a := 1;\n#b := #a + 2;\n#c := #b;";
    let noted = "#a := 1;\n#b := #a + 2; // two more\n#c := #b;";
    let old = project_with(vec![Routine::ladder("FC1", vec![network(code)])]);
    let new = project_with(vec![Routine::ladder("FC1", vec![network(noted)])]);
    let listed = rung_diff::diff(&old, &new, &DiffOptions::default());
    assert!(!listed.changes.is_empty());
    assert!(
        listed
            .changes
            .iter()
            .all(|change| change.category == rung_diff::Category::Documentation),
        "{:?}",
        sentences(&listed)
    );
    let quiet = DiffOptions {
        documentation: false,
        ..DiffOptions::default()
    };
    let result = rung_diff::diff(&old, &new, &quiet);
    assert!(result.changes.is_empty(), "{:?}", sentences(&result));
    assert!(result.identical);
}

#[test]
fn a_rename_is_counted_in_the_same_rungs_from_either_side() {
    let rung = |input: Node, output: &str| series(vec![input, xic("Keep"), ote(output)]);
    let old = ladder_project(vec![
        rung(xic("Start_PB"), "Out0"),
        rung(xic("Start_PB"), "Out1"),
        rung(xic("Guard.Closed"), "Out2"),
    ]);
    // Out2 now reads the renamed tag where it read something else.
    let new = ladder_project(vec![
        rung(xic("Start_Button"), "Out0"),
        rung(xic("Start_Button"), "Out1"),
        rung(xic("Start_Button"), "Out2"),
    ]);
    // The edited rung itself is told with the names of the new file, so
    // only the rename is asked to read the same.
    let (result, backward) = (compare(&old, &new), compare(&new, &old));
    let renames = |said: Vec<String>| -> Vec<String> {
        said.into_iter()
            .filter(|text| text.starts_with("Renamed"))
            .collect()
    };
    assert_eq!(
        renames(all_said(&result, false)),
        renames(all_said(&backward, true))
    );
    let rename = result
        .changes
        .iter()
        .find(|change| change.kind == ChangeKind::Renamed)
        .expect("a rename");
    assert_eq!(rename.terms, vec!["Start_PB -> Start_Button"]);
    assert_eq!(rename.rungs.len(), 2);
}

/// Two programs, each with a routine that calls the routine `callee` of its
/// own program. The two called routines differ in content.
fn two_callers(callee: [&str; 2]) -> Project {
    let body = |word: &str| {
        rungs(
            (0..4)
                .map(|n| {
                    series(vec![
                        xic(&format!("{word}_In{n}")),
                        ote(&format!("{word}_Out{n}")),
                    ])
                })
                .collect(),
        )
    };
    let caller = |callee: &str| {
        Routine::ladder(
            "Run",
            rungs(vec![series(vec![
                xic("Go"),
                boxed("JSR", Role::Action, &[callee]),
            ])]),
        )
    };
    let mut project = project_with(vec![
        caller(callee[0]),
        Routine::ladder(callee[0], body("Crane")),
    ]);
    let mut other = Program::new("Other");
    other.routines = vec![caller(callee[1]), Routine::ladder(callee[1], body("Stamp"))];
    project.controller.programs.push(other);
    project
}

#[test]
fn a_routine_name_that_became_two_names_is_read_through_from_neither_side() {
    let result = mirrored(
        &two_callers(["Reset", "Reset"]),
        &two_callers(["Reset_Crane", "Reset_Stamp"]),
    );
    let renamed = result
        .changes
        .iter()
        .filter(|change| change.kind == ChangeKind::Renamed)
        .count();
    assert_eq!(renamed, 2, "{:?}", sentences(&result));
    // Each call names a routine the other file does not have: both are listed.
    let calls = result
        .changes
        .iter()
        .filter(|change| change.subject == rung_diff::Subject::Rung)
        .count();
    assert_eq!(calls, 2, "{:?}", sentences(&result));
}
