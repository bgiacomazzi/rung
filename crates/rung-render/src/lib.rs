//! Drawing: rungs and changes as SVG, as terminal text, and whole projects
//! and comparisons as one self-contained HTML file.
//!
//! One [`layout`] pass feeds every back end, so the terminal and the SVG
//! cannot disagree. Symbols follow the vendor convention in [`Convention`]:
//! a Rockwell file looks like Logix Designer, a Siemens file like TIA Portal
//! LAD, PLCopen and TwinCAT files like the IEC editors.
//!
//! Every function here treats text from the model as hostile: terminal
//! output has control characters stripped, SVG and HTML have all text
//! escaped, and the HTML carries a strict Content-Security-Policy and no
//! script at all.
//!
//! A change is never shown by colour alone. In every back end it also has a
//! sign (`+`, `-`, `~`) and its own line style.
//!
//! # Limits
//!
//! * The drawings use the vendor editors' symbols. They are not pixel for
//!   pixel what Logix Designer, TIA Portal or CODESYS draw.
//! * A sub-rung wired into a box pin (a TIA `Rs` box) is written beside the
//!   pin as its text form, not drawn as a second wire.
//! * Columns are counted one per character. East Asian wide characters and
//!   combining marks in tag names will push a terminal drawing out of line.
//! * The HTML export lists tags and data types but has no cross-reference.

mod help;
mod html;
pub mod layout;
mod merge;
mod svg;
mod text;
pub mod words;

pub use help::{instruction_help, rockwell_help, rockwell_mnemonics, rockwell_operand_names};
pub use merge::{merge as merge_in_place, Merged};
pub use svg::{
    heading_lines, opaque_notice, standalone_css, undrawn, RUNG_CSS, TOO_DEEP, TOO_LARGE,
};

use rung_diff::{Change, ChangeKind, NodeMark, ProjectDiff, RungPair, RungSide};
use rung_model::{Convention, Project, Routine, RoutineBody, Rung, RungContent};
use rung_safe::escape;
use text::Ink;

/// True: this crate draws. The command line reads it.
pub const IMPLEMENTED: bool = true;

/// Characters used for terminal drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Charset {
    /// Box-drawing characters: `──┤ ├──`.
    #[default]
    Unicode,
    /// ASCII only: `--] [--`, `--]/[--`, `--( )--`.
    Ascii,
}

/// Colour theme for SVG and HTML.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Theme {
    /// Dark background.
    #[default]
    Dark,
    /// Light background.
    Light,
    /// High contrast.
    HighContrast,
}

/// How a changed rung is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DiffLayout {
    /// Old rung beside (SVG, HTML) or above (terminal) the new rung.
    #[default]
    SideBySide,
    /// One rung with removed and added parts both drawn in place.
    InPlace,
}

/// Options for terminal text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextOptions {
    /// Unicode or ASCII drawing characters.
    pub charset: Charset,
    /// Whether to write ANSI colour. Changes are marked by sign and line
    /// style as well, so output without colour loses nothing. This crate
    /// does not read the environment; see [`color_allowed`].
    pub color: bool,
    /// Terminal width in columns, when known; a rung wider than this is cut
    /// between elements and continued below.
    pub width: Option<usize>,
    /// Whose editor the drawing follows.
    pub convention: Convention,
    /// Layout for [`change_text`].
    pub layout: DiffLayout,
}

impl Default for TextOptions {
    fn default() -> Self {
        Self {
            charset: Charset::Unicode,
            color: false,
            width: None,
            convention: Convention::default(),
            layout: DiffLayout::default(),
        }
    }
}

/// Options for SVG.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SvgOptions {
    /// Colour theme. Its colours are the fallbacks of the `--rung-*` CSS
    /// variables, so a page that sets the variables overrides it.
    pub theme: Theme,
    /// Whose editor the drawing follows.
    pub convention: Convention,
    /// Layout for [`change_svg`].
    pub layout: DiffLayout,
}

/// Options for the HTML export.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HtmlOptions {
    /// A fixed theme, or `None` to follow the viewer's system setting.
    pub theme: Option<Theme>,
    /// Which layout of changed rungs [`diff_html`] shows first. The page
    /// holds both and switches without a script.
    pub layout: DiffLayout,
    /// Page title; defaults to the controller name.
    pub title: Option<String>,
    /// [`diff_html`] lists the changes of two different programs too.
    pub anyway: bool,
}

/// Whether colour may be written, from facts the caller read from the
/// environment: the value of `NO_COLOR`, the value of `TERM`, and whether
/// output goes to a terminal.
///
/// Colour is off when `NO_COLOR` is set and not empty (<https://no-color.org>),
/// when `TERM` is `dumb`, or when output is not a terminal.
pub fn color_allowed(no_color: Option<&str>, term: Option<&str>, is_terminal: bool) -> bool {
    is_terminal && no_color.is_none_or(str::is_empty) && term != Some("dumb")
}

/// Columns a side-by-side rung is stretched to in SVG and HTML.
pub(crate) const HALF_COLS: usize = 46;
/// Columns a full-width rung is stretched to in SVG and HTML.
pub(crate) const FULL_COLS: usize = 102;
/// Most lines of an opaque block printed to a terminal.
const MAX_OPAQUE_LINES: usize = 40;

pub(crate) fn rung_heading(rung: &Rung, convention: Convention) -> String {
    let mut heading = match convention {
        Convention::Rockwell => format!("Rung {}", rung.number),
        Convention::Iec | Convention::Siemens => format!("Network {}", rung.number),
    };
    if let Some(title) = rung
        .title
        .as_deref()
        .filter(|title| !title.trim().is_empty())
    {
        heading.push_str(": ");
        heading.push_str(&escape::terminal_line(title));
    }
    heading
}

fn push_line(out: &mut String, indent: &str, text: &str) {
    out.push_str(indent);
    out.push_str(text);
    while out.ends_with(' ') {
        out.pop();
    }
    out.push('\n');
}

/// A sign and a note for a rung heading in a change.
struct Flag {
    sign: char,
    ink: Ink,
    note: String,
}

fn write_rung(
    out: &mut String,
    rung: &Rung,
    marks: &[NodeMark],
    options: &TextOptions,
    indent: &str,
    flag: Option<Flag>,
) {
    let heading = rung_heading(rung, options.convention);
    match flag {
        Some(flag) => {
            let sign = text::paint(&flag.sign.to_string(), flag.ink, options.color);
            push_line(out, indent, &format!("{sign} {heading}{}", flag.note));
        }
        None => push_line(out, indent, &heading),
    }
    let inner = format!("{indent}  ");
    if let Some(label) = &rung.label {
        push_line(
            out,
            &inner,
            &format!("Label {}", escape::terminal_line(label)),
        );
    }
    if let Some(state) = &rung.edit_state {
        push_line(
            out,
            &inner,
            &format!("Edit state {}", escape::terminal_line(state)),
        );
    }
    if let Some(comment) = &rung.comment {
        let mark = text::comment_mark(options.charset);
        for line in escape::terminal(comment).lines() {
            let line = line.replace('\t', "    ");
            push_line(
                out,
                &inner,
                &text::paint(&format!("{mark} {line}"), Ink::Dim, options.color),
            );
        }
    }
    match &rung.content {
        RungContent::Ladder(node) => {
            let drawn = layout::layout(node, marks, options.convention, 0)
                .map(|layout| text::ladder_lines(&layout, options, &inner));
            match drawn {
                Some(Some(lines)) => {
                    for line in lines {
                        push_line(out, "", &line);
                    }
                }
                // Too large for a grid: the text form says the same thing.
                Some(None) => {
                    push_line(out, &inner, &escape::terminal_line(&rung.canonical_line()))
                }
                None => push_line(out, &inner, &format!("({})", TOO_DEEP)),
            }
        }
        RungContent::Text { language, lines } => {
            let language = escape::terminal_line(&language.to_string());
            push_line(
                out,
                &inner,
                &text::paint(&language, Ink::Dim, options.color),
            );
            write_numbered(out, lines, &inner);
        }
        RungContent::Opaque(block) => write_opaque(out, block, options, &inner),
    }
}

fn write_numbered(out: &mut String, lines: &[String], indent: &str) {
    for (index, line) in lines.iter().enumerate() {
        push_line(
            out,
            indent,
            &format!(
                "{:>5}  {}",
                index + 1,
                escape::terminal_line(line).replace('\t', "    ")
            ),
        );
    }
}

fn write_opaque(
    out: &mut String,
    block: &rung_model::OpaqueBlock,
    options: &TextOptions,
    indent: &str,
) {
    let notice = opaque_notice(block);
    push_line(
        out,
        indent,
        &format!("({})", escape::terminal_line(&notice)),
    );
    let lines: Vec<&str> = block.text.lines().collect();
    for line in lines.iter().take(MAX_OPAQUE_LINES) {
        let line = text::paint(&escape::terminal_line(line), Ink::Dim, options.color);
        push_line(out, indent, &format!("  {line}"));
    }
    if lines.len() > MAX_OPAQUE_LINES {
        push_line(
            out,
            indent,
            &format!("  ... {} more lines", lines.len() - MAX_OPAQUE_LINES),
        );
    }
}

/// One rung as terminal text, several lines, each ending in a newline.
///
/// `marks` come from a [`rung_diff::RungSide`]; pass `&[]` for a plain rung.
pub fn rung_text(rung: &Rung, marks: &[NodeMark], options: &TextOptions) -> String {
    let mut out = String::new();
    write_rung(&mut out, rung, marks, options, "", None);
    out
}

/// A whole routine as terminal text: every rung, or the text lines with
/// numbers, or a notice that the content is opaque and why.
pub fn routine_text(routine: &Routine, options: &TextOptions) -> String {
    let mut out = String::new();
    match &routine.body {
        RoutineBody::Empty => out.push_str("  (no logic)\n"),
        RoutineBody::Rungs(rungs) => {
            if rungs.is_empty() {
                out.push_str("  (no rungs)\n");
            }
            for (index, rung) in rungs.iter().enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                write_rung(&mut out, rung, &[], options, "", None);
            }
        }
        RoutineBody::Text(lines) => write_numbered(&mut out, lines, ""),
        RoutineBody::Opaque(block) => write_opaque(&mut out, block, options, "  "),
    }
    out
}

/// Most lines a legend has; a routine with more kinds of instruction than
/// this has the rest counted.
const MAX_LEGEND_LINES: usize = 24;

/// A legend for a routine drawn in the terminal: each symbol and mnemonic
/// used in it, once, with what it does in plain words. This is the same
/// help text the HTML export and the app show on hover. Instructions with
/// no help text (boxes outside the table, Add-On Instruction calls) are
/// left out rather than guessed at. Empty when there is nothing to explain.
pub fn legend_text(routine: &Routine, options: &TextOptions) -> String {
    let mut rows: Vec<(String, String, &'static str)> = Vec::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for rung in routine.rungs() {
        let RungContent::Ladder(node) = &rung.content else {
            continue;
        };
        if layout::too_deep(node) {
            continue;
        }
        for instruction in node.instructions() {
            let Some(help) = instruction_help(instruction, options.convention) else {
                continue;
            };
            let mnemonic = escape::terminal_line(&instruction.mnemonic);
            let symbol = match layout::glyph_for(instruction, &mnemonic, options.convention) {
                Some((kind, inner)) => text::symbol_text(kind, &inner, options),
                None => String::new(),
            };
            if seen.insert(format!("{symbol}\u{0}{mnemonic}")) {
                rows.push((symbol, mnemonic, help));
            }
        }
    }
    if rows.is_empty() {
        return String::new();
    }
    let width = |pick: fn(&(String, String, &'static str)) -> usize| {
        rows.iter().map(pick).max().unwrap_or(0)
    };
    let symbols = width(|row| row.0.chars().count());
    let mnemonics = width(|row| row.1.chars().count());
    let mut out = String::from("Legend\n");
    for (symbol, mnemonic, help) in rows.iter().take(MAX_LEGEND_LINES) {
        let pad = symbols - symbol.chars().count();
        // A bracket symbol already spells the mnemonic.
        let name = if symbol.contains(mnemonic.as_str()) {
            ""
        } else {
            mnemonic.as_str()
        };
        push_line(
            &mut out,
            "  ",
            &format!("{symbol}{:pad$}  {name:<mnemonics$}  {help}", ""),
        );
    }
    if rows.len() > MAX_LEGEND_LINES {
        push_line(
            &mut out,
            "  ",
            &format!(
                "and {} more kinds of instruction",
                rows.len() - MAX_LEGEND_LINES
            ),
        );
    }
    out
}

fn separator(options: &TextOptions) -> &'static str {
    match options.charset {
        Charset::Unicode => "·",
        Charset::Ascii => "|",
    }
}

fn kind_ink(kind: ChangeKind) -> Ink {
    match kind {
        ChangeKind::Added => Ink::Add,
        ChangeKind::Removed => Ink::Del,
        ChangeKind::Changed | ChangeKind::Renamed | ChangeKind::Moved => Ink::Chg,
    }
}

fn flag(sign: char, ink: Ink, note: impl Into<String>) -> Option<Flag> {
    Some(Flag {
        sign,
        ink,
        note: note.into(),
    })
}

fn write_pair_sides(out: &mut String, pair: &RungPair, options: &TextOptions) {
    let both = pair.old.is_some() && pair.new.is_some();
    if pair.kind == ChangeKind::Moved {
        if let (Some(old), Some(new)) = (&pair.old, &pair.new) {
            let note = format!(
                " (was {})",
                rung_heading(&old.rung, options.convention).to_lowercase()
            );
            write_rung(
                out,
                &new.rung,
                &new.marks,
                options,
                "  ",
                flag('>', Ink::Chg, note),
            );
            return;
        }
    }
    if let Some(side) = &pair.old {
        let note = if both { " (before)" } else { "" };
        write_rung(
            out,
            &side.rung,
            &side.marks,
            options,
            "  ",
            flag('-', Ink::Del, note),
        );
    }
    if let Some(side) = &pair.new {
        let note = if both { " (after)" } else { "" };
        write_rung(
            out,
            &side.rung,
            &side.marks,
            options,
            "  ",
            flag('+', Ink::Add, note),
        );
    }
}

fn write_pair(out: &mut String, pair: &RungPair, options: &TextOptions) {
    if options.layout == DiffLayout::InPlace {
        if let Some(merged) = merge::merge(pair) {
            let sign = match (&pair.old, &pair.new) {
                (None, _) => flag('+', Ink::Add, ""),
                (_, None) => flag('-', Ink::Del, ""),
                _ => flag(pair.kind.sign(), kind_ink(pair.kind), ""),
            };
            write_rung(out, &merged.rung, &merged.marks, options, "  ", sign);
            let has =
                |state: rung_diff::MarkState| merged.marks.iter().any(|mark| mark.state == state);
            if has(rung_diff::MarkState::Removed) && has(rung_diff::MarkState::Added) {
                push_line(
                    out,
                    "    ",
                    &text::paint(&text::in_place_caption(options), Ink::Dim, options.color),
                );
            }
            return;
        }
    }
    write_pair_sides(out, pair, options);
}

/// One change as terminal text: the sign and sentence, the exact terms, and
/// the rungs or lines involved. Side by side means old above new here, a
/// terminal being narrow; in place draws one rung holding both.
pub fn change_text(change: &Change, options: &TextOptions) -> String {
    let mut out = String::new();
    let sign = text::paint(
        &change.kind.sign().to_string(),
        kind_ink(change.kind),
        options.color,
    );
    push_line(
        &mut out,
        "",
        &format!("{sign} {}", escape::terminal_line(&change.sentence)),
    );
    let mut detail = vec![escape::terminal_line(&change.location.to_string())];
    if change.safety {
        detail.push("safety".to_string());
    }
    if change.occurrences > 1 {
        detail.push(format!("{} places", change.occurrences));
    }
    // Where the lines themselves are shown below, the terms would repeat them.
    if change.lines.is_empty() {
        detail.extend(change.terms.iter().map(|term| escape::terminal_line(term)));
    }
    let detail = detail.join(&format!(" {} ", separator(options)));
    push_line(
        &mut out,
        "  ",
        &text::paint(&detail, Ink::Dim, options.color),
    );
    for pair in &change.rungs {
        write_pair(&mut out, pair, options);
    }
    for pair in &change.lines {
        let line = |number: u32, text: &str| {
            format!(
                "{number:>5}  {}",
                escape::terminal_line(text).replace('\t', "    ")
            )
        };
        match (&pair.old, &pair.new) {
            (Some(old), Some(new)) if old.text == new.text => {
                push_line(&mut out, "    ", &line(new.number, &new.text));
            }
            (old, new) => {
                if let Some(old) = old {
                    let text = format!("- {}", line(old.number, &old.text));
                    push_line(&mut out, "  ", &text::paint(&text, Ink::Del, options.color));
                }
                if let Some(new) = new {
                    let text = format!("+ {}", line(new.number, &new.text));
                    push_line(&mut out, "  ", &text::paint(&text, Ink::Add, options.color));
                }
            }
        }
    }
    out
}

/// One rung as a complete `<svg>` element: number gutter, comment box,
/// rails and the ladder in the convention's symbols.
///
/// Tags carry `data-tag`, instructions `data-mnemonic`, `data-path` and,
/// where there is one, `data-help` with the plain-word text, so an app can
/// attach hover and click. The SVG uses a fixed set of elements (no
/// `script`, no `foreignObject`, no event attributes, no external
/// references) and escapes all text.
pub fn rung_svg(rung: &Rung, marks: &[NodeMark], options: &SvgOptions) -> String {
    let block = svg::framed(rung, marks, options.convention, FULL_COLS);
    let attributes = format!(" data-rung=\"{}\"", rung.number);
    svg::document(
        &block,
        Some(options.theme),
        &rung_heading(rung, options.convention),
        &attributes,
    )
}

fn caption(text: &str) -> svg::Block {
    svg::text_block(&[svg::TextRow::classed("rg-sub", text)])
}

fn side_block(side: Option<&RungSide>, title: &str, convention: Convention) -> svg::Block {
    let content = match side {
        Some(side) => svg::framed(&side.rung, &side.marks, convention, HALF_COLS),
        None => caption("No rung here"),
    };
    svg::stack(&[caption(title), content], 0)
}

/// The drawing of one rung pair in a layout, without a root element.
pub(crate) fn pair_block(
    pair: &RungPair,
    convention: Convention,
    layout: DiffLayout,
) -> svg::Block {
    if layout == DiffLayout::InPlace {
        if let Some(merged) = merge::merge(pair) {
            return svg::framed(&merged.rung, &merged.marks, convention, FULL_COLS);
        }
    }
    let mut left = side_block(pair.old.as_ref(), "Before", convention);
    let right = side_block(pair.new.as_ref(), "After", convention);
    left.width = left.width.max(HALF_COLS * svg::CELL_W + 44);
    // Two sides wider together than a full-width rung go old above new, so
    // that the new side is never pushed out of view.
    if left.width + 24 + right.width > FULL_COLS * svg::CELL_W + 88 {
        return svg::stack(&[left, right], 12);
    }
    svg::beside(&left, &right, 24)
}

/// The text lines of a change as rows for an SVG text block.
fn line_rows(change: &Change) -> Vec<svg::TextRow> {
    let mut rows = Vec::new();
    for pair in &change.lines {
        match (&pair.old, &pair.new) {
            (Some(old), Some(new)) if old.text == new.text => {
                rows.push(svg::TextRow::plain(format!(
                    "  {:>5}  {}",
                    new.number, new.text
                )));
            }
            (old, new) => {
                if let Some(old) = old {
                    rows.push(svg::TextRow::classed(
                        "rg-del",
                        format!("\u{2212} {:>5}  {}", old.number, old.text),
                    ));
                }
                if let Some(new) = new {
                    rows.push(svg::TextRow::classed(
                        "rg-add",
                        format!("+ {:>5}  {}", new.number, new.text),
                    ));
                }
            }
        }
    }
    rows
}

/// One change as a complete `<svg>` element: the sentence, the exact terms,
/// and the old and new rungs laid out as [`SvgOptions::layout`] says.
pub fn change_svg(change: &Change, options: &SvgOptions) -> String {
    let class = match change.kind {
        ChangeKind::Added => "rg-add rg-b",
        ChangeKind::Removed => "rg-del rg-b",
        ChangeKind::Changed | ChangeKind::Renamed | ChangeKind::Moved => "rg-chg rg-b",
    };
    let mut detail = vec![change.location.to_string()];
    detail.extend(change.terms.iter().cloned());
    let mut blocks = vec![svg::text_block(&[
        svg::TextRow::classed(class, format!("{} {}", change.kind.sign(), change.sentence)),
        svg::TextRow::classed("rg-sub", format!("  {}", detail.join(" \u{b7} "))),
    ])];
    for pair in &change.rungs {
        blocks.push(pair_block(pair, options.convention, options.layout));
    }
    let rows = line_rows(change);
    if !rows.is_empty() {
        blocks.push(svg::text_block(&rows));
    }
    let block = svg::stack(&blocks, 8);
    let attributes = format!(" data-change=\"{}\"", escape::svg(&change.id));
    svg::document(&block, Some(options.theme), &change.sentence, &attributes)
}

/// One aligned rung pair as a complete `<svg>` element, without the sentence
/// and terms that [`change_svg`] writes above it: the old rung beside the
/// new one, or both in one rung, as [`SvgOptions::layout`] says.
///
/// For a view that shows the sentence itself, as the desktop app does.
pub fn pair_svg(pair: &RungPair, options: &SvgOptions) -> String {
    let block = pair_block(pair, options.convention, options.layout);
    let label = match pair.new.as_ref().or(pair.old.as_ref()) {
        Some(side) => rung_heading(&side.rung, options.convention),
        None => String::new(),
    };
    svg::document(&block, Some(options.theme), &label, "")
}

/// A whole project as one self-contained HTML document: the project tree,
/// every routine drawn, tags and data types, and what the reader could not
/// read.
///
/// Nothing is loaded from anywhere; the page carries a strict
/// Content-Security-Policy and no script.
pub fn project_html(project: &Project, options: &HtmlOptions) -> String {
    html::project(project, options)
}

/// A comparison as one self-contained HTML document: the list of sentences
/// as navigation, and each change with its terms and drawing, side by side
/// and in place, switched without a script.
pub fn diff_html(
    old: &Project,
    new: &Project,
    diff: &ProjectDiff,
    options: &HtmlOptions,
) -> String {
    html::diff(old, new, diff, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_diff::{diff, DiffOptions};
    use rung_model::{Instruction, Program};

    const ATTACK: &str = "<script>alert(1)</script>\u{1b}]52;c;AAAA\u{7}\" onload=\"x";

    fn hostile_project() -> Project {
        let mut project = Project::default();
        project.controller.name = ATTACK.to_string();
        let mut program = Program::new(ATTACK);
        let rung = Rung::ladder(0, Instruction::new("OTE").operand(ATTACK).into())
            .with_comment(ATTACK)
            .with_title(ATTACK);
        program.routines.push(Routine::ladder(ATTACK, vec![rung]));
        project.controller.programs.push(program);
        project
    }

    #[test]
    fn terminal_text_has_no_control_characters() {
        let project = hostile_project();
        let routine = &project.controller.programs[0].routines[0];
        let text = routine_text(routine, &TextOptions::default());
        assert!(
            text.chars().all(|c| c == '\n' || !c.is_control()),
            "{text:?}"
        );
        assert!(text.starts_with("Network 0"));
        let rockwell = TextOptions {
            convention: Convention::Rockwell,
            ..TextOptions::default()
        };
        assert!(rung_text(&routine.rungs()[0], &[], &rockwell).starts_with("Rung 0"));
    }

    #[test]
    fn svg_escapes_everything_and_is_well_formed() {
        let project = hostile_project();
        let rung = &project.controller.programs[0].routines[0].rungs()[0];
        let svg = rung_svg(rung, &[], &SvgOptions::default());
        assert!(!svg.contains("<script"));
        assert!(!svg.contains("\" onload=\""));
        assert!(rung_safe::xml::parse(&svg, &rung_safe::xml::XmlLimits::default()).is_ok());
    }

    #[test]
    fn html_has_csp_and_no_script_from_the_file() {
        let project = hostile_project();
        let page = project_html(&project, &HtmlOptions::default());
        assert!(page.contains("Content-Security-Policy"));
        assert!(page.contains("default-src 'none'"));
        assert!(!page.contains("<script"));
        assert!(!page.contains('\u{1b}'));
        let other = Project::default();
        let result = diff(&other, &project, &DiffOptions::default());
        let page = diff_html(&other, &project, &result, &HtmlOptions::default());
        assert!(page.contains("Content-Security-Policy"));
        assert!(!page.contains("<script"));
    }

    #[test]
    fn colour_follows_no_color_and_term() {
        assert!(color_allowed(None, Some("xterm-256color"), true));
        assert!(color_allowed(Some(""), None, true));
        assert!(!color_allowed(Some("1"), Some("xterm"), true));
        assert!(!color_allowed(None, Some("dumb"), true));
        assert!(!color_allowed(None, None, false));
    }
}
