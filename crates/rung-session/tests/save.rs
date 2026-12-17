//! What leaves the app as a file: every kind is made from what is open, is
//! the kind of file its name says, and says what the views say.

use rung_roles::RoleModel;
use rung_session::facts::Clock;
use rung_session::held::{self, HeldFile};
use rung_session::paper::Paper;
use rung_session::roles;
use rung_session::save::{save, Save, Saved, TableFormat, TableKind};
use rung_session::session::{self, Shared};
use rung_session::view::Opened;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn held_file(name: &str, modified: Option<u64>) -> HeldFile {
    let path = repo().join(name);
    HeldFile {
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        bytes: std::fs::read(path).unwrap(),
        modified,
    }
}

/// 2026-12-07 09:35 in a zone five hours behind UTC.
const CLOCK: Clock = Clock {
    now_ms: 1_796_654_100_000,
    offset_minutes: -300,
};

/// Labels an open file with the made-up model, as a host would.
fn label(shared: &Shared, doc: u32) {
    let model = RoleModel::from_bytes(
        &rung_roles::sample::weights(),
        &rung_roles::sample::settings(),
    )
    .unwrap();
    let document = session::document(shared, doc).unwrap();
    let cards = rung_session::commands::role_cards(shared, doc)
        .unwrap()
        .unwrap();
    let total = cards.len() as u32;
    let answers = roles::answers(&model, cards);
    rung_session::commands::role_answers(shared, doc, total, total, answers.shown).unwrap();
    document
        .roles()
        .finish("sample", None, answers.labelled as usize);
}

fn text_of(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|window| *window == needle)
        .count()
}

fn assert_pdf(saved: &Saved, name: &str) {
    assert_eq!(saved.file_name, name);
    assert!(saved.bytes.starts_with(b"%PDF-1."), "{name}");
    assert!(
        count(&saved.bytes, b"/FontFile2") >= 2,
        "{name} carries its fonts"
    );
    assert!(
        count(&saved.bytes, b"/ToUnicode") >= 2,
        "{name} has selectable text"
    );
    assert_eq!(count(&saved.bytes, b"/Image"), 0, "{name} has no pictures");
}

#[test]
fn every_kind_of_file_is_made_from_what_is_open() {
    let shared = Shared::default();
    let Ok(Opened::Document { document }) = held::open_file(
        &shared,
        &held_file("examples/motor_before.L5X", Some(1_795_000_000_000)),
    ) else {
        panic!()
    };
    let doc = document.id;
    label(&shared, doc);

    let html = save(&shared, Save::Document { id: doc }, &CLOCK).unwrap();
    assert_eq!(html.file_name, "motor_before.html");
    assert!(text_of(&html.bytes).contains("<html"));

    for paper in [Paper::A4, Paper::Letter] {
        let routine = save(
            &shared,
            Save::Routine {
                id: doc,
                routine: 2,
                uses: true,
                paper,
            },
            &CLOCK,
        )
        .unwrap();
        assert_eq!(routine.file_name, "motor_before_Motor_Control.pdf");
        assert_pdf(&routine, &routine.file_name.clone());
        let plain = save(
            &shared,
            Save::Routine {
                id: doc,
                routine: 2,
                uses: false,
                paper,
            },
            &CLOCK,
        )
        .unwrap();
        assert!(
            plain.bytes.len() < routine.bytes.len(),
            "cross-references add to a routine"
        );
        assert_pdf(
            &save(
                &shared,
                Save::Program {
                    id: doc,
                    uses: true,
                    paper,
                },
                &CLOCK,
            )
            .unwrap(),
            "motor_before.pdf",
        );
    }
    assert!(save(
        &shared,
        Save::Routine {
            id: doc,
            routine: 9_999,
            uses: false,
            paper: Paper::A4
        },
        &CLOCK
    )
    .is_err());

    for (table, word) in [
        (TableKind::Protection, "protection"),
        (TableKind::Tags, "tags"),
    ] {
        let csv = save(
            &shared,
            Save::Table {
                id: doc,
                table,
                format: TableFormat::Csv,
            },
            &CLOCK,
        )
        .unwrap();
        assert_eq!(csv.file_name, format!("motor_before_{word}.csv"));
        let text = text_of(&csv.bytes);
        assert!(text.starts_with("\u{feff}Tag,"), "{text}");
        assert!(text.ends_with("\r\n"));
        let xlsx = save(
            &shared,
            Save::Table {
                id: doc,
                table,
                format: TableFormat::Xlsx,
            },
            &CLOCK,
        )
        .unwrap();
        assert_eq!(xlsx.file_name, format!("motor_before_{word}.xlsx"));
        assert!(xlsx.bytes.starts_with(b"PK"));
    }
    let tags = save(
        &shared,
        Save::Table {
            id: doc,
            table: TableKind::Tags,
            format: TableFormat::Csv,
        },
        &CLOCK,
    )
    .unwrap();
    let tags = text_of(&tags.bytes);
    assert!(
        tags.lines()
            .any(|line| line.starts_with("Motor1_Run_Cmd,BOOL,Controller tag,")),
        "{tags}"
    );
    // The kind of a tag is written in the words the app has for it.
    let protection = save(
        &shared,
        Save::Table {
            id: doc,
            table: TableKind::Protection,
            format: TableFormat::Csv,
        },
        &CLOCK,
    )
    .unwrap();
    let protection = text_of(&protection.bytes);
    let view = session::document(&shared, doc).unwrap().roles_view();
    assert!(
        !view.rows.is_empty(),
        "the made-up model points something out in this file"
    );
    assert_eq!(protection.lines().count(), view.rows.len() + 1);
    for row in &view.rows {
        assert!(
            protection.contains(&format!("{},{},", row.name, row.label)),
            "{} in {protection}",
            row.name
        );
    }
}

#[test]
fn a_comparison_is_saved_as_a_page_and_as_a_report() {
    let shared = Shared::default();
    let before = held_file("examples/motor_before.L5X", None);
    let after = held_file("examples/motor_after.L5X", Some(1_795_000_000_000));
    let Ok(Opened::Comparison { comparison }) = held::compare_files(&shared, &before, &after)
    else {
        panic!()
    };
    let html = save(
        &shared,
        Save::Comparison {
            id: comparison.id,
            in_place: false,
            anyway: false,
        },
        &CLOCK,
    )
    .unwrap();
    assert_eq!(html.file_name, "motor_after_changes.html");
    for in_place in [false, true] {
        let report = save(
            &shared,
            Save::Report {
                id: comparison.id,
                in_place,
                anyway: false,
                paper: Paper::Letter,
            },
            &CLOCK,
        )
        .unwrap();
        assert_pdf(&report, "motor_after_changes.pdf");
        assert_eq!(
            report.bytes,
            save(
                &shared,
                Save::Report {
                    id: comparison.id,
                    in_place,
                    anyway: false,
                    paper: Paper::Letter
                },
                &CLOCK
            )
            .unwrap()
            .bytes
        );
    }
    assert!(save(
        &shared,
        Save::Report {
            id: comparison.id + 1,
            in_place: false,
            anyway: false,
            paper: Paper::A4
        },
        &CLOCK
    )
    .is_err());
}

/// What a comparison saved as a page or as a report says, as text.
fn said(shared: &Shared, id: u32, anyway: bool) -> (String, String) {
    let page = save(
        shared,
        Save::Comparison {
            id,
            in_place: false,
            anyway,
        },
        &CLOCK,
    )
    .unwrap();
    let comparison = session::comparison(shared, id).unwrap();
    let report = rung_session::report::document(
        &comparison,
        rung_render::DiffLayout::SideBySide,
        anyway,
        Paper::A4,
        &CLOCK,
    )
    .unwrap();
    (
        text_of(&page.bytes).to_string(),
        format!("{:?}", report.blocks),
    )
}

#[test]
fn what_is_saved_of_two_different_programs_lists_their_changes_only_when_asked() {
    let shared = Shared::default();
    let motor = held_file("examples/motor_before.L5X", None);
    let reclaim = held_file("web/sample/Reclaim_Line.L5X", None);
    let Ok(Opened::Comparison { comparison }) = held::compare_files(&shared, &motor, &reclaim)
    else {
        panic!()
    };
    let held_back = comparison
        .held_back
        .clone()
        .expect("two different programs with changes");
    // Held back, the changes are not sent to the page either: not listed,
    // not counted, not drawn, and not looked up for protective tags.
    assert!(comparison.changes.is_empty() && comparison.summary.is_empty());
    let commands = rung_session::commands::dispatch;
    let asked = serde_json::json!({ "comparison": comparison.id, "index": 0, "inPlace": false });
    assert!(commands(&shared, "change", &asked).unwrap().is_err());
    assert!(commands(&shared, "compare_roles", &asked).unwrap().is_err());
    let anyway = serde_json::json!({ "comparison": comparison.id, "index": 0, "inPlace": false, "anyway": true });
    assert!(commands(&shared, "change", &anyway).unwrap().is_ok());
    assert!(commands(&shared, "compare_roles", &anyway).unwrap().is_ok());
    let comparison = rung_session::commands::compare_anyway(&shared, comparison.id).unwrap();
    assert!(comparison.held_back.is_none() && !comparison.summary.is_empty());
    let first_change = comparison.changes[0].sentence.as_str();

    let (page, report) = said(&shared, comparison.id, false);
    for saved in [&page, &report] {
        assert!(saved.contains("Two different programs: "));
        assert!(
            saved.contains(&held_back),
            "the held-back sentence stands in for the list"
        );
        assert!(!saved.contains(first_change), "no change is listed");
        assert!(!saved.contains(&comparison.summary), "nor counted by kind");
    }
    let (page, report) = said(&shared, comparison.id, true);
    for saved in [&page, &report] {
        assert!(saved.contains("Two different programs: "));
        assert!(!saved.contains(&held_back));
        assert!(
            saved.contains(first_change),
            "asked for, the changes are listed"
        );
    }
}

/// Every piece of text on one page, in order, a space between.
fn words_on_paper_of(page: &[rung_pdf::flow::Placed]) -> String {
    fn gather(items: &[rung_pdf::paint::Item], out: &mut Vec<String>) {
        for item in items {
            match item {
                rung_pdf::paint::Item::Text { text, .. } => out.push(text.clone()),
                rung_pdf::paint::Item::Group { items, .. } => gather(items, out),
                rung_pdf::paint::Item::Shape { .. } => {}
            }
        }
    }
    let mut out = Vec::new();
    for placed in page {
        gather(&placed.items, &mut out);
    }
    out.join(" ")
}

/// Every piece of text a document puts on its pages, in order, a space between.
fn words_on_paper(document: &rung_pdf::Document) -> String {
    let pages = rung_pdf::flow::pages(document, rung_pdf::font::Fonts::shared());
    pages
        .iter()
        .map(|page| words_on_paper_of(page))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A sign as the report prints it.
fn printed_sign(sign: &str) -> &str {
    if sign == "-" {
        "\u{2212}"
    } else {
        sign
    }
}

fn spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_change_report_says_what_the_compare_view_says() {
    let shared = Shared::default();
    let before = held_file("examples/motor_before.L5X", None);
    let after = held_file("examples/motor_after.L5X", None);
    let Ok(Opened::Comparison { comparison }) = held::compare_files(&shared, &before, &after)
    else {
        panic!()
    };
    let comparison = session::comparison(&shared, comparison.id).unwrap();
    let view = comparison.view(false);
    assert!(view.changes.len() > 3 && !view.identity.is_empty());
    let report = rung_session::report::document(
        &comparison,
        rung_render::DiffLayout::SideBySide,
        false,
        Paper::A4,
        &CLOCK,
    )
    .unwrap();
    let paper = words_on_paper(&report);
    for said in [
        "Change report",
        "Before",
        "After",
        "motor_before.L5X",
        "motor_after.L5X",
        "Exported (in the file)",
        "2026-12-07 09:35 UTC-05:00",
    ] {
        assert!(paper.contains(said), "{said} is not in the report");
    }
    for line in view.identity.iter().chain([&view.summary]) {
        assert!(paper.contains(&spaced(line)), "{line} is not in the report");
    }
    for change in &view.changes {
        assert!(
            paper.contains(&spaced(&change.sentence)),
            "{} is not in the report",
            change.sentence
        );
    }
    // The changes are numbered from one, each with its sign.
    let first = format!(
        "1. {} {}",
        printed_sign(&view.changes[0].sign),
        spaced(&view.changes[0].sentence)
    );
    assert!(paper.contains(&first), "{first} is not in the report");
    // A changed rung is drawn with its tags, the added ones with their sign.
    assert!(
        paper.contains("Motor1_Run") && paper.contains(" + "),
        "{paper}"
    );
}

#[test]
fn the_first_change_begins_on_the_first_page_when_it_fits() {
    let shared = Shared::default();
    let before = held_file("examples/motor_before.L5X", None);
    let after = held_file("examples/motor_after.L5X", None);
    let Ok(Opened::Comparison { comparison }) = held::compare_files(&shared, &before, &after)
    else {
        panic!()
    };
    let comparison = session::comparison(&shared, comparison.id).unwrap();
    let view = comparison.view(false);
    let first = format!(
        "1. {} {}",
        printed_sign(&view.changes[0].sign),
        spaced(&view.changes[0].sentence)
    );
    for paper in [Paper::A4, Paper::Letter] {
        let report = rung_session::report::document(
            &comparison,
            rung_render::DiffLayout::SideBySide,
            false,
            paper,
            &CLOCK,
        )
        .unwrap();
        let pages = rung_pdf::flow::pages(&report, rung_pdf::font::Fonts::shared());
        let first_page = words_on_paper_of(&pages[0]);
        // The change is two wide rungs, old above new: its sentence and
        // the old rung fit under the summary, and the new rung goes over
        // the page.
        assert!(
            first_page.contains(&first),
            "{paper:?}: the first change is not on the first page: {first_page}"
        );
        assert!(
            first_page.contains("Start_PB"),
            "{paper:?}: the old rung is not under the change's sentence"
        );
        assert!(
            words_on_paper_of(&pages[1]).contains("Start_PB"),
            "{paper:?}: the new rung is not over the page"
        );
    }
}

#[test]
fn a_printed_routine_has_its_rungs_and_where_its_tags_are_used() {
    let shared = Shared::default();
    let Ok(Opened::Document { document }) =
        held::open_file(&shared, &held_file("examples/motor_before.L5X", None))
    else {
        panic!()
    };
    let document = session::document(&shared, document.id).unwrap();
    let print = |uses| {
        words_on_paper(
            &rung_session::print::document(
                &document,
                rung_session::print::Which::One(2),
                uses,
                Paper::A4,
                &CLOCK,
            )
            .unwrap(),
        )
    };
    let (plain, with_uses) = (print(false), print(true));
    for said in [
        "Motor_Control",
        "motor_before.L5X",
        "Start_PB",
        "Motor1_Run",
        "Page 1 of",
    ] {
        assert!(plain.contains(said), "{said} is not on the page");
    }
    assert!(!plain.contains("Also written in"));
    for said in [
        "Also written in",
        "Also read in",
        "Start pushbutton, momentary",
        "BOOL",
    ] {
        assert!(with_uses.contains(said), "{said} is not on the page");
    }
    let whole = words_on_paper(
        &rung_session::print::document(
            &document,
            rung_session::print::Which::All,
            false,
            Paper::A4,
            &CLOCK,
        )
        .unwrap(),
    );
    for item in document.project.routines() {
        assert!(
            whole.contains(&item.routine.name),
            "{} is not printed",
            item.routine.name
        );
    }
}

/// The motor program with one rung of more instructions than are drawn.
fn held_with_a_huge_rung() -> HeldFile {
    let mut file = held_file("examples/motor_before.L5X", None);
    let text = String::from_utf8(file.bytes).unwrap();
    let huge = format!(
        "{}OTL(Latched);",
        "XIC(Trip)".repeat(rung_render::layout::MAX_DRAWN_NODES + 1_000)
    );
    assert!(text.contains("XIC(Trip)OTL(Latched);"));
    file.bytes = text.replace("XIC(Trip)OTL(Latched);", &huge).into_bytes();
    file
}

#[test]
fn a_rung_too_large_to_draw_is_printed_as_a_notice_and_its_whole_text_form() {
    let shared = Shared::default();
    let Ok(Opened::Document { document }) = held::open_file(&shared, &held_with_a_huge_rung())
    else {
        panic!()
    };
    let document = session::document(&shared, document.id).unwrap();
    let printed = rung_session::print::document(
        &document,
        rung_session::print::Which::All,
        false,
        Paper::A4,
        &CLOCK,
    )
    .unwrap();
    let paper: String = words_on_paper(&printed).split_whitespace().collect();
    assert!(
        paper.contains(&rung_render::TOO_LARGE.replace(' ', "")),
        "the page says why the rung is not drawn"
    );
    // All of it, but for an instruction a page's footer falls in the middle of.
    let instructions = paper.matches("XIC(Trip)").count();
    assert!(
        instructions > rung_render::layout::MAX_DRAWN_NODES + 900,
        "{instructions} of the rung's instructions are on paper"
    );
    // The other rungs are drawn as ever.
    assert!(paper.contains("Motor1_Run"));
}

#[test]
fn a_changed_rung_too_large_to_draw_is_in_the_report_as_text_before_and_after() {
    let shared = Shared::default();
    let Ok(Opened::Comparison { comparison }) = held::compare_files(
        &shared,
        &held_file("examples/motor_before.L5X", None),
        &held_with_a_huge_rung(),
    ) else {
        panic!()
    };
    let comparison = session::comparison(&shared, comparison.id).unwrap();
    let report = rung_session::report::document(
        &comparison,
        rung_render::DiffLayout::SideBySide,
        true,
        Paper::A4,
        &CLOCK,
    )
    .unwrap();
    let paper: String = words_on_paper(&report).split_whitespace().collect();
    assert!(paper.contains(&rung_render::TOO_LARGE.replace(' ', "")));
    assert!(
        paper.matches("XIC(Trip)").count() > rung_render::layout::MAX_DRAWN_NODES + 900,
        "the whole new rung is in the report"
    );
}

#[test]
fn the_page_asks_in_its_own_words() {
    let what: Save = serde_json::from_str(
        r#"{"kind":"report","id":3,"inPlace":true,"anyway":true,"paper":"a4"}"#,
    )
    .unwrap();
    assert_eq!(
        what,
        Save::Report {
            id: 3,
            in_place: true,
            anyway: true,
            paper: Paper::A4
        }
    );
    let what: Save =
        serde_json::from_str(r#"{"kind":"report","id":3,"inPlace":true,"paper":"letter"}"#)
            .unwrap();
    assert_eq!(
        what,
        Save::Report {
            id: 3,
            in_place: true,
            anyway: false,
            paper: Paper::Letter
        }
    );
    let what: Save =
        serde_json::from_str(r#"{"kind":"table","id":1,"table":"protection","format":"xlsx"}"#)
            .unwrap();
    assert_eq!(
        what,
        Save::Table {
            id: 1,
            table: TableKind::Protection,
            format: TableFormat::Xlsx
        }
    );
    let what: Save =
        serde_json::from_str(r#"{"kind":"routine","id":1,"routine":4,"uses":false,"paper":"a4"}"#)
            .unwrap();
    assert_eq!(
        what,
        Save::Routine {
            id: 1,
            routine: 4,
            uses: false,
            paper: Paper::A4
        }
    );
}

/// A host that asks where to save before the file is made is told the
/// name the file will have, for every kind of file.
#[test]
fn the_name_is_known_before_the_file_is_made() {
    use rung_session::save::file_name;
    let shared = Shared::default();
    let before = held_file("examples/motor_before.L5X", None);
    let after = held_file("examples/motor_after.L5X", None);
    let Ok(Opened::Document { document }) = held::open_file(&shared, &before) else {
        panic!()
    };
    let Ok(Opened::Comparison { comparison }) = held::compare_files(&shared, &before, &after)
    else {
        panic!()
    };
    let (doc, cmp, paper) = (document.id, comparison.id, Paper::A4);
    let kinds = [
        Save::Document { id: doc },
        Save::Comparison {
            id: cmp,
            in_place: false,
            anyway: false,
        },
        Save::Report {
            id: cmp,
            in_place: true,
            anyway: false,
            paper,
        },
        Save::Routine {
            id: doc,
            routine: 2,
            uses: false,
            paper,
        },
        Save::Program {
            id: doc,
            uses: false,
            paper,
        },
        Save::Table {
            id: doc,
            table: TableKind::Tags,
            format: TableFormat::Csv,
        },
        Save::Table {
            id: doc,
            table: TableKind::Protection,
            format: TableFormat::Xlsx,
        },
    ];
    for what in kinds {
        assert_eq!(
            file_name(&shared, what).unwrap(),
            save(&shared, what, &CLOCK).unwrap().file_name,
            "{what:?}"
        );
    }
    assert_eq!(
        file_name(&shared, Save::Document { id: doc + 100 }).unwrap_err(),
        "That file is no longer open."
    );
    assert_eq!(
        file_name(
            &shared,
            Save::Report {
                id: cmp + 100,
                in_place: false,
                anyway: false,
                paper
            }
        )
        .unwrap_err(),
        "That comparison is no longer open."
    );
}
