//! The SVG back end: a laid-out rung as classic ladder symbols.
//!
//! Every grid cell of the layout is [`CELL_W`] by [`ROW_H`] pixels. Colours
//! come from CSS variables (`--rung-wire`, `--rung-add`, ...) so a page or an
//! app can theme the drawing; a standalone SVG carries the theme's values as
//! fallbacks. Changes are marked by a sign and by line style (heavy for
//! added, dashed for removed, dotted for changed) as well as by colour.
//!
//! The SVG uses only `svg`, `g`, `path`, `rect`, `circle`, `text`, `title`
//! and `style`. All text from the file is escaped through `rung-safe`.

use crate::layout::{
    self, BoxShape, Element, Glyph, GlyphKind, Label, Layout, PinSide, Shape, Side,
};
use crate::{rung_heading, Theme};
use rung_diff::{MarkState, NodeMark};
use rung_model::{Convention, OpaqueBlock, OpaqueReason, OperandKind, Rung, RungContent};
use rung_safe::escape;
use std::fmt::Write as _;

/// Width of one grid column in pixels.
pub(crate) const CELL_W: usize = 8;
/// Height of one grid row in pixels.
pub(crate) const ROW_H: usize = 20;
/// Width of the rung number gutter of a framed rung.
const GUTTER: usize = 44;
/// Height of one line of plain text.
const LINE_H: usize = 16;
/// Approximate width of one character of the 11 px monospace face.
const CHAR_W: f32 = 6.7;
/// Longest comment line before it is wrapped.
const COMMENT_COLS: usize = 96;
/// Most comment or text lines drawn inside one SVG.
const MAX_TEXT_LINES: usize = 60;

/// A piece of SVG drawn from its own origin, with its size.
#[derive(Debug, Clone, Default)]
pub(crate) struct Block {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// SVG elements, no root.
    pub body: String,
}

impl Block {
    /// The block moved to `(x, y)`.
    pub(crate) fn at(&self, x: usize, y: usize) -> String {
        if x == 0 && y == 0 {
            return self.body.clone();
        }
        format!("<g transform=\"translate({x},{y})\">{}</g>", self.body)
    }
}

/// The colours of a theme, as CSS variable name and value.
pub(crate) fn palette(theme: Theme) -> [(&'static str, &'static str); 15] {
    match theme {
        Theme::Dark => [
            ("bg", "#1f1f1f"),
            ("side", "#181818"),
            ("line", "#2b2b2b"),
            ("text", "#cccccc"),
            ("bright", "#ffffff"),
            ("dim", "#8b8b8b"),
            ("hover", "#2a2d2e"),
            ("wire", "#c5c5c5"),
            ("accent", "#3794ff"),
            ("box", "#181818"),
            ("cmt", "#12261a"),
            ("cmtt", "#7fc793"),
            ("add", "#3fb950"),
            ("del", "#f85149"),
            ("chg", "#d29922"),
        ],
        Theme::Light => [
            ("bg", "#ffffff"),
            ("side", "#f8f8f8"),
            ("line", "#e5e5e5"),
            ("text", "#3b3b3b"),
            ("bright", "#000000"),
            ("dim", "#767676"),
            ("hover", "#f0f0f0"),
            ("wire", "#1f1f1f"),
            ("accent", "#005fb8"),
            ("box", "#f8f8f8"),
            ("cmt", "#eef8f0"),
            ("cmtt", "#1a6b33"),
            ("add", "#1a7f37"),
            ("del", "#cf222e"),
            ("chg", "#9a6700"),
        ],
        Theme::HighContrast => [
            ("bg", "#000000"),
            ("side", "#000000"),
            ("line", "#6fc3df"),
            ("text", "#ffffff"),
            ("bright", "#ffffff"),
            ("dim", "#d4d4d4"),
            ("hover", "#1a1a1a"),
            ("wire", "#ffffff"),
            ("accent", "#f38518"),
            ("box", "#000000"),
            ("cmt", "#000000"),
            ("cmtt", "#89d185"),
            ("add", "#3fb950"),
            ("del", "#f85149"),
            ("chg", "#d29922"),
        ],
    }
}

/// The style rules every rung drawing needs. They read the `--rung-*`
/// variables and nothing else.
pub const RUNG_CSS: &str = "\
.rung-svg text{font:11px ui-monospace,\"SF Mono\",Menlo,Consolas,monospace;fill:var(--rung-text)}\
.rung-svg .rg-bg{fill:var(--rung-bg)}\
.rung-svg .rg-w{stroke:var(--rung-wire);stroke-width:1.4;fill:none}\
.rung-svg .rg-rail{stroke:var(--rung-accent);stroke-width:2;fill:none}\
.rung-svg .rg-box{fill:var(--rung-box)}\
.rung-svg .rg-hit{fill:transparent;stroke:none}\
.rung-svg .rg-sub,.rung-svg .rg-no{fill:var(--rung-dim)}\
.rung-svg .rg-b{font-weight:700}\
.rung-svg .rg-tag{cursor:pointer}\
.rung-svg .rg-sym{cursor:help}\
.rung-svg .rg-cm{fill:var(--rung-cmt);stroke:var(--rung-line)}\
.rung-svg .rg-cmt{fill:var(--rung-cmtt)}\
.rung-svg .rg-add .rg-w,.rung-svg .rg-w.rg-add{stroke:var(--rung-add);stroke-width:2.4}\
.rung-svg .rg-del .rg-w,.rung-svg .rg-w.rg-del{stroke:var(--rung-del);stroke-dasharray:4 3}\
.rung-svg .rg-chg .rg-w,.rung-svg .rg-w.rg-chg{stroke:var(--rung-chg);stroke-dasharray:1 2.5}\
.rung-svg .rg-add text,.rung-svg text.rg-add{fill:var(--rung-add)}\
.rung-svg .rg-del text,.rung-svg text.rg-del{fill:var(--rung-del)}\
.rung-svg .rg-chg text,.rung-svg text.rg-chg{fill:var(--rung-chg)}";

/// [`RUNG_CSS`] with a theme's colours as the fallback of every variable,
/// for an SVG that has to look right on its own.
pub fn standalone_css(theme: Theme) -> String {
    let mut css = RUNG_CSS.to_string();
    for (name, value) in palette(theme) {
        css = css.replace(
            &format!("var(--rung-{name})"),
            &format!("var(--rung-{name},{value})"),
        );
    }
    css
}

fn state_class(state: Option<MarkState>) -> &'static str {
    match state {
        None => "",
        Some(MarkState::Added) => " rg-add",
        Some(MarkState::Removed) => " rg-del",
        Some(MarkState::Changed) => " rg-chg",
    }
}

fn state_word(state: Option<MarkState>) -> Option<&'static str> {
    match state {
        None => None,
        Some(MarkState::Added) => Some("added"),
        Some(MarkState::Removed) => Some("removed"),
        Some(MarkState::Changed) => Some("changed"),
    }
}

/// The sign drawn beside a marked instruction. A real minus sign reads
/// better beside a wire than a hyphen.
fn state_sign(state: Option<MarkState>) -> Option<&'static str> {
    match state {
        None => None,
        Some(MarkState::Added) => Some("+"),
        Some(MarkState::Removed) => Some("\u{2212}"),
        Some(MarkState::Changed) => Some("~"),
    }
}

const STATES: [Option<MarkState>; 4] = [
    None,
    Some(MarkState::Added),
    Some(MarkState::Removed),
    Some(MarkState::Changed),
];

fn wire_y(row: usize) -> usize {
    row * ROW_H + ROW_H / 2
}

fn baseline(row: usize) -> usize {
    row * ROW_H + 14
}

fn text_width(chars: usize) -> usize {
    (chars as f32 * CHAR_W).ceil() as usize
}

/// A `<text>` for an operand, with the data attribute that says what it is.
fn label_text(out: &mut String, label: &Label, x: usize, y: usize, anchor: &str) {
    if label.text.is_empty() {
        return;
    }
    let full = escape::svg(&label.full);
    let (class, data) = match label.kind {
        OperandKind::Tag | OperandKind::Unknown => ("rg-tag", format!(" data-tag=\"{full}\"")),
        OperandKind::Name => ("rg-name", format!(" data-name=\"{full}\"")),
        OperandKind::Expression => ("rg-expr", format!(" data-expression=\"{full}\"")),
        OperandKind::Literal | OperandKind::Placeholder => ("rg-lit", String::new()),
    };
    let anchor = if anchor.is_empty() {
        String::new()
    } else {
        format!(" text-anchor=\"{anchor}\"")
    };
    let title = if label.is_cut() {
        format!("<title>{full}</title>")
    } else {
        String::new()
    };
    let _ = write!(
        out,
        "<text class=\"{class}\"{data} x=\"{x}\" y=\"{y}\"{anchor}>{title}{}</text>",
        escape::svg(&label.text)
    );
}

fn glyph(out: &mut String, element: &Element, glyph: &Glyph) {
    let y = wire_y(element.row);
    let (x0, x1) = (glyph.col * CELL_W, (glyph.col + glyph.width) * CELL_W);
    let centre = (x0 + x1) / 2;
    let (top, bottom) = (y - 10, y + 10);
    let _ = write!(
        out,
        "<g class=\"rg-sym\"><rect class=\"rg-hit\" x=\"{x0}\" y=\"{}\" width=\"{}\" height=\"24\"/>",
        y - 12,
        x1 - x0
    );
    let mut inner = glyph.inner.as_str();
    match glyph.kind {
        GlyphKind::Contact => {
            let _ = write!(
                out,
                "<path class=\"rg-w\" d=\"M{x0} {top}V{bottom}M{x1} {top}V{bottom}"
            );
            if inner == "/" {
                let _ = write!(out, "M{} {}L{} {}", x0 + 4, y + 9, x1 - 4, y - 9);
                inner = "";
            }
            out.push_str("\"/>");
        }
        GlyphKind::Coil => {
            let _ = write!(
                out,
                "<path class=\"rg-w\" d=\"M{} {top}Q{} {y} {} {bottom}M{} {top}Q{} {y} {} {bottom}\"/>",
                x0 + 4,
                x0.saturating_sub(4),
                x0 + 4,
                x1 - 4,
                x1 + 4,
                x1 - 4
            );
        }
        GlyphKind::Bracket => {
            let _ = write!(
                out,
                "<path class=\"rg-w\" d=\"M{} {top}H{x0}V{bottom}H{}M{} {top}H{x1}V{bottom}H{}\"/>",
                x0 + 5,
                x0 + 5,
                x1 - 5,
                x1 - 5
            );
        }
    }
    if !inner.is_empty() {
        let _ = write!(
            out,
            "<text x=\"{centre}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
            y + 4,
            escape::svg(inner)
        );
    }
    out.push_str("</g>");
    let middle = element.col * CELL_W + element.width * CELL_W / 2;
    if let (Some(label), true) = (&glyph.above, element.row > 0) {
        label_text(out, label, middle, baseline(element.row - 1), "middle");
    }
    for (index, label) in glyph.below.iter().enumerate() {
        label_text(
            out,
            label,
            middle,
            baseline(element.row + 1 + index),
            "middle",
        );
    }
    if let Some(sign) = state_sign(element.state) {
        let _ = write!(
            out,
            "<text class=\"rg-b\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">{sign}</text>",
            x0.saturating_sub(14),
            y - 5
        );
    }
}

fn boxed(out: &mut String, element: &Element, shape: &BoxShape) {
    let (x, width) = (shape.col * CELL_W, shape.width * CELL_W);
    let (top, bottom) = (wire_y(shape.top), wire_y(shape.bottom));
    let _ = write!(
        out,
        "<rect class=\"rg-w rg-box\" x=\"{x}\" y=\"{top}\" width=\"{width}\" height=\"{}\"/>",
        bottom - top
    );
    let _ = write!(
        out,
        "<text class=\"rg-sym rg-b\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
        x + width / 2,
        baseline(shape.title_row),
        escape::svg(&element.mnemonic)
    );
    if let (Some(instance), true) = (&shape.instance, shape.top > 0) {
        label_text(
            out,
            instance,
            x + width / 2,
            baseline(shape.top - 1),
            "middle",
        );
    }
    for pin in &shape.pins {
        let y = baseline(pin.row);
        let name = escape::svg(&pin.name);
        let stub_y = wire_y(pin.row);
        match pin.side {
            PinSide::Listed => {
                let _ = write!(
                    out,
                    "<text class=\"rg-sub\" x=\"{}\" y=\"{y}\">{name}</text>",
                    x + 8
                );
                label_text(out, &pin.value, x + width - 8, y, "end");
            }
            PinSide::Left => {
                let _ = write!(
                    out,
                    "<text class=\"rg-sub\" x=\"{}\" y=\"{y}\">{name}</text>",
                    x + 5
                );
                if pin.negated {
                    let _ = write!(
                        out,
                        "<circle class=\"rg-w\" cx=\"{}\" cy=\"{stub_y}\" r=\"3\"/>",
                        x.saturating_sub(4)
                    );
                } else if !pin.value.text.is_empty() {
                    let _ = write!(
                        out,
                        "<path class=\"rg-w\" d=\"M{} {stub_y}H{x}\"/>",
                        x.saturating_sub(7)
                    );
                }
                label_text(out, &pin.value, x.saturating_sub(12), y, "end");
            }
            PinSide::Right => {
                let edge = x + width;
                let _ = write!(
                    out,
                    "<text class=\"rg-sub\" x=\"{}\" y=\"{y}\" text-anchor=\"end\">{name}</text>",
                    edge - 5
                );
                if pin.negated {
                    let _ = write!(
                        out,
                        "<circle class=\"rg-w\" cx=\"{}\" cy=\"{stub_y}\" r=\"3\"/>",
                        edge + 4
                    );
                } else if !pin.value.text.is_empty() {
                    let _ = write!(
                        out,
                        "<path class=\"rg-w\" d=\"M{edge} {stub_y}H{}\"/>",
                        edge + 7
                    );
                }
                label_text(out, &pin.value, edge + 12, y, "");
            }
        }
    }
    if let Some(sign) = state_sign(element.state) {
        let _ = write!(
            out,
            "<text class=\"rg-b\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">{sign}</text>",
            x + 10,
            baseline(shape.title_row)
        );
    }
}

fn element(out: &mut String, element: &Element) {
    let path: Vec<String> = element.path.iter().map(u32::to_string).collect();
    let mnemonic = escape::svg(&element.mnemonic);
    let _ = write!(
        out,
        "<g class=\"rg-el{}\" data-path=\"{}\" data-mnemonic=\"{mnemonic}\"",
        state_class(element.state),
        path.join(".")
    );
    if let Some(help) = element.help {
        let _ = write!(out, " data-help=\"{}\"", escape::svg(help));
    }
    if let Some(word) = state_word(element.state) {
        let _ = write!(out, " data-state=\"{word}\"");
    }
    out.push_str("><title>");
    out.push_str(&mnemonic);
    if let Some(help) = element.help {
        let _ = write!(out, ": {}", escape::svg(help));
    }
    if let Some(word) = state_word(element.state) {
        let _ = write!(out, " ({word})");
    }
    out.push_str("</title>");
    match &element.shape {
        Shape::Glyph(shape) => glyph(out, element, shape),
        Shape::Box(shape) => boxed(out, element, shape),
    }
    out.push_str("</g>");
}

/// The ladder itself: rails, wires and instructions, no number and no comment.
pub(crate) fn ladder(layout: &Layout) -> Block {
    let width = layout.cols * CELL_W;
    let height = layout.rows * ROW_H + 8;
    let mut body = String::new();
    for state in STATES {
        let mut d = String::new();
        for wire in layout.wires.iter().filter(|wire| wire.state == state) {
            let _ = write!(
                d,
                "M{} {}H{}",
                wire.col * CELL_W,
                wire_y(wire.row),
                (wire.col + wire.len) * CELL_W
            );
        }
        for riser in layout.risers.iter().filter(|riser| riser.state == state) {
            let x = riser.col * CELL_W + CELL_W / 2;
            let to = match riser.side {
                Side::Left => (riser.col + 1) * CELL_W,
                Side::Right => riser.col * CELL_W,
            };
            let _ = write!(
                d,
                "M{x} {}V{}H{to}",
                wire_y(riser.top),
                wire_y(riser.bottom)
            );
        }
        if !d.is_empty() {
            let _ = write!(
                body,
                "<path class=\"rg-w{}\" d=\"{d}\"/>",
                state_class(state)
            );
        }
    }
    for item in &layout.elements {
        element(&mut body, item);
    }
    let _ = write!(
        body,
        "<path class=\"rg-rail\" d=\"M{CELL_W} 2V{}M{} 2V{}\"/>",
        height - 2,
        width.saturating_sub(CELL_W),
        height - 2
    );
    Block {
        width,
        height,
        body,
    }
}

/// One line of plain text in a text block.
pub(crate) struct TextRow {
    /// Class added to the `<text>`: empty, `rg-add`, `rg-del`, `rg-sub`, `rg-b`...
    pub class: &'static str,
    /// The text, not yet escaped.
    pub text: String,
}

impl TextRow {
    /// A row in the default colour.
    pub(crate) fn plain(text: impl Into<String>) -> Self {
        Self {
            class: "",
            text: text.into(),
        }
    }

    /// A row in a class.
    pub(crate) fn classed(class: &'static str, text: impl Into<String>) -> Self {
        Self {
            class,
            text: text.into(),
        }
    }
}

/// Lines of text, one under the other, kept to [`MAX_TEXT_LINES`].
pub(crate) fn text_block(rows: &[TextRow]) -> Block {
    let mut body = String::new();
    let mut widest = 0;
    let shown = rows.len().min(MAX_TEXT_LINES);
    let mut draw = |index: usize, class: &str, text: &str| {
        widest = widest.max(text.chars().count());
        let class = if class.is_empty() {
            String::new()
        } else {
            format!(" class=\"{class}\"")
        };
        let _ = write!(
            body,
            "<text{class} x=\"4\" y=\"{}\" xml:space=\"preserve\">{}</text>",
            index * LINE_H + 12,
            escape::svg(&escape::terminal_line(text))
        );
    };
    for (index, row) in rows.iter().take(shown).enumerate() {
        draw(index, row.class, &row.text);
    }
    let mut lines = shown;
    if rows.len() > shown {
        draw(
            shown,
            "rg-sub",
            &format!("... {} more lines", rows.len() - shown),
        );
        lines += 1;
    }
    Block {
        width: text_width(widest) + 8,
        height: lines * LINE_H + 4,
        body,
    }
}

fn wrap(text: &str, cols: usize) -> Vec<String> {
    let mut out = Vec::new();
    for source in escape::terminal(text).lines() {
        let mut line = String::new();
        let mut len = 0;
        for word in source.split(' ') {
            let word_len = word.chars().count();
            if len > 0 && len + 1 + word_len > cols {
                out.push(std::mem::take(&mut line));
                len = 0;
            }
            if len > 0 {
                line.push(' ');
                len += 1;
            }
            // A single word longer than a line is cut rather than left to run on.
            let mut rest = word;
            while len == 0 && rest.chars().count() > cols {
                let at = rest
                    .char_indices()
                    .nth(cols)
                    .map(|(i, _)| i)
                    .unwrap_or(rest.len());
                out.push(rest[..at].to_string());
                rest = &rest[at..];
            }
            line.push_str(rest);
            len += rest.chars().count();
        }
        out.push(line);
    }
    out
}

fn comment_block(comment: &str) -> Block {
    let rows: Vec<TextRow> = wrap(comment, COMMENT_COLS)
        .into_iter()
        .map(|line| TextRow::classed("rg-cmt", line))
        .collect();
    let text = text_block(&rows);
    let (width, height) = (text.width + 8, text.height + 6);
    let body = format!(
        "<rect class=\"rg-cm\" x=\"0.5\" y=\"0.5\" width=\"{}\" height=\"{}\"/>{}",
        width - 1,
        height - 1,
        text.at(4, 3)
    );
    Block {
        width,
        height,
        body,
    }
}

/// Why an opaque block is not drawn, as a sentence.
pub fn opaque_notice(block: &OpaqueBlock) -> String {
    let kind = if block.kind.is_empty() {
        "This".to_string()
    } else {
        format!("{} content", block.kind)
    };
    match block.reason {
        // Nothing kept: saying "kept and compared" would be untrue. The
        // reader's own diagnostic says why.
        OpaqueReason::Unsupported if block.text.trim().is_empty() => {
            format!("{kind} is not drawn, and the reader kept none of it. Changes inside it will not be seen.")
        }
        OpaqueReason::Unsupported => {
            format!("{kind} is not drawn yet. It is kept and compared as text.")
        }
        OpaqueReason::Protected => format!("{kind} is protected by its author and stays closed."),
        OpaqueReason::NotSeriesParallel => {
            format!("{kind} is not a series and parallel circuit, so it is kept as text rather than guessed at.")
        }
        OpaqueReason::Unrecognised => {
            format!("{kind} was not recognised by the reader. It is kept as text.")
        }
    }
}

/// The notice shown for a rung nested too deeply to draw.
pub const TOO_DEEP: &str =
    "This rung is nested more deeply than any editor allows and is not drawn.";

/// The notice shown for a rung with more on it than is drawn
/// ([`layout::MAX_DRAWN_NODES`]). Its text form follows the notice.
pub const TOO_LARGE: &str = "This rung is too large to draw. Its text form:";

/// Why a ladder rung is not drawn, when it is not.
pub fn undrawn(rung: &Rung) -> Option<&'static str> {
    let node = rung.logic()?;
    if layout::too_deep(node) {
        Some(TOO_DEEP)
    } else if layout::too_large(node) {
        Some(TOO_LARGE)
    } else {
        None
    }
}

/// A rung too large to draw: the notice, and the start of its text form.
fn too_large_block(rung: &Rung) -> Block {
    let mut rows = vec![TextRow::classed("rg-sub", TOO_LARGE)];
    rows.extend(
        wrap(&rung.canonical_line(), COMMENT_COLS)
            .into_iter()
            .map(TextRow::plain),
    );
    text_block(&rows)
}

/// What a rung holds, drawn: the ladder, or its text lines, or a notice.
/// Returns the block and the row offset of the main wire inside it.
pub(crate) fn content(
    rung: &Rung,
    marks: &[NodeMark],
    convention: Convention,
    min_cols: usize,
) -> (Block, usize) {
    match &rung.content {
        RungContent::Ladder(_) if undrawn(rung) == Some(TOO_LARGE) => (too_large_block(rung), 12),
        RungContent::Ladder(node) => match layout::layout(node, marks, convention, min_cols) {
            Some(layout) => (ladder(&layout), baseline(layout.wire_row)),
            None => (text_block(&[TextRow::classed("rg-sub", TOO_DEEP)]), 12),
        },
        RungContent::Text { language, lines } => {
            let mut rows = vec![TextRow::classed("rg-sub", language.to_string())];
            rows.extend(lines.iter().map(TextRow::plain));
            (text_block(&rows), 12)
        }
        RungContent::Opaque(block) => {
            let mut rows = vec![TextRow::classed("rg-sub", opaque_notice(block))];
            rows.extend(block.text.lines().map(TextRow::plain));
            (text_block(&rows), 12)
        }
    }
}

/// The lines an editor shows above a rung besides its comment: the network
/// heading where the convention has one, a jump label, an online-edit state.
pub fn heading_lines(rung: &Rung, convention: Convention) -> Vec<String> {
    let mut heading: Vec<String> = Vec::new();
    if convention != Convention::Rockwell || rung.title.is_some() {
        heading.push(rung_heading(rung, convention));
    }
    if let Some(label) = &rung.label {
        heading.push(format!("Label {label}"));
    }
    if let Some(state) = &rung.edit_state {
        heading.push(format!("Edit state {state}"));
    }
    heading
}

/// A ladder with its number in a gutter and nothing else. `None` when the
/// rung is not ladder or is not drawn ([`undrawn`]).
pub(crate) fn numbered_ladder(
    rung: &Rung,
    marks: &[NodeMark],
    convention: Convention,
    min_cols: usize,
) -> Option<Block> {
    if undrawn(rung).is_some() {
        return None;
    }
    let layout = layout::layout(rung.logic()?, marks, convention, min_cols)?;
    let block = ladder(&layout);
    let body = format!(
        "<text class=\"rg-no\" x=\"{}\" y=\"{}\" text-anchor=\"end\">{}</text>{}",
        GUTTER - 6,
        baseline(layout.wire_row),
        rung.number,
        block.at(GUTTER, 0)
    );
    Some(Block {
        width: GUTTER + block.width,
        height: block.height,
        body,
    })
}

/// A whole rung: heading where the editor shows one, comment box, number
/// gutter and content.
pub(crate) fn framed(
    rung: &Rung,
    marks: &[NodeMark],
    convention: Convention,
    min_cols: usize,
) -> Block {
    let mut body = String::new();
    let mut y = 0;
    let mut width = 0;
    let heading = heading_lines(rung, convention);
    if !heading.is_empty() {
        let rows: Vec<TextRow> = heading
            .into_iter()
            .map(|line| TextRow::classed("rg-b", line))
            .collect();
        let block = text_block(&rows);
        body.push_str(&block.at(GUTTER, y));
        y += block.height;
        width = width.max(GUTTER + block.width);
    }
    if let Some(comment) = rung.comment.as_deref().filter(|c| !c.trim().is_empty()) {
        let block = comment_block(comment);
        body.push_str(&block.at(GUTTER + CELL_W, y + 2));
        y += block.height + 4;
        width = width.max(GUTTER + CELL_W + block.width);
    }
    let (block, number_y) = content(rung, marks, convention, min_cols);
    let _ = write!(
        body,
        "<text class=\"rg-no\" x=\"{}\" y=\"{}\" text-anchor=\"end\">{}</text>",
        GUTTER - 6,
        y + number_y,
        rung.number
    );
    body.push_str(&block.at(GUTTER, y));
    Block {
        width: width.max(GUTTER + block.width),
        height: y + block.height,
        body,
    }
}

/// Wraps a block in a complete `<svg>` element.
///
/// With a theme the SVG stands alone: it carries its own style rules and a
/// background. Without one it is meant for a page that already has
/// [`RUNG_CSS`] and the variables.
pub(crate) fn document(
    block: &Block,
    theme: Option<Theme>,
    label: &str,
    attributes: &str,
) -> String {
    let (width, height) = (block.width.max(1), block.height.max(1));
    // Inside an HTML page the element needs no namespace, and the page then
    // holds no URL of any kind.
    let namespace = if theme.is_some() {
        " xmlns=\"http://www.w3.org/2000/svg\""
    } else {
        ""
    };
    let mut out = format!(
        "<svg{namespace} class=\"rung-svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\" role=\"img\" aria-label=\"{}\"{attributes}>",
        escape::svg(&escape::terminal_line(label))
    );
    if let Some(theme) = theme {
        let _ = write!(
            out,
            "<style>{}</style><rect class=\"rg-bg\" width=\"{width}\" height=\"{height}\"/>",
            standalone_css(theme)
        );
    }
    out.push_str(&block.body);
    out.push_str("</svg>");
    out
}

/// Blocks placed one under the other with a gap.
pub(crate) fn stack(blocks: &[Block], gap: usize) -> Block {
    let mut out = Block::default();
    for block in blocks {
        if out.height > 0 {
            out.height += gap;
        }
        out.body.push_str(&block.at(0, out.height));
        out.height += block.height;
        out.width = out.width.max(block.width);
    }
    out
}

/// Two blocks side by side with a gap.
pub(crate) fn beside(left: &Block, right: &Block, gap: usize) -> Block {
    Block {
        width: left.width + gap + right.width,
        height: left.height.max(right.height),
        body: format!("{}{}", left.at(0, 0), right.at(left.width + gap, 0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_css_gives_every_variable_a_fallback() {
        let css = standalone_css(Theme::Light);
        assert!(css.contains("var(--rung-wire,#1f1f1f)"));
        assert!(!css.contains("var(--rung-wire)"));
        for (index, _) in css.match_indices("var(--rung-") {
            let end = css[index..].find(')').unwrap();
            assert!(
                css[index..index + end].contains(",#"),
                "{}",
                &css[index..index + end]
            );
        }
        assert!(!css.contains('<') && !css.contains("url("));
    }

    #[test]
    fn comments_wrap_on_words_and_cut_endless_ones() {
        assert_eq!(wrap("one two three", 7), vec!["one two", "three"]);
        assert_eq!(wrap("a\nb", 10), vec!["a", "b"]);
        let cut = wrap(&"x".repeat(25), 10);
        assert_eq!(
            cut.iter().map(String::len).collect::<Vec<_>>(),
            vec![10, 10, 5]
        );
    }

    fn chain(instructions: usize) -> Rung {
        use rung_model::{Instruction, Node};
        Rung::ladder(
            4,
            Node::series(
                (0..instructions)
                    .map(|index| {
                        Instruction::new("XIC")
                            .operand(format!("Permit_{index}"))
                            .into()
                    })
                    .collect(),
            ),
        )
    }

    #[test]
    fn a_rung_past_the_most_drawn_is_a_notice_and_the_start_of_its_text_form() {
        let most = chain(layout::MAX_DRAWN_NODES - 1);
        assert_eq!(undrawn(&most), None);
        assert!(framed(&most, &[], Convention::Rockwell, 0)
            .body
            .contains("data-tag=\"Permit_0\""));

        let huge = chain(200_000);
        assert_eq!(undrawn(&huge), Some(TOO_LARGE));
        let block = framed(&huge, &[], Convention::Rockwell, 0);
        assert!(
            block.body.len() < 20_000,
            "{} bytes drawn for a rung that is not drawn",
            block.body.len()
        );
        assert!(
            block.body.contains(TOO_LARGE)
                && block.body.contains("Permit_0")
                && block.body.contains("more lines")
        );
        assert!(!block.body.contains("data-tag"));
        assert!(numbered_ladder(&huge, &[], Convention::Rockwell, 0).is_none());
    }

    #[test]
    fn branches_with_nothing_on_them_count_towards_too_large() {
        use rung_model::Node;
        let empty = Rung::ladder(
            1,
            Node::parallel(
                (0..layout::MAX_DRAWN_NODES)
                    .map(|_| Node::series(Vec::new()))
                    .collect(),
            ),
        );
        assert_eq!(undrawn(&empty), Some(TOO_LARGE));
    }

    #[test]
    fn a_long_text_block_says_how_much_it_left_out() {
        let rows: Vec<TextRow> = (0..100)
            .map(|i| TextRow::plain(format!("line {i}")))
            .collect();
        let block = text_block(&rows);
        assert!(block.body.contains("... 40 more lines"));
        assert_eq!(block.body.matches("<text").count(), MAX_TEXT_LINES + 1);
    }
}
