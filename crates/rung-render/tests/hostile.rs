//! What every output must hold whatever the file said: nothing from the
//! file runs, moves the cursor or breaks the markup, and no tree makes the
//! renderer panic.

mod common;

use common::*;
use rung_diff::{
    Change, ChangeKind, MarkState, NodeMark, ProjectDiff, RungPair, RungSide, Side, DIFF_VERSION,
};
use rung_model::*;
use rung_render::*;
use rung_safe::xml::{parse, XmlLimits};

const ATTACK: &str = "<script>alert(1)</script><img src=x onerror=alert(2)>\u{1b}]52;c;AAAA\u{7}\u{1b}[2J\" onload=\"x' style='y</title></style></svg>\u{202e}]]>&#x41;&amp;";

fn hostile_instruction(mnemonic: &str, symbol: Symbol) -> Node {
    Instruction::new(mnemonic)
        .with_symbol(symbol)
        .with_instance(ATTACK)
        .operand(ATTACK)
        .with_operand(Operand::input(ATTACK, ATTACK).with_negated(true))
        .with_operand(Operand::output(ATTACK, ATTACK).with_kind(OperandKind::Name))
        .with_operand(Operand::power(
            ATTACK,
            Instruction::new(ATTACK).operand(ATTACK).into(),
        ))
        .with_operand(Operand::positional(ATTACK).with_kind(OperandKind::Expression))
        .into()
}

fn hostile_rungs() -> Vec<Rung> {
    let tree = Node::series(vec![
        hostile_instruction(ATTACK, Symbol::NO_CONTACT),
        Node::parallel(vec![
            hostile_instruction(ATTACK, Symbol::Box),
            hostile_instruction(ATTACK, Symbol::Inline),
            hostile_instruction(ATTACK, Symbol::Jump),
            hostile_instruction(ATTACK, Symbol::Label),
        ]),
        hostile_instruction(ATTACK, Symbol::SET_COIL),
    ]);
    let mut ladder = Rung::ladder(0, tree)
        .with_comment(ATTACK)
        .with_title(ATTACK);
    ladder.label = Some(ATTACK.into());
    ladder.edit_state = Some(ATTACK.into());
    let text = Rung {
        number: 1,
        content: RungContent::Text {
            language: Language::Other(ATTACK.into()),
            lines: vec![ATTACK.into()],
        },
        ..Rung::default()
    };
    let opaque = Rung::opaque(
        2,
        OpaqueBlock::new(ATTACK, OpaqueReason::Unrecognised, ATTACK),
    );
    vec![ladder, text, opaque]
}

fn hostile_project() -> Project {
    let mut project = Project::default();
    project.source.file_name = Some(ATTACK.into());
    project.source.software = Some(ATTACK.into());
    project.source.software_version = Some(ATTACK.into());
    project.source.format = SourceFormat::Other(ATTACK.into());
    project.controller.name = ATTACK.into();
    project.controller.processor = Some(ATTACK.into());
    let mut tag = Tag::new(ATTACK, ATTACK).with_description(ATTACK);
    tag.dimensions = Some(ATTACK.into());
    tag.members.push(Tag::new(ATTACK, ATTACK));
    project.controller.tags.push(tag.clone());
    project.controller.data_types.push(DataType {
        name: ATTACK.into(),
        members: vec![tag.clone()],
        ..DataType::default()
    });
    let mut program = Program::new(ATTACK);
    program.tags.push(tag.clone());
    let mut routine = Routine::ladder(ATTACK, hostile_rungs());
    routine.description = Some(ATTACK.into());
    program.routines.push(routine);
    program
        .routines
        .push(Routine::structured_text(ATTACK, ATTACK));
    program.routines.push(Routine::opaque(
        ATTACK,
        Language::Other(ATTACK.into()),
        OpaqueBlock::new(ATTACK, OpaqueReason::Protected, ATTACK),
    ));
    project.controller.programs.push(program);
    let mut add_on = AddOn {
        name: ATTACK.into(),
        ..AddOn::default()
    };
    add_on.parameters.push(tag);
    add_on
        .routines
        .push(Routine::ladder(ATTACK, hostile_rungs()));
    project.controller.add_ons.push(add_on);
    project.controller.tasks.push(Task {
        name: ATTACK.into(),
        programs: vec![ATTACK.into()],
        ..Task::default()
    });
    project.diagnose(Diagnostic::error(
        ATTACK,
        Location::routine(ATTACK, ATTACK).with_detail(ATTACK),
        ATTACK,
    ));
    project
}

fn hostile_change() -> Change {
    let rungs = hostile_rungs();
    let side = |rung: &Rung, state| {
        Some(RungSide {
            rung: rung.clone(),
            marks: vec![NodeMark {
                path: vec![1],
                state,
            }],
        })
    };
    let mut change = change_lines();
    change.id = ATTACK.into();
    change.sentence = ATTACK.into();
    change.terms = vec![ATTACK.into(), ATTACK.into()];
    change.location = Location::routine(ATTACK, ATTACK).with_detail(ATTACK);
    for pair in &mut change.lines {
        for line in [&mut pair.old, &mut pair.new].into_iter().flatten() {
            line.text = ATTACK.into();
        }
    }
    change.rungs = vec![
        RungPair {
            kind: ChangeKind::Changed,
            old: side(&rungs[0], MarkState::Removed),
            new: side(&rungs[0], MarkState::Added),
        },
        RungPair {
            kind: ChangeKind::Changed,
            old: side(&rungs[1], MarkState::Changed),
            new: side(&rungs[2], MarkState::Changed),
        },
        RungPair {
            kind: ChangeKind::Removed,
            old: side(&rungs[0], MarkState::Removed),
            new: None,
        },
        RungPair {
            kind: ChangeKind::Moved,
            old: side(&rungs[0], MarkState::Changed),
            new: side(&rungs[0], MarkState::Changed),
        },
        RungPair {
            kind: ChangeKind::Added,
            old: None,
            new: None,
        },
    ];
    change
}

fn hostile_diff() -> (Project, ProjectDiff) {
    let project = hostile_project();
    let diff = ProjectDiff {
        version: DIFF_VERSION,
        old: Side::of(&project),
        new: Side::of(&project),
        identical: false,
        changes: vec![hostile_change(), change_replaced()],
        unchanged_rungs: 3,
        not_compared: 0,
        verdict: None,
        order: None,
    };
    (project, diff)
}

fn conventions() -> [Convention; 3] {
    [Convention::Rockwell, Convention::Iec, Convention::Siemens]
}

/// The tags an SVG from this crate may contain.
const SVG_ELEMENTS: [&str; 8] = [
    "svg", "g", "path", "rect", "circle", "text", "title", "style",
];

fn assert_safe_svg(svg: &str) {
    let document = parse(svg, &XmlLimits::default())
        .unwrap_or_else(|error| panic!("not well formed: {error}\n{svg}"));
    for node in document.descendants().filter(|node| node.is_element()) {
        let name = node.tag_name().name();
        assert!(SVG_ELEMENTS.contains(&name), "unexpected element <{name}>");
        for attribute in node.attributes() {
            let key = attribute.name();
            assert!(!key.starts_with("on"), "event attribute {key}");
            assert!(key != "href" && key != "src", "reference attribute {key}");
            if key == "style" {
                panic!("style attribute built at run time");
            }
            if key == "class" || key == "d" || key == "transform" {
                assert!(!attribute.value().contains("alert"), "file text in {key}");
            }
        }
        if name == "style" {
            let css = node.text().unwrap_or("");
            assert!(!css.contains("alert") && !css.contains("url(") && !css.contains("@import"));
        }
    }
}

/// Everything in an HTML page that is markup rather than escaped text.
fn assert_safe_html(page: &str) {
    assert!(page.starts_with("<!doctype html>"));
    assert_eq!(page.matches("Content-Security-Policy").count(), 1);
    assert!(page.contains("content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'\""));
    let lower = page.to_lowercase();
    for banned in [
        "<script",
        "<iframe",
        "<object",
        "<embed",
        "<link",
        "<img",
        "<form",
        "<base",
        "javascript:",
        "http://",
        "https://",
        "@import",
        "url(",
        "<foreignobject",
    ] {
        assert!(!lower.contains(banned), "page contains {banned}");
    }
    assert!(!page.contains('\u{1b}') && !page.contains('\u{7}') && !page.contains('\u{202e}'));
    // No tag in the page carries an event handler or a style attribute.
    // Attribute values are dropped first: escaping leaves no quote inside one,
    // so what is left of a tag is its name and its attribute names.
    for tag in page.split('<').skip(1) {
        let tag = tag.split('>').next().unwrap_or("");
        let names: String = tag.split('"').step_by(2).collect();
        assert!(!names.contains(" on"), "handler in <{tag}>");
        assert!(!names.contains(" style"), "style attribute in <{tag}>");
        assert!(
            !names.contains(" href") || names.starts_with("a "),
            "link outside the navigation in <{tag}>"
        );
    }
    for link in page.split("href=\"").skip(1) {
        assert!(link.starts_with('#'), "a link that leaves the page");
    }
    // Exactly one style element and it closes once.
    assert_eq!(page.matches("<style>").count(), 1);
    assert_eq!(page.matches("</style>").count(), 1);
    assert_eq!(
        page.matches("</title>").count(),
        page.matches("<title>").count()
    );
}

#[test]
fn terminal_output_carries_nothing_but_text() {
    let project = hostile_project();
    let change = hostile_change();
    for convention in conventions() {
        for charset in [Charset::Unicode, Charset::Ascii] {
            for layout in [DiffLayout::SideBySide, DiffLayout::InPlace] {
                for width in [None, Some(40)] {
                    let options = TextOptions {
                        charset,
                        color: false,
                        width,
                        convention,
                        layout,
                    };
                    let mut out = String::new();
                    for item in project.routines() {
                        out.push_str(&routine_text(item.routine, &options));
                    }
                    out.push_str(&change_text(&change, &options));
                    assert!(out.ends_with('\n'));
                    assert!(out.chars().all(|c| c == '\n' || !c.is_control()), "{out:?}");
                    assert!(!out.contains('\u{202e}'));
                    assert!(out.lines().all(|line| !line.ends_with(' ')));
                }
            }
        }
    }
}

#[test]
fn colour_adds_only_whole_sgr_sequences() {
    let options = TextOptions {
        color: true,
        layout: DiffLayout::InPlace,
        convention: Convention::Rockwell,
        ..TextOptions::default()
    };
    let out = change_text(&hostile_change(), &options) + &change_text(&change_branch(), &options);
    assert!(out.contains("\u{1b}[32m") && out.contains("\u{1b}[31m") && out.contains("\u{1b}[33m"));
    let mut rest = out.as_str();
    while let Some(at) = rest.find('\u{1b}') {
        let tail = &rest[at + 1..];
        let end = tail.find('m').expect("unterminated sequence");
        let body = &tail[..end];
        assert!(body.starts_with('['), "{body:?}");
        assert!(
            ["[0", "[2", "[31", "[32", "[33", "[34"].contains(&body),
            "{body:?}"
        );
        rest = &tail[end..];
    }
    // The same text without colour is the same text.
    let plain = TextOptions {
        color: false,
        ..options
    };
    let stripped: String = {
        let mut text = String::new();
        let mut skipping = false;
        for c in out.chars() {
            match (skipping, c) {
                (false, '\u{1b}') => skipping = true,
                (true, 'm') => skipping = false,
                (false, c) => text.push(c),
                _ => {}
            }
        }
        text
    };
    let without: String =
        change_text(&hostile_change(), &plain) + &change_text(&change_branch(), &plain);
    let squeeze = |text: &str| {
        text.lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(squeeze(&stripped), squeeze(&without));
}

#[test]
fn ascii_drawing_is_ascii_when_the_file_is() {
    let project = rockwell_project();
    let options = TextOptions {
        charset: Charset::Ascii,
        convention: Convention::Rockwell,
        ..TextOptions::default()
    };
    for item in project.routines() {
        let out = routine_text(item.routine, &options);
        assert!(out.is_ascii(), "{}", item.routine.name);
    }
    for layout in [DiffLayout::SideBySide, DiffLayout::InPlace] {
        let options = TextOptions {
            layout,
            ..options.clone()
        };
        for change in [
            change_replaced(),
            change_added(),
            change_branch(),
            change_lines(),
            change_rename(),
        ] {
            assert!(change_text(&change, &options).is_ascii());
        }
    }
    let siemens = TextOptions {
        charset: Charset::Ascii,
        convention: Convention::Siemens,
        ..TextOptions::default()
    };
    assert!(routine_text(
        &siemens_project().controller.programs[0].routines[0],
        &siemens
    )
    .is_ascii());
}

#[test]
fn a_width_is_kept_when_the_elements_fit_it() {
    let project = rockwell_project();
    let options = TextOptions {
        width: Some(60),
        convention: Convention::Rockwell,
        ..TextOptions::default()
    };
    let out = routine_text(&project.controller.programs[1].routines[0], &options);
    for line in out
        .lines()
        .filter(|line| !line.trim_start().starts_with('┆'))
    {
        assert!(line.chars().count() <= 60, "{line}");
    }
    // Nothing is lost by cutting: every operand is still there.
    for tag in [
        "M201_Start_Req",
        "M201_Run_Permit",
        "R201_Trip_Reset",
        "XV2016_FB_Alarm",
    ] {
        assert!(out.contains(tag), "{tag}");
    }
}

#[test]
fn svg_is_well_formed_and_holds_only_drawing_elements() {
    for convention in conventions() {
        for theme in [Theme::Dark, Theme::Light, Theme::HighContrast] {
            let options = SvgOptions {
                theme,
                convention,
                layout: DiffLayout::SideBySide,
            };
            for rung in hostile_rungs()
                .iter()
                .chain(&interlock_rungs())
                .chain(&siemens_rungs())
            {
                assert_safe_svg(&rung_svg(rung, &[], &options));
            }
            for layout in [DiffLayout::SideBySide, DiffLayout::InPlace] {
                let options = SvgOptions {
                    layout,
                    ..options.clone()
                };
                for change in [
                    hostile_change(),
                    change_replaced(),
                    change_added(),
                    change_branch(),
                    change_lines(),
                    change_rename(),
                ] {
                    assert_safe_svg(&change_svg(&change, &options));
                }
            }
        }
    }
}

#[test]
fn svg_carries_the_hooks_an_app_needs() {
    let rung = &interlock_rungs()[0];
    let svg = rung_svg(
        rung,
        &[],
        &SvgOptions {
            convention: Convention::Rockwell,
            ..SvgOptions::default()
        },
    );
    assert!(svg.contains("data-rung=\"12\""));
    assert!(svg.contains("data-tag=\"M201_Start_Req\""));
    assert!(svg.contains("data-mnemonic=\"XIC\""));
    assert!(svg.contains("data-help=\"Examine if closed. Passes when the tag is on.\""));
    assert!(svg.contains("<title>XIO: Examine if open. Passes when the tag is off.</title>"));
    assert!(svg.contains("data-path=\"1.1\""));
    // Colours come from variables, with the theme as the fallback.
    assert!(svg.contains("var(--rung-wire,#c5c5c5)"));
    assert!(!svg.contains("stroke=\"#"));
    // A literal is not offered as a tag.
    let timer = rung_svg(
        &interlock_rungs()[2],
        &[],
        &SvgOptions {
            convention: Convention::Rockwell,
            ..SvgOptions::default()
        },
    );
    assert!(timer.contains("data-tag=\"R201_HiHi_Dly\""));
    assert!(!timer.contains("data-tag=\"2000\""));
}

#[test]
fn a_change_is_marked_by_sign_and_line_style_not_only_colour() {
    let options = SvgOptions {
        convention: Convention::Rockwell,
        ..SvgOptions::default()
    };
    let svg = change_svg(&change_replaced(), &options);
    assert!(svg.contains("class=\"rg-el rg-del\"") && svg.contains("class=\"rg-el rg-add\""));
    assert!(svg.contains("data-state=\"removed\"") && svg.contains("data-state=\"added\""));
    assert!(svg.contains(">\u{2212}</text>") && svg.contains(">+</text>"));
    assert!(svg.contains("(removed)</title>") && svg.contains("(added)</title>"));
    let css = standalone_css(Theme::Dark);
    assert!(css.contains(".rg-del .rg-w") && css.contains("stroke-dasharray:4 3"));
    assert!(css.contains(".rg-add .rg-w") && css.contains("stroke-width:2.4"));

    let text = change_text(
        &change_replaced(),
        &TextOptions {
            convention: Convention::Rockwell,
            ..TextOptions::default()
        },
    );
    assert!(text.contains("- R201_Steam_Trip") && text.contains("+ TON"));
    assert!(text.contains('╌') && text.contains('━'));
    let ascii = change_text(
        &change_replaced(),
        &TextOptions {
            charset: Charset::Ascii,
            convention: Convention::Rockwell,
            ..TextOptions::default()
        },
    );
    assert!(ascii.contains("....") && ascii.contains("=|"));
}

#[test]
fn a_pair_is_drawn_without_the_sentence_in_both_layouts() {
    let change = change_replaced();
    let pair = &change.rungs[0];
    let side = SvgOptions {
        convention: Convention::Rockwell,
        ..SvgOptions::default()
    };
    let svg = pair_svg(pair, &side);
    assert_safe_svg(&svg);
    assert!(svg.contains(">Before</text>") && svg.contains(">After</text>"));
    assert!(svg.contains("data-state=\"removed\"") && svg.contains("data-state=\"added\""));
    assert!(
        !svg.contains("was replaced by"),
        "the sentence belongs to the caller"
    );
    let in_place = SvgOptions {
        layout: DiffLayout::InPlace,
        ..side
    };
    let svg = pair_svg(pair, &in_place);
    assert_safe_svg(&svg);
    assert!(!svg.contains(">Before</text>"));
    assert!(svg.contains("data-state=\"removed\"") && svg.contains("data-state=\"added\""));
}

#[test]
fn a_pair_too_wide_for_the_page_goes_old_above_new() {
    let options = SvgOptions {
        convention: Convention::Rockwell,
        ..SvgOptions::default()
    };
    let width = |svg: &str| -> usize {
        let start = svg.find("width=\"").unwrap() + 7;
        svg[start..start + svg[start..].find('"').unwrap()]
            .parse()
            .unwrap()
    };
    let narrow = pair_svg(&change_replaced().rungs[0], &options);
    let wide = pair_svg(&change_branch().rungs[0], &options);
    assert!(wide.contains(">Before</text>") && wide.contains(">After</text>"));
    assert!(width(&narrow) > 800, "a narrow pair stays side by side");
    assert!(
        width(&wide) < width(&narrow),
        "a wide pair is stacked, so it is no wider than one side"
    );
}

#[test]
fn pages_are_inert_whatever_the_file_says() {
    let (project, diff) = hostile_diff();
    for theme in [
        None,
        Some(Theme::Dark),
        Some(Theme::Light),
        Some(Theme::HighContrast),
    ] {
        for layout in [DiffLayout::SideBySide, DiffLayout::InPlace] {
            let options = HtmlOptions {
                theme,
                layout,
                title: Some(ATTACK.into()),
                anyway: false,
            };
            assert_safe_html(&project_html(&project, &options));
            assert_safe_html(&diff_html(&project, &project, &diff, &options));
        }
    }
    let page = project_html(&project, &HtmlOptions::default());
    assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
}

#[test]
fn the_diff_page_holds_both_layouts_and_starts_on_the_one_asked_for() {
    let (old, new, diff) = rockwell_diff();
    let side = diff_html(&old, &new, &diff, &HtmlOptions::default());
    assert!(side.contains("id=\"rung-side\" aria-label=\"Side by side\" checked>"));
    assert!(side.contains("id=\"rung-in\" aria-label=\"In place\">"));
    assert!(side.contains("v-side") && side.contains("v-in"));
    assert!(side
        .contains("#rung-side:checked~.page .v-in,#rung-in:checked~.page .v-side{display:none}"));
    let in_place = diff_html(
        &old,
        &new,
        &diff,
        &HtmlOptions {
            layout: DiffLayout::InPlace,
            ..HtmlOptions::default()
        },
    );
    assert!(in_place.contains("id=\"rung-in\" aria-label=\"In place\" checked>"));
    // The sentence list is the navigation; each entry points at its change.
    for change in &diff.changes {
        assert!(side.contains(&format!("href=\"#{}\"", change.id)));
        assert!(side.contains(&format!("<article class=\"chg\" id=\"{}\">", change.id)));
        assert!(side.contains(&change.sentence));
    }
    assert!(side.contains("Left out: 636 tag values, 4 timestamps."));
    assert!(side.contains("5 changes: 1 added, 3 changed, 1 renamed. 9 rungs unchanged."));
    assert!(
        side.contains(&diff.old.fingerprint.to_string())
            && side.contains(&diff.new.fingerprint.to_string())
    );
}

#[test]
fn pages_follow_the_system_theme_unless_one_is_fixed_and_print_light() {
    let project = rockwell_project();
    let auto = project_html(&project, &HtmlOptions::default());
    assert!(auto.contains("@media (prefers-color-scheme:dark)"));
    assert!(auto.contains("@media print{:root{color-scheme:light;"));
    assert!(auto.contains("break-inside:avoid"));
    let dark = project_html(
        &project,
        &HtmlOptions {
            theme: Some(Theme::Dark),
            ..HtmlOptions::default()
        },
    );
    assert!(!dark.contains("prefers-color-scheme"));
    assert!(dark.contains(":root{color-scheme:dark;--rung-bg:#1f1f1f;"));
}

#[test]
fn the_project_page_states_what_was_not_read() {
    let page = project_html(&rockwell_project(), &HtmlOptions::default());
    assert!(page.contains("What the reader could not fully read"));
    assert!(page.contains("Function block diagrams are not drawn yet."));
    assert!(page.contains("is protected by its author and stays closed."));
    assert!(page.contains("Controller Organizer"));
    assert!(page.contains("href=\"#rung-r1\""));
    let empty = project_html(&Project::default(), &HtmlOptions::default());
    assert!(empty.contains("<title>Controller program</title>"));
    assert_safe_html(&empty);
}

#[test]
fn an_identical_comparison_says_so() {
    let project = rockwell_project();
    let diff = ProjectDiff {
        version: DIFF_VERSION,
        old: Side::of(&project),
        new: Side::of(&project),
        identical: true,
        changes: vec![],
        unchanged_rungs: 10,
        not_compared: 0,
        verdict: None,
        order: None,
    };
    let page = diff_html(&project, &project, &diff, &HtmlOptions::default());
    assert!(page.contains("No changes: the logic is the same in both files."));
    assert!(!page.contains("class=\"seg\""));
}

#[test]
fn odd_trees_and_wrong_marks_are_drawn_without_panicking() {
    let leaf = || -> Node {
        Instruction::new("XIC")
            .operand("a")
            .with_symbol(Symbol::NO_CONTACT)
            .into()
    };
    let mut deep = leaf();
    for _ in 0..500 {
        deep = Node::parallel(vec![Node::series(vec![deep])]);
    }
    let mut nested_pin = leaf();
    for _ in 0..300 {
        nested_pin = Instruction::new("B")
            .with_operand(Operand::power("in", nested_pin))
            .into();
    }
    let wide = Node::series((0..1500).map(|_| leaf()).collect());
    let trees = vec![
        Node::wire(),
        Node::parallel(vec![]),
        Node::parallel(vec![Node::wire()]),
        Node::parallel(vec![
            Node::parallel(vec![]),
            Node::series(vec![Node::series(vec![])]),
        ]),
        leaf(),
        Instruction::new("").into(),
        Instruction::new("X").with_symbol(Symbol::Return).into(),
        Instruction::new("X".repeat(10_000))
            .operand("y".repeat(100_000))
            .into(),
        deep,
        nested_pin,
        wide,
    ];
    let marks = vec![
        NodeMark {
            path: vec![],
            state: MarkState::Changed,
        },
        NodeMark {
            path: vec![9, 9, 9],
            state: MarkState::Added,
        },
        NodeMark {
            path: vec![0],
            state: MarkState::Removed,
        },
        NodeMark {
            path: vec![u32::MAX; 40],
            state: MarkState::Added,
        },
    ];
    for (index, tree) in trees.iter().enumerate() {
        let rung = Rung::ladder(u32::MAX, tree.clone());
        for convention in conventions() {
            for width in [None, Some(0), Some(1), Some(80)] {
                let options = TextOptions {
                    width,
                    convention,
                    ..TextOptions::default()
                };
                let text = rung_text(&rung, &marks, &options);
                assert!(text.ends_with('\n'), "tree {index}");
            }
            let svg = rung_svg(
                &rung,
                &marks,
                &SvgOptions {
                    convention,
                    ..SvgOptions::default()
                },
            );
            assert_safe_svg(&svg);
        }
        let side = RungSide {
            rung,
            marks: marks.clone(),
        };
        let other = RungSide {
            rung: Rung::ladder(1, leaf()),
            marks: marks.clone(),
        };
        for (old, new) in [
            (Some(&side), Some(&other)),
            (Some(&other), Some(&side)),
            (Some(&side), Some(&side)),
        ] {
            let pair = RungPair {
                kind: ChangeKind::Changed,
                old: old.cloned(),
                new: new.cloned(),
            };
            let _ = merge_in_place(&pair);
        }
    }
}

#[test]
fn a_rung_too_large_for_a_grid_falls_back_to_its_text_form() {
    let leaf = || -> Node {
        Instruction::new("XIC")
            .operand("a")
            .with_symbol(Symbol::NO_CONTACT)
            .into()
    };
    // One long leg and twenty thousand empty ones: a grid of some nine million cells.
    let mut legs = vec![Node::series((0..30).map(|_| leaf()).collect())];
    legs.extend((0..20_000).map(|_| Node::wire()));
    let text = rung_text(
        &Rung::ladder(0, Node::parallel(legs)),
        &[],
        &TextOptions::default(),
    );
    assert!(
        text.lines().count() == 2 && text.contains("[XIC(a) XIC(a)"),
        "{}",
        &text[..200.min(text.len())]
    );
}

#[test]
fn a_tree_deeper_than_any_reader_builds_gets_a_notice() {
    let mut deep: Node = Instruction::new("XIC").operand("a").into();
    for _ in 0..500 {
        deep = Node::parallel(vec![Node::series(vec![deep])]);
    }
    let rung = Rung::ladder(4, deep);
    assert!(rung_text(&rung, &[], &TextOptions::default()).contains("nested more deeply"));
    assert!(rung_svg(&rung, &[], &SvgOptions::default()).contains("nested more deeply"));
}
