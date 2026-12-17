//! A rung drawing on paper.
//!
//! `rung-render` draws a rung, or a rung before and after a change, as an
//! SVG made of a few elements (`svg`, `g`, `path`, `rect`, `circle`, `text`,
//! `title`, `style`) whose look comes from their classes (its `RUNG_CSS`).
//! This reads exactly that and nothing more, so a rung on paper is the rung
//! on screen: the same symbols at the same places, as lines and text.
//!
//! Paper has its own colours. Wires and text are black. What a comparison
//! marks keeps its sign and its line (heavy for added, dashed for removed,
//! dotted for changed) in a colour that stays dark printed in grey.
//!
//! A drawing also knows where it may be cut ([`Drawing::solid_x`],
//! [`Drawing::solid_y`]): a rung too wide or too tall for a page goes on
//! in a second part, and the cut passes through wires, never through an
//! instruction or a line of text. Where `rung-render` put the rung before
//! a change above the rung after it, the drawing knows the place between
//! the two ([`Drawing::seams`]): a page may end there. Empty room inside
//! one rung, as blank lines of a text network leave it, is no such place.

use crate::font::{Face, Fonts};
use crate::paint::{circle_path, line, rect_path, Ink, Item, Mark, Rect, Seg, Stroke};
use rung_safe::xml::roxmltree::Node;
use rung_safe::xml::{self, XmlLimits};
use std::rc::Rc;

/// The type size of every text in a drawing, as `RUNG_CSS` sets it.
const TEXT_SIZE: f32 = 11.0;
/// Width of a wire.
const WIRE: f32 = 1.4;
/// Width of a power rail.
const RAIL: f32 = 2.0;
/// Width of an added wire.
const ADDED_WIRE: f32 = 2.4;
/// Dash and gap of a removed wire.
const REMOVED_DASH: [f32; 2] = [4.0, 3.0];
/// Dash and gap of a changed wire.
const CHANGED_DASH: [f32; 2] = [1.0, 2.5];
/// How far above and below its baseline a line of text reaches.
const TEXT_ABOVE: f32 = 9.5;
const TEXT_BELOW: f32 = 3.5;
/// The room a cut keeps from a line it runs beside.
const CLEAR: f32 = 1.5;
/// The least empty room from top to bottom that is a seam. `rung-render`
/// leaves 12 units between two rungs it puts one above the other.
const SEAM: f32 = 8.0;

/// The largest drawing read.
const LIMITS: XmlLimits = XmlLimits {
    max_bytes: 64 * 1024 * 1024,
    max_depth: 64,
    max_elements: 2_000_000,
};

/// A drawing in its own units (the pixels of the SVG), ready to be placed.
#[derive(Debug, Clone)]
pub struct Drawing {
    /// Width.
    pub(crate) width: f32,
    /// Height.
    pub(crate) height: f32,
    /// What is drawn.
    pub(crate) items: Rc<Vec<Item>>,
    /// The stretches from left to right that a cut may not fall in.
    pub(crate) solid_x: Vec<(f32, f32)>,
    /// The stretches from top to bottom that a cut may not fall in.
    pub(crate) solid_y: Vec<(f32, f32)>,
    /// Where one rung ends and the rung under it begins, from the top down.
    pub(crate) seams: Vec<f32>,
}

/// What an element inherits from the elements around it.
#[derive(Clone, Copy)]
struct Around {
    dx: f32,
    dy: f32,
    mark: Option<Mark>,
}

struct Reader<'a> {
    fonts: &'a Fonts,
    underlined: &'a dyn Fn(&str) -> bool,
    items: Vec<Item>,
    solid_x: Vec<(f32, f32)>,
    solid_y: Vec<(f32, f32)>,
}

fn number(node: Node<'_, '_>, name: &str) -> Option<f32> {
    match node.attribute(name) {
        None => Some(0.0),
        Some(text) => text.parse::<f32>().ok().filter(|value| value.is_finite()),
    }
}

fn has_class(node: Node<'_, '_>, class: &str) -> bool {
    node.attribute("class")
        .is_some_and(|classes| classes.split(' ').any(|own| own == class))
}

fn mark_of(node: Node<'_, '_>) -> Option<Mark> {
    [
        ("rg-add", Mark::Added),
        ("rg-del", Mark::Removed),
        ("rg-chg", Mark::Changed),
    ]
    .into_iter()
    .find_map(|(class, mark)| has_class(node, class).then_some(mark))
}

/// Reads `translate(x,y)`, the one transform `rung-render` writes.
fn translation(text: &str) -> Option<(f32, f32)> {
    let inner = text.strip_prefix("translate(")?.strip_suffix(')')?;
    let (x, y) = inner.split_once(',')?;
    let finite = |text: &str| {
        text.trim()
            .parse::<f32>()
            .ok()
            .filter(|value| value.is_finite())
    };
    Some((finite(x)?, finite(y)?))
}

fn wire(mark: Option<Mark>) -> Stroke {
    match mark {
        None => Stroke::solid(WIRE, Ink::BLACK),
        Some(Mark::Added) => Stroke::solid(ADDED_WIRE, Ink::ADDED),
        Some(Mark::Removed) => Stroke {
            width: WIRE,
            ink: Ink::REMOVED,
            dash: Some(REMOVED_DASH),
        },
        Some(Mark::Changed) => Stroke {
            width: WIRE,
            ink: Ink::CHANGED,
            dash: Some(CHANGED_DASH),
        },
    }
}

/// The numbers after one letter of a path.
fn path_numbers(text: &str) -> Option<Vec<f32>> {
    text.split([' ', ','])
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<f32>().ok().filter(|v| v.is_finite()))
        .collect()
}

impl Reader<'_> {
    fn solid(&mut self, x: (f32, f32), y: (f32, f32)) {
        self.solid_x.push(x);
        self.solid_y.push(y);
    }

    /// Reads the `d` of a path: `M`, `H`, `V`, `L` and `Q` with absolute
    /// numbers, which is all `rung-render` writes. A level stretch may be
    /// cut from above and an upright one from the side; anything else is
    /// kept whole.
    fn path(&mut self, d: &str, around: Around) -> Option<Vec<Seg>> {
        let mut segs = Vec::new();
        let (mut x, mut y) = (0.0f32, 0.0f32);
        let mut rest = d.trim();
        while let Some(letter) = rest.chars().next().filter(char::is_ascii_alphabetic) {
            let end = rest[1..]
                .find(|c: char| c.is_ascii_alphabetic())
                .map_or(rest.len(), |at| at + 1);
            let numbers = path_numbers(&rest[1..end])?;
            rest = &rest[end..];
            let (from_x, from_y) = (x, y);
            match (letter, numbers.as_slice()) {
                ('M', &[to_x, to_y]) => {
                    (x, y) = (to_x + around.dx, to_y + around.dy);
                    segs.push(Seg::Move(x, y));
                    continue;
                }
                ('H', &[to_x]) => x = to_x + around.dx,
                ('V', &[to_y]) => y = to_y + around.dy,
                ('L', &[to_x, to_y]) => (x, y) = (to_x + around.dx, to_y + around.dy),
                ('Q', &[bend_x, bend_y, to_x, to_y]) => {
                    let (bend_x, bend_y) = (bend_x + around.dx, bend_y + around.dy);
                    (x, y) = (to_x + around.dx, to_y + around.dy);
                    let third = |from: f32, bend: f32| from + (bend - from) * 2.0 / 3.0;
                    segs.push(Seg::Curve(
                        third(from_x, bend_x),
                        third(from_y, bend_y),
                        third(x, bend_x),
                        third(y, bend_y),
                        x,
                        y,
                    ));
                    self.solid(
                        (from_x.min(x).min(bend_x), from_x.max(x).max(bend_x)),
                        (from_y.min(y), from_y.max(y)),
                    );
                    continue;
                }
                _ => return None,
            }
            segs.push(Seg::Line(x, y));
            let across = (from_x.min(x), from_x.max(x));
            let down = (from_y.min(y), from_y.max(y));
            match letter {
                'H' => self.solid_y.push((y - CLEAR, y + CLEAR)),
                'V' => self.solid_x.push((x - CLEAR, x + CLEAR)),
                _ => self.solid(across, down),
            }
        }
        rest.is_empty().then_some(segs)
    }

    fn text(&mut self, node: Node<'_, '_>, around: Around) -> Option<()> {
        let text: String = node
            .children()
            .filter(Node::is_text)
            .filter_map(|child| child.text())
            .collect();
        if text.is_empty() {
            return Some(());
        }
        let mark = mark_of(node).or(around.mark);
        let face = if has_class(node, "rg-b") {
            Face::MonoBold
        } else {
            Face::Mono
        };
        let ink = match mark {
            Some(mark) => mark.ink(),
            None if has_class(node, "rg-sub") || has_class(node, "rg-no") => Ink::DIM,
            None => Ink::BLACK,
        };
        let width = self.fonts.width(face, TEXT_SIZE, &text);
        let anchor = number(node, "x")? + around.dx;
        let x = match node.attribute("text-anchor") {
            Some("middle") => anchor - width / 2.0,
            Some("end") => anchor - width,
            _ => anchor,
        };
        let y = number(node, "y")? + around.dy;
        if node
            .attribute("data-tag")
            .is_some_and(|tag| (self.underlined)(tag))
        {
            self.items.push(line(
                (x, y + 2.0),
                (x + width, y + 2.0),
                Stroke::solid(1.0, ink),
            ));
        }
        self.solid((x, x + width), (y - TEXT_ABOVE, y + TEXT_BELOW));
        self.items.push(Item::Text {
            x,
            y,
            face,
            size: TEXT_SIZE,
            ink,
            text,
        });
        Some(())
    }

    fn element(&mut self, node: Node<'_, '_>, around: Around) -> Option<()> {
        let mark = mark_of(node).or(around.mark);
        match node.tag_name().name() {
            "title" | "style" => {}
            "svg" | "g" => {
                let (dx, dy) = match node.attribute("transform") {
                    Some(transform) => translation(transform)?,
                    None => (0.0, 0.0),
                };
                let inside = Around {
                    dx: around.dx + dx,
                    dy: around.dy + dy,
                    mark,
                };
                for child in node.children().filter(Node::is_element) {
                    self.element(child, inside)?;
                }
            }
            "path" => {
                let stroke = if has_class(node, "rg-rail") {
                    Stroke::solid(RAIL, Ink::BLACK)
                } else {
                    wire(mark)
                };
                let path = self.path(node.attribute("d")?, around)?;
                self.items.push(Item::Shape {
                    path,
                    stroke: Some(stroke),
                    fill: None,
                });
            }
            // Where a pointer lands on screen, and the page behind the drawing.
            "rect" if has_class(node, "rg-hit") || has_class(node, "rg-bg") => {}
            "rect" => {
                let rect = Rect {
                    x: number(node, "x")? + around.dx,
                    y: number(node, "y")? + around.dy,
                    width: number(node, "width")?,
                    height: number(node, "height")?,
                };
                let across = (rect.x, rect.x + rect.width);
                if has_class(node, "rg-cm") {
                    // A comment may go on in the next part between two of its lines.
                    self.solid_x.push(across);
                    self.items.push(Item::Shape {
                        path: rect_path(rect),
                        stroke: Some(Stroke::solid(0.8, Ink::LINE)),
                        fill: Some(Ink::TINT),
                    });
                } else {
                    self.solid(across, (rect.y, rect.y + rect.height));
                    self.items.push(Item::Shape {
                        path: rect_path(rect),
                        stroke: Some(wire(mark)),
                        fill: None,
                    });
                }
            }
            "circle" => {
                let (cx, cy, r) = (
                    number(node, "cx")? + around.dx,
                    number(node, "cy")? + around.dy,
                    number(node, "r")?,
                );
                self.solid((cx - r, cx + r), (cy - r, cy + r));
                self.items.push(Item::Shape {
                    path: circle_path(cx, cy, r),
                    stroke: Some(wire(mark)),
                    fill: None,
                });
            }
            "text" => self.text(node, around)?,
            _ => return None,
        }
        Some(())
    }
}

impl Drawing {
    /// Reads an SVG that `rung-render` made. `underlined` says which tags,
    /// by the text of their `data-tag`, are to be underlined.
    ///
    /// `None` for anything `rung-render` does not write: nothing is guessed
    /// at and nothing is half drawn.
    pub fn from_svg(svg: &str, underlined: &dyn Fn(&str) -> bool) -> Option<Drawing> {
        let document = xml::parse(svg, &LIMITS).ok()?;
        let root = document.root_element();
        if root.tag_name().name() != "svg" {
            return None;
        }
        let size =
            |name: &str| number(root, name).filter(|value| (1.0..=1_000_000.0).contains(value));
        let (width, height) = (size("width")?, size("height")?);
        let mut reader = Reader {
            fonts: Fonts::shared(),
            underlined,
            items: Vec::new(),
            solid_x: Vec::new(),
            solid_y: Vec::new(),
        };
        reader.element(
            root,
            Around {
                dx: 0.0,
                dy: 0.0,
                mark: None,
            },
        )?;
        let seams = seams(&reader.items, reader.fonts, &joints(root))
            .into_iter()
            .filter(|seam| *seam > 0.0 && *seam < height)
            .collect();
        Some(Drawing {
            width,
            height,
            items: Rc::new(reader.items),
            solid_x: reader.solid_x,
            solid_y: reader.solid_y,
            seams,
        })
    }
}

/// Where `rung-render` set one block under another: it writes the first
/// block as a group and the block under it as the next group, moved down
/// and not sideways. The parts of one rung (its heading, comment and
/// content) are moved sideways as well, past the number gutter, and two
/// rungs side by side are not moved down, so neither is found here.
fn joints(root: Node<'_, '_>) -> Vec<f32> {
    let mut joints = Vec::new();
    let mut after_a_group = false;
    for child in root.children().filter(Node::is_element) {
        let group = child.tag_name().name() == "g";
        if group && after_a_group {
            if let Some((dx, dy)) = child.attribute("transform").and_then(translation) {
                if dx == 0.0 && dy > 0.0 {
                    joints.push(dy);
                }
            }
        }
        after_a_group = after_a_group || group;
    }
    joints
}

/// The middle of every stretch from top to bottom, at least [`SEAM`] long,
/// that nothing drawn reaches into, with something drawn above and below,
/// and with one of `joints` in it: empty room alone does not part a rung.
fn seams(items: &[Item], fonts: &Fonts, joints: &[f32]) -> Vec<f32> {
    let mut reaches: Vec<(f32, f32)> = items
        .iter()
        .filter_map(|item| item.reach(fonts))
        .map(|reach| (reach.y, reach.y + reach.height))
        .collect();
    reaches.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut seams = Vec::new();
    // How far down the items looked at so far reach.
    let mut drawn_to: Option<f32> = None;
    for (top, bottom) in reaches {
        if let Some(above) = drawn_to.filter(|above| top - above >= SEAM) {
            // A line along the edge of a block reaches half its width past it.
            if joints
                .iter()
                .any(|joint| above - CLEAR <= *joint && *joint <= top + CLEAR)
            {
                seams.push((above + top) / 2.0);
            }
        }
        drawn_to = Some(drawn_to.map_or(bottom, |above| above.max(bottom)));
    }
    seams
}

/// The stretches from first to last, those that overlap made one. A cut
/// is then inside at most one of them.
fn joined(solid: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut sorted: Vec<(f32, f32)> = solid
        .iter()
        .copied()
        .filter(|(from, to)| from < to)
        .collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(sorted.len());
    for (from, to) in sorted {
        match out.last_mut() {
            // Two that only touch leave a place between them to cut at.
            Some(last) if from < last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

/// Where to cut something `length` long into parts of at most `limit`:
/// the ends of the parts, from 0 to `length`. A part ends at each of
/// `seams`, which are in order and inside the length. A cut is moved back
/// out of any stretch in `solid`, as far as half a part; where even that
/// finds no free place the part is cut at its full length.
pub(crate) fn cuts(length: f32, limit: f32, solid: &[(f32, f32)], seams: &[f32]) -> Vec<f32> {
    let solid = joined(solid);
    let mut ends = vec![0.0];
    let mut start = 0.0;
    for end in seams.iter().copied().chain([length]) {
        while end - start > limit && limit > 0.0 {
            let full = start + limit;
            // The one stretch the cut can be inside is the last that starts before it.
            let before = solid.partition_point(|(from, _)| *from < full);
            let cut = match before.checked_sub(1).and_then(|index| solid.get(index)) {
                Some(&(from, to)) if full < to && from >= start + limit / 2.0 => from,
                _ => full,
            };
            ends.push(cut);
            start = cut;
        }
        ends.push(end);
        start = end;
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_diff::align_rungs;
    use rung_model::{Convention, Instruction, Node as Logic, Rung};
    use rung_render::{DiffLayout, SvgOptions, Theme};

    fn options(layout: DiffLayout) -> SvgOptions {
        SvgOptions {
            theme: Theme::Light,
            convention: Convention::Rockwell,
            layout,
        }
    }

    fn rung(tags: &[&str]) -> Rung {
        let mut series: Vec<Logic> = tags
            .iter()
            .map(|tag| Instruction::new("XIC").operand(*tag).into())
            .collect();
        series.push(Logic::parallel(vec![
            Instruction::new("OTE").operand("Run").into(),
            Instruction::new("OTL").operand("Seal").into(),
        ]));
        series.push(
            Instruction::new("TON")
                .operand("Timer")
                .operand("500")
                .operand("0")
                .into(),
        );
        Rung::ladder(7, Logic::series(series)).with_comment("Start and stop.\nSecond line.")
    }

    fn texts(drawing: &Drawing) -> Vec<&str> {
        drawing
            .items
            .iter()
            .filter_map(|item| {
                if let Item::Text { text, .. } = item {
                    Some(text.as_str())
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn a_rung_is_read_whole() {
        let svg = rung_render::rung_svg(
            &rung(&["Start", "Guard_OK"]),
            &[],
            &options(DiffLayout::SideBySide),
        );
        let drawing =
            Drawing::from_svg(&svg, &|tag| tag == "Guard_OK").expect("rung-render's own drawing");
        let texts = texts(&drawing);
        for expected in [
            "7",
            "Start",
            "Guard_OK",
            "Run",
            "Seal",
            "TON",
            "Start and stop.",
            "Second line.",
        ] {
            assert!(
                texts.contains(&expected),
                "{expected} is missing from {texts:?}"
            );
        }
        // One underline, under the tag asked for.
        let underlines = drawing.items.iter().filter(|item| matches!(item, Item::Shape { stroke: Some(stroke), .. } if stroke.width == 1.0)).count();
        assert_eq!(underlines, 1);
        assert!(drawing.width >= 800.0 && drawing.height > 60.0);
    }

    #[test]
    fn a_change_keeps_its_signs_and_its_lines() {
        let pair = align_rungs(&rung(&["Start"]), &rung(&["Start", "Bypass"]));
        for layout in [DiffLayout::SideBySide, DiffLayout::InPlace] {
            let svg = rung_render::pair_svg(&pair, &options(layout));
            let drawing = Drawing::from_svg(&svg, &|_| false).expect("rung-render's own drawing");
            assert!(texts(&drawing).contains(&"+"), "{layout:?}");
            let heavy = drawing.items.iter().any(|item| matches!(item, Item::Shape { stroke: Some(stroke), .. } if stroke.width == ADDED_WIRE && stroke.ink == Ink::ADDED));
            assert!(heavy, "{layout:?}");
            assert!(drawing.items.iter().any(
                |item| matches!(item, Item::Text { ink: Ink::ADDED, text, .. } if text == "Bypass")
            ));
        }
    }

    #[test]
    fn a_rung_above_another_has_a_seam_between_the_two_and_one_rung_has_none() {
        let wide: Vec<String> = (0..30).map(|index| format!("Permissive_{index}")).collect();
        let wide: Vec<&str> = wide.iter().map(String::as_str).collect();
        let seams = |svg: &str| {
            Drawing::from_svg(svg, &|_| false)
                .expect("rung-render's own drawing")
                .seams
        };
        // Two wide rungs go old above new.
        let stacked = rung_render::pair_svg(
            &align_rungs(&rung(&wide[1..]), &rung(&wide)),
            &options(DiffLayout::SideBySide),
        );
        let drawing = Drawing::from_svg(&stacked, &|_| false).unwrap();
        let top = |said: &str| {
            drawing.items.iter().find_map(|item| {
                matches!(item, Item::Text { text, .. } if text == said)
                    .then(|| item.reach(Fonts::shared()).unwrap().y)
            })
        };
        let [seam] = drawing.seams[..] else {
            panic!("{:?}", drawing.seams)
        };
        assert!(
            top("Before").unwrap() < seam && seam < top("After").unwrap(),
            "a seam at {seam}"
        );
        assert!(
            !drawing
                .solid_y
                .iter()
                .any(|(from, to)| *from < seam && seam < *to),
            "the seam goes through something"
        );
        // Side by side, in one rung, and a rung alone with its heading and comment: nothing to part.
        let small = |tags: &[&str]| {
            Rung::ladder(
                3,
                Logic::series(
                    tags.iter()
                        .map(|tag| Instruction::new("XIC").operand(*tag).into())
                        .collect(),
                ),
            )
            .with_comment("Permit.")
        };
        let narrow = align_rungs(&small(&["Start"]), &small(&["Start", "Bypass"]));
        assert!(seams(&rung_render::pair_svg(
            &narrow,
            &options(DiffLayout::SideBySide)
        ))
        .is_empty());
        assert!(seams(&rung_render::pair_svg(
            &narrow,
            &options(DiffLayout::InPlace)
        ))
        .is_empty());
        assert!(seams(&rung_render::rung_svg(
            &rung(&wide).with_title("Permissives"),
            &[],
            &options(DiffLayout::SideBySide)
        ))
        .is_empty());
    }

    #[test]
    fn blank_lines_inside_a_text_rung_are_no_seam() {
        use rung_model::{Language, RungContent};
        // Blank lines leave empty room from side to side inside the rung.
        let network = |last: &str| {
            let long = format!(
                "Line_Speed_Setpoint := Line_Speed_Request * {};",
                "1".repeat(150)
            );
            Rung {
                number: 2,
                content: RungContent::Text {
                    language: Language::StructuredText,
                    lines: vec![
                        long.clone(),
                        String::new(),
                        String::new(),
                        String::new(),
                        long,
                        String::new(),
                        String::new(),
                        last.to_string(),
                    ],
                },
                ..Rung::default()
            }
        };
        let read =
            |svg: &str| Drawing::from_svg(svg, &|_| false).expect("rung-render's own drawing");
        let alone = read(&rung_render::rung_svg(
            &network("Run := TRUE;"),
            &[],
            &options(DiffLayout::SideBySide),
        ));
        assert!(alone.seams.is_empty(), "{:?}", alone.seams);
        // Old above new: the one seam is between the two rungs.
        let stacked = read(&rung_render::pair_svg(
            &align_rungs(&network("Run := TRUE;"), &network("Run := FALSE;")),
            &options(DiffLayout::SideBySide),
        ));
        let top = |said: &str| {
            stacked.items.iter().find_map(|item| {
                matches!(item, Item::Text { text, .. } if text == said)
                    .then(|| item.reach(Fonts::shared()).unwrap().y)
            })
        };
        let [seam] = stacked.seams[..] else {
            panic!("{:?}", stacked.seams)
        };
        assert!(top("Before").unwrap() < seam && seam < top("After").unwrap());
    }

    #[test]
    fn anything_rung_render_does_not_write_is_refused() {
        let none = |svg: &str| Drawing::from_svg(svg, &|_| false).is_none();
        assert!(none(
            "<svg width=\"10\" height=\"10\"><image href=\"x\"/></svg>"
        ));
        assert!(none(
            "<svg width=\"10\" height=\"10\"><path d=\"M0 0C1 1 2 2 3 3\"/></svg>"
        ));
        assert!(none(
            "<svg width=\"10\" height=\"10\"><g transform=\"rotate(3)\"/></svg>"
        ));
        assert!(none("<svg width=\"0\" height=\"10\"/>"));
        assert!(none("<div/>"));
        assert!(none("not markup"));
        assert!(!none(
            "<svg width=\"10\" height=\"10\"><path d=\"M0 0H5V5L1 1Q2 2 3 3\"/></svg>"
        ));
    }

    #[test]
    fn cuts_fall_between_things() {
        assert_eq!(cuts(100.0, 200.0, &[], &[]), vec![0.0, 100.0]);
        assert_eq!(cuts(250.0, 100.0, &[], &[]), vec![0.0, 100.0, 200.0, 250.0]);
        // Moved back to the left end of what it would have gone through.
        assert_eq!(
            cuts(150.0, 100.0, &[(80.0, 120.0), (60.0, 85.0)], &[]),
            vec![0.0, 60.0, 150.0]
        );
        // Nothing free in the second half of the part: cut at full length.
        assert_eq!(
            cuts(150.0, 100.0, &[(10.0, 130.0)], &[]),
            vec![0.0, 100.0, 150.0]
        );
        // A part ends at a seam, and what is longer than the limit after it is cut from there.
        assert_eq!(cuts(150.0, 200.0, &[], &[40.0]), vec![0.0, 40.0, 150.0]);
        assert_eq!(
            cuts(290.0, 100.0, &[], &[40.0, 60.0]),
            vec![0.0, 40.0, 60.0, 160.0, 260.0, 290.0]
        );
    }

    /// The cuts made the slow way: every stretch looked at for every step
    /// back.
    fn cuts_one_stretch_at_a_time(length: f32, limit: f32, solid: &[(f32, f32)]) -> Vec<f32> {
        let mut ends = vec![0.0];
        let mut start = 0.0;
        while length - start > limit && limit > 0.0 {
            let full = start + limit;
            let mut cut = full;
            while let Some(&(from, _)) = solid.iter().find(|(from, to)| *from < cut && cut < *to) {
                cut = from;
            }
            if cut < start + limit / 2.0 {
                cut = full;
            }
            ends.push(cut);
            start = cut;
        }
        ends.push(length);
        ends
    }

    #[test]
    fn cuts_are_where_they_were_with_the_stretches_joined_first() {
        // Stretches of many lengths that overlap, touch and nest.
        let mut seed = 7u32;
        let mut next = |most: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % most
        };
        for round in 0..40 {
            let solid: Vec<(f32, f32)> = (0..300)
                .map(|_| (next(20_000) as f32 / 2.0, next(400) as f32 / 4.0))
                .map(|(from, long)| (from, from + long))
                .collect();
            let limit = 50.0 + next(900) as f32;
            assert_eq!(
                cuts(10_500.0, limit, &solid, &[]),
                cuts_one_stretch_at_a_time(10_500.0, limit, &solid),
                "round {round}"
            );
        }
    }

    #[test]
    fn cuts_through_very_many_stretches_take_no_time_to_speak_of() {
        // A million stretches in chains of fifty, each reaching a little
        // into the next, and a cut every 150: looking at every stretch
        // for every step back would not finish.
        let solid: Vec<(f32, f32)> = (0..1_000_000)
            .map(|index| (index as f32, index as f32 + 1.5))
            .filter(|(from, _)| (*from as u32) % 50 != 0)
            .collect();
        let ends = cuts(1_000_000.0, 190.0, &solid, &[]);
        assert!(ends.len() > 5_000);
        for cut in &ends[1..ends.len() - 1] {
            assert_eq!(
                *cut as u32 % 50,
                1,
                "a cut at {cut} is not at the start of a chain"
            );
        }
    }

    #[test]
    fn a_wide_rung_can_be_cut_between_its_instructions() {
        let tags: Vec<String> = (0..40).map(|index| format!("Permissive_{index}")).collect();
        let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
        let svg = rung_render::rung_svg(&rung(&tags), &[], &options(DiffLayout::SideBySide));
        let drawing = Drawing::from_svg(&svg, &|_| false).unwrap();
        let ends = cuts(drawing.width, 900.0, &drawing.solid_x, &[]);
        assert!(ends.len() > 3, "{ends:?}");
        for cut in &ends[1..ends.len() - 1] {
            assert!(
                !drawing
                    .solid_x
                    .iter()
                    .any(|(from, to)| from < cut && cut < to),
                "a cut at {cut} goes through something"
            );
        }
    }
}
