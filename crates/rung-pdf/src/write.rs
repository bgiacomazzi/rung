//! The laid-out pages as a PDF file.
//!
//! Text is written as text: each face is carried in the file, cut down to
//! the glyphs the document uses, with the table that lets a reader select,
//! search and copy it. Streams are compressed.

use crate::flow::Placed;
use crate::font::{Face, Fonts};
use crate::paint::{Ink, Item, Seg};
use crate::Document;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use std::collections::BTreeMap;
use std::io::Write;

/// The glyphs a document uses of each face, each with a character it stands for.
type Used = [BTreeMap<u16, char>; 4];

fn compressed(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    // Writing into memory does not fail.
    let _ = encoder.write_all(data);
    encoder.finish().unwrap_or_default()
}

fn rgb(ink: Ink) -> (f32, f32, f32) {
    (
        f32::from(ink.0) / 255.0,
        f32::from(ink.1) / 255.0,
        f32::from(ink.2) / 255.0,
    )
}

/// Writes `items` into a page's content, noting in `used` the glyphs they
/// take of each face and in `set_in` the faces the page is set in.
fn draw(
    items: &[Item],
    fonts: &Fonts,
    used: &mut Used,
    set_in: &mut [bool; 4],
    content: &mut Content,
) {
    for item in items {
        match item {
            Item::Text {
                x,
                y,
                face,
                size,
                ink,
                text,
            } => {
                let mut glyphs = Vec::with_capacity(text.len() * 2);
                // Whether a reader gets the characters back from the glyphs
                // alone. A glyph stands for one character in the font's
                // table (`ToUnicode`): not where the font has no glyph for
                // a character, and not for the second of two characters
                // drawn with one glyph, as the Greek capital delta and the
                // increment sign are, or a wide space drawn as the space;
                // and not where a character is not drawn at all.
                let mut reads_back = true;
                set_in[face.index()] = true;
                for c in text.chars() {
                    let Some(glyph) = fonts.shape(*face, c) else {
                        reads_back = false;
                        continue;
                    };
                    let stands_for = *used[face.index()].entry(glyph).or_insert(c);
                    reads_back &= glyph != 0 && stands_for == c;
                    glyphs.extend_from_slice(&glyph.to_be_bytes());
                }
                // Such a run carries its characters beside its glyphs, which
                // is what search and copy then go by.
                if !reads_back {
                    content
                        .begin_marked_content_with_properties(Name(b"Span"))
                        .properties()
                        .actual_text(TextStr(text));
                }
                let (r, g, b) = rgb(*ink);
                content.set_fill_rgb(r, g, b);
                content.begin_text();
                content.set_font(Name(face.resource()), *size);
                // The page is turned so that y runs downwards; text is turned back.
                content.set_text_matrix([1.0, 0.0, 0.0, -1.0, *x, *y]);
                content.show(Str(&glyphs));
                content.end_text();
                if !reads_back {
                    content.end_marked_content();
                }
            }
            Item::Shape { path, stroke, fill } => {
                for seg in path {
                    match *seg {
                        Seg::Move(x, y) => content.move_to(x, y),
                        Seg::Line(x, y) => content.line_to(x, y),
                        Seg::Curve(x1, y1, x2, y2, x, y) => content.cubic_to(x1, y1, x2, y2, x, y),
                        Seg::Close => content.close_path(),
                    };
                }
                if let Some(fill) = fill {
                    let (r, g, b) = rgb(*fill);
                    content.set_fill_rgb(r, g, b);
                }
                if let Some(stroke) = stroke {
                    let (r, g, b) = rgb(stroke.ink);
                    content.set_stroke_rgb(r, g, b);
                    content.set_line_width(stroke.width);
                    content.set_dash_pattern(stroke.dash.into_iter().flatten(), 0.0);
                }
                match (stroke.is_some(), fill.is_some()) {
                    (true, true) => content.fill_nonzero_and_stroke(),
                    (true, false) => content.stroke(),
                    (false, true) => content.fill_nonzero(),
                    (false, false) => content.end_path(),
                };
            }
            Item::Group {
                x,
                y,
                scale,
                window,
                items,
            } => {
                content.save_state();
                if let Some(window) = window {
                    content.rect(window.x, window.y, window.width, window.height);
                    content.clip_nonzero();
                    content.end_path();
                }
                content.transform([*scale, 0.0, 0.0, *scale, *x, *y]);
                draw(items, fonts, used, set_in, content);
                content.restore_state();
            }
        }
    }
}

/// The content of one page, compressed, and which faces it is set in.
fn page_content(
    page: &[Placed],
    height: f32,
    fonts: &Fonts,
    used: &mut Used,
) -> (Vec<u8>, [bool; 4]) {
    let mut set_in = [false; 4];
    let mut content = Content::new();
    // Measured from the top left from here on.
    content.transform([1.0, 0.0, 0.0, -1.0, 0.0, height]);
    for placed in page {
        content.save_state();
        content.transform([1.0, 0.0, 0.0, 1.0, placed.x, placed.y]);
        draw(&placed.items, fonts, used, &mut set_in, &mut content);
        content.restore_state();
    }
    (compressed(&content.finish()), set_in)
}

/// The six letters a font cut down to some glyphs carries before its name,
/// made from which glyphs they are.
fn subset_tag(glyphs: &[u16]) -> String {
    let mut hash: u32 = 2_166_136_261;
    for glyph in glyphs {
        for byte in glyph.to_be_bytes() {
            hash = (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
        }
    }
    (0..6)
        .map(|place| char::from(b'A' + ((hash >> (place * 5)) % 26) as u8))
        .collect()
}

/// The five objects of one face.
struct FontRefs {
    font: Ref,
    descendant: Ref,
    descriptor: Ref,
    file: Ref,
    to_unicode: Ref,
}

fn write_font(
    pdf: &mut Pdf,
    refs: &FontRefs,
    face: Face,
    used: &BTreeMap<u16, char>,
    fonts: &Fonts,
) {
    let glyphs: Vec<u16> = used.keys().copied().collect();
    // The font keeps its glyph numbers when it is cut down, so the text in
    // the pages needs no renumbering. Should cutting fail, the whole file
    // goes in.
    let file = subsetter::subset(face.file(), 0, subsetter::Profile::pdf(&glyphs))
        .unwrap_or_else(|_| face.file().to_vec());
    let name = format!("{}+{}", subset_tag(&glyphs), face.base_name());
    let system = SystemInfo {
        registry: Str(b"Adobe"),
        ordering: Str(b"Identity"),
        supplement: 0,
    };

    pdf.type0_font(refs.font)
        .base_font(Name(name.as_bytes()))
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(refs.descendant)
        .to_unicode(refs.to_unicode);

    let mut descendant = pdf.cid_font(refs.descendant);
    descendant
        .subtype(CidFontType::Type2)
        .base_font(Name(name.as_bytes()))
        .system_info(system)
        .font_descriptor(refs.descriptor)
        .default_width(0.0)
        .cid_to_gid_map_predefined(Name(b"Identity"));
    let mut widths = descendant.widths();
    for glyph in &glyphs {
        widths.consecutive(*glyph, [fonts.advance(face, *glyph)]);
    }
    widths.finish();
    descendant.finish();

    let [left, bottom, right, top] = fonts.bounds(face);
    let mut flags = FontFlags::NON_SYMBOLIC;
    if face.is_mono() {
        flags |= FontFlags::FIXED_PITCH;
    }
    pdf.font_descriptor(refs.descriptor)
        .name(Name(name.as_bytes()))
        .flags(flags)
        .bbox(Rect::new(left, bottom, right, top))
        .italic_angle(0.0)
        .ascent(fonts.ascent(face))
        .descent(fonts.descent(face))
        .cap_height(fonts.cap_height(face))
        .stem_v(if face.is_bold() { 140.0 } else { 80.0 })
        .font_file2(refs.file);

    let packed = compressed(&file);
    let mut stream = pdf.stream(refs.file, &packed);
    stream.filter(Filter::FlateDecode);
    stream.pair(
        Name(b"Length1"),
        i32::try_from(file.len()).unwrap_or(i32::MAX),
    );
    stream.finish();

    let mut cmap = UnicodeCmap::new(Name(b"Custom"), system);
    for (glyph, c) in used {
        // Glyph 0 stands for every character the font lacks: no one character.
        if *glyph != 0 {
            cmap.pair(*glyph, *c);
        }
    }
    pdf.cmap(refs.to_unicode, &cmap.finish());
}

/// Writes the pages of a document as a PDF file.
pub(crate) fn pdf(document: &Document, pages: &[Vec<Placed>], fonts: &Fonts) -> Vec<u8> {
    let mut next = 0;
    let mut alloc = || {
        next += 1;
        Ref::new(next)
    };
    let (catalog, tree, info) = (alloc(), alloc(), alloc());
    let font_refs = Face::ALL.map(|_| FontRefs {
        font: alloc(),
        descendant: alloc(),
        descriptor: alloc(),
        file: alloc(),
        to_unicode: alloc(),
    });
    let page_refs: Vec<(Ref, Ref)> = pages.iter().map(|_| (alloc(), alloc())).collect();

    let (width, height) = document.paper.size();
    let mut used: Used = Default::default();

    let mut pdf = Pdf::new();
    pdf.catalog(catalog).pages(tree);
    pdf.document_info(info)
        .title(TextStr(&document.title))
        .creator(TextStr(&document.creator));
    pdf.pages(tree)
        .kids(page_refs.iter().map(|(page, _)| *page))
        .count(i32::try_from(pages.len()).unwrap_or(i32::MAX));
    // Each page is written as soon as its content is made, and names the
    // faces it is set in: the contents of a long document are never all
    // held at once beside the file.
    for ((page_ref, content_ref), placed) in page_refs.iter().zip(pages) {
        let (content, set_in) = page_content(placed, height, fonts, &mut used);
        let mut page = pdf.page(*page_ref);
        page.parent(tree)
            .media_box(Rect::new(0.0, 0.0, width, height))
            .contents(*content_ref);
        let mut resources = page.resources();
        let mut names = resources.fonts();
        for face in Face::ALL.into_iter().filter(|face| set_in[face.index()]) {
            names.pair(Name(face.resource()), font_refs[face.index()].font);
        }
        names.finish();
        resources.finish();
        page.finish();
        pdf.stream(*content_ref, &content)
            .filter(Filter::FlateDecode);
    }
    for face in Face::ALL
        .into_iter()
        .filter(|face| !used[face.index()].is_empty())
    {
        write_font(
            &mut pdf,
            &font_refs[face.index()],
            face,
            &used[face.index()],
            fonts,
        );
    }
    pdf.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render, Block, Span};

    fn sample() -> Document {
        Document {
            title: "Change report".into(),
            creator: "Rung 0.1.0".into(),
            footer: "Rung 0.1.0".into(),
            running: "a.L5X".into(),
            blocks: vec![
                Block::Title("Change report".into()),
                Block::Line(vec![
                    Span::plain("Motor \u{e9}t\u{e9}"),
                    Span::mono("Start_PB"),
                ]),
            ],
            ..Document::default()
        }
    }

    fn count(haystack: &[u8], needle: &[u8]) -> usize {
        haystack
            .windows(needle.len())
            .filter(|window| *window == needle)
            .count()
    }

    #[test]
    fn the_file_is_a_pdf_with_its_fonts_inside() {
        let bytes = render(sample());
        assert!(bytes.starts_with(b"%PDF-1."));
        assert!(bytes.ends_with(b"%%EOF") || bytes.ends_with(b"%%EOF\n"));
        // Three faces are used: title, running text, a tag. Each is carried.
        assert_eq!(count(&bytes, b"/FontFile2"), 3);
        assert_eq!(count(&bytes, b"/ToUnicode"), 3);
        assert!(
            count(&bytes, b"+Roboto-Regular") >= 1 && count(&bytes, b"+RobotoMono-Regular") >= 1
        );
        assert_eq!(count(&bytes, b"RobotoMono-Bold"), 0);
        assert!(
            bytes.len() < 60_000,
            "{} bytes for two lines of text",
            bytes.len()
        );
    }

    /// What `draw` writes for one run of text in the running face.
    fn written(texts: &[&str]) -> Vec<u8> {
        let items: Vec<Item> = texts
            .iter()
            .map(|text| Item::Text {
                x: 0.0,
                y: 0.0,
                face: Face::Sans,
                size: 9.0,
                ink: Ink::BLACK,
                text: text.to_string(),
            })
            .collect();
        let mut content = Content::new();
        draw(
            &items,
            Fonts::shared(),
            &mut Used::default(),
            &mut [false; 4],
            &mut content,
        );
        content.finish().to_vec()
    }

    /// Text as a PDF writes it outside a font: UTF-16 in hexadecimal.
    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .map(|unit| format!("{unit:04X}"))
            .collect::<String>()
            .into_bytes()
    }

    #[test]
    fn two_characters_drawn_with_one_glyph_are_each_read_back_as_written() {
        let fonts = Fonts::shared();
        // The Greek capitals and the signs that look like them.
        for (letter, sign) in [('\u{394}', '\u{2206}'), ('\u{3a9}', '\u{2126}')] {
            assert_eq!(
                fonts.glyph(Face::Sans, letter),
                fonts.glyph(Face::Sans, sign)
            );
            let (first, second) = (format!("{letter}P high"), format!("{sign}P high"));
            let bytes = written(&[&first, &second, &first]);
            // The first to use the glyph is what the font's table gives; the
            // other says what it is.
            assert_eq!(count(&bytes, b"/ActualText"), 1);
            assert_eq!(count(&bytes, &utf16(&second)), 1);
        }
        assert_eq!(
            count(&written(&["Motor \u{e9}t\u{e9} \u{416}"]), b"/ActualText"),
            0,
            "text the fonts have needs nothing beside it"
        );
    }

    #[test]
    fn text_the_fonts_have_no_glyphs_for_is_kept_as_text_beside_its_boxes() {
        let comment = "\u{6025}\u{505c} E-Stop \u{30e2}\u{30fc}\u{30bf}";
        let bytes = written(&[comment]);
        assert_eq!(count(&bytes, b"/ActualText"), 1);
        assert_eq!(count(&bytes, &utf16(comment)), 1);
        assert_eq!(count(&bytes, b"BDC"), count(&bytes, b"EMC"));
    }

    #[test]
    fn spaces_of_any_width_and_characters_without_room_print_no_box_and_are_kept_as_text() {
        let fonts = Fonts::shared();
        // An em space, an ideographic space, a variation selector, a zero-width joiner.
        let comment = "Pump\u{2003}1\u{3000}ok \u{2714}\u{fe0f} a\u{200d}b";
        assert!(comment
            .chars()
            .filter(|c| *c != '\u{2714}')
            .all(|c| fonts.shape(Face::Sans, c) != Some(0)));
        let bytes = written(&[comment]);
        assert_eq!(count(&bytes, b"/ActualText"), 1);
        assert_eq!(count(&bytes, &utf16(comment)), 1);
        // Without the one character the fonts have no shape for, no box is drawn.
        let comment = "Pump\u{2003}1\u{3000}ok\u{fe0f} a\u{200d}b";
        let mut used: Used = Default::default();
        let mut content = Content::new();
        let item = Item::Text {
            x: 0.0,
            y: 0.0,
            face: Face::Sans,
            size: 9.0,
            ink: Ink(0, 0, 0),
            text: comment.to_string(),
        };
        draw(&[item], fonts, &mut used, &mut [false; 4], &mut content);
        assert!(
            !used[Face::Sans.index()].contains_key(&0),
            "the empty box is not among the glyphs used"
        );
        assert_eq!(
            used[Face::Sans.index()].len(),
            "Pump 1okab"
                .chars()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        );
    }

    #[test]
    fn the_same_document_gives_the_same_bytes() {
        assert_eq!(render(sample()), render(sample()));
    }

    #[test]
    fn a_font_cut_down_to_its_used_glyphs_still_reads_and_keeps_their_numbers() {
        let fonts = Fonts::shared();
        let glyphs: Vec<u16> = "Rung".chars().map(|c| fonts.glyph(Face::Sans, c)).collect();
        let cut =
            subsetter::subset(Face::Sans.file(), 0, subsetter::Profile::pdf(&glyphs)).unwrap();
        assert!(cut.len() < Face::Sans.file().len() / 2);
        let face = ttf_parser::Face::parse(&cut, 0).unwrap();
        assert_eq!(face.number_of_glyphs(), fonts.glyphs(Face::Sans));
        for glyph in glyphs {
            assert!(face
                .glyph_bounding_box(ttf_parser::GlyphId(glyph))
                .is_some());
        }
    }
}
