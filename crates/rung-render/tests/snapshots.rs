//! The drawings, pinned. Each output is compared with a file in
//! `tests/snapshots/`; see `common::snapshot`.

mod common;

use common::*;
use rung_model::Convention;
use rung_render::*;

fn rockwell(charset: Charset) -> TextOptions {
    TextOptions {
        charset,
        convention: Convention::Rockwell,
        ..TextOptions::default()
    }
}

fn siemens(charset: Charset) -> TextOptions {
    TextOptions {
        charset,
        convention: Convention::Siemens,
        ..TextOptions::default()
    }
}

#[test]
fn rockwell_routine_in_the_terminal() {
    let project = rockwell_project();
    let routine = &project.controller.programs[1].routines[0];
    snapshot(
        "rockwell_routine.unicode.txt",
        &routine_text(routine, &rockwell(Charset::Unicode)),
    );
    snapshot(
        "rockwell_routine.ascii.txt",
        &routine_text(routine, &rockwell(Charset::Ascii)),
    );
}

#[test]
fn rockwell_boxes_and_inline_symbols_in_the_terminal() {
    let rung = rung_model::Rung::ladder(
        3,
        rung_model::Node::series(vec![
            ons("Start_ONS"),
            boxed("GRT", &["Tank_Level", "80.5"]),
            rung_model::Node::parallel(vec![
                boxed("MOVE", &["Speed_SP", "Drive.Ref"]),
                otu("Idle"),
                boxed("Valve_2Pos", &["XV101", "XV101_Cmd", "XV101_Out"]),
            ]),
        ]),
    );
    snapshot(
        "rockwell_boxes.unicode.txt",
        &rung_text(&rung, &[], &rockwell(Charset::Unicode)),
    );
    snapshot(
        "rockwell_boxes.ascii.txt",
        &rung_text(&rung, &[], &rockwell(Charset::Ascii)),
    );
    snapshot(
        "rockwell_boxes.svg",
        &rung_svg(
            &rung,
            &[],
            &SvgOptions {
                convention: Convention::Rockwell,
                ..SvgOptions::default()
            },
        ),
    );
}

#[test]
fn siemens_block_in_the_terminal() {
    let project = siemens_project();
    let routine = &project.controller.programs[0].routines[0];
    snapshot(
        "siemens_block.unicode.txt",
        &routine_text(routine, &siemens(Charset::Unicode)),
    );
    snapshot(
        "siemens_block.ascii.txt",
        &routine_text(routine, &siemens(Charset::Ascii)),
    );
}

#[test]
fn iec_network_in_the_terminal_and_as_svg() {
    let options = TextOptions {
        convention: Convention::Iec,
        ..TextOptions::default()
    };
    snapshot(
        "iec_network.unicode.txt",
        &rung_text(&iec_rung(), &[], &options),
    );
    let svg = SvgOptions {
        theme: Theme::Light,
        convention: Convention::Iec,
        ..SvgOptions::default()
    };
    snapshot("iec_network.svg", &rung_svg(&iec_rung(), &[], &svg));
}

#[test]
fn routines_that_are_text_or_opaque() {
    let project = rockwell_project();
    let routines = &project.controller.programs[1].routines;
    let mut out = String::new();
    for routine in &routines[1..] {
        out.push_str(&format!("== {}\n", routine.name));
        out.push_str(&routine_text(routine, &rockwell(Charset::Unicode)));
    }
    snapshot("rockwell_text_and_opaque.txt", &out);
}

#[test]
fn changes_in_the_terminal() {
    let changes = [
        change_replaced(),
        change_added(),
        change_branch(),
        change_lines(),
        change_rename(),
    ];
    for (layout, name) in [
        (DiffLayout::SideBySide, "side"),
        (DiffLayout::InPlace, "inplace"),
    ] {
        for (charset, set) in [(Charset::Unicode, "unicode"), (Charset::Ascii, "ascii")] {
            let options = TextOptions {
                layout,
                ..rockwell(charset)
            };
            let out: Vec<String> = changes
                .iter()
                .map(|change| change_text(change, &options))
                .collect();
            snapshot(&format!("changes_{name}.{set}.txt"), &out.join("\n"));
        }
    }
}

#[test]
fn changes_in_colour() {
    let options = TextOptions {
        color: true,
        layout: DiffLayout::InPlace,
        ..rockwell(Charset::Unicode)
    };
    snapshot(
        "change_inplace.colour.txt",
        &change_text(&change_replaced(), &options),
    );
}

#[test]
fn rungs_as_svg() {
    let rungs = interlock_rungs();
    let options = SvgOptions {
        convention: Convention::Rockwell,
        ..SvgOptions::default()
    };
    snapshot("rockwell_rung_12.svg", &rung_svg(&rungs[0], &[], &options));
    snapshot("rockwell_rung_14.svg", &rung_svg(&rungs[2], &[], &options));
    let siemens = SvgOptions {
        theme: Theme::Light,
        convention: Convention::Siemens,
        ..SvgOptions::default()
    };
    for rung in siemens_rungs() {
        snapshot(
            &format!("siemens_network_{}.svg", rung.number),
            &rung_svg(&rung, &[], &siemens),
        );
    }
}

#[test]
fn changes_as_svg() {
    for (layout, name) in [
        (DiffLayout::SideBySide, "side"),
        (DiffLayout::InPlace, "inplace"),
    ] {
        let options = SvgOptions {
            theme: Theme::Dark,
            convention: Convention::Rockwell,
            layout,
        };
        snapshot(
            &format!("change_replaced.{name}.svg"),
            &change_svg(&change_replaced(), &options),
        );
        snapshot(
            &format!("change_branch.{name}.svg"),
            &change_svg(&change_branch(), &options),
        );
    }
    let options = SvgOptions {
        convention: Convention::Rockwell,
        ..SvgOptions::default()
    };
    snapshot("change_lines.svg", &change_svg(&change_lines(), &options));
}

#[test]
fn whole_pages() {
    snapshot(
        "project.html",
        &project_html(&rockwell_project(), &HtmlOptions::default()),
    );
    snapshot(
        "project_siemens.html",
        &project_html(&siemens_project(), &HtmlOptions::default()),
    );
    let (old, new, diff) = rockwell_diff();
    snapshot(
        "diff.html",
        &diff_html(&old, &new, &diff, &HtmlOptions::default()),
    );
}
