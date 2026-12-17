//! One layout pass over a rung's series/parallel tree.
//!
//! The result is a grid: columns one character wide, rows one text line
//! high. The terminal back end prints the grid cell by cell and the SVG back
//! end multiplies it by a cell size, so the two drawings cannot disagree.
//!
//! The rules:
//!
//! * a contact or coil is its operand above the wire and the symbol on it;
//! * a box hangs below the wire with one operand per row;
//! * a series is its children side by side on a common wire row;
//! * a parallel is its legs stacked, one junction column on each side, with
//!   short legs padded by wire;
//! * the outermost series is stretched to the asked width by wire in front
//!   of its last element, so outputs sit at the right rail.
//!
//! Text from the file is sanitised here once (control characters removed,
//! one line, long values shortened), so both back ends count the same
//! columns. Back ends still escape for their own output.

use crate::help;
use rung_diff::{MarkState, NodeMark};
use rung_model::{
    canonical, Convention, Direction, Edge, Instruction, Latch, Node, NodePath, Operand,
    OperandKind, OperandValue, Symbol, MAX_NODE_DEPTH,
};
use rung_safe::escape;
use std::collections::HashMap;

/// Longest operand text drawn in full; longer text is cut and ends in `...`.
pub const MAX_LABEL: usize = 40;

/// Longest mnemonic drawn in full.
const MAX_MNEMONIC: usize = 24;

/// Narrowest empty wire: an empty rung or an empty branch leg.
const MIN_WIRE: usize = 4;

/// A piece of text from the file, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    /// The text to draw: one line, no control characters, at most
    /// [`MAX_LABEL`] characters.
    pub text: String,
    /// The whole text on one line, for hover and data attributes.
    pub full: String,
    /// What the reader said the text is.
    pub kind: OperandKind,
}

impl Label {
    fn new(raw: &str, kind: OperandKind) -> Self {
        let full = escape::terminal_line(raw);
        let text = shorten(&full, MAX_LABEL);
        Self { text, full, kind }
    }

    /// Width in columns.
    pub fn width(&self) -> usize {
        self.text.chars().count()
    }

    /// True when the text was shortened.
    pub fn is_cut(&self) -> bool {
        self.text != self.full
    }
}

fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

/// The shape of a symbol drawn on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlyphKind {
    /// Two bars: `] [` in Logix, `| |` in the IEC and TIA editors.
    Contact,
    /// Two arcs: `( )`.
    Coil,
    /// Square brackets around a mnemonic: `[ONS]`.
    Bracket,
}

/// A contact, coil or other short symbol on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glyph {
    /// Bars, arcs or brackets.
    pub kind: GlyphKind,
    /// What is written between them: nothing, `/`, `L`, `P`, a mnemonic.
    pub inner: String,
    /// First column of the symbol.
    pub col: usize,
    /// Columns the symbol takes, both ends included.
    pub width: usize,
    /// Operand drawn above the symbol.
    pub above: Option<Label>,
    /// Further operands, drawn below it one per row.
    pub below: Vec<Label>,
}

/// Where a box row puts its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinSide {
    /// Name at the left inside the box, value at the right inside (Logix).
    Listed,
    /// Pin name inside at the left edge, value outside to the left.
    Left,
    /// Pin name inside at the right edge, value outside to the right.
    Right,
}

/// One operand row of a box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    /// Grid row.
    pub row: usize,
    /// Where the text goes.
    pub side: PinSide,
    /// Operand or pin name; may be empty.
    pub name: String,
    /// The pin is negated (a small circle on the box edge).
    pub negated: bool,
    /// What is connected.
    pub value: Label,
}

/// An instruction drawn as a box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxShape {
    /// First column of the box border.
    pub col: usize,
    /// Columns the box takes, borders included.
    pub width: usize,
    /// Row of the top border.
    pub top: usize,
    /// Row of the bottom border.
    pub bottom: usize,
    /// Row of the mnemonic.
    pub title_row: usize,
    /// Instance name, drawn above the box.
    pub instance: Option<Label>,
    /// Operand rows.
    pub pins: Vec<Pin>,
}

/// What an element looks like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// A symbol on the wire.
    Glyph(Glyph),
    /// A box.
    Box(BoxShape),
}

/// One instruction, placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// Where the instruction sits in the rung's tree.
    pub path: NodePath,
    /// First column, lead wires included.
    pub col: usize,
    /// Columns taken, lead wires included.
    pub width: usize,
    /// Row of the wire through it.
    pub row: usize,
    /// Change mark, its own or inherited from a branch.
    pub state: Option<MarkState>,
    /// Mnemonic as the file writes it, sanitised.
    pub mnemonic: String,
    /// Plain-word help.
    pub help: Option<&'static str>,
    /// Symbol or box.
    pub shape: Shape,
}

/// A horizontal run of wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    /// Grid row.
    pub row: usize,
    /// First column.
    pub col: usize,
    /// Number of columns.
    pub len: usize,
    /// Change mark.
    pub state: Option<MarkState>,
}

/// Which side of a branch a riser is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Where the branch opens.
    Left,
    /// Where it closes.
    Right,
}

/// The vertical wire joining one branch leg to the leg above it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Riser {
    /// Grid column.
    pub col: usize,
    /// Wire row of the leg above.
    pub top: usize,
    /// Wire row of this leg.
    pub bottom: usize,
    /// Opening or closing side.
    pub side: Side,
    /// Change mark of this leg.
    pub state: Option<MarkState>,
}

/// A rung laid out on the grid. Column 0 and the last column are the rails.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Layout {
    /// Grid width, rails included.
    pub cols: usize,
    /// Grid height.
    pub rows: usize,
    /// Row of the main wire.
    pub wire_row: usize,
    /// Wire runs.
    pub wires: Vec<Wire>,
    /// Branch risers, top to bottom within each branch.
    pub risers: Vec<Riser>,
    /// Instructions in drawing order.
    pub elements: Vec<Element>,
    /// Columns where the grid can be cut for a narrow terminal: the starts
    /// of the outermost series' children.
    pub breaks: Vec<usize>,
}

/// True when the tree nests deeper than a reader is allowed to build.
///
/// Walks at most `MAX_NODE_DEPTH + 1` levels, so it is safe on any tree.
pub fn too_deep(node: &Node) -> bool {
    fn deeper(node: &Node, left: usize) -> bool {
        if left == 0 {
            return true;
        }
        match node {
            Node::Series(children) | Node::Parallel(children) => {
                children.iter().any(|child| deeper(child, left - 1))
            }
            Node::Instruction(instruction) => instruction.operands.iter().any(|operand| {
                matches!(&operand.value, OperandValue::Power(inner) if deeper(inner, left - 1))
            }),
        }
    }
    deeper(node, MAX_NODE_DEPTH)
}

/// The most series, branches and instructions a rung may have and still be
/// drawn: several times what a large rung in a real program holds. A drawing
/// grows with this number, and one far past it is no use to a reader and
/// a load on whatever shows it; the rung's text form is given instead.
pub const MAX_DRAWN_NODES: usize = 5_000;

/// True when the tree has more than [`MAX_DRAWN_NODES`] nodes. Stops
/// counting there, and does not recurse, so it is safe on any tree.
pub fn too_large(node: &Node) -> bool {
    let mut count = 0usize;
    let mut left = vec![node];
    while let Some(node) = left.pop() {
        count += 1;
        if count > MAX_DRAWN_NODES {
            return true;
        }
        match node {
            Node::Series(children) | Node::Parallel(children) => left.extend(children),
            Node::Instruction(instruction) => left.extend(instruction.operands.iter().filter_map(
                |operand| match &operand.value {
                    OperandValue::Power(inner) => Some(inner.as_ref()),
                    _ => None,
                },
            )),
        }
    }
    false
}

/// Lays out one rung. `min_cols` stretches a narrow rung, rails included;
/// pass 0 for the natural width.
///
/// Returns `None` for a tree nested deeper than
/// [`MAX_NODE_DEPTH`](rung_model::MAX_NODE_DEPTH), which no reader builds;
/// the caller then says so instead of drawing.
pub fn layout(
    node: &Node,
    marks: &[NodeMark],
    convention: Convention,
    min_cols: usize,
) -> Option<Layout> {
    if too_deep(node) {
        return None;
    }
    let mut marked: HashMap<&[u32], MarkState> = HashMap::new();
    for mark in marks {
        marked.insert(mark.path.as_slice(), mark.state);
    }
    let measurer = Measurer {
        marks: marked,
        convention,
    };
    let mut path = Vec::new();
    let root = measurer.measure(node, &mut path, None);

    // One column of wire between each rail and the logic, so a branch that
    // opens the rung does not sit on the rail.
    let natural = root.width.max(MIN_WIRE);
    let inner = natural.max(min_cols.saturating_sub(4));
    let wire_row = root.ascent;
    let mut out = Layout {
        cols: inner + 4,
        rows: root.ascent + 1 + root.descent,
        wire_row,
        ..Layout::default()
    };
    if let Body::Series(children) = &root.body {
        let mut col = 2;
        for child in children {
            out.breaks.push(col);
            col += child.width;
        }
    }
    let state = root.state;
    push_wire(&mut out, wire_row, 1, 1, state);
    place(root, 2, wire_row, inner, true, &mut out);
    push_wire(&mut out, wire_row, inner + 2, 1, state);
    Some(out)
}

enum Body {
    Series(Vec<Measured>),
    Parallel(Vec<Measured>),
    Leaf(Box<Element>),
}

struct Measured {
    width: usize,
    ascent: usize,
    descent: usize,
    state: Option<MarkState>,
    body: Body,
}

struct Measurer<'a> {
    marks: HashMap<&'a [u32], MarkState>,
    convention: Convention,
}

impl Measurer<'_> {
    fn measure(&self, node: &Node, path: &mut Vec<u32>, inherited: Option<MarkState>) -> Measured {
        let state = self.marks.get(path.as_slice()).copied().or(inherited);
        match node {
            Node::Instruction(instruction) => self.leaf(instruction, path, state),
            Node::Series(children) => {
                let children = self.children(children, path, state);
                Measured {
                    width: children.iter().map(|c| c.width).sum(),
                    ascent: children.iter().map(|c| c.ascent).max().unwrap_or(1),
                    descent: children.iter().map(|c| c.descent).max().unwrap_or(0),
                    state,
                    body: Body::Series(children),
                }
            }
            Node::Parallel(legs) => {
                let legs = self.children(legs, path, state);
                let widest = legs
                    .iter()
                    .map(|c| c.width)
                    .max()
                    .unwrap_or(0)
                    .max(MIN_WIRE);
                let height: usize = legs.iter().map(|c| c.ascent + 1 + c.descent).sum();
                let ascent = legs.first().map(|c| c.ascent).unwrap_or(1);
                Measured {
                    width: widest + 2,
                    ascent,
                    descent: height.saturating_sub(ascent + 1),
                    state,
                    body: Body::Parallel(legs),
                }
            }
        }
    }

    fn children(
        &self,
        nodes: &[Node],
        path: &mut Vec<u32>,
        state: Option<MarkState>,
    ) -> Vec<Measured> {
        let mut out = Vec::with_capacity(nodes.len());
        for (index, child) in nodes.iter().enumerate() {
            path.push(index as u32);
            out.push(self.measure(child, path, state));
            path.pop();
        }
        out
    }

    /// Builds the element with its top-left corner at the grid origin; it is
    /// moved into place afterwards.
    fn leaf(&self, instruction: &Instruction, path: &[u32], state: Option<MarkState>) -> Measured {
        let mnemonic = shorten(&escape::terminal_line(&instruction.mnemonic), MAX_MNEMONIC);
        let help = help::instruction_help(instruction, self.convention);
        let (shape, width, ascent, descent) =
            match glyph_for(instruction, &mnemonic, self.convention) {
                Some((kind, inner)) => glyph_shape(instruction, kind, inner, state.is_some()),
                None => match self.convention {
                    Convention::Rockwell => listed_box(instruction, &mnemonic),
                    Convention::Iec | Convention::Siemens => {
                        pinned_box(instruction, &mnemonic, self.convention)
                    }
                },
            };
        let element = Element {
            path: path.to_vec(),
            col: 0,
            width,
            row: ascent,
            state,
            mnemonic,
            help,
            shape,
        };
        Measured {
            width,
            ascent,
            descent,
            state,
            body: Body::Leaf(Box::new(element)),
        }
    }
}

fn edge_letter(edge: Edge) -> &'static str {
    match edge {
        Edge::None => "",
        Edge::Rising => "P",
        Edge::Falling => "N",
    }
}

/// The symbol for an instruction in a convention, or `None` for a box.
pub(crate) fn glyph_for(
    instruction: &Instruction,
    mnemonic: &str,
    convention: Convention,
) -> Option<(GlyphKind, String)> {
    let slash = |negated: bool| if negated { "/" } else { "" };
    match instruction.symbol {
        Symbol::Contact { negated, edge } => Some((
            GlyphKind::Contact,
            format!("{}{}", slash(negated), edge_letter(edge)),
        )),
        Symbol::Coil {
            negated,
            latch,
            edge,
        } => {
            let letter = match (latch, convention) {
                (Latch::None, _) => "",
                (Latch::Set, Convention::Rockwell) => "L",
                (Latch::Reset, Convention::Rockwell) => "U",
                (Latch::Set, _) => "S",
                (Latch::Reset, _) => "R",
            };
            Some((
                GlyphKind::Coil,
                format!("{}{}{}", slash(negated), letter, edge_letter(edge)),
            ))
        }
        Symbol::Box => None,
        Symbol::Inline => match convention {
            Convention::Rockwell => Some((GlyphKind::Bracket, mnemonic.to_string())),
            Convention::Iec | Convention::Siemens => {
                Some((GlyphKind::Contact, mnemonic.to_string()))
            }
        },
        Symbol::Label => Some((GlyphKind::Bracket, mnemonic.to_string())),
        Symbol::Jump | Symbol::Return => Some((GlyphKind::Coil, mnemonic.to_string())),
    }
}

fn operand_label(operand: &Operand) -> Label {
    // A placeholder is drawn as the value the vendor editor shows there,
    // when the reader found it (a timer preset kept in the tag).
    if operand.kind == OperandKind::Placeholder {
        if let Some(shown) = operand.shown.as_deref().filter(|shown| !shown.is_empty()) {
            return Label::new(shown, OperandKind::Literal);
        }
    }
    match &operand.value {
        OperandValue::Empty => Label::new("", operand.kind),
        OperandValue::Text(text) => Label::new(text, operand.kind),
        // A sub-rung wired into a pin is written as its canonical text.
        OperandValue::Power(node) => Label::new(
            &format!("<{}>", canonical::node_text(node)),
            OperandKind::Expression,
        ),
    }
}

/// `marked` leaves room for the change sign written in front of the operand.
fn glyph_shape(
    instruction: &Instruction,
    kind: GlyphKind,
    inner: String,
    marked: bool,
) -> (Shape, usize, usize, usize) {
    let mut labels: Vec<Label> = instruction.operands.iter().map(operand_label).collect();
    let above = if labels.is_empty() {
        None
    } else {
        Some(labels.remove(0))
    };
    let symbol_width = inner.chars().count().max(1) + 2;
    let sign = if marked { 2 } else { 0 };
    let first = above
        .as_ref()
        .map(|label| label.width() + sign)
        .unwrap_or(sign);
    let widest = labels
        .iter()
        .map(Label::width)
        .max()
        .unwrap_or(0)
        .max(first);
    let width = widest.max(symbol_width + 2) + 2;
    let descent = labels.len();
    let glyph = Glyph {
        kind,
        inner,
        col: (width - symbol_width) / 2,
        width: symbol_width,
        above: above.filter(|label| !label.text.is_empty()),
        below: labels,
    };
    (Shape::Glyph(glyph), width, 1, descent)
}

fn pin_name(operand: &Operand, fallback: Option<&str>) -> String {
    let raw = operand
        .pin
        .as_deref()
        .or(operand.label.as_deref())
        .or(fallback)
        .unwrap_or("");
    shorten(&escape::terminal_line(raw), MAX_MNEMONIC)
}

/// How many of a `JSR`'s parameters are inputs: its second operand, when it
/// is a number that fits the operand list.
fn jsr_input_count(instruction: &Instruction) -> Option<usize> {
    if !instruction.canonical_mnemonic().eq_ignore_ascii_case("JSR") {
        return None;
    }
    let count = instruction
        .operands
        .get(1)?
        .text()?
        .trim()
        .parse::<usize>()
        .ok()?;
    (count.checked_add(2)? <= instruction.operands.len()).then_some(count)
}

/// A Logix box: mnemonic on the wire row, then one `name  value` row per operand.
fn listed_box(instruction: &Instruction, mnemonic: &str) -> (Shape, usize, usize, usize) {
    let names = help::rockwell_operand_names(instruction.canonical_mnemonic());
    let instance = instruction
        .instance
        .as_deref()
        .map(|name| Label::new(name, OperandKind::Tag));
    let top = usize::from(instance.is_some());
    let wire_row = top + 1;
    let mut inner = mnemonic.chars().count().max(10);
    let mut pins = Vec::with_capacity(instruction.operands.len());
    // Logix Designer does not list a JSR's input count. It labels the
    // parameters instead: the count says how many are inputs, the rest are
    // returns. A count that does not fit the operands is drawn as written.
    let jsr_inputs = jsr_input_count(instruction);
    for (index, operand) in instruction.operands.iter().enumerate() {
        let fallback = match jsr_inputs {
            Some(_) if index == 1 => continue,
            Some(inputs) if index >= 2 => Some(if index < inputs + 2 {
                "Input Par"
            } else {
                "Return Par"
            }),
            _ => names.get(index).copied(),
        };
        let name = pin_name(operand, fallback);
        let value = operand_label(operand);
        let gap = if name.is_empty() || value.text.is_empty() {
            0
        } else {
            2
        };
        inner = inner.max(name.chars().count() + gap + value.width());
        pins.push(Pin {
            row: wire_row + 1 + pins.len(),
            side: PinSide::Listed,
            name,
            negated: operand.negated,
            value,
        });
    }
    let box_width = inner + 4;
    let rows = pins.len();
    let shape = BoxShape {
        col: 1,
        width: box_width,
        top,
        bottom: wire_row + rows + 1,
        title_row: wire_row,
        instance,
        pins,
    };
    (Shape::Box(shape), box_width + 2, wire_row, rows + 1)
}

/// The pin of a box that the rung's wire joins on one side, as an index
/// into `pins`.
///
/// The PLCopen reader names it in the `power_in` / `power_out` attribute.
/// Without the attribute, in an IEC drawing, it is the first pin when that
/// pin has nothing else connected: the TwinCAT formats put the power pin
/// first and leave it empty. A TIA box has no such operand (EN and ENO are
/// not listed), so nothing is assumed there.
fn power_pin(
    instruction: &Instruction,
    pins: &[Pin],
    attribute: &str,
    convention: Convention,
) -> Option<usize> {
    let free = |pin: &Pin| pin.value.text.is_empty() && !pin.negated;
    match instruction.attrs.get(attribute) {
        Some(name) => {
            let wanted = shorten(&escape::terminal_line(name), MAX_MNEMONIC);
            pins.iter().position(|pin| pin.name == wanted && free(pin))
        }
        None if convention == Convention::Iec && !instruction.attrs.contains_key("power_in") => {
            pins.first()
                .filter(|pin| free(pin) && !pin.name.is_empty())
                .map(|_| 0)
        }
        None => None,
    }
}

/// An IEC or TIA box: mnemonic inside at the top, the wire through the row
/// below it, input pins down the left edge with their operands outside,
/// output pins down the right. The pins the wire itself joins are named on
/// the wire row.
fn pinned_box(
    instruction: &Instruction,
    mnemonic: &str,
    convention: Convention,
) -> (Shape, usize, usize, usize) {
    let instance = instruction
        .instance
        .as_deref()
        .map(|name| Label::new(name, OperandKind::Tag));
    let top = usize::from(instance.is_some());
    let wire_row = top + 2;
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for operand in &instruction.operands {
        let side = if operand.direction == Direction::Output {
            PinSide::Right
        } else {
            PinSide::Left
        };
        let pin = Pin {
            row: 0,
            side,
            name: pin_name(operand, None),
            negated: operand.negated,
            value: operand_label(operand),
        };
        if side == PinSide::Right {
            right.push(pin);
        } else {
            left.push(pin);
        }
    }
    let power_in =
        power_pin(instruction, &left, "power_in", convention).map(|index| left.remove(index));
    let power_out =
        power_pin(instruction, &right, "power_out", convention).map(|index| right.remove(index));
    let rows = left.len().max(right.len());
    let outside = |pins: &[Pin]| {
        let widest = pins.iter().map(|pin| pin.value.width()).max().unwrap_or(0);
        if widest == 0 {
            0
        } else {
            widest + 2
        }
    };
    let (left_width, right_width) = (outside(&left), outside(&right));
    let mut inner = mnemonic.chars().count().max(6);
    let name_width = |pin: Option<&Pin>| pin.map(|pin| pin.name.chars().count()).unwrap_or(0);
    inner = inner.max(name_width(power_in.as_ref()) + 1 + name_width(power_out.as_ref()));
    for index in 0..rows {
        inner = inner.max(name_width(left.get(index)) + 1 + name_width(right.get(index)));
    }
    let box_width = inner + 4;
    let mut pins = Vec::with_capacity(left.len() + right.len() + 2);
    for mut pin in power_in.into_iter().chain(power_out) {
        pin.row = wire_row;
        pins.push(pin);
    }
    for (index, mut pin) in left.into_iter().enumerate() {
        pin.row = wire_row + 1 + index;
        pins.push(pin);
    }
    for (index, mut pin) in right.into_iter().enumerate() {
        pin.row = wire_row + 1 + index;
        pins.push(pin);
    }
    let shape = BoxShape {
        col: 1 + left_width,
        width: box_width,
        top,
        bottom: wire_row + rows + 1,
        title_row: top + 1,
        instance,
        pins,
    };
    (
        Shape::Box(shape),
        1 + left_width + box_width + right_width + 1,
        wire_row,
        rows + 1,
    )
}

fn push_wire(out: &mut Layout, row: usize, col: usize, len: usize, state: Option<MarkState>) {
    if len > 0 {
        out.wires.push(Wire {
            row,
            col,
            len,
            state,
        });
    }
}

/// Puts a measured node at column `x` with its wire on `row`, filling
/// `alloc` columns.
fn place(node: Measured, x: usize, row: usize, alloc: usize, stretch: bool, out: &mut Layout) {
    let Measured {
        width, state, body, ..
    } = node;
    let extra = alloc.saturating_sub(width);
    match body {
        Body::Leaf(mut element) => {
            let down = row - element.row;
            element.col = x;
            element.row = row;
            match &mut element.shape {
                Shape::Glyph(glyph) => {
                    glyph.col += x;
                    push_wire(out, row, x, glyph.col - x, state);
                    let after = glyph.col + glyph.width;
                    push_wire(out, row, after, (x + width).saturating_sub(after), state);
                }
                Shape::Box(shape) => {
                    shape.col += x;
                    shape.top += down;
                    shape.bottom += down;
                    shape.title_row += down;
                    for pin in &mut shape.pins {
                        pin.row += down;
                    }
                    push_wire(out, row, x, shape.col - x, state);
                    let after = shape.col + shape.width;
                    push_wire(out, row, after, (x + width).saturating_sub(after), state);
                }
            }
            out.elements.push(*element);
            push_wire(out, row, x + width, extra, state);
        }
        Body::Series(children) => {
            let count = children.len();
            let mut col = x;
            for (index, child) in children.into_iter().enumerate() {
                if stretch && count > 1 && index + 1 == count {
                    push_wire(out, row, col, extra, state);
                    col += extra;
                }
                let child_width = child.width;
                place(child, col, row, child_width, false, out);
                col += child_width;
            }
            push_wire(out, row, col, (x + alloc).saturating_sub(col), state);
        }
        Body::Parallel(legs) => {
            if legs.is_empty() {
                // A branch with no legs is not something an editor shows; keep the wire whole.
                push_wire(out, row, x, alloc, state);
                return;
            }
            let inner = width - 2;
            let right = x + width - 1;
            let mut top = row;
            let mut previous = row;
            for (index, leg) in legs.into_iter().enumerate() {
                let leg_state = leg.state;
                let leg_row = if index == 0 { row } else { top + leg.ascent };
                let height = leg.ascent + 1 + leg.descent;
                if index == 0 {
                    push_wire(out, row, x, 1, leg_state.or(state));
                    push_wire(out, row, right, 1, leg_state.or(state));
                    top = row - leg.ascent;
                } else {
                    for (col, side) in [(x, Side::Left), (right, Side::Right)] {
                        out.risers.push(Riser {
                            col,
                            top: previous,
                            bottom: leg_row,
                            side,
                            state: leg_state,
                        });
                    }
                }
                place(leg, x + 1, leg_row, inner, false, out);
                previous = leg_row;
                top += height;
            }
            push_wire(out, row, x + width, extra, state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xic(tag: &str) -> Node {
        Instruction::new("XIC")
            .operand(tag)
            .with_symbol(Symbol::NO_CONTACT)
            .into()
    }

    fn ote(tag: &str) -> Node {
        Instruction::new("OTE")
            .operand(tag)
            .with_symbol(Symbol::COIL)
            .into()
    }

    #[test]
    fn a_series_shares_one_wire_row() {
        let rung = Node::series(vec![xic("a"), xic("b"), ote("c")]);
        let layout = layout(&rung, &[], Convention::Rockwell, 0).unwrap();
        assert_eq!(layout.elements.len(), 3);
        assert!(layout.elements.iter().all(|e| e.row == layout.wire_row));
        assert_eq!(layout.rows, 2);
        let widths: usize = layout.elements.iter().map(|e| e.width).sum();
        assert_eq!(layout.cols, widths + 4);
        assert_eq!(layout.breaks.len(), 3);
    }

    #[test]
    fn legs_stack_and_short_legs_are_padded() {
        let rung = Node::series(vec![
            Node::parallel(vec![xic("a_long_tag_name"), xic("b"), Node::wire()]),
            ote("c"),
        ]);
        let layout = layout(&rung, &[], Convention::Rockwell, 0).unwrap();
        let rows: Vec<usize> = layout.elements.iter().map(|e| e.row).collect();
        assert_eq!(rows, vec![1, 3, 1]);
        assert_eq!(layout.rows, 6);
        assert_eq!(layout.risers.len(), 4);
        // Every leg row is covered by wire from the opening junction to the closing one.
        let close = layout
            .risers
            .iter()
            .filter(|r| r.side == Side::Right)
            .map(|r| r.col)
            .max()
            .unwrap();
        for row in [3, 5] {
            let covered: usize = layout
                .wires
                .iter()
                .filter(|w| w.row == row)
                .map(|w| w.len)
                .sum();
            let symbols: usize = layout
                .elements
                .iter()
                .filter(|e| e.row == row)
                .map(|e| match &e.shape {
                    Shape::Glyph(glyph) => glyph.width,
                    Shape::Box(shape) => shape.width,
                })
                .sum();
            assert_eq!(covered + symbols, close - 3, "row {row}");
        }
    }

    #[test]
    fn the_power_pins_of_an_iec_box_are_named_on_the_wire_row() {
        use rung_model::Operand;
        let ton = |with_attrs: bool| {
            let mut ton = Instruction::new("TON")
                .with_instance("RunTimer")
                .with_operand(Operand {
                    pin: Some("IN".into()),
                    direction: Direction::Input,
                    ..Operand::default()
                })
                .with_operand(Operand::input("PT", "T#5s"))
                .with_operand(Operand {
                    pin: Some("Q".into()),
                    direction: Direction::Output,
                    ..Operand::default()
                })
                .with_operand(Operand {
                    pin: Some("ET".into()),
                    direction: Direction::Output,
                    ..Operand::default()
                });
            if with_attrs {
                ton = ton.with_attr("power_in", "IN").with_attr("power_out", "Q");
            }
            Node::series(vec![xic("Motor"), ton.into(), ote("AtSpeed")])
        };
        // Each pin's name and how many rows below the wire it is drawn.
        let rows = |node: &Node, convention: Convention| -> Vec<(String, usize)> {
            let layout = layout(node, &[], convention, 0).unwrap();
            let element = &layout.elements[1];
            let Shape::Box(shape) = &element.shape else {
                panic!("a box")
            };
            shape
                .pins
                .iter()
                .map(|pin| (pin.name.clone(), pin.row - element.row))
                .collect()
        };
        let on_the_wire = vec![
            ("IN".to_string(), 0),
            ("Q".to_string(), 0),
            ("PT".to_string(), 1),
            ("ET".to_string(), 1),
        ];
        // Named by the reader (PLCopen), or first and empty (TwinCAT).
        assert_eq!(rows(&ton(true), Convention::Iec), on_the_wire);
        assert_eq!(rows(&ton(false), Convention::Iec), on_the_wire);
        // A TIA box lists no power pin, so nothing is assumed there.
        let listed: Vec<usize> = rows(&ton(false), Convention::Siemens)
            .into_iter()
            .map(|(_, row)| row)
            .collect();
        assert_eq!(listed, vec![1, 2, 1, 2]);
    }

    #[test]
    fn the_last_element_is_pushed_to_the_right_rail() {
        let rung = Node::series(vec![xic("a"), ote("c")]);
        let layout = layout(&rung, &[], Convention::Rockwell, 80).unwrap();
        assert_eq!(layout.cols, 80);
        let last = layout.elements.last().unwrap();
        assert_eq!(last.col + last.width, 78);
    }

    #[test]
    fn marks_are_inherited_by_everything_under_them() {
        let rung = Node::series(vec![
            Node::parallel(vec![xic("a"), Node::series(vec![xic("b"), xic("c")])]),
            ote("d"),
        ]);
        let marks = vec![NodeMark {
            path: vec![0, 1],
            state: MarkState::Added,
        }];
        let layout = layout(&rung, &marks, Convention::Rockwell, 0).unwrap();
        let states: Vec<Option<MarkState>> = layout.elements.iter().map(|e| e.state).collect();
        assert_eq!(
            states,
            vec![None, Some(MarkState::Added), Some(MarkState::Added), None]
        );
        assert!(layout
            .risers
            .iter()
            .all(|r| r.state == Some(MarkState::Added)));
    }

    #[test]
    fn latch_letters_follow_the_convention() {
        let set: Instruction = Instruction::coil("x", false, Latch::Set, Edge::None);
        let inner = |convention| glyph_for(&set, "coil", convention).unwrap().1;
        assert_eq!(inner(Convention::Rockwell), "L");
        assert_eq!(inner(Convention::Siemens), "S");
        assert_eq!(inner(Convention::Iec), "S");
    }

    #[test]
    fn long_and_hostile_text_is_cut_and_cleaned() {
        let long = "x".repeat(500);
        let label = Label::new(&format!("a\u{1b}[31m\n{long}"), OperandKind::Tag);
        assert_eq!(label.width(), MAX_LABEL);
        assert!(label.text.ends_with("..."));
        assert!(!label.full.contains('\u{1b}') && !label.full.contains('\n'));
        assert!(label.is_cut());
    }

    #[test]
    fn a_tree_deeper_than_readers_build_is_refused() {
        let mut node = xic("a");
        for _ in 0..200 {
            node = Node::parallel(vec![Node::series(vec![node])]);
        }
        assert!(too_deep(&node));
        assert!(layout(&node, &[], Convention::Rockwell, 0).is_none());
        assert!(!too_deep(&Node::wire()));
    }

    #[test]
    fn an_empty_rung_is_a_wire_between_the_rails() {
        let layout = layout(&Node::wire(), &[], Convention::Rockwell, 0).unwrap();
        assert_eq!(
            (layout.cols, layout.rows, layout.wire_row),
            (MIN_WIRE + 4, 2, 1)
        );
        let covered: usize = layout.wires.iter().map(|wire| wire.len).sum();
        assert_eq!(covered, MIN_WIRE + 2);
        assert!(layout
            .wires
            .iter()
            .all(|wire| wire.row == 1 && wire.state.is_none()));
    }
}
