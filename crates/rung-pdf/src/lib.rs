//! Documents as PDF.
//!
//! A [`Document`] is a list of [`Block`]s: headings, lines of text, tables,
//! listings and rung drawings. [`render`] lays them out on pages, with a
//! footer on each, and writes the PDF. The text in it is text, set in fonts
//! carried inside the file; a drawing is lines and text, not a picture.
//!
//! * [`drawing`]: a rung drawing by `rung-render`, read into lines and text.
//! * [`flow`]: blocks measured, wrapped and put on pages.
//! * [`write`]: the pages as a PDF file.
//! * [`font`], [`paint`]: the faces, and what a page is made of.
//!
//! Pages are landscape: a rung is wide, and reads at a size a person can
//! read printed. Nothing here knows what a controller program is; what goes
//! into a document is decided by whoever builds it.
//!
//! The same document always gives the same bytes: no clock is read and
//! nothing is random.

mod drawing;
pub mod flow;
pub mod font;
pub mod paint;
mod write;

pub use drawing::Drawing;
pub use paint::Mark;

/// The paper a document is laid out for, on its side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Paper {
    /// 297 by 210 mm.
    #[default]
    A4,
    /// 11 by 8.5 inches.
    Letter,
}

impl Paper {
    /// Width and height in points.
    pub fn size(self) -> (f32, f32) {
        match self {
            Paper::A4 => (841.89, 595.28),
            Paper::Letter => (792.0, 612.0),
        }
    }
}

/// How a piece of text within a line looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Running text.
    Plain,
    /// Emphasis.
    Bold,
    /// Secondary: a place, a caption.
    Dim,
    /// A tag, a name, a piece of logic.
    Mono,
    /// The sign of a change, in the colour of its kind.
    Marked(Mark),
    /// A few letters, white on dark, with round ends.
    Badge,
    /// A word or two in an outline with round ends.
    Chip,
}

/// A piece of text in one style. The spans of a line stand apart like words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// The text.
    pub text: String,
    /// How it looks.
    pub style: Style,
}

impl Span {
    /// Text in a style.
    pub fn new(style: Style, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }

    /// Running text.
    pub fn plain(text: impl Into<String>) -> Self {
        Self::new(Style::Plain, text)
    }

    /// Emphasised text.
    pub fn bold(text: impl Into<String>) -> Self {
        Self::new(Style::Bold, text)
    }

    /// Secondary text.
    pub fn dim(text: impl Into<String>) -> Self {
        Self::new(Style::Dim, text)
    }

    /// A tag, a name, a piece of logic.
    pub fn mono(text: impl Into<String>) -> Self {
        Self::new(Style::Mono, text)
    }
}

/// One column of a table.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// The heading over it; a table whose headings are all empty has no
    /// heading row.
    pub title: String,
    /// Its share of the table's width, against the other columns' shares.
    pub share: f32,
}

impl Column {
    /// A column with a heading and a share of the width.
    pub fn new(title: impl Into<String>, share: f32) -> Self {
        Self {
            title: title.into(),
            share,
        }
    }
}

/// A table. Its heading row is repeated at the top of every page the table
/// goes on to, and no row is split between pages.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    /// The columns.
    pub columns: Vec<Column>,
    /// The rows: one cell a column, each a line of spans that wraps inside
    /// its column.
    pub rows: Vec<Vec<Vec<Span>>>,
}

/// One line of a listing: program text, or lines old against new.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListLine {
    /// The line's number, when it has one.
    pub number: Option<u32>,
    /// Whether a comparison added or removed the line.
    pub mark: Option<Mark>,
    /// The line, which keeps its spacing.
    pub text: String,
}

/// One part of a document.
#[derive(Debug, Clone)]
pub enum Block {
    /// The document's title.
    Title(String),
    /// The heading of a section. It stays with what follows it.
    Heading(String),
    /// A line of text, wrapped to the page.
    Line(Vec<Span>),
    /// A line of text that belongs to what follows it, and stays with it.
    Caption(Vec<Span>),
    /// A table.
    Table(Table),
    /// A rung drawing. One too wide or too tall for the page goes on in
    /// further parts, and a page may end between a rung and the rung drawn
    /// under it.
    Drawing(Drawing),
    /// Lines in the fixed-width face, numbered where they have numbers. A
    /// line too long for the page goes on below itself.
    Listing(Vec<ListLine>),
    /// Blocks kept on one page whenever they fit on one.
    Together(Vec<Block>),
    /// A hairline across the page.
    Rule,
    /// Some empty room.
    Gap,
}

/// A document to lay out.
#[derive(Debug, Clone, Default)]
pub struct Document {
    /// The paper.
    pub paper: Paper,
    /// The title in the file's own properties.
    pub title: String,
    /// The program that made it, in the file's own properties.
    pub creator: String,
    /// The left of every page's footer.
    pub footer: String,
    /// The middle of every page's footer; cut short when it is too long.
    pub running: String,
    /// The content.
    pub blocks: Vec<Block>,
}

/// Lays a document out and writes it as a PDF file. The document is taken
/// whole, and its content is let go as it goes on pages: a document of a
/// hundred thousand pages is then not held twice.
pub fn render(mut document: Document) -> Vec<u8> {
    let fonts = font::Fonts::shared();
    let pages = flow::pages_taking_content(&mut document, fonts);
    write::pdf(&document, &pages, fonts)
}
