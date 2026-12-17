//! End-to-end tests on real files: every fixture of every format through the
//! binary, a Rockwell change story, and an ACD against its own L5X export.

mod support;

use std::path::{Path, PathBuf};
use support::html::assert_safe_page;
use support::{fixture, rung, rung_with_env, temp_dir};

fn text(path: &Path) -> &str {
    path.to_str().expect("fixture paths are UTF-8")
}

/// The reader each fixture file must be read by, from where it sits and how
/// it is named. `None` for files that are not controller programs (licence
/// texts, notes, workspace settings).
fn expected_reader(relative: &str) -> Option<&'static str> {
    let lower = relative.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or("");
    if name.starts_with("licen")
        || name == "notice"
        || name.ends_with(".md")
        || name.ends_with(".config")
    {
        return None;
    }
    let extension = name.rsplit('.').next().unwrap_or("");
    Some(match extension {
        "l5x" => "rockwell-l5x",
        "acd" => "rockwell-acd",
        "tcpou" | "tcdut" | "tcgvl" | "tcio" | "tctto" | "plcproj" | "tsproj" => "twincat",
        "scl" | "awl" | "db" | "udt" => "siemens",
        "xml" if lower.contains("plcopen") => "plcopen-xml",
        "xml" if lower.contains("siemens") => "siemens",
        other => panic!("no expectation for fixture {relative} (extension {other}); add one here"),
    })
}

fn fixture_files(folder: &str) -> Vec<(PathBuf, String)> {
    let root = fixture(folder);
    rung_safe::fs::walk(&root, &rung_safe::fs::WalkLimits::default())
        .expect("the fixture folder can be listed")
        .into_iter()
        .map(|entry| (entry.path, format!("{folder}/{}", entry.relative)))
        .collect()
}

#[test]
fn every_fixture_of_every_format_opens() {
    let mut by_reader = std::collections::BTreeMap::new();
    for folder in ["handwritten", "third_party"] {
        for (path, relative) in fixture_files(folder) {
            let Some(reader) = expected_reader(&relative) else {
                continue;
            };
            let run = rung(&["open", text(&path), "--json"]);
            assert_eq!(run.code, 0, "{relative}: {}", run.stderr);
            assert!(
                run.stderr.is_empty(),
                "{relative} wrote to stderr: {}",
                run.stderr
            );
            let json = run.json();
            assert_eq!(json["command"], "open", "{relative}");
            assert_eq!(json["project"]["source"]["reader"], reader, "{relative}");
            let fingerprint = json["fingerprint"].as_str().unwrap_or("");
            assert_eq!(
                fingerprint.len(),
                64,
                "{relative}: fingerprint {fingerprint:?}"
            );
            *by_reader.entry(reader).or_insert(0usize) += 1;
        }
    }
    // Every format has fixtures, so no reader is passed by silently.
    for reader in [
        "rockwell-l5x",
        "rockwell-acd",
        "plcopen-xml",
        "twincat",
        "siemens",
    ] {
        assert!(
            by_reader.get(reader).copied().unwrap_or(0) >= 2,
            "too few {reader} fixtures: {by_reader:?}"
        );
    }
}

/// (fixture, reader, rungs, a routine to draw, text that must be in the drawing)
const DRAWN: &[(&str, &str, u64, &str, &str)] = &[
    (
        "handwritten/rockwell_minimal.L5X",
        "Rockwell L5X",
        9,
        "Motor_Control",
        "Guard_Bypass_Key",
    ),
    (
        "handwritten/plcopen_minimal.xml",
        "PLCopen XML",
        2,
        "MotorLadder",
        "RunTimer",
    ),
    (
        "handwritten/plcopen_codesys_dialect.xml",
        "PLCopen XML",
        5,
        "PLC_PRG",
        "Auto_Reset",
    ),
    (
        "handwritten/twincat_minimal/MotorLadder.TcPOU",
        "TwinCAT 3",
        2,
        "MotorLadder",
        "AtSpeed",
    ),
    (
        "handwritten/twincat_minimal/StopInverted_NWL.TcPOU",
        "TwinCAT 3",
        1,
        "StopInverted_NWL",
        "Healthy",
    ),
    (
        "handwritten/siemens_minimal/FC_MotorStart.xml",
        "Siemens SimaticML",
        2,
        "FC_MotorStart",
        "(",
    ),
    (
        "third_party/rockwell/sample_with_aoi_dependencies.L5X",
        "Rockwell L5X",
        5,
        "MainRoutine",
        "(",
    ),
    (
        "third_party/twincat/toast/FC_NOT.TcPOU",
        "TwinCAT 3",
        1,
        "FC_NOT",
        "FC_NOT",
    ),
    (
        "third_party/twincat/multi-plc-agent/MAIN.TcPOU",
        "TwinCAT 3",
        5,
        "MAIN",
        "StartDelay",
    ),
    (
        "third_party/acd/studio5000emulator/AOILab.ACD",
        "Rockwell ACD",
        11,
        "MainRoutine",
        "(",
    ),
    // Folders.
    (
        "handwritten/twincat_minimal",
        "TwinCAT 3",
        3,
        "MotorLadder",
        "AtSpeed",
    ),
    (
        "handwritten/siemens_minimal",
        "Siemens",
        2,
        "FC_MotorStart",
        "(",
    ),
    (
        "third_party/siemens/practicalseries/CON100",
        "Siemens SimaticML",
        16,
        "FC18151_StdSubTimeEventRTC",
        "#TRIGGER",
    ),
    (
        "third_party/twincat/toast",
        "TwinCAT 3",
        4,
        "FC_NOT",
        "FC_NOT",
    ),
];

#[test]
fn files_and_folders_are_summarised_drawn_and_exported() {
    let dir = temp_dir("drawn");
    for (index, (relative, format, rungs, routine, expected)) in DRAWN.iter().enumerate() {
        let path = fixture(relative);
        let path = text(&path);

        let open = rung(&["open", path]);
        assert_eq!(open.code, 0, "{relative}: {}", open.stderr);
        assert!(
            open.stdout.contains(format),
            "{relative}: the summary does not name {format}\n{}",
            open.stdout
        );
        assert!(open.stdout.contains("Logic fingerprint "), "{relative}");
        assert!(
            open.stdout.contains(routine),
            "{relative}: the summary does not list {routine}"
        );
        assert!(open.stdout.contains("Next: rung show "), "{relative}");
        let json = rung(&["open", path, "--json"]).json();
        assert_eq!(json["counts"]["rungs"], *rungs, "{relative}");

        let show = rung(&["show", path, routine]);
        assert_eq!(show.code, 0, "{relative}: {}", show.stderr);
        assert!(
            show.stdout.contains(expected),
            "{relative}: {expected:?} is not in the drawing\n{}",
            show.stdout
        );
        assert!(
            show.stdout.contains('│') || show.stdout.contains("  1  "),
            "{relative}: nothing drawn\n{}",
            show.stdout
        );

        let ascii = rung(&["show", path, routine, "--ascii"]);
        assert_eq!(ascii.code, 0, "{relative}");
        // Names and comments from the file may hold any character; the
        // drawing itself must not.
        // (Comment lines, which start with a colon, are the file's own text.)
        let drawn: String = ascii
            .stdout
            .lines()
            .filter(|line| !line.trim_start().starts_with(':'))
            .collect::<Vec<_>>()
            .join("\n");
        for drawing in [
            '│', '├', '┤', '─', '┬', '┴', '┌', '┐', '└', '┘', '┆', '━', '┃', '╌', '·',
        ] {
            assert!(
                !drawn.contains(drawing),
                "{relative}: --ascii output has {drawing:?}"
            );
        }

        let page = dir.join(format!("p{index}.html"));
        let export = rung(&["export", path, "--html", text(&page)]);
        assert_eq!(export.code, 0, "{relative}: {}", export.stderr);
        let html = std::fs::read_to_string(&page).expect("the page was written");
        let checked = assert_safe_page(&html);
        assert!(
            checked.elements.iter().any(|name| name == "svg"),
            "{relative}: the page has no drawing"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_project_list_file_opens_its_folder() {
    let plcproj = fixture("third_party/twincat/tcunit/TcUnit/TcUnit/TcUnit.plcproj");
    let folder = fixture("third_party/twincat/tcunit/TcUnit/TcUnit");
    let by_file = rung(&["open", text(&plcproj), "--json"]).json();
    let by_folder = rung(&["open", text(&folder), "--json"]).json();
    assert_eq!(by_file["fingerprint"], by_folder["fingerprint"]);
    assert!(by_file["counts"]["routines"].as_u64().unwrap() > 10);
}

// ---------------------------------------------------------------------------
// The Rockwell story
// ---------------------------------------------------------------------------

/// A comment a hostile author could leave on a rung: a C1 terminal control
/// (allowed in XML 1.0, where ESC is not), markup, and an attribute break-out.
const HOSTILE_COMMENT: &str =
    "Horn \u{9b}31m<script>alert(1)</script> \"><img src=x onerror=alert(2)>";

fn replace_once(text: &str, from: &str, to: &str) -> String {
    assert_eq!(
        text.matches(from).count(),
        1,
        "expected exactly one {from:?} in the sample"
    );
    text.replacen(from, to, 1)
}

/// The second version of the hand-written sample, made the way an engineer
/// would have changed it in Logix Designer:
///
/// 1. tag `Motor1_Run_Cmd` renamed to `Motor1_Run_Req` everywhere;
/// 2. a rung inserted after rung 0 of `Motor_Control` (later rungs renumber);
/// 3. on old rung 2 the output `OTE(Motor1_Run)` replaced by a timer;
/// 4. on old rung 4 a bypass branch added around `XIC(Motor1_Run)`;
/// 5. one structured text line changed.
///
/// Tag values and the export date change too, as they do in every export.
fn second_version(first: &str) -> String {
    let mut text = first.replace("Motor1_Run_Cmd", "Motor1_Run_Req");
    text = replace_once(
        &text,
        "XIC(Motor1_StartDelay.DN)OTE(Motor1_Run);",
        "XIC(Motor1_StartDelay.DN)TON(Motor1_RunDelay,2000,0);",
    );
    text = replace_once(
        &text,
        "XIC(Motor1_Run)[MOV(",
        "[XIC(Motor1_Run) ,XIC(Maint_Bypass) ][MOV(",
    );
    text = replace_once(
        &text,
        "Motor1_Starts := Motor1_Starts + 1;",
        "Motor1_Starts := Motor1_Starts + 2;",
    );

    // Insert the new rung and renumber what follows, inside Motor_Control only.
    let start = text
        .find("<Routine Name=\"Motor_Control\"")
        .expect("the routine");
    let end = start + text[start..].find("</Routine>").expect("its end");
    let mut routine = text[start..end].to_string();
    for number in (1..=4).rev() {
        routine = replace_once(
            &routine,
            &format!("<Rung Number=\"{number}\" Type=\"N\">"),
            &format!("<Rung Number=\"{}\" Type=\"N\">", number + 1),
        );
    }
    let new_rung = format!(
        "<Rung Number=\"1\" Type=\"N\">\n<Comment>\n<![CDATA[{HOSTILE_COMMENT}]]>\n</Comment>\n<Text>\n<![CDATA[XIC(Motor1_Run_Req)XIO(Motor1_Run)OTE(Start_Horn);]]>\n</Text>\n</Rung>\n"
    );
    routine = replace_once(
        &routine,
        "<Rung Number=\"2\" Type=\"N\">",
        &format!("{new_rung}<Rung Number=\"2\" Type=\"N\">"),
    );
    text.replace_range(start..end, &routine);

    // What every re-export changes and no comparison should report.
    text = replace_once(&text, "<![CDATA[1287]]>", "<![CDATA[1311]]>");
    let stamp = "ExportDate=\"";
    let at = text.find(stamp).expect("the export date") + stamp.len();
    let close = at + text[at..].find('"').expect("its end");
    text.replace_range(at..close, "Mon Nov 30 17:00:00 2026");
    text
}

struct Story {
    dir: PathBuf,
    old: String,
    new: String,
}

impl Story {
    fn write(tag: &str) -> Self {
        let dir = temp_dir(tag);
        let first = std::fs::read_to_string(fixture("handwritten/rockwell_minimal.L5X")).unwrap();
        let old = dir.join("line4_approved.L5X");
        let new = dir.join("line4_today.L5X");
        std::fs::write(&old, &first).unwrap();
        std::fs::write(&new, second_version(&first)).unwrap();
        Self {
            old: text(&old).to_string(),
            new: text(&new).to_string(),
            dir,
        }
    }
}

impl Drop for Story {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn rockwell_story_the_change_list() {
    let story = Story::write("story-json");
    let run = rung(&["diff", &story.old, &story.new, "--json"]);
    assert_eq!(run.code, 1, "{}", run.stderr);
    let json = run.json();
    let diff = &json["diff"];
    assert_eq!(diff["identical"], false);

    let changes = diff["changes"].as_array().expect("changes");
    let summary: Vec<(String, String, String)> = changes
        .iter()
        .map(|change| {
            let location = &change["location"];
            let place = match (
                location["routine"].as_str(),
                location["rung"].as_u64(),
                location["line"].as_u64(),
            ) {
                (Some(routine), Some(rung), _) => format!("{routine} rung {rung}"),
                (Some(routine), None, Some(line)) => format!("{routine} line {line}"),
                _ => location["detail"].as_str().unwrap_or("").to_string(),
            };
            (
                format!(
                    "{} {}",
                    change["kind"].as_str().unwrap(),
                    change["subject"].as_str().unwrap()
                ),
                place,
                change["sentence"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let expected = [
        ("renamed tag", "Motor1_Run_Req", "Tag Motor1_Run_Cmd was renamed to Motor1_Run_Req in 2 rungs."),
        ("added rung", "Motor_Control rung 1", "Rung 1 was added with output OTE Start_Horn."),
        (
            "changed rung",
            "Motor_Control rung 3",
            "OTE Motor1_Run was replaced by TON Motor1_RunDelay with a preset of 2000 ms.",
        ),
        (
            "changed rung",
            "Motor_Control rung 5",
            "XIC Maint_Bypass was added in parallel with XIC Motor1_Run, which is a bypass: power can now pass without XIC Motor1_Run.",
        ),
        ("changed lines", "Motor_Stats line 3", "Line 3 changed."),
    ];
    let expected: Vec<(String, String, String)> = expected
        .iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect();
    assert_eq!(summary, expected, "\n{summary:#?}");

    // The rename is one change, with the exact term, and no tag is reported
    // as removed or added because of it.
    assert_eq!(
        changes[0]["terms"],
        serde_json::json!(["Motor1_Run_Cmd -> Motor1_Run_Req"])
    );
    // The exact instruction terms of the others.
    assert_eq!(
        changes[1]["terms"],
        serde_json::json!(["+ XIC(Motor1_Run_Req) XIO(Motor1_Run) OTE(Start_Horn)"])
    );
    assert_eq!(
        changes[2]["terms"],
        serde_json::json!(["- OTE Motor1_Run", "+ TON Motor1_RunDelay, 2000, 0"])
    );
    assert_eq!(
        changes[3]["terms"],
        serde_json::json!(["+ XIC Maint_Bypass"])
    );
    assert_eq!(
        changes[4]["terms"],
        serde_json::json!([
            "- Motor1_Starts := Motor1_Starts + 1;",
            "+ Motor1_Starts := Motor1_Starts + 2;"
        ])
    );

    // Later rungs are not marked changed. The Add-On Instruction call was
    // rung 3 and is rung 4 now; it appears in no change. The replaced and
    // the bypassed rung are paired with their own old rungs, not with
    // whatever used to have their number.
    let all = serde_json::to_string(changes).unwrap();
    assert!(
        !all.contains("FaultLatch"),
        "the unchanged AOI rung is in a change"
    );
    let numbers = |change: &serde_json::Value| -> (u64, u64) {
        let pair = &change["rungs"][0];
        (
            pair["old"]["rung"]["number"].as_u64().unwrap(),
            pair["new"]["rung"]["number"].as_u64().unwrap(),
        )
    };
    assert_eq!(numbers(&changes[2]), (2, 3));
    assert_eq!(numbers(&changes[3]), (4, 5));
    assert!(changes[1]["rungs"][0]["old"].is_null());
    // Two rungs of MainRoutine, two of the Add-On Instruction and the AOI
    // call are untouched. The two rungs where only the tag name changed are
    // counted with the rename, not as unchanged.
    assert_eq!(diff["unchanged_rungs"], 5);

    // Marks sit on what changed and nowhere else: on the after side of the
    // replaced rung only the timer is marked, not the contact before it.
    let marks = changes[2]["rungs"][0]["new"]["marks"].as_array().unwrap();
    assert!(!marks.is_empty());
    assert!(marks.iter().all(|mark| mark["path"][0] == 1), "{marks:?}");
}

#[test]
fn rockwell_story_in_the_terminal() {
    let story = Story::write("story-text");
    let run = rung(&["diff", &story.old, &story.new]);
    assert_eq!(run.code, 1, "{}", run.stderr);
    let out = &run.stdout;
    // First what the files are to each other and which is the older, then the counts.
    assert!(
        out.starts_with("Two versions of one program: both are named Motor_Demo; "),
        "{out}"
    );
    assert!(out.contains("\nThe older file was exported 2026-11-30 15:20, the newer exported 2026-11-30 17:00.\n\n5 changes: 1 added, 3 changed, 1 renamed\n"), "{out}");
    for sentence in [
        "~ Tag Motor1_Run_Cmd was renamed to Motor1_Run_Req in 2 rungs.",
        "+ Rung 1 was added with output OTE Start_Horn.",
        "~ OTE Motor1_Run was replaced by TON Motor1_RunDelay with a preset of 2000 ms.",
        "~ XIC Maint_Bypass was added in parallel with XIC Motor1_Run, which is a bypass",
        "~ Line 3 changed.",
    ] {
        assert!(out.contains(sentence), "missing: {sentence}\n{out}");
    }
    // Each sentence has its place and a drawing under it.
    assert!(out.contains("MainProgram / Motor_Control / rung 3"));
    assert!(
        out.contains("- Rung 2 (before)") && out.contains("+ Rung 3 (after)"),
        "{out}"
    );
    assert!(
        out.contains("┤ + TON"),
        "the new timer is not drawn with its sign\n{out}"
    );
    assert!(out.contains("+ Maint_Bypass"));
    assert!(out.contains("5 rungs unchanged."));
    assert!(out.contains("Left out: "), "{out}");
    assert!(out.contains("--report changes.pdf"));
    // The hostile comment is shown, with its control character gone.
    assert!(out.contains("Horn 31m<script>alert(1)</script>"), "{out}");
    assert!(!out.contains('\u{9b}') && !out.contains('\u{1b}'));
    // The AOI call rung is drawn nowhere.
    assert!(!out.contains("FaultLatch"));

    // In place: one drawing per changed rung, old and new together.
    let in_place = rung(&["diff", &story.old, &story.new, "--in-place", "--ascii"]);
    assert_eq!(in_place.code, 1);
    assert!(in_place.stdout.is_ascii(), "--ascii output is not ASCII");
    assert!(
        in_place.stdout.contains("~ Rung 3\n"),
        "{}",
        in_place.stdout
    );
    assert!(!in_place.stdout.contains("(before)"));
    assert!(
        in_place.stdout.contains("- Motor1_Run") && in_place.stdout.contains("| + TON"),
        "{}",
        in_place.stdout
    );

    // Colour is never written to a pipe, and NO_COLOR is honoured.
    assert!(
        !rung_with_env(&["diff", &story.old, &story.new], &[("NO_COLOR", "1")])
            .stdout
            .contains('\u{1b}')
    );

    // The same file against itself.
    let same = rung(&["diff", &story.old, &story.old]);
    assert_eq!(same.code, 0);
    assert!(
        same.stdout.starts_with("Two versions of one program: "),
        "{}",
        same.stdout
    );
    assert!(
        same.stdout
            .contains("\n\nNo changes: the logic is the same in both files.\n"),
        "{}",
        same.stdout
    );
}

#[test]
fn rockwell_story_the_html_page() {
    let story = Story::write("story-html");
    let page = story.dir.join("changes.html");
    let run = rung(&["diff", &story.old, &story.new, "--html", text(&page)]);
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(run.stdout.contains(&format!("Saved {}", page.display())));
    let html = std::fs::read_to_string(&page).unwrap();
    let checked = assert_safe_page(&html);

    // Nothing from the hostile comment is markup. It is all there as text.
    assert!(
        !html.contains("<script"),
        "a script element reached the page"
    );
    assert!(!html.contains("<img"), "an img element reached the page");
    assert!(!html.contains("onerror=alert(2)>"));
    assert!(!html.contains('\u{9b}'));
    assert!(
        html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
        "the comment text is missing"
    );
    assert!(html.contains("&quot;&gt;&lt;img src=x onerror=alert(2)&gt;"));

    // The sentences are the navigation, and each change has its drawings.
    for sentence in [
        "Tag Motor1_Run_Cmd was renamed to Motor1_Run_Req in 2 rungs.",
        "Rung 1 was added with output OTE Start_Horn.",
        "OTE Motor1_Run was replaced by TON Motor1_RunDelay with a preset of 2000 ms.",
        "Line 3 changed.",
    ] {
        assert!(
            html.matches(sentence).count() >= 2,
            "{sentence} is not in both the list and its card"
        );
    }
    for id in ["c1", "c2", "c3", "c4", "c5"] {
        assert!(
            html.contains(&format!("href=\"#{id}\"")) && html.contains(&format!("id=\"{id}\"")),
            "{id}"
        );
    }
    assert!(
        checked
            .elements
            .iter()
            .filter(|name| *name == "svg")
            .count()
            >= 8
    );
    assert!(html.contains("Side by side") && html.contains("In place"));
    assert!(html.contains("line4_approved.L5X") && html.contains("line4_today.L5X"));
    assert!(html.contains("Left out: "));
    // Changes carry a sign and a class, not colour alone.
    assert!(html.contains("data-state=\"added\"") && html.contains("data-state=\"removed\""));
}

#[test]
fn rockwell_story_the_other_commands_on_the_new_file() {
    let story = Story::write("story-rest");
    let open = rung(&["open", &story.new]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(open.stdout.contains("10 rungs"), "{}", open.stdout);
    assert!(open.stdout.contains("5 lines of text"));

    let show = rung(&["show", &story.new, "Motor_Control"]);
    assert_eq!(show.code, 0);
    assert!(show.stdout.contains("Rung 5\n") && !show.stdout.contains("Rung 6\n"));

    let xref = rung(&["xref", &story.new, "Motor1_Run_Req"]);
    assert_eq!(xref.code, 0, "{}", xref.stderr);
    assert!(xref.stdout.contains("4 uses"), "{}", xref.stdout);
    assert!(xref.stdout.contains("What writes it"));
    assert!(xref.stdout.contains("OTE(Motor1_Run_Req)"));
    assert!(xref.stdout.contains("What it is a condition for"));
    let gone = rung(&["xref", &story.new, "Motor1_Run_Cmd"]);
    assert_eq!(gone.code, 1);
    let json = rung(&["xref", &story.new, "Motor1_StartDelay.DN", "--json"]).json();
    assert_eq!(json["found"], true);
    assert_eq!(json["references"].as_array().unwrap().len(), 1);
}

// ---------------------------------------------------------------------------
// ACD against its own L5X export
// ---------------------------------------------------------------------------

fn logic_changes(diff: &serde_json::Value) -> Vec<String> {
    diff["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .filter(|change| matches!(change["subject"].as_str(), Some("rung") | Some("lines")))
        .filter(|change| change["category"] == "logic")
        .map(|change| change["sentence"].as_str().unwrap_or("").to_string())
        .collect()
}

#[test]
fn an_acd_has_the_same_rungs_as_its_l5x() {
    let acd = fixture("third_party/acd/studio5000emulator/AOILab.ACD");
    let l5x = fixture("third_party/acd/studio5000emulator/AOILab.L5X");

    let open = rung(&["open", text(&acd)]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(open.stdout.starts_with("AOILab\n"), "{}", open.stdout);
    assert!(open.stdout.contains("Rockwell ACD"));
    assert!(open.stdout.contains("35.03"));
    assert!(open.stdout.contains("11 rungs"));
    assert!(
        open.stdout.contains("read best-effort"),
        "an ACD must say it is read best-effort\n{}",
        open.stdout
    );

    let run = rung(&["diff", text(&l5x), text(&acd), "--json"]);
    assert!(run.code == 0 || run.code == 1, "{}", run.stderr);
    let json = run.json();
    let diff = &json["diff"];
    // Every ladder rung reads the same from both files (this pair has no
    // structured text; the LogixDb pair below has). What does differ is
    // settings the ACD reader does not read.
    assert_eq!(logic_changes(diff), Vec::<String>::new());
    assert_eq!(diff["unchanged_rungs"], 11);

    let shown = rung(&["diff", text(&l5x), text(&acd)]);
    assert!(
        shown
            .stdout
            .contains("The files are in different formats (Rockwell L5X and Rockwell ACD)"),
        "{}",
        shown.stdout
    );
}

#[test]
fn the_second_acd_pair_differs_by_the_one_rung_its_export_lacks() {
    // The LogixDb export is older than its ACD, which has one more rung.
    // Nothing else differs, the structured text routine included.
    let acd = fixture("third_party/acd/logixdb/Test.ACD");
    let l5x = fixture("third_party/acd/logixdb/Test.L5X");
    let json = rung(&["diff", text(&l5x), text(&acd), "--json"]).json();
    let diff = &json["diff"];
    let changes = logic_changes(diff);
    assert_eq!(changes.len(), 1, "{changes:#?}");
    assert!(changes[0].starts_with("Rung 10 was added"), "{changes:?}");
    assert_eq!(diff["unchanged_rungs"], 16);
}

// ---------------------------------------------------------------------------
// Findings of the first outside reviews, each kept fixed by a test
// ---------------------------------------------------------------------------

fn example(name: &str) -> String {
    let path = fixture("../../examples").join(name);
    assert!(path.exists(), "{} is missing", path.display());
    text(&path).to_string()
}

fn sample_with(tag: &str, change: impl FnOnce(&str) -> String) -> (PathBuf, String, String) {
    let dir = temp_dir(tag);
    let first = std::fs::read_to_string(fixture("handwritten/rockwell_minimal.L5X")).unwrap();
    let old = dir.join("before.L5X");
    let new = dir.join("after.L5X");
    std::fs::write(&old, &first).unwrap();
    std::fs::write(&new, change(&first)).unwrap();
    (dir, text(&old).to_string(), text(&new).to_string())
}

/// A timer is written `TON(Timer,?,?)` and its preset lives in the tag. A
/// changed preset changes what the machine does: it is reported, the exit
/// code is 1, and nothing says the logic is the same.
#[test]
fn a_timer_preset_changed_in_the_tag_is_reported() {
    let (dir, old, new) = sample_with("preset", |first| {
        replace_once(
            first,
            r#"<DataValueMember Name="PRE" DataType="DINT" Radix="Decimal" Value="3000"/>"#,
            r#"<DataValueMember Name="PRE" DataType="DINT" Radix="Decimal" Value="8000"/>"#,
        )
    });
    let run = rung(&["diff", &old, &new]);
    assert_eq!(run.code, 1, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout
            .contains("The preset of timer Motor1_StartDelay changed from 3000 ms to 8000 ms."),
        "{}",
        run.stdout
    );
    assert!(!run.stdout.contains("No changes"), "{}", run.stdout);
    assert!(!run.stdout.contains("logic is the same"), "{}", run.stdout);

    // The box shows the preset from the tag, as Logix Designer does.
    let show = rung(&["show", &new, "Motor_Control", "--ascii"]);
    assert_eq!(show.code, 0, "{}", show.stderr);
    let preset = show
        .stdout
        .lines()
        .find(|line| line.contains("Preset"))
        .expect("a preset row");
    assert!(preset.contains("8000") && !preset.contains('?'), "{preset}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Rung numbers that repeat are a hand-edited file. `rung open` says so.
#[test]
fn repeated_rung_numbers_get_a_diagnostic() {
    let (dir, old, new) = sample_with("numbers", |first| {
        let start = first
            .find("<Routine Name=\"Motor_Control\"")
            .expect("the routine");
        let mut text = first.to_string();
        let at = start + text[start..].find("<Rung Number=\"2\"").expect("rung 2");
        text.replace_range(at..at + "<Rung Number=\"2\"".len(), "<Rung Number=\"1\"");
        text
    });
    assert!(!rung(&["open", &old]).stdout.contains("rung number"));
    let open = rung(&["open", &new]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(
        open.stdout
            .contains("has rung number 1 after rung number 1"),
        "{}",
        open.stdout
    );
    let _ = std::fs::remove_dir_all(dir);
}

const ON_DISK: &str = "(on disk)";

/// The README's example pair: rungs numbered as Logix Designer would number
/// them, every tag declared, and every sentence the README quotes is what
/// the tool prints today.
#[test]
fn the_readme_example_is_sound_and_the_readme_quotes_real_output() {
    let (before, after) = (example("motor_before.L5X"), example("motor_after.L5X"));
    for file in [&before, &after] {
        let json = rung(&["open", file, "--json"]).json();
        let diagnostics = json["project"]["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .clone();
        assert!(diagnostics.is_empty(), "{file}: {diagnostics:#?}");
        let numbers: Vec<u64> = rung(&["show", file, "Motor_Control", "--json"]).json()["routines"]
            [0]["rungs"]
            .as_array()
            .expect("rungs")
            .iter()
            .map(|rung| rung["number"].as_u64().unwrap())
            .collect();
        assert_eq!(
            numbers,
            (0..numbers.len() as u64).collect::<Vec<_>>(),
            "{file}"
        );
    }
    for tag in ["Start_Horn", "Motor1_RunDelay", "Maint_Bypass"] {
        let xref = rung(&["xref", &after, tag]);
        assert_eq!(xref.code, 0, "{tag}: {}", xref.stdout);
        assert!(
            !xref.stdout.contains("not declared"),
            "{tag}: {}",
            xref.stdout
        );
    }

    // Every line the README quotes from these three commands is a line the
    // command prints. `...` marks where the README cuts, and the last line
    // names the path as typed.
    let readme = std::fs::read_to_string(fixture("../../README.md")).unwrap();
    let quoted = |command: &str| -> Vec<String> {
        let start = readme
            .find(&format!("```\n$ {command}\n"))
            .unwrap_or_else(|| panic!("no block for {command}"));
        let body = &readme[start..];
        let body = &body[body.find('\n').unwrap() + 1..];
        let body = &body[body.find('\n').unwrap() + 1..];
        body[..body.find("\n```").expect("the block ends")]
            .lines()
            .filter(|line| {
                !line.trim().is_empty() && line.trim() != "..." && !line.starts_with("Next: ")
            })
            .map(str::to_string)
            .collect()
    };
    let checks: [(&str, Vec<&str>); 3] = [
        (
            "rung open examples/motor_before.L5X",
            vec!["open", &before, "--no-app"],
        ),
        (
            "rung diff examples/motor_before.L5X examples/motor_after.L5X",
            vec!["diff", &before, &after],
        ),
        (
            "rung xref examples/motor_after.L5X Motor1_Run",
            vec!["xref", &after, "Motor1_Run"],
        ),
    ];
    for (command, args) in checks {
        let printed = rung(&args).stdout;
        let lines = quoted(command);
        assert!(lines.len() > 5, "{command}: {lines:?}");
        for line in lines {
            // When the file was last written on disk is this checkout's
            // doing: the line is there, with whatever time the disk gives.
            let printed_as_quoted = |real: &str| match line.split_once(ON_DISK) {
                Some((label, _)) => real.starts_with(label) && real.contains(ON_DISK),
                None => real == line,
            };
            assert!(
                printed.lines().any(printed_as_quoted),
                "README quotes a line `{command}` does not print:\n{line}"
            );
        }
    }
    let run = rung(&["diff", &before, &after, "--json"]);
    assert_eq!(run.code, 1);
    let json = run.json();
    let rungs: Vec<String> = json["diff"]["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|change| change["location"]["rung"].as_u64())
        .map(|number| number.to_string())
        .collect();
    assert_eq!(
        rungs,
        ["1", "3", "5"],
        "rung numbers as Logix Designer shows them"
    );
}

/// An ACD against its own L5X export: the note that explains the comparison
/// comes before any change, and nothing is reported as changed "to nothing"
/// only because the ACD reader reads less.
#[test]
fn an_acd_against_its_export_explains_itself_first_and_invents_no_changes() {
    for pair in [
        "third_party/acd/studio5000emulator/AOILab",
        "third_party/acd/studio5000emulator/ConveyorDemo",
        "third_party/acd/logixdb/Test",
    ] {
        let acd = fixture(&format!("{pair}.ACD"));
        let l5x = fixture(&format!("{pair}.L5X"));
        let run = rung(&["diff", text(&l5x), text(&acd), "--ascii"]);
        assert!(run.code == 0 || run.code == 1, "{}", run.stderr);
        let out = &run.stdout;
        assert!(
            out.starts_with("The files are in different formats (Rockwell L5X and Rockwell ACD)."),
            "{out}"
        );
        assert!(out.contains("Not compared: "), "{out}");
        for false_sentence in [
            "to nothing",
            "from  to",
            "from nothing",
            "The processor changed",
            "changed type from",
        ] {
            assert!(
                !out.contains(false_sentence),
                "{pair}: found {false_sentence:?} in\n{out}"
            );
        }
        assert!(!out.contains("logic is the same"), "{out}");
        let json = rung(&["diff", text(&l5x), text(&acd), "--json"]).json();
        assert!(json["diff"]["not_compared"].as_u64().unwrap() > 0);
        let modules = json["diff"]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|change| {
                change["sentence"]
                    .as_str()
                    .unwrap()
                    .contains("changed from")
            })
            .count();
        assert_eq!(modules, 0, "{out}");
    }
}

/// A chart the ACD reader could not read: `rung show` must not say it is
/// kept and compared. It says what `rung open` says.
#[test]
fn show_does_not_claim_to_keep_a_chart_that_was_not_read() {
    let acd = fixture("third_party/acd/logixdb/Test.ACD");
    let show = rung(&["show", text(&acd), "SFC"]);
    assert_eq!(show.code, 0, "{}", show.stderr);
    assert!(
        !show.stdout.contains("kept and compared"),
        "{}",
        show.stdout
    );
    assert!(
        show.stdout
            .contains("nothing of this routine's content could be read"),
        "{}",
        show.stdout
    );
}

/// Boxes as Logix Designer labels them, and a legend for the newcomer.
#[test]
fn boxes_are_labelled_like_the_editor_and_show_ends_with_a_legend() {
    let show = rung(&[
        "show",
        &example("motor_before.L5X"),
        "Motor_Control",
        "--ascii",
    ]);
    assert_eq!(show.code, 0, "{}", show.stderr);
    let out = &show.stdout;
    // The Add-On Instruction call names its parameters.
    for (name, operand) in [
        ("Trip", "Motor1_OL_Trip"),
        ("Reset", "Fault_Reset_PB"),
        ("Latched", "Motor1_Faulted"),
    ] {
        assert!(
            out.lines()
                .any(|line| line.contains(&format!("| {name} ")) && line.contains(operand)),
            "no row {name} .. {operand} in\n{out}"
        );
    }
    assert!(out.contains("\nLegend\n"), "{out}");
    assert!(
        out.contains("] [  XIC  Examine if closed. Passes when the tag is on."),
        "{out}"
    );
    assert!(out.contains("TON  Timer on delay."), "{out}");

    // JSR: no input count row; parameters split by the count.
    let jsr = fixture("third_party/acd/logixdb/Test.L5X");
    let json = rung(&["show", text(&jsr), "--json"]).json();
    let ladder: Vec<String> = json["routines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|routine| routine["language"] == "ladder" && routine["in_add_on"] == false)
        .map(|routine| {
            format!(
                "{}/{}",
                routine["owner"].as_str().unwrap(),
                routine["name"].as_str().unwrap()
            )
        })
        .collect();
    let mut seen_parameters = false;
    for routine in ladder {
        let shown = rung(&["show", text(&jsr), &routine, "--ascii"]).stdout;
        assert!(!shown.contains("Input Count"), "{routine}\n{shown}");
        seen_parameters |= shown.contains("Input Par") && shown.contains("Return Par");
    }
    assert!(
        seen_parameters,
        "the fixture has a JSR with an input and a return parameter"
    );
}

/// A folder of exports is not one project. `rung open` lists what is in it,
/// with the command for each; the other commands say where to look.
#[test]
fn a_folder_of_exports_is_listed() {
    let folder = fixture("../../examples");
    let open = rung(&["open", text(&folder)]);
    assert_eq!(open.code, 0, "{}", open.stderr);
    assert!(
        open.stdout
            .contains("is a folder, not one project. 2 controller programs in it:"),
        "{}",
        open.stdout
    );
    for name in ["motor_before.L5X", "motor_after.L5X"] {
        let line = open
            .stdout
            .lines()
            .find(|line| line.ends_with(name))
            .unwrap_or_else(|| panic!("{name}"));
        assert!(
            line.contains("Rockwell L5X") && line.contains("rung open "),
            "{line}"
        );
    }
    let json = rung(&["open", text(&folder), "--json"]).json();
    assert_eq!(json["files"].as_array().unwrap().len(), 2);

    let show = rung(&["show", text(&folder)]);
    assert_eq!(show.code, 2);
    assert!(show.stderr.contains("is a folder"), "{}", show.stderr);
    assert!(show.stderr.contains("Next: rung open "), "{}", show.stderr);
    assert!(
        !show.stderr.contains("not a file format"),
        "{}",
        show.stderr
    );

    let empty = temp_dir("empty-folder");
    let none = rung(&["open", text(&empty)]);
    assert_eq!(none.code, 2);
    assert!(
        none.stderr.contains("no controller program in it"),
        "{}",
        none.stderr
    );
    let _ = std::fs::remove_dir_all(empty);
}

/// Small lookups: suggestions say how many were cut, a tag nothing writes
/// says so, and the name of an Add-On Instruction shows its logic.
#[test]
fn lookups_say_what_they_left_out() {
    let after = example("motor_after.L5X");
    let near = rung(&["xref", &after, "Motor1"]);
    assert_eq!(near.code, 1);
    let line = near
        .stdout
        .lines()
        .find(|line| line.starts_with("Tags with that in their name:"))
        .expect("suggestions");
    assert!(line.contains(", and ") && line.ends_with(" more"), "{line}");

    let unwritten = rung(&["xref", &after, "Motor1_Run"]);
    assert_eq!(unwritten.code, 0, "{}", unwritten.stderr);
    assert!(
        unwritten
            .stdout
            .contains("What writes it\n  Nothing in this file writes it."),
        "{}",
        unwritten.stdout
    );
    let written = rung(&["xref", &after, "Motor1_Run_Req"]);
    assert!(
        !written.stdout.contains("Nothing in this file writes it"),
        "{}",
        written.stdout
    );

    let add_on = rung(&["show", &after, "FaultLatch", "--ascii"]);
    assert_eq!(add_on.code, 0, "{}", add_on.stderr);
    assert!(
        add_on.stdout.starts_with("FaultLatch / Logic"),
        "{}",
        add_on.stdout
    );
    assert!(add_on.stdout.contains("(L)"), "{}", add_on.stdout);
    let program = rung(&["show", &after, "MainProgram"]);
    assert_eq!(program.code, 0, "{}", program.stderr);
    assert!(
        program
            .stdout
            .contains("MainProgram is a program with 3 routines"),
        "{}",
        program.stdout
    );
    assert!(
        program.stdout.contains("Next: rung show "),
        "{}",
        program.stdout
    );
}

#[test]
fn the_changes_of_two_different_programs_are_held_back_everywhere_until_asked_for() {
    let motor = example("motor_before.L5X");
    let reclaim = fixture("../../web/sample/Reclaim_Line.L5X");
    let pair = [motor.as_str(), text(&reclaim)];

    let shown = rung(&["diff", pair[0], pair[1]]);
    let held_back = shown
        .stdout
        .lines()
        .find(|line| line.contains("--anyway"))
        .expect("the next step")
        .to_string();
    assert!(held_back.starts_with("Next: rung diff "), "{held_back}");

    let json = rung(&["diff", pair[0], pair[1], "--json"]).json();
    assert_eq!(json["diff"]["changes"], serde_json::json!([]));
    assert!(json["held_back"].is_string());
    assert_eq!(json["diff"]["identical"], false);

    let asked = rung(&["diff", pair[0], pair[1], "--json", "--anyway"]).json();
    assert!(!asked["diff"]["changes"].as_array().unwrap().is_empty());
    assert!(asked["held_back"].is_null());
    let listed = rung(&["diff", pair[0], pair[1], "--anyway"]);
    assert!(
        listed.stdout.contains("Next: rung diff ")
            && listed.stdout.contains("--report changes.pdf")
    );
    assert!(!listed
        .stdout
        .lines()
        .any(|line| line.starts_with("Next:") && line.contains("--anyway")));
}
