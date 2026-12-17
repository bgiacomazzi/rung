//! The terminal back end: a laid-out rung as lines of text.
//!
//! Unicode box drawing by default, ASCII on request. A change is shown three
//! ways at once so that none of them is needed alone: a sign in front of the
//! operand or mnemonic (`+`, `-`, `~`), the line style of its wires (heavy
//! for added, broken for removed), and colour when colour is on.

use crate::layout::{BoxShape, Element, Glyph, GlyphKind, Layout, PinSide, Shape, Side};
use crate::{Charset, TextOptions};
use rung_diff::MarkState;
use rung_model::Convention;

/// A grid larger than this many cells is not drawn (a rung with tens of
/// thousands of instructions); its text form is printed instead.
pub(crate) const MAX_CELLS: usize = 4_000_000;

/// How a cell is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ink {
    /// Default colour.
    Plain,
    /// Less important: numbers, pin names, comments.
    Dim,
    /// The power rails.
    Rail,
    /// Added.
    Add,
    /// Removed.
    Del,
    /// Changed.
    Chg,
}

impl Ink {
    fn code(self) -> &'static str {
        match self {
            Ink::Plain => "",
            Ink::Dim => "2",
            Ink::Rail => "34",
            Ink::Add => "32",
            Ink::Del => "31",
            Ink::Chg => "33",
        }
    }

    /// The colour of a change mark.
    pub(crate) fn of(state: Option<MarkState>) -> Ink {
        match state {
            None => Ink::Plain,
            Some(MarkState::Added) => Ink::Add,
            Some(MarkState::Removed) => Ink::Del,
            Some(MarkState::Changed) => Ink::Chg,
        }
    }
}

/// The sign written in front of a marked instruction.
pub(crate) fn sign(state: Option<MarkState>) -> Option<char> {
    match state {
        None => None,
        Some(MarkState::Added) => Some('+'),
        Some(MarkState::Removed) => Some('-'),
        Some(MarkState::Changed) => Some('~'),
    }
}

/// Wraps `text` in the colour for `ink`, when colour is on.
pub(crate) fn paint(text: &str, ink: Ink, color: bool) -> String {
    if !color || ink == Ink::Plain || text.is_empty() {
        return text.to_string();
    }
    format!("\u{1b}[{}m{}\u{1b}[0m", ink.code(), text)
}

/// A contact, coil or bracket symbol as it is drawn on the wire, on its own:
/// `┤ ├`, `┤/├`, `(L)`, `[ONS]`. Used by the legend.
pub(crate) fn symbol_text(kind: GlyphKind, inner: &str, options: &TextOptions) -> String {
    let pen = Pen::new(options.charset, options.convention);
    let (open, close) = match kind {
        GlyphKind::Contact => pen.contact,
        GlyphKind::Coil => ('(', ')'),
        GlyphKind::Bracket => ('[', ']'),
    };
    let inner = if inner.is_empty() { " " } else { inner };
    format!("{open}{inner}{close}")
}

/// The caption under a rung drawn in place: which line style is the old
/// logic and which the new. Without it, and without colour, a replaced
/// instruction and its replacement read as two legs of a real branch.
pub(crate) fn in_place_caption(options: &TextOptions) -> String {
    let pen = Pen::new(options.charset, options.convention);
    let run = |c: char| c.to_string().repeat(3);
    format!(
        "{} with - was removed, {} with + was added. Both are drawn in one rung here; they are not parallel logic.",
        run(pen.wire_removed),
        run(pen.wire_added)
    )
}

/// The drawing characters of one charset and convention.
struct Pen {
    wire: char,
    wire_added: char,
    wire_removed: char,
    riser: char,
    riser_added: char,
    riser_removed: char,
    open_first: char,
    open_more: char,
    open_last: char,
    close_first: char,
    close_more: char,
    close_last: char,
    rail: char,
    rail_left: char,
    rail_right: char,
    box_corners: [char; 4],
    box_side: char,
    box_top: char,
    box_in: char,
    box_out: char,
    contact: (char, char),
    more: char,
    comment: char,
    negated_pin: char,
}

impl Pen {
    fn new(charset: Charset, convention: Convention) -> Self {
        match charset {
            Charset::Unicode => Pen {
                wire: '─',
                wire_added: '━',
                wire_removed: '╌',
                riser: '│',
                riser_added: '┃',
                riser_removed: '╎',
                open_first: '┬',
                open_more: '├',
                open_last: '└',
                close_first: '┬',
                close_more: '┤',
                close_last: '┘',
                rail: '│',
                rail_left: '├',
                rail_right: '┤',
                box_corners: ['┌', '┐', '└', '┘'],
                box_side: '│',
                box_top: '─',
                box_in: '┤',
                box_out: '├',
                contact: ('┤', '├'),
                more: '→',
                comment: '┆',
                negated_pin: '○',
            },
            Charset::Ascii => Pen {
                wire: '-',
                wire_added: '=',
                wire_removed: '.',
                riser: '|',
                riser_added: '|',
                riser_removed: ':',
                open_first: '+',
                open_more: '+',
                open_last: '+',
                close_first: '+',
                close_more: '+',
                close_last: '+',
                rail: '|',
                rail_left: '|',
                rail_right: '|',
                box_corners: ['+', '+', '+', '+'],
                box_side: '|',
                box_top: '-',
                box_in: '|',
                box_out: '|',
                contact: match convention {
                    Convention::Rockwell => (']', '['),
                    Convention::Iec | Convention::Siemens => ('|', '|'),
                },
                more: '>',
                comment: ':',
                negated_pin: 'o',
            },
        }
    }

    fn wire_for(&self, state: Option<MarkState>) -> char {
        match state {
            Some(MarkState::Added) => self.wire_added,
            Some(MarkState::Removed) => self.wire_removed,
            _ => self.wire,
        }
    }

    fn riser_for(&self, state: Option<MarkState>) -> char {
        match state {
            Some(MarkState::Added) => self.riser_added,
            Some(MarkState::Removed) => self.riser_removed,
            _ => self.riser,
        }
    }
}

/// The comment marker of a charset.
pub(crate) fn comment_mark(charset: Charset) -> char {
    Pen::new(charset, Convention::Rockwell).comment
}

struct Canvas {
    cols: usize,
    rows: usize,
    cells: Vec<(char, Ink)>,
}

impl Canvas {
    fn new(cols: usize, rows: usize) -> Self {
        Self {
            cols,
            rows,
            cells: vec![(' ', Ink::Plain); cols * rows],
        }
    }

    fn put(&mut self, col: usize, row: usize, ch: char, ink: Ink) {
        if col < self.cols && row < self.rows {
            self.cells[row * self.cols + col] = (ch, ink);
        }
    }

    fn get(&self, col: usize, row: usize) -> char {
        if col < self.cols && row < self.rows {
            self.cells[row * self.cols + col].0
        } else {
            ' '
        }
    }

    fn write(&mut self, col: usize, row: usize, text: &str, ink: Ink) {
        for (offset, ch) in text.chars().enumerate() {
            self.put(col + offset, row, ch, ink);
        }
    }

    /// Writes text centred in `width` columns starting at `col`.
    fn centre(&mut self, col: usize, width: usize, row: usize, text: &str, ink: Ink) {
        let len = text.chars().count();
        self.write(col + width.saturating_sub(len) / 2, row, text, ink);
    }

    /// Writes text so that it ends just before column `end`.
    fn right(&mut self, end: usize, row: usize, text: &str, ink: Ink) {
        let len = text.chars().count();
        if len <= end {
            self.write(end - len, row, text, ink);
        }
    }

    /// One row between two columns as a line of output, trailing blanks removed.
    fn line(&self, row: usize, from: usize, to: usize, color: bool) -> String {
        let cells = &self.cells[row * self.cols + from..row * self.cols + to];
        let end = cells
            .iter()
            .rposition(|(ch, _)| *ch != ' ')
            .map(|i| i + 1)
            .unwrap_or(0);
        let mut out = String::new();
        let mut run = String::new();
        let mut run_ink = Ink::Plain;
        for (ch, ink) in &cells[..end] {
            let ink = if *ch == ' ' { run_ink } else { *ink };
            if ink != run_ink {
                out.push_str(&paint(&run, run_ink, color));
                run.clear();
                run_ink = ink;
            }
            run.push(*ch);
        }
        out.push_str(&paint(&run, run_ink, color));
        out
    }

    fn is_blank(&self, row: usize, from: usize, to: usize) -> bool {
        self.cells[row * self.cols + from..row * self.cols + to]
            .iter()
            .all(|(ch, _)| *ch == ' ')
    }
}

fn with_sign(text: &str, state: Option<MarkState>) -> String {
    match sign(state) {
        Some(sign) if text.is_empty() => sign.to_string(),
        Some(sign) => format!("{sign} {text}"),
        None => text.to_string(),
    }
}

fn draw_glyph(canvas: &mut Canvas, pen: &Pen, element: &Element, glyph: &Glyph) {
    let ink = Ink::of(element.state);
    let (open, close) = match glyph.kind {
        GlyphKind::Contact => pen.contact,
        GlyphKind::Coil => ('(', ')'),
        GlyphKind::Bracket => ('[', ']'),
    };
    canvas.put(glyph.col, element.row, open, ink);
    canvas.put(glyph.col + glyph.width - 1, element.row, close, ink);
    canvas.centre(
        glyph.col + 1,
        glyph.width - 2,
        element.row,
        &glyph.inner,
        ink,
    );
    let above = glyph
        .above
        .as_ref()
        .map(|label| label.text.as_str())
        .unwrap_or("");
    if element.row > 0 {
        canvas.centre(
            element.col,
            element.width,
            element.row - 1,
            &with_sign(above, element.state),
            ink,
        );
    }
    for (index, label) in glyph.below.iter().enumerate() {
        canvas.centre(
            element.col,
            element.width,
            element.row + 1 + index,
            &label.text,
            ink,
        );
    }
}

fn draw_box(canvas: &mut Canvas, pen: &Pen, element: &Element, shape: &BoxShape) {
    let ink = Ink::of(element.state);
    let (left, right) = (shape.col, shape.col + shape.width - 1);
    for col in left + 1..right {
        canvas.put(col, shape.top, pen.box_top, ink);
        canvas.put(col, shape.bottom, pen.box_top, ink);
    }
    for row in shape.top + 1..shape.bottom {
        canvas.put(left, row, pen.box_side, ink);
        canvas.put(right, row, pen.box_side, ink);
    }
    let [top_left, top_right, bottom_left, bottom_right] = pen.box_corners;
    canvas.put(left, shape.top, top_left, ink);
    canvas.put(right, shape.top, top_right, ink);
    canvas.put(left, shape.bottom, bottom_left, ink);
    canvas.put(right, shape.bottom, bottom_right, ink);
    canvas.put(left, element.row, pen.box_in, ink);
    canvas.put(right, element.row, pen.box_out, ink);

    let title = with_sign(&element.mnemonic, element.state);
    if shape.title_row == element.row {
        canvas.write(left + 2, shape.title_row, &title, ink);
    } else {
        canvas.centre(left + 1, shape.width - 2, shape.title_row, &title, ink);
    }
    if let (Some(instance), true) = (&shape.instance, shape.top > 0) {
        canvas.centre(left, shape.width, shape.top - 1, &instance.text, ink);
    }
    let dim = if element.state.is_some() {
        ink
    } else {
        Ink::Dim
    };
    for pin in &shape.pins {
        match pin.side {
            PinSide::Listed => {
                canvas.write(left + 2, pin.row, &pin.name, dim);
                canvas.right(right - 1, pin.row, &pin.value.text, ink);
            }
            PinSide::Left => {
                canvas.write(left + 1, pin.row, &pin.name, dim);
                if !pin.value.text.is_empty() || pin.negated {
                    canvas.put(left, pin.row, pen.box_in, ink);
                    let stub = if pin.negated {
                        pen.negated_pin
                    } else {
                        pen.wire_for(element.state)
                    };
                    if left > 1 {
                        canvas.put(left - 1, pin.row, stub, ink);
                        canvas.right(left - 2, pin.row, &pin.value.text, ink);
                    }
                }
            }
            PinSide::Right => {
                canvas.right(right, pin.row, &pin.name, dim);
                if !pin.value.text.is_empty() || pin.negated {
                    canvas.put(right, pin.row, pen.box_out, ink);
                    let stub = if pin.negated {
                        pen.negated_pin
                    } else {
                        pen.wire_for(element.state)
                    };
                    canvas.put(right + 1, pin.row, stub, ink);
                    canvas.write(right + 3, pin.row, &pin.value.text, ink);
                }
            }
        }
    }
}

fn draw(layout: &Layout, pen: &Pen) -> Canvas {
    let mut canvas = Canvas::new(layout.cols, layout.rows);
    for wire in &layout.wires {
        let ch = pen.wire_for(wire.state);
        for col in wire.col..wire.col + wire.len {
            canvas.put(col, wire.row, ch, Ink::of(wire.state));
        }
    }
    for riser in &layout.risers {
        let ink = Ink::of(riser.state);
        let (first, more, last) = match riser.side {
            Side::Left => (pen.open_first, pen.open_more, pen.open_last),
            Side::Right => (pen.close_first, pen.close_more, pen.close_last),
        };
        // The top of a riser is either the main wire or the corner of the leg above.
        let above = canvas.get(riser.col, riser.top);
        let joint = if above == last && first != last {
            more
        } else {
            first
        };
        let joint = if above == more { more } else { joint };
        let top_ink = canvas
            .cells
            .get(riser.top * canvas.cols + riser.col)
            .map(|c| c.1)
            .unwrap_or(Ink::Plain);
        canvas.put(riser.col, riser.top, joint, top_ink);
        for row in riser.top + 1..riser.bottom {
            canvas.put(riser.col, row, pen.riser_for(riser.state), ink);
        }
        canvas.put(riser.col, riser.bottom, last, ink);
    }
    for element in &layout.elements {
        match &element.shape {
            Shape::Glyph(glyph) => draw_glyph(&mut canvas, pen, element, glyph),
            Shape::Box(shape) => draw_box(&mut canvas, pen, element, shape),
        }
    }
    if layout.cols > 0 {
        let last = layout.cols - 1;
        for row in 0..layout.rows {
            let (left, right) = if row == layout.wire_row {
                (pen.rail_left, pen.rail_right)
            } else {
                (pen.rail, pen.rail)
            };
            canvas.put(0, row, left, Ink::Rail);
            canvas.put(last, row, right, Ink::Rail);
        }
    }
    canvas
}

/// Where to cut a grid that is wider than the terminal: at the starts of the
/// outermost elements where possible, anywhere when one element is too wide.
fn chunks(layout: &Layout, available: usize) -> Vec<(usize, usize)> {
    if layout.cols <= available {
        return vec![(0, layout.cols)];
    }
    let room = available.saturating_sub(2).max(8);
    let mut out = Vec::new();
    let mut start = 0;
    while layout.cols - start > room {
        let limit = start + room;
        let cut = layout
            .breaks
            .iter()
            .copied()
            .filter(|at| *at > start && *at <= limit)
            .max()
            .unwrap_or(limit);
        out.push((start, cut));
        start = cut;
    }
    out.push((start, layout.cols));
    out
}

/// The laid-out rung as lines, each starting with `indent` and without a
/// line end. `None` when the grid is too large to draw.
pub(crate) fn ladder_lines(
    layout: &Layout,
    options: &TextOptions,
    indent: &str,
) -> Option<Vec<String>> {
    if layout
        .cols
        .checked_mul(layout.rows)
        .is_none_or(|cells| cells > MAX_CELLS)
    {
        return None;
    }
    let pen = Pen::new(options.charset, options.convention);
    let canvas = draw(layout, &pen);
    let available = options
        .width
        .map(|width| width.saturating_sub(indent.chars().count()).max(12))
        .unwrap_or(usize::MAX);
    let parts = chunks(layout, available);
    let mut lines = Vec::new();
    for (index, (from, to)) in parts.iter().copied().enumerate() {
        if index > 0 {
            lines.push(String::new());
        }
        let (first, last) = (index == 0, index + 1 == parts.len());
        for row in 0..canvas.rows {
            let on_wire = row == layout.wire_row;
            if !on_wire && canvas.is_blank(row, from, to) {
                continue;
            }
            let mut line = String::from(indent);
            if !first {
                line.push_str(&if on_wire {
                    paint(&pen.more.to_string(), Ink::Dim, options.color)
                } else {
                    " ".into()
                });
            }
            line.push_str(&canvas.line(row, from, to, options.color));
            if !last && on_wire {
                line.push_str(&paint(&pen.more.to_string(), Ink::Dim, options.color));
            }
            lines.push(line.trim_end().to_string());
        }
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::layout;
    use rung_model::{Instruction, Node, Symbol};

    fn rung() -> Node {
        Node::series(vec![
            Instruction::new("XIC")
                .operand("a")
                .with_symbol(Symbol::NO_CONTACT)
                .into(),
            Instruction::new("XIO")
                .operand("b")
                .with_symbol(Symbol::NC_CONTACT)
                .into(),
            Instruction::new("OTE")
                .operand("c")
                .with_symbol(Symbol::COIL)
                .into(),
        ])
    }

    fn lines(options: &TextOptions) -> Vec<String> {
        let layout = layout(&rung(), &[], options.convention, 0).unwrap();
        ladder_lines(&layout, options, "").unwrap()
    }

    #[test]
    fn ascii_uses_each_vendors_contact() {
        let rockwell = TextOptions {
            charset: Charset::Ascii,
            convention: Convention::Rockwell,
            ..TextOptions::default()
        };
        assert_eq!(lines(&rockwell)[1], "|---] [----]/[----( )---|");
        let siemens = TextOptions {
            charset: Charset::Ascii,
            convention: Convention::Siemens,
            ..TextOptions::default()
        };
        assert_eq!(lines(&siemens)[1], "|---| |----|/|----( )---|");
        assert!(lines(&rockwell).iter().all(|line| line.is_ascii()));
    }

    #[test]
    fn unicode_draws_the_rails_and_the_wire() {
        let options = TextOptions {
            convention: Convention::Rockwell,
            ..TextOptions::default()
        };
        assert_eq!(
            lines(&options),
            vec!["│    a      b      c    │", "├───┤ ├────┤/├────( )───┤"]
        );
    }

    #[test]
    fn a_wide_rung_is_cut_between_elements() {
        let options = TextOptions {
            charset: Charset::Ascii,
            convention: Convention::Rockwell,
            width: Some(14),
            ..TextOptions::default()
        };
        let out = lines(&options);
        assert!(out.iter().all(|line| line.chars().count() <= 14), "{out:?}");
        assert_eq!(out.iter().filter(|line| line.is_empty()).count(), 2);
        assert!(out[1].ends_with('>') && out[4].starts_with('>'));
    }

    #[test]
    fn colour_is_only_written_when_asked() {
        let plain = TextOptions {
            convention: Convention::Rockwell,
            ..TextOptions::default()
        };
        assert!(!lines(&plain).concat().contains('\u{1b}'));
        let colour = TextOptions {
            color: true,
            ..plain
        };
        assert!(lines(&colour).concat().contains("\u{1b}[34m"));
    }
}
