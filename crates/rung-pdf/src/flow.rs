//! Laying a document out: every block becomes pieces of a known height,
//! and the pieces go down the pages.
//!
//! A piece is never split. A paragraph, a table row, a line of a listing
//! and a part of a drawing are each one piece, so a page breaks between
//! them and never through one. A rung drawn above another is a part of
//! its own, so a change starts in the room a page has left and goes on
//! over the page. [`Block::Together`] makes one piece of several blocks
//! when they fit on a page.

use crate::drawing::{cuts, Drawing};
use crate::font::{printable, Face, Fonts};
use crate::paint::{line, pill_path, rect_path, Ink, Item, Rect, Stroke};
use crate::{Block, Document, ListLine, Span, Style, Table};
use std::rc::Rc;

/// Room between the paper's edge and the content, left, right and top.
const MARGIN: f32 = 36.0;
/// Room kept at the foot of a page, where the footer goes.
const FOOT: f32 = 46.0;
/// The footer's baseline, measured up from the paper's lower edge.
const FOOTER_BASELINE: f32 = 24.0;
const FOOTER_SIZE: f32 = 7.5;

const TITLE_SIZE: f32 = 16.0;
const HEADING_SIZE: f32 = 11.0;
const BODY_SIZE: f32 = 9.0;
const TABLE_SIZE: f32 = 8.0;
const LISTING_SIZE: f32 = 8.0;
/// Line height as a multiple of the type size.
const LEADING: f32 = 1.4;
/// Where the baseline sits in a line, as a multiple of the type size.
const BASELINE: f32 = 1.02;
/// Room between two blocks.
const BLOCK_GAP: f32 = 5.0;
/// Padding of a table cell: at the sides, and above and below.
const CELL_PAD: (f32, f32) = (4.0, 2.5);
/// The most lines a heading of a table's column is set in.
const MOST_HEADING_LINES: usize = 4;
/// A paragraph of more lines than this may break between its lines.
const WHOLE_PARAGRAPH_LINES: usize = 8;

/// The size a rung's own units are drawn at when there is room: its
/// 11-unit text comes out a little under 9 points.
const DRAWING_SCALE: f32 = 0.8;
/// The smallest size a drawing is shrunk to before it is cut into parts.
const DRAWING_MIN_SCALE: f32 = 0.6;

/// Something of a known height that goes on one page whole.
#[derive(Debug, Clone, Default)]
pub struct Piece {
    /// Height.
    pub height: f32,
    /// Room above it, unless it starts a page.
    pub space_above: f32,
    /// What is drawn, measured from the piece's top left corner.
    pub items: Vec<Item>,
    /// Never the last thing on a page: the next piece comes with it.
    pub keep_with_next: bool,
    /// A table's heading row, put above this piece when it starts a page.
    pub heading_row: Option<Rc<Piece>>,
}

/// A piece at its place on a page.
#[derive(Debug, Clone)]
pub struct Placed {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// What is drawn there.
    pub items: Rc<Vec<Item>>,
}

/// How a style is set at a base type size: face, size and colour.
fn set_in(style: Style, size: f32) -> (Face, f32, Ink) {
    match style {
        Style::Plain => (Face::Sans, size, Ink::BLACK),
        Style::Bold => (Face::SansBold, size, Ink::BLACK),
        Style::Dim => (Face::Sans, size, Ink::DIM),
        Style::Mono => (Face::Mono, size * 0.95, Ink::BLACK),
        Style::Marked(mark) => (Face::SansBold, size, mark.ink()),
        Style::Badge => (Face::SansBold, size * 0.78, Ink::WHITE),
        Style::Chip => (Face::Sans, size * 0.9, Ink::BLACK),
    }
}

/// Room inside the ends of a badge or a chip, as a multiple of the type size.
fn end_padding(style: Style) -> f32 {
    match style {
        Style::Badge => 0.38,
        Style::Chip => 0.5,
        _ => 0.0,
    }
}

/// A word, or a badge or chip: what a line is broken between.
struct Atom {
    text: String,
    style: Style,
    width: f32,
    /// Room before it when it is not first on its line.
    gap: f32,
    /// The text had a line break before it: it starts a line.
    starts_line: bool,
}

struct Wrapper<'a> {
    fonts: &'a Fonts,
    size: f32,
}

impl Wrapper<'_> {
    fn atom(&self, text: &str, style: Style, spaced: bool) -> Atom {
        let (face, size, _) = set_in(style, self.size);
        let width = self.fonts.width(face, size, text) + 2.0 * end_padding(style) * self.size;
        let gap = if spaced {
            self.fonts.width(Face::Sans, self.size, " ")
        } else {
            0.0
        };
        Atom {
            text: text.to_string(),
            style,
            width,
            gap,
            starts_line: false,
        }
    }

    /// Cuts a word wider than a line into parts that fit. A badge or a
    /// chip stays one box: its text is cut short, ending in an ellipsis.
    fn split(&self, atom: Atom, limit: f32, out: &mut Vec<Atom>) {
        if atom.width <= limit {
            out.push(atom);
            return;
        }
        let (face, size, _) = set_in(atom.style, self.size);
        if matches!(atom.style, Style::Badge | Style::Chip) {
            let room = limit - 2.0 * end_padding(atom.style) * self.size;
            out.push(self.atom(
                &cut_to(self.fonts, face, size, &atom.text, room),
                atom.style,
                atom.gap > 0.0,
            ));
            return;
        }
        let mut part = String::new();
        // The width of `part`, added up as `Fonts::width` adds it, so that
        // a word of any length is gone through once.
        let mut advances = 0.0;
        let mut spaced = atom.gap > 0.0;
        for c in atom.text.chars() {
            let advance = self.fonts.advance_of(face, c);
            if (advances + advance) * size / 1000.0 > limit && !part.is_empty() {
                out.push(self.atom(&part, atom.style, spaced));
                spaced = false;
                part.clear();
                advances = 0.0;
            }
            part.push(c);
            advances += advance;
        }
        out.push(self.atom(&part, atom.style, spaced));
    }

    fn atoms(&self, spans: &[Span], limit: f32) -> Vec<Atom> {
        let mut atoms = Vec::new();
        for span in spans {
            if matches!(span.style, Style::Badge | Style::Chip) {
                let text = printable(&span.text);
                if !text.trim().is_empty() {
                    self.split(
                        self.atom(text.trim(), span.style, !atoms.is_empty()),
                        limit,
                        &mut atoms,
                    );
                }
                continue;
            }
            // Spans stand apart like words, and a line of the text is a line on paper.
            let mut spaced = true;
            for (line, text) in span.text.split('\n').enumerate() {
                let mut starts_line = line > 0;
                for (index, word) in printable(text).split(' ').enumerate() {
                    spaced |= index > 0;
                    if word.is_empty() {
                        continue;
                    }
                    let first = atoms.len();
                    self.split(
                        self.atom(word, span.style, spaced && !atoms.is_empty()),
                        limit,
                        &mut atoms,
                    );
                    atoms[first].starts_line = starts_line;
                    starts_line = false;
                    spaced = false;
                }
            }
        }
        atoms
    }

    /// Breaks spans into lines no wider than `limit`.
    fn lines(&self, spans: &[Span], limit: f32) -> Vec<Vec<Atom>> {
        let mut lines: Vec<Vec<Atom>> = Vec::new();
        let mut used = 0.0;
        for atom in self.atoms(spans, limit) {
            let fits = !atom.starts_line
                && lines.last().is_some_and(|line| !line.is_empty())
                && used + atom.gap + atom.width <= limit;
            if fits {
                used += atom.gap + atom.width;
            } else {
                lines.push(Vec::new());
                used = atom.width;
            }
            lines.last_mut().expect("a line was just made").push(atom);
        }
        lines
    }

    fn line_height(&self) -> f32 {
        self.size * LEADING
    }

    /// Draws wrapped lines with their left edge at `x` and their top at `y`.
    fn draw(&self, lines: &[Vec<Atom>], x: f32, y: f32, items: &mut Vec<Item>) {
        /// As near as two measures of the same room come.
        const SAME: f32 = 0.001;
        for (index, atoms) in lines.iter().enumerate() {
            let baseline = y + index as f32 * self.line_height() + self.size * BASELINE;
            let mut pen = x;
            // The style of the text last drawn on this line, when the next
            // word may go on in the same run of text.
            let mut run: Option<Style> = None;
            for (position, atom) in atoms.iter().enumerate() {
                if position > 0 {
                    pen += atom.gap;
                }
                let (face, size, ink) = set_in(atom.style, self.size);
                let pad = end_padding(atom.style) * self.size;
                // Words in one style are one run of text with real spaces
                // between them wherever that puts them exactly where they
                // are measured to be: a reader can then select a sentence,
                // and a line is written once, not word by word.
                let space = if atom.gap.abs() < SAME {
                    Some("")
                } else if (atom.gap - self.fonts.width(face, size, " ")).abs() < SAME {
                    Some(" ")
                } else {
                    None
                };
                match (space, items.last_mut()) {
                    (Some(space), Some(Item::Text { text, .. }))
                        if run == Some(atom.style) && pad == 0.0 =>
                    {
                        text.push_str(space);
                        text.push_str(&atom.text);
                    }
                    _ => {
                        if pad > 0.0 {
                            let outline = Rect {
                                x: pen,
                                y: baseline - self.size * 0.86,
                                width: atom.width,
                                height: self.size * 1.12,
                            };
                            let (stroke, fill) = match atom.style {
                                Style::Badge => (None, Some(Ink::DIM)),
                                _ => (Some(Stroke::solid(0.6, Ink::BLACK)), None),
                            };
                            items.push(Item::Shape {
                                path: pill_path(outline),
                                stroke,
                                fill,
                            });
                        }
                        items.push(Item::Text {
                            x: pen + pad,
                            y: baseline,
                            face,
                            size,
                            ink,
                            text: atom.text.clone(),
                        });
                    }
                }
                run = (pad == 0.0).then_some(atom.style);
                pen += atom.width;
            }
        }
    }
}

/// The measures of the page a document is laid out on.
struct Layout<'a> {
    fonts: &'a Fonts,
    /// Width of the content.
    width: f32,
    /// Height of the content on one page.
    height: f32,
}

impl Layout<'_> {
    /// Wrapped lines of text. `kept` lines stay with the piece after them.
    fn paragraph(
        &self,
        spans: &[Span],
        size: f32,
        space_above: f32,
        kept: bool,
        out: &mut Vec<Piece>,
    ) {
        let wrapper = Wrapper {
            fonts: self.fonts,
            size,
        };
        let lines = wrapper.lines(spans, self.width);
        let groups: Vec<&[Vec<Atom>]> = if lines.len() <= WHOLE_PARAGRAPH_LINES {
            vec![&lines[..]]
        } else {
            lines.chunks(1).collect()
        };
        for (index, group) in groups.into_iter().enumerate() {
            let mut items = Vec::new();
            wrapper.draw(group, 0.0, 0.0, &mut items);
            let space_above = if index == 0 { space_above } else { 0.0 };
            out.push(Piece {
                height: group.len() as f32 * wrapper.line_height(),
                space_above,
                items,
                keep_with_next: kept,
                ..Piece::default()
            });
        }
    }

    /// One row. A row is never split between pages, so a cell holds at
    /// most `most_lines` lines; one cut short ends in an ellipsis.
    fn table_row(
        &self,
        widths: &[f32],
        cells: &[Vec<Span>],
        heading: bool,
        most_lines: usize,
    ) -> Piece {
        let wrapper = Wrapper {
            fonts: self.fonts,
            size: TABLE_SIZE,
        };
        let (pad_x, pad_y) = CELL_PAD;
        let cell = |(width, spans): (&f32, &Vec<Span>)| {
            let mut lines = wrapper.lines(spans, (width - 2.0 * pad_x).max(1.0));
            if lines.len() > most_lines {
                lines.truncate(most_lines);
                let ellipsis = wrapper.atom("\u{2026}", Style::Plain, true);
                match lines.last_mut() {
                    Some(last) if last.len() > 1 => {
                        *last.last_mut().expect("the line has atoms") = ellipsis
                    }
                    Some(last) => last.push(ellipsis),
                    None => {}
                }
            }
            lines
        };
        let wrapped: Vec<Vec<Vec<Atom>>> = widths.iter().zip(cells).map(cell).collect();
        let tallest = wrapped.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let height = tallest as f32 * wrapper.line_height() + 2.0 * pad_y;
        let mut items = Vec::new();
        if heading {
            let band = Rect {
                x: 0.0,
                y: 0.0,
                width: self.width,
                height,
            };
            items.push(Item::Shape {
                path: rect_path(band),
                stroke: None,
                fill: Some(Ink::TINT),
            });
        }
        let mut x = 0.0;
        for (width, lines) in widths.iter().zip(&wrapped) {
            wrapper.draw(lines, x + pad_x, pad_y, &mut items);
            x += width;
        }
        let under = if heading {
            Stroke::solid(0.6, Ink::DIM)
        } else {
            Stroke::solid(0.4, Ink::LINE)
        };
        items.push(line((0.0, height), (self.width, height), under));
        Piece {
            height,
            items,
            ..Piece::default()
        }
    }

    fn table(&self, table: &Table, out: &mut Vec<Piece>) {
        let shares: f32 = table
            .columns
            .iter()
            .map(|column| column.share.max(0.0))
            .sum();
        if shares <= 0.0 {
            return;
        }
        let widths: Vec<f32> = table
            .columns
            .iter()
            .map(|column| column.share.max(0.0) / shares * self.width)
            .collect();
        let heading_row = table
            .columns
            .iter()
            .any(|column| !column.title.is_empty())
            .then(|| {
                let titles: Vec<Vec<Span>> = table
                    .columns
                    .iter()
                    .map(|column| vec![Span::bold(column.title.as_str())])
                    .collect();
                Rc::new(Piece {
                    keep_with_next: true,
                    space_above: BLOCK_GAP,
                    ..self.table_row(&widths, &titles, true, MOST_HEADING_LINES)
                })
            });
        // What a page has left for one row under the heading row.
        let room =
            self.height - heading_row.as_ref().map_or(0.0, |row| row.height) - 2.0 * CELL_PAD.1;
        let most_lines = ((room / (TABLE_SIZE * LEADING)).floor() as usize).max(1);
        if let Some(heading_row) = &heading_row {
            out.push(heading_row.as_ref().clone());
        }
        for (index, cells) in table.rows.iter().enumerate() {
            let space_above = if index == 0 && heading_row.is_none() {
                BLOCK_GAP
            } else {
                0.0
            };
            out.push(Piece {
                heading_row: heading_row.clone(),
                space_above,
                ..self.table_row(&widths, cells, false, most_lines)
            });
        }
    }

    fn listing(&self, lines: &[ListLine], out: &mut Vec<Piece>) {
        let advance = self.fonts.width(Face::Mono, LISTING_SIZE, "0");
        let digits = lines
            .iter()
            .filter_map(|line| line.number)
            .max()
            .map_or(0, |most| most.to_string().len());
        // A sign, the number, and two spaces before the text.
        let gutter = (digits + 4) as f32 * advance;
        let per_line = (((self.width - gutter) / advance).floor() as usize).max(8);
        let line_height = LISTING_SIZE * LEADING;
        for (index, line) in lines.iter().enumerate() {
            let ink = line.mark.map_or(Ink::BLACK, |mark| mark.ink());
            let sign = match line.mark {
                Some(crate::Mark::Added) => "+",
                Some(crate::Mark::Removed) => "\u{2212}",
                Some(crate::Mark::Changed) => "~",
                None => " ",
            };
            let number = line
                .number
                .map(|number| number.to_string())
                .unwrap_or_default();
            let label = format!("{sign} {number:>digits$}");
            let chars: Vec<char> = printable(&line.text).chars().collect();
            let rows: Vec<String> = if chars.is_empty() {
                vec![String::new()]
            } else {
                chars
                    .chunks(per_line)
                    .map(|row| row.iter().collect())
                    .collect()
            };
            let label_ink = if line.mark.is_some() { ink } else { Ink::DIM };
            let label = Item::Text {
                x: 0.0,
                y: LISTING_SIZE * BASELINE,
                face: Face::Mono,
                size: LISTING_SIZE,
                ink: label_ink,
                text: label,
            };
            let row = |text: &String, y: f32| Item::Text {
                x: gutter,
                y: y + LISTING_SIZE * BASELINE,
                face: Face::Mono,
                size: LISTING_SIZE,
                ink,
                text: text.clone(),
            };
            let space_above = if index == 0 { BLOCK_GAP } else { 0.0 };
            let height = rows.len() as f32 * line_height;
            if height <= self.height {
                let mut items = vec![label];
                items.extend(
                    rows.iter()
                        .enumerate()
                        .map(|(at, text)| row(text, at as f32 * line_height)),
                );
                out.push(Piece {
                    height,
                    space_above,
                    items,
                    ..Piece::default()
                });
                continue;
            }
            // A line that fills more than a page goes on from page to page.
            out.push(Piece {
                height: line_height,
                space_above,
                items: vec![label, row(&rows[0], 0.0)],
                ..Piece::default()
            });
            out.extend(rows[1..].iter().map(|text| Piece {
                height: line_height,
                items: vec![row(text, 0.0)],
                ..Piece::default()
            }));
        }
    }

    /// A drawing at the size it reads best at, in as many parts as it takes.
    fn drawing(&self, drawing: &Drawing, out: &mut Vec<Piece>) {
        let fit = self.width / drawing.width;
        let scale = if fit >= DRAWING_SCALE {
            DRAWING_SCALE
        } else {
            fit.max(DRAWING_MIN_SCALE)
        };
        let across = stretches(
            &cuts(drawing.width, self.width / scale, &drawing.solid_x, &[]),
            &[],
            drawing.width,
            scale,
        );
        // A rung under another is a part of its own: a page may end between the two.
        let down = stretches(
            &cuts(
                drawing.height,
                self.height / scale,
                &drawing.solid_y,
                &drawing.seams,
            ),
            &drawing.seams,
            drawing.height,
            scale,
        );
        let cut_line = Stroke {
            width: 0.5,
            ink: Ink::DIM,
            dash: Some([2.0, 2.0]),
        };
        // A drawing in one part is drawn as it is. Each of several parts
        // carries only what reaches into it, so that a drawing in a
        // hundred parts is not written a hundred times. Every item is put
        // straight into the parts it reaches, so that a drawing in
        // thousands of parts is not looked through thousands of times.
        let whole = across.len() == 1 && down.len() == 1;
        let mut shown: Vec<Vec<Item>> = if whole {
            Vec::new()
        } else {
            vec![Vec::new(); across.len() * down.len()]
        };
        if !whole {
            for item in drawing.items.iter() {
                // What marks nothing is in no part.
                let Some(reach) = item.reach(self.fonts) else {
                    continue;
                };
                for strip in reached(&across, reach.x, reach.x + reach.width) {
                    for band in reached(&down, reach.y, reach.y + reach.height) {
                        shown[strip * down.len() + band].push(item.clone());
                    }
                }
            }
        }
        let mut shown = shown.into_iter();
        let mut first = true;
        for strip in &across {
            // The band above this one ended at a seam: the room between the
            // two rungs is in the bands, and none is added.
            let mut under_seam = false;
            for band in &down {
                let (width, height) = (strip.length * scale, band.length * scale);
                let window = Rect {
                    x: -strip.hair_before,
                    y: -band.hair_before,
                    width: strip.window,
                    height: band.window,
                };
                let inside = if whole {
                    drawing.items.clone()
                } else {
                    Rc::new(shown.next().unwrap_or_default())
                };
                let mut items = vec![Item::Group {
                    x: -strip.from * scale,
                    y: -band.from * scale,
                    scale,
                    window: Some(window),
                    items: inside,
                }];
                if strip.cut {
                    items.push(line((width + 2.0, 0.0), (width + 2.0, height), cut_line));
                }
                if band.cut {
                    items.push(line((0.0, height + 2.0), (width, height + 2.0), cut_line));
                }
                let space_above = match (first, under_seam) {
                    (true, _) => BLOCK_GAP,
                    (false, true) => 0.0,
                    (false, false) => BLOCK_GAP * 2.0,
                };
                out.push(Piece {
                    height: height + 3.0,
                    space_above,
                    items,
                    ..Piece::default()
                });
                first = false;
                under_seam = !band.last && !band.cut;
            }
        }
    }

    /// Several pieces as one, when together they fit on a page.
    fn together(&self, pieces: Vec<Piece>, out: &mut Vec<Piece>) {
        let height: f32 = pieces
            .iter()
            .enumerate()
            .map(|(index, piece)| piece.height + if index > 0 { piece.space_above } else { 0.0 })
            .sum();
        let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else {
            return;
        };
        if height > self.height {
            out.extend(pieces);
            return;
        }
        let mut whole = Piece {
            height,
            space_above: first.space_above,
            keep_with_next: last.keep_with_next,
            ..Piece::default()
        };
        let mut y = 0.0;
        for (index, piece) in pieces.into_iter().enumerate() {
            if index > 0 {
                y += piece.space_above;
            }
            whole.items.push(Item::Group {
                x: 0.0,
                y,
                scale: 1.0,
                window: None,
                items: Rc::new(piece.items),
            });
            y += piece.height;
        }
        out.push(whole);
    }

    fn block(&self, block: &Block, out: &mut Vec<Piece>) {
        match block {
            Block::Title(text) => {
                self.paragraph(&[Span::bold(text.as_str())], TITLE_SIZE, 0.0, true, out)
            }
            Block::Heading(text) => self.paragraph(
                &[Span::bold(text.as_str())],
                HEADING_SIZE,
                BLOCK_GAP * 3.0,
                true,
                out,
            ),
            Block::Line(spans) => self.paragraph(spans, BODY_SIZE, BLOCK_GAP * 0.6, false, out),
            Block::Caption(spans) => self.paragraph(spans, BODY_SIZE, BLOCK_GAP * 0.6, true, out),
            Block::Table(table) => self.table(table, out),
            Block::Drawing(drawing) => self.drawing(drawing, out),
            Block::Listing(lines) => self.listing(lines, out),
            Block::Together(blocks) => {
                let mut pieces = Vec::new();
                for block in blocks {
                    self.block(block, &mut pieces);
                }
                self.together(pieces, out);
            }
            Block::Rule => out.push(Piece {
                height: 1.0,
                space_above: BLOCK_GAP * 2.0,
                items: vec![line(
                    (0.0, 0.5),
                    (self.width, 0.5),
                    Stroke::solid(0.5, Ink::LINE),
                )],
                ..Piece::default()
            }),
            Block::Gap => out.push(Piece {
                height: BLOCK_GAP * 2.0,
                ..Piece::default()
            }),
        }
    }
}

/// One part of a drawing along one direction: a strip from left to right,
/// or a band from top to bottom.
struct Stretch {
    /// Where it starts and how long it is, in the drawing's own units.
    from: f32,
    length: f32,
    /// A hair of room at the drawing's own edge, on paper, so that a line
    /// along the edge is not thinned. At a cut there is none: what starts
    /// there belongs to the next part.
    hair_before: f32,
    /// The length of the part's window on paper, hairs included.
    window: f32,
    /// What the window shows, in the drawing's own units.
    shown: (f32, f32),
    /// The drawing ends with this part.
    last: bool,
    /// The part ends at a cut through the drawing, not at a seam of it.
    cut: bool,
}

/// The parts between the `ends` of a drawing `length` long, drawn at
/// `scale`. Those of the ends that are among `seams`, which are in order,
/// are not cuts.
fn stretches(ends: &[f32], seams: &[f32], length: f32, scale: f32) -> Vec<Stretch> {
    const HAIR: f32 = 1.5;
    let part = |ends: &[f32]| {
        let (from, to) = (ends[0], ends[1]);
        let last = to >= length;
        let cut = !last && seams.binary_search_by(|seam| seam.total_cmp(&to)).is_err();
        let hair_before = if from == 0.0 { HAIR } else { 0.0 };
        let window = (to - from) * scale + hair_before + if last { HAIR } else { 0.0 };
        let shown_from = from - hair_before / scale;
        Stretch {
            from,
            length: to - from,
            hair_before,
            window,
            shown: (shown_from, shown_from + window / scale),
            last,
            cut,
        }
    };
    ends.windows(2).map(part).collect()
}

/// Which of the parts show something that reaches from `low` to `high`.
/// What the parts show starts later and ends later from one to the next.
fn reached(parts: &[Stretch], low: f32, high: f32) -> std::ops::Range<usize> {
    let first = parts.partition_point(|part| part.shown.1 < low);
    let end = parts.partition_point(|part| part.shown.0 <= high);
    first..end.max(first)
}

/// The room each piece needs on the page it goes on: its own, and that of
/// the pieces that have to end up on the same page, when a page `height`
/// high holds them all. Worked out from the last piece back, so that a
/// long run of pieces that stay together is gone through once.
fn needed(pieces: &[Piece], height: f32) -> Vec<f32> {
    let mut needed = vec![0.0; pieces.len()];
    // The room of the piece after this one and of all that stay with it.
    let mut after = 0.0;
    for index in (0..pieces.len()).rev() {
        let piece = &pieces[index];
        let kept = match pieces.get(index + 1) {
            Some(next) if piece.keep_with_next => piece.height + next.space_above + after,
            _ => piece.height,
        };
        needed[index] = if kept <= height { kept } else { piece.height };
        after = kept;
    }
    needed
}

/// What a document says when Chinese, Japanese or Korean text in it is
/// printed as boxes, and when any other text is.
pub const CJK_AS_BOXES: &str = "Chinese, Japanese and Korean text is printed as boxes. The file keeps the text for search and copy.";
pub const SOME_AS_BOXES: &str =
    "Some characters are printed as boxes. The file keeps the text for search and copy.";

/// True for the characters of Chinese, Japanese and Korean writing: the
/// Han characters, kana, Hangul, and the punctuation and full-width forms
/// set with them.
fn is_cjk(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x11ff | 0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xffef | 0x20000..=0x3ffff)
}

/// The sentence for a document some of whose characters the fonts have no
/// shape for: each is printed as the font's empty box. `None` when every
/// character has its shape.
fn boxes_sentence(pieces: &[Piece], fonts: &Fonts) -> Option<&'static str> {
    /// Whether text without a shape was met, of the three scripts and of any other.
    fn look(items: &[Item], fonts: &Fonts, met: &mut (bool, bool)) {
        for item in items {
            match item {
                Item::Text { face, text, .. } if !text.is_ascii() => {
                    for c in text
                        .chars()
                        .filter(|c| !c.is_ascii() && fonts.shape(*face, *c) == Some(0))
                    {
                        if is_cjk(c) {
                            met.0 = true;
                        } else {
                            met.1 = true;
                        }
                    }
                }
                Item::Group { items, .. } => look(items, fonts, met),
                Item::Text { .. } | Item::Shape { .. } => {}
            }
        }
    }
    let mut met = (false, false);
    for piece in pieces {
        look(&piece.items, fonts, &mut met);
        if let Some(heading_row) = &piece.heading_row {
            look(&heading_row.items, fonts, &mut met);
        }
    }
    match met {
        (_, true) => Some(SOME_AS_BOXES),
        (true, false) => Some(CJK_AS_BOXES),
        (false, false) => None,
    }
}

/// Text cut to `limit` wide, ending in an ellipsis where it was cut.
fn cut_to(fonts: &Fonts, face: Face, size: f32, text: &str, limit: f32) -> String {
    if fonts.width(face, size, text) <= limit {
        return text.to_string();
    }
    let ellipsis = fonts.width(face, size, "\u{2026}");
    let mut kept = String::new();
    let mut advances = 0.0;
    for c in text.chars() {
        advances += fonts.advance_of(face, c);
        if advances * size / 1000.0 + ellipsis > limit {
            break;
        }
        kept.push(c);
    }
    format!("{}\u{2026}", kept.trim_end())
}

/// The footer of page `number` of `count`.
fn footer(document: &Document, fonts: &Fonts, number: usize, count: usize) -> Placed {
    let (width, height) = document.paper.size();
    let content = width - 2.0 * MARGIN;
    let text = |x: f32, text: String| Item::Text {
        x,
        y: 0.0,
        face: Face::Sans,
        size: FOOTER_SIZE,
        ink: Ink::DIM,
        text,
    };
    let measure = |text: &str| fonts.width(Face::Sans, FOOTER_SIZE, text);
    let left = printable(&document.footer);
    let right = format!("Page {number} of {count}");
    // The middle gets what the two ends leave, and stays centred on the page.
    let room = content - 2.0 * (measure(&left).max(measure(&right)) + 12.0);
    let middle = cut_to(
        fonts,
        Face::Sans,
        FOOTER_SIZE,
        &printable(&document.running),
        room.max(0.0),
    );
    let items = vec![
        line(
            (0.0, -FOOTER_SIZE * 1.6),
            (content, -FOOTER_SIZE * 1.6),
            Stroke::solid(0.5, Ink::LINE),
        ),
        text((content - measure(&middle)) / 2.0, middle),
        text(content - measure(&right), right),
        text(0.0, left),
    ];
    Placed {
        x: MARGIN,
        y: height - FOOTER_BASELINE,
        items: Rc::new(items),
    }
}

/// Lays the document out: what is drawn on each page, footers included.
pub fn pages(document: &Document, fonts: &Fonts) -> Vec<Vec<Placed>> {
    pages_of(document, document.blocks.iter(), fonts)
}

/// Lays the document out and takes its content: each block is let go as
/// soon as it is measured, so a long document is not held as blocks and
/// as pages at once.
pub fn pages_taking_content(document: &mut Document, fonts: &Fonts) -> Vec<Vec<Placed>> {
    let blocks = std::mem::take(&mut document.blocks);
    pages_of(document, blocks.into_iter(), fonts)
}

/// Lays `blocks` out as the content of `document`.
fn pages_of<B: std::borrow::Borrow<Block>>(
    document: &Document,
    blocks: impl Iterator<Item = B>,
    fonts: &Fonts,
) -> Vec<Vec<Placed>> {
    let (paper_width, paper_height) = document.paper.size();
    let layout = Layout {
        fonts,
        width: paper_width - 2.0 * MARGIN,
        height: paper_height - MARGIN - FOOT,
    };
    let mut pieces = Vec::new();
    // Where the pieces of the title end, when the document starts with one.
    let mut under_title = 0;
    for (index, block) in blocks.enumerate() {
        let block = block.borrow();
        layout.block(block, &mut pieces);
        if index == 0 && matches!(block, Block::Title(_)) {
            under_title = pieces.len();
        }
    }
    // A document with text its fonts cannot print says so before anything else.
    if let Some(sentence) = boxes_sentence(&pieces, fonts) {
        let mut said = Vec::new();
        layout.paragraph(
            &[Span::dim(sentence)],
            BODY_SIZE,
            BLOCK_GAP * 0.6,
            false,
            &mut said,
        );
        pieces.splice(under_title..under_title, said);
    }

    let needed = needed(&pieces, layout.height);

    let mut pages: Vec<Vec<Placed>> = vec![Vec::new()];
    // How far down the current page is filled.
    let mut filled = 0.0;
    let place = |pages: &mut Vec<Vec<Placed>>, filled: &mut f32, items: Vec<Item>, height: f32| {
        let page = pages.last_mut().expect("there is always a page");
        page.push(Placed {
            x: MARGIN,
            y: MARGIN + *filled,
            items: Rc::new(items),
        });
        *filled += height;
    };
    for (piece, needed) in pieces.into_iter().zip(needed) {
        let at_top = filled == 0.0;
        if !at_top && filled + piece.space_above + needed > layout.height {
            pages.push(Vec::new());
            filled = 0.0;
            if let Some(heading_row) = &piece.heading_row {
                place(
                    &mut pages,
                    &mut filled,
                    heading_row.items.clone(),
                    heading_row.height,
                );
            }
        } else if !at_top {
            filled += piece.space_above;
        }
        place(&mut pages, &mut filled, piece.items, piece.height);
    }

    let count = pages.len();
    for (index, page) in pages.iter_mut().enumerate() {
        page.push(footer(document, fonts, index + 1, count));
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Paper};

    fn document(blocks: Vec<Block>) -> Document {
        Document {
            paper: Paper::A4,
            footer: "Rung 0.1.0".into(),
            running: "a.L5X".into(),
            blocks,
            ..Document::default()
        }
    }

    fn texts(items: &[Item], out: &mut Vec<String>) {
        for item in items {
            match item {
                Item::Text { text, .. } => out.push(text.clone()),
                Item::Group { items, .. } => texts(items, out),
                Item::Shape { .. } => {}
            }
        }
    }

    fn page_texts(page: &[Placed]) -> Vec<String> {
        let mut out = Vec::new();
        for placed in page {
            texts(&placed.items, &mut out);
        }
        out
    }

    fn row(index: usize) -> Vec<Vec<Span>> {
        vec![
            vec![Span::mono(format!("Tag_{index}"))],
            vec![Span::plain("reads")],
        ]
    }

    #[test]
    fn every_page_has_its_footer_and_its_number() {
        let lines: Vec<ListLine> = (1..=200)
            .map(|number| ListLine {
                number: Some(number),
                mark: None,
                text: format!("x := {number};"),
            })
            .collect();
        let pages = pages(
            &document(vec![Block::Title("Report".into()), Block::Listing(lines)]),
            Fonts::shared(),
        );
        assert!(pages.len() >= 3);
        for (index, page) in pages.iter().enumerate() {
            let texts = page_texts(page);
            assert!(
                texts.contains(&format!("Page {} of {}", index + 1, pages.len())),
                "{texts:?}"
            );
            assert!(
                texts.contains(&"Rung 0.1.0".to_string()) && texts.contains(&"a.L5X".to_string())
            );
        }
        let all: Vec<String> = pages.iter().flat_map(|page| page_texts(page)).collect();
        assert!(all.contains(&"x := 1;".to_string()) && all.contains(&"x := 200;".to_string()));
    }

    #[test]
    fn nothing_is_placed_below_the_content_area_but_the_footer() {
        let lines: Vec<ListLine> = (1..=300)
            .map(|number| ListLine {
                number: Some(number),
                mark: None,
                text: "y".repeat(400),
            })
            .collect();
        let document = document(vec![Block::Listing(lines)]);
        let (_, height) = document.paper.size();
        for page in pages(&document, Fonts::shared()) {
            let (footer, content) = page.split_last().unwrap();
            assert!(footer.y > height - FOOT);
            assert!(content
                .iter()
                .all(|placed| placed.y >= MARGIN && placed.y < height - FOOT));
        }
    }

    #[test]
    fn a_table_repeats_its_heading_row_on_each_page() {
        let table = Table {
            columns: vec![Column::new("Tag", 2.0), Column::new("Access", 1.0)],
            rows: (0..120).map(row).collect(),
        };
        let pages = pages(&document(vec![Block::Table(table)]), Fonts::shared());
        assert!(pages.len() >= 2);
        for page in &pages {
            let texts = page_texts(page);
            assert_eq!(
                texts.iter().filter(|text| *text == "Tag").count(),
                1,
                "{texts:?}"
            );
            assert_eq!(texts.first().map(String::as_str), Some("Tag"));
        }
    }

    #[test]
    fn a_heading_is_never_left_at_the_foot_of_a_page() {
        // Enough lines to leave room for the heading and not for the first row under it.
        for filler in 30..60 {
            let lines: Vec<ListLine> = (0..filler).map(|_| ListLine::default()).collect();
            let table = Table {
                columns: vec![Column::new("Tag", 1.0), Column::new("Access", 1.0)],
                rows: (0..3).map(row).collect(),
            };
            let pages = pages(
                &document(vec![
                    Block::Listing(lines),
                    Block::Heading("Uses".into()),
                    Block::Table(table),
                ]),
                Fonts::shared(),
            );
            for page in &pages {
                let texts = page_texts(page);
                if texts.contains(&"Uses".to_string()) {
                    assert!(
                        texts.contains(&"Tag_0".to_string()),
                        "{filler} lines: the heading is alone at the foot of its page"
                    );
                }
            }
        }
    }

    #[test]
    fn blocks_kept_together_move_to_the_next_page_together() {
        let group = || {
            Block::Together(vec![
                Block::Line(vec![Span::plain("first")]),
                Block::Listing(
                    (0..20)
                        .map(|_| ListLine {
                            text: "inside".into(),
                            ..ListLine::default()
                        })
                        .collect(),
                ),
            ])
        };
        let pages = pages(
            &document((0..8).map(|_| group()).collect()),
            Fonts::shared(),
        );
        assert!(pages.len() >= 2);
        for page in &pages {
            let texts = page_texts(page);
            let firsts = texts.iter().filter(|text| *text == "first").count();
            let insides = texts.iter().filter(|text| *text == "inside").count();
            assert_eq!(insides, firsts * 20);
        }
    }

    fn layout() -> Layout<'static> {
        let (width, height) = Paper::A4.size();
        Layout {
            fonts: Fonts::shared(),
            width: width - 2.0 * MARGIN,
            height: height - MARGIN - FOOT,
        }
    }

    fn piece_texts(pieces: &[Piece]) -> Vec<String> {
        let mut out = Vec::new();
        for piece in pieces {
            texts(&piece.items, &mut out);
        }
        out
    }

    #[test]
    fn a_line_of_the_text_is_a_line_on_paper() {
        let wrapper = Wrapper {
            fonts: Fonts::shared(),
            size: BODY_SIZE,
        };
        let lines = wrapper.lines(
            &[
                Span::plain("\nStops the pump\n\nwhen the tank is low\n"),
                Span::mono("LSL_101"),
            ],
            400.0,
        );
        let words: Vec<Vec<&str>> = lines
            .iter()
            .map(|line| line.iter().map(|atom| atom.text.as_str()).collect())
            .collect();
        assert_eq!(
            words,
            [
                vec!["Stops", "the", "pump"],
                vec!["when", "the", "tank", "is", "low", "LSL_101"]
            ]
        );
    }

    #[test]
    fn words_in_one_style_are_one_run_of_text_where_they_were_measured_to_be() {
        let fonts = Fonts::shared();
        let wrapper = Wrapper {
            fonts,
            size: BODY_SIZE,
        };
        let spans = [
            Span::plain("Stops the pump"),
            Span::plain("when low."),
            Span::mono("LSL_101"),
            Span::new(Style::Chip, "trip"),
            Span::bold("Two words"),
            Span::mono("x".repeat(200)),
        ];
        let lines = wrapper.lines(&spans, 500.0);
        let mut items = Vec::new();
        wrapper.draw(&lines, 0.0, 0.0, &mut items);
        let mut runs = Vec::new();
        texts(&items, &mut runs);
        // Bold words stand the width of a plain space apart, which is not
        // the width of a bold one: they stay where they are, a run each.
        assert_eq!(
            runs[..5],
            [
                "Stops the pump when low.",
                "LSL_101",
                "trip",
                "Two",
                "words"
            ]
        );
        // The long name is cut where the line ends, and each part is its own run.
        assert!(runs.len() > 6 && runs[5..].iter().all(|run| run.chars().all(|c| c == 'x')));
        // A run starts where its first word was measured to start.
        let starts: Vec<f32> = items
            .iter()
            .filter_map(|item| {
                if let Item::Text { x, .. } = item {
                    Some(*x)
                } else {
                    None
                }
            })
            .collect();
        let gap = fonts.width(Face::Sans, BODY_SIZE, " ");
        let sentence = fonts.width(Face::Sans, BODY_SIZE, "Stops the pump when low.");
        assert!((starts[1] - (sentence + gap)).abs() < 0.01, "{starts:?}");
    }

    #[test]
    fn a_cell_too_long_for_a_page_is_cut_and_says_so() {
        let layout = layout();
        let long = vec![
            vec![Span::mono("Guard")],
            vec![Span::plain("word ".repeat(30_000))],
        ];
        let table = Table {
            columns: vec![Column::new("Tag", 1.0), Column::new("Description", 1.0)],
            rows: vec![row(1), long, row(2)],
        };
        let mut pieces = Vec::new();
        layout.table(&table, &mut pieces);
        let heading = pieces[0].height;
        assert!(
            pieces
                .iter()
                .all(|piece| piece.height + heading <= layout.height),
            "a row and its heading fit on a page"
        );
        let texts = piece_texts(&pieces);
        let all = texts.join(" ");
        assert_eq!(all.matches('\u{2026}').count(), 1);
        assert!(texts.contains(&"Tag_2".to_string()));
        // As much of the cell as a page holds is there.
        assert!(all.matches("word").count() > 400);
    }

    #[test]
    fn a_listing_line_longer_than_a_page_goes_on_from_page_to_page() {
        let layout = layout();
        let text = "A AND ".repeat(40_000);
        let lines = vec![
            ListLine {
                number: Some(1),
                mark: None,
                text: "B := A;".into(),
            },
            ListLine {
                number: Some(2),
                mark: None,
                text: text.clone(),
            },
        ];
        let mut pieces = Vec::new();
        layout.listing(&lines, &mut pieces);
        assert!(pieces.iter().all(|piece| piece.height <= layout.height));
        let listed: usize = piece_texts(&pieces).iter().map(String::len).sum();
        assert!(
            listed >= text.len(),
            "every character of the line is on paper"
        );
        let document = document(vec![Block::Listing(lines)]);
        assert!(pages(&document, Fonts::shared()).len() > 5);
    }

    #[test]
    fn a_drawing_in_parts_is_not_written_whole_in_each_part() {
        let count = 400;
        let mut svg = format!("<svg width=\"{}\" height=\"40\">", count * 100);
        for index in 0..count {
            svg.push_str(&format!(
                "<text x=\"{}\" y=\"20\">T{index}</text><path d=\"M{} 30H{}\"/>",
                index * 100 + 10,
                index * 100 + 5,
                index * 100 + 60
            ));
        }
        svg.push_str("</svg>");
        let drawing = Drawing::from_svg(&svg, &|_| false).unwrap();
        let mut pieces = Vec::new();
        layout().drawing(&drawing, &mut pieces);
        assert!(pieces.len() > 20);
        let texts = piece_texts(&pieces);
        for index in 0..count {
            assert!(
                texts.contains(&format!("T{index}")),
                "T{index} is in no part"
            );
        }
        assert!(
            texts.len() < count * 2,
            "{} texts written for {count}",
            texts.len()
        );
    }

    /// Two rungs, one above the other with empty room between, each a
    /// rail 200 high and its name, set as `rung-render` sets one block
    /// under another.
    fn two_rungs() -> Drawing {
        let rung = |name: &str, y: u32| {
            format!(
                "<g transform=\"translate(0,{y})\"><text x=\"20\" y=\"20\">{name}</text><path d=\"M10 0V200\"/></g>"
            )
        };
        Drawing::from_svg(
            &format!(
                "<svg width=\"600\" height=\"412\">{}{}</svg>",
                rung("Above", 0),
                rung("Below", 212)
            ),
            &|_| false,
        )
        .unwrap()
    }

    #[test]
    fn a_rung_above_another_is_a_part_of_its_own_with_no_cut_drawn() {
        let mut pieces = Vec::new();
        layout().drawing(&two_rungs(), &mut pieces);
        assert_eq!(
            pieces
                .iter()
                .map(|piece| piece_texts(std::slice::from_ref(piece)))
                .collect::<Vec<_>>(),
            [["Above"], ["Below"]]
        );
        // Each part is its window and nothing else: no dashed line of a cut.
        assert!(pieces.iter().all(|piece| piece.items.len() == 1));
        // The room between the two is theirs: together they are as high as the drawing.
        assert_eq!(pieces[1].space_above, 0.0);
        let height: f32 = pieces.iter().map(|piece| piece.height - 3.0).sum();
        assert!((height - 412.0 * DRAWING_SCALE).abs() < 0.01, "{height}");
    }

    #[test]
    fn a_drawing_of_two_rungs_starts_in_the_room_left_and_goes_on_over_the_page() {
        // Room for the caption and the rung above, not for both rungs.
        let filler: Vec<ListLine> = (0..22).map(|_| ListLine::default()).collect();
        let blocks = vec![
            Block::Listing(filler),
            Block::Caption(vec![Span::plain("The change")]),
            Block::Drawing(two_rungs()),
        ];
        let pages = pages(&document(blocks), Fonts::shared());
        assert_eq!(pages.len(), 2);
        let (first, second) = (page_texts(&pages[0]), page_texts(&pages[1]));
        assert!(
            first.contains(&"The change".to_string()) && first.contains(&"Above".to_string()),
            "{first:?}"
        );
        assert!(
            second.contains(&"Below".to_string()) && !second.contains(&"Above".to_string()),
            "{second:?}"
        );
    }

    #[test]
    fn a_drawing_in_thousands_of_parts_is_laid_out_once_through() {
        // 120,000 things in a row, a few to a part: looking at every one of
        // them for every part would be hundreds of millions of looks.
        let count = 120_000;
        let mut svg = format!("<svg width=\"{}\" height=\"40\">", count * 8);
        for index in 0..count {
            svg.push_str(&format!(
                "<path d=\"M{} 30H{}\"/>",
                index * 8 + 1,
                index * 8 + 6
            ));
        }
        svg.push_str("</svg>");
        let drawing = Drawing::from_svg(&svg, &|_| false).unwrap();
        let mut pieces = Vec::new();
        layout().drawing(&drawing, &mut pieces);
        fn shapes(items: &[Item]) -> usize {
            items
                .iter()
                .map(|item| match item {
                    Item::Group { items, .. } => shapes(items),
                    Item::Shape { path, .. }
                        if path.len() == 2
                            && matches!(path[1], crate::paint::Seg::Line(_, y) if y == 30.0) =>
                    {
                        1
                    }
                    _ => 0,
                })
                .sum()
        }
        let drawn: usize = pieces.iter().map(|piece| shapes(&piece.items)).sum();
        assert!(pieces.len() > 700, "{} parts", pieces.len());
        assert!(
            (count..count + 2 * pieces.len()).contains(&drawn),
            "{drawn} lines drawn for {count}"
        );
    }

    #[test]
    fn a_part_shows_what_reaches_into_it_in_the_order_it_was_drawn() {
        let mut svg = String::from("<svg width=\"4000\" height=\"3000\">");
        for index in 0..300 {
            let (x, y) = ((index * 37) % 3_900, (index * 53) % 2_900);
            svg.push_str(&format!("<text x=\"{x}\" y=\"{y}\">T{index}</text><rect x=\"{x}\" y=\"{y}\" width=\"90\" height=\"70\"/>"));
        }
        svg.push_str("</svg>");
        let drawing = Drawing::from_svg(&svg, &|_| false).unwrap();
        let layout = layout();
        let mut pieces = Vec::new();
        layout.drawing(&drawing, &mut pieces);
        assert!(pieces.len() >= 12, "{} parts", pieces.len());
        let reaches: Vec<Option<Rect>> = drawing
            .items
            .iter()
            .map(|item| item.reach(layout.fonts))
            .collect();
        for piece in &pieces {
            let Some(Item::Group {
                x,
                y,
                scale,
                window: Some(window),
                items,
            }) = piece.items.first()
            else {
                panic!("a part is a group with a window")
            };
            // The window in the drawing's own units.
            let shown = Rect {
                x: (window.x - x) / scale,
                y: (window.y - y) / scale,
                width: window.width / scale,
                height: window.height / scale,
            };
            let expected: Vec<&Item> = drawing
                .items
                .iter()
                .zip(&reaches)
                .filter(|(_, reach)| reach.is_some_and(|reach| reach.overlaps(shown)))
                .map(|(item, _)| item)
                .collect();
            assert_eq!(items.iter().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn very_many_empty_lines_that_stay_with_the_next_are_paged_once_through() {
        // An empty title has no height and no room above it, and stays
        // with what follows it: nothing but the end of the run stops a
        // look ahead from it.
        let mut blocks: Vec<Block> = (0..300_000).map(|_| Block::Title(String::new())).collect();
        blocks.push(Block::Line(vec![Span::plain("end")]));
        let pages = pages(&document(blocks), Fonts::shared());
        assert_eq!(pages.len(), 1);
    }

    #[test]
    fn pieces_that_stay_together_need_the_room_of_all_of_them_when_a_page_holds_them() {
        let piece = |height: f32, keep_with_next: bool| Piece {
            height,
            space_above: 2.0,
            keep_with_next,
            ..Piece::default()
        };
        let pieces = [
            piece(10.0, true),
            piece(20.0, true),
            piece(30.0, false),
            piece(400.0, true),
            piece(300.0, true),
            piece(5.0, false),
            piece(7.0, true),
        ];
        assert_eq!(
            needed(&pieces, 500.0),
            [64.0, 52.0, 30.0, 400.0, 307.0, 5.0, 7.0]
        );
    }

    #[test]
    fn a_badge_or_a_chip_wider_than_the_line_is_cut_to_it_and_says_so() {
        let fonts = Fonts::shared();
        let wrapper = Wrapper {
            fonts,
            size: TABLE_SIZE,
        };
        for style in [Style::Badge, Style::Chip] {
            let lines = wrapper.lines(
                &[Span::mono("Tag"), Span::new(style, "W".repeat(200))],
                80.0,
            );
            for line in &lines {
                let width: f32 = line
                    .iter()
                    .enumerate()
                    .map(|(index, atom)| atom.width + if index > 0 { atom.gap } else { 0.0 })
                    .sum();
                assert!(
                    width <= 80.5,
                    "{style:?}: a line {width} wide in room for 80"
                );
            }
            let boxed = lines
                .iter()
                .flatten()
                .find(|atom| atom.style == style)
                .unwrap();
            assert!(
                boxed.text.ends_with('\u{2026}') && boxed.text.starts_with("WW"),
                "{}",
                boxed.text
            );
        }
        // One that fits is left as it is.
        let lines = wrapper.lines(&[Span::new(Style::Chip, "trip")], 80.0);
        assert_eq!(lines[0][0].text, "trip");
    }

    #[test]
    fn a_document_with_text_its_fonts_cannot_print_says_so_under_its_title() {
        let with = |comment: &str| {
            let table = Table {
                columns: vec![Column::new("Tag", 1.0), Column::new("Description", 2.0)],
                rows: vec![vec![vec![Span::mono("EStop")], vec![Span::plain(comment)]]],
            };
            let pages = pages(
                &document(vec![
                    Block::Title("Report".into()),
                    Block::Line(vec![Span::plain("First line")]),
                    Block::Table(table),
                ]),
                Fonts::shared(),
            );
            page_texts(&pages[0])
        };
        let texts = with("\u{6025}\u{505c}\u{30dc}\u{30bf}\u{30f3}");
        assert_eq!(texts[..3], ["Report", CJK_AS_BOXES, "First line"]);
        let texts = with("\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{6025}");
        assert_eq!(texts[1], SOME_AS_BOXES);
        let texts = with("Pump\u{a0}1\u{2003}on\u{3000}\u{fe0f}\u{200b}");
        assert!(
            !texts.iter().any(|text| text.contains("boxes")),
            "{texts:?}"
        );
        let texts =
            with("Arr\u{ea}t d\u{2019}urgence, \u{41d}\u{430}\u{441}\u{43e}\u{441} \u{3a9}");
        assert!(
            !texts.iter().any(|text| text.contains("boxes")),
            "{texts:?}"
        );
    }

    #[test]
    fn long_text_wraps_inside_the_page_and_long_words_are_cut() {
        let fonts = Fonts::shared();
        let wrapper = Wrapper {
            fonts,
            size: BODY_SIZE,
        };
        let spans = [
            Span::plain("word ".repeat(200)),
            Span::mono("x".repeat(500)),
            Span::new(Style::Badge, "AI"),
        ];
        let lines = wrapper.lines(&spans, 300.0);
        assert!(lines.len() > 5);
        for line in &lines {
            let width: f32 = line
                .iter()
                .enumerate()
                .map(|(index, atom)| atom.width + if index > 0 { atom.gap } else { 0.0 })
                .sum();
            assert!(width <= 300.5, "{width}");
        }
        let cut = cut_to(fonts, Face::Sans, 8.0, &"long name ".repeat(40), 100.0);
        assert!(cut.ends_with('\u{2026}') && fonts.width(Face::Sans, 8.0, &cut) <= 100.0);
    }
}
