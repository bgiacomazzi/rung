//! What ends up on a page: text and shapes at fixed places.
//!
//! Places are measured from the top left corner, x to the right and y
//! downwards, as on a screen. The writer turns them the way a PDF wants.

use crate::font::Face;
use std::rc::Rc;

/// A colour: red, green, blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ink(pub u8, pub u8, pub u8);

impl Ink {
    /// Text and wires.
    pub const BLACK: Ink = Ink(0, 0, 0);
    /// Paper.
    pub const WHITE: Ink = Ink(255, 255, 255);
    /// Secondary text: numbers, captions, the footer.
    pub const DIM: Ink = Ink(85, 85, 85);
    /// Hairlines between rows.
    pub const LINE: Ink = Ink(190, 190, 190);
    /// The fill behind a comment or a heading row.
    pub const TINT: Ink = Ink(242, 242, 242);
    /// Something added. Dark enough to stay dark printed in grey.
    pub const ADDED: Ink = Ink(0x1a, 0x7f, 0x37);
    /// Something removed.
    pub const REMOVED: Ink = Ink(0xcf, 0x22, 0x2e);
    /// Something changed.
    pub const CHANGED: Ink = Ink(0x9a, 0x67, 0x00);
}

/// How one thing differs between two files. A difference is never shown by
/// colour alone: each also has its sign and its own line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Only in the newer file.
    Added,
    /// Only in the older file.
    Removed,
    /// In both, and not the same.
    Changed,
}

impl Mark {
    /// The colour of the mark.
    pub fn ink(self) -> Ink {
        match self {
            Mark::Added => Ink::ADDED,
            Mark::Removed => Ink::REMOVED,
            Mark::Changed => Ink::CHANGED,
        }
    }
}

/// One step of an outline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seg {
    /// Start a new outline here.
    Move(f32, f32),
    /// A straight line to here.
    Line(f32, f32),
    /// A curve to the last point, bent towards the first two.
    Curve(f32, f32, f32, f32, f32, f32),
    /// Back to where the outline started.
    Close,
}

/// How an outline is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    /// Line width.
    pub width: f32,
    /// Line colour.
    pub ink: Ink,
    /// Lengths of dash and gap, for a broken line.
    pub dash: Option<[f32; 2]>,
}

impl Stroke {
    /// An unbroken line.
    pub fn solid(width: f32, ink: Ink) -> Self {
        Self {
            width,
            ink,
            dash: None,
        }
    }
}

/// A rectangle: left, top, width, height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

/// One thing on a page.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A run of text in one face, starting at `x` on the baseline `y`.
    Text {
        /// Left end.
        x: f32,
        /// Baseline.
        y: f32,
        /// Face.
        face: Face,
        /// Type size.
        size: f32,
        /// Colour.
        ink: Ink,
        /// The characters.
        text: String,
    },
    /// An outline, drawn, filled or both.
    Shape {
        /// The outline.
        path: Vec<Seg>,
        /// The line along it.
        stroke: Option<Stroke>,
        /// The colour inside it.
        fill: Option<Ink>,
    },
    /// Items drawn at their own scale from their own corner; with a window,
    /// only as far as the window shows them.
    Group {
        /// Where the items' own corner goes.
        x: f32,
        /// Where the items' own corner goes.
        y: f32,
        /// Size of one of the items' units.
        scale: f32,
        /// The part of the page the items may mark, measured where the
        /// group itself is placed.
        window: Option<Rect>,
        /// The items, shared between the groups that show parts of them.
        items: Rc<Vec<Item>>,
    },
}

impl Rect {
    /// Whether the two rectangles share any room.
    pub fn overlaps(self, other: Rect) -> bool {
        self.x <= other.x + other.width
            && other.x <= self.x + self.width
            && self.y <= other.y + other.height
            && other.y <= self.y + self.height
    }
}

impl Item {
    /// The room the item marks, measured where the item is placed; `None`
    /// for a group, whose items have places of their own.
    pub fn reach(&self, fonts: &crate::font::Fonts) -> Option<Rect> {
        match self {
            Item::Text {
                x,
                y,
                face,
                size,
                text,
                ..
            } => Some(Rect {
                x: *x,
                y: y - size,
                width: fonts.width(*face, *size, text),
                height: size * 1.5,
            }),
            Item::Shape { path, stroke, .. } => {
                let points = path.iter().flat_map(|seg| match *seg {
                    Seg::Move(x, y) | Seg::Line(x, y) => vec![(x, y)],
                    Seg::Curve(x1, y1, x2, y2, x, y) => vec![(x1, y1), (x2, y2), (x, y)],
                    Seg::Close => Vec::new(),
                });
                let (mut left, mut top, mut right, mut bottom) =
                    (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for (x, y) in points {
                    (left, top, right, bottom) =
                        (left.min(x), top.min(y), right.max(x), bottom.max(y));
                }
                let edge = stroke.map_or(0.0, |stroke| stroke.width);
                (left <= right).then_some(Rect {
                    x: left - edge,
                    y: top - edge,
                    width: right - left + 2.0 * edge,
                    height: bottom - top + 2.0 * edge,
                })
            }
            Item::Group { .. } => None,
        }
    }
}

/// The outline of a rectangle.
pub fn rect_path(rect: Rect) -> Vec<Seg> {
    let Rect {
        x,
        y,
        width,
        height,
    } = rect;
    vec![
        Seg::Move(x, y),
        Seg::Line(x + width, y),
        Seg::Line(x + width, y + height),
        Seg::Line(x, y + height),
        Seg::Close,
    ]
}

/// How far from a corner the bend of a quarter circle is pulled.
const QUARTER: f32 = 0.552_284_8;

/// The outline of a circle.
pub fn circle_path(cx: f32, cy: f32, r: f32) -> Vec<Seg> {
    let k = r * QUARTER;
    vec![
        Seg::Move(cx + r, cy),
        Seg::Curve(cx + r, cy + k, cx + k, cy + r, cx, cy + r),
        Seg::Curve(cx - k, cy + r, cx - r, cy + k, cx - r, cy),
        Seg::Curve(cx - r, cy - k, cx - k, cy - r, cx, cy - r),
        Seg::Curve(cx + k, cy - r, cx + r, cy - k, cx + r, cy),
        Seg::Close,
    ]
}

/// The outline of a rectangle whose ends are half circles.
pub fn pill_path(rect: Rect) -> Vec<Seg> {
    let Rect {
        x,
        y,
        width,
        height,
    } = rect;
    let r = (height / 2.0).min(width / 2.0);
    let k = r * QUARTER;
    let (right, bottom) = (x + width, y + height);
    vec![
        Seg::Move(x + r, y),
        Seg::Line(right - r, y),
        Seg::Curve(right - r + k, y, right, y + r - k, right, y + r),
        Seg::Curve(
            right,
            bottom - r + k,
            right - r + k,
            bottom,
            right - r,
            bottom,
        ),
        Seg::Line(x + r, bottom),
        Seg::Curve(x + r - k, bottom, x, bottom - r + k, x, y + r),
        Seg::Curve(x, y + r - k, x + r - k, y, x + r, y),
        Seg::Close,
    ]
}

/// A straight line from one point to another.
pub fn line(from: (f32, f32), to: (f32, f32), stroke: Stroke) -> Item {
    Item::Shape {
        path: vec![Seg::Move(from.0, from.1), Seg::Line(to.0, to.1)],
        stroke: Some(stroke),
        fill: None,
    }
}
