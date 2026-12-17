//! The four faces a document is set in, and how wide text is in them.
//!
//! The font files are in `fonts/` and are compiled into the program, so a
//! document looks the same wherever it is made and needs nothing from the
//! computer it is made on. `fonts/README.md` says where they come from.

use ttf_parser::GlyphId;

/// A face of the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Face {
    /// Running text.
    Sans,
    /// Headings and emphasis.
    SansBold,
    /// Tags, logic and everything inside a drawing.
    Mono,
    /// Emphasis inside a drawing.
    MonoBold,
}

impl Face {
    /// Every face, in the order of [`Face::index`].
    pub const ALL: [Face; 4] = [Face::Sans, Face::SansBold, Face::Mono, Face::MonoBold];

    /// Position in [`Face::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The font file.
    pub fn file(self) -> &'static [u8] {
        match self {
            Face::Sans => include_bytes!("../fonts/Roboto-Regular.ttf"),
            Face::SansBold => include_bytes!("../fonts/Roboto-Bold.ttf"),
            Face::Mono => include_bytes!("../fonts/RobotoMono-Regular.ttf"),
            Face::MonoBold => include_bytes!("../fonts/RobotoMono-Bold.ttf"),
        }
    }

    /// The name the font goes by inside a PDF.
    pub fn base_name(self) -> &'static str {
        match self {
            Face::Sans => "Roboto-Regular",
            Face::SansBold => "Roboto-Bold",
            Face::Mono => "RobotoMono-Regular",
            Face::MonoBold => "RobotoMono-Bold",
        }
    }

    /// The name a page's content calls the font by.
    pub fn resource(self) -> &'static [u8] {
        match self {
            Face::Sans => b"F1",
            Face::SansBold => b"F2",
            Face::Mono => b"F3",
            Face::MonoBold => b"F4",
        }
    }

    /// True for the emphasised faces.
    pub fn is_bold(self) -> bool {
        matches!(self, Face::SansBold | Face::MonoBold)
    }

    /// True for the fixed-width faces.
    pub fn is_mono(self) -> bool {
        matches!(self, Face::Mono | Face::MonoBold)
    }
}

/// Text as a document shows it: a tab is four spaces, and what has no shape
/// or would reorder the text around it (control characters, the
/// bidirectional overrides) is left out.
pub fn printable(text: &str) -> String {
    rung_safe::escape::terminal(text)
        .replace('\t', "    ")
        .replace('\n', "")
}

/// The characters whose glyphs are looked up once and kept: the Latin
/// ones, which nearly all of every document is written in.
const KEPT_CHARACTERS: u32 = 0x250;

/// The parsed font files.
pub struct Fonts {
    faces: [ttf_parser::Face<'static>; 4],
    /// Per face, the glyph of each of the first [`KEPT_CHARACTERS`].
    kept_glyphs: [Vec<u16>; 4],
    /// Per face, how far each glyph moves the pen, in thousandths of the type size.
    advances: [Vec<f32>; 4],
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

/// True for the characters that have no shape and no width: the variation
/// selectors, which choose between forms of the character before them, the
/// zero-width space, joiners and word joiner, the soft hyphen and the byte
/// order mark.
fn takes_no_room(c: char) -> bool {
    matches!(u32::from(c), 0xad | 0x180b..=0x180d | 0x200b..=0x200d | 0x2060 | 0xfe00..=0xfe0f | 0xfeff | 0xe0100..=0xe01ef)
}

fn glyph_in(font: &ttf_parser::Face<'_>, c: char) -> u16 {
    font.glyph_index(c).map_or(0, |glyph| glyph.0)
}

impl Fonts {
    /// The font files, read the first time they are asked for.
    pub fn shared() -> &'static Fonts {
        static FONTS: std::sync::OnceLock<Fonts> = std::sync::OnceLock::new();
        FONTS.get_or_init(Fonts::new)
    }

    /// Reads the four font files.
    pub fn new() -> Self {
        // The files are part of this crate and a test reads each of them.
        let faces = Face::ALL.map(|face| {
            ttf_parser::Face::parse(face.file(), 0).expect("a font file of this crate")
        });
        let kept_glyphs = Face::ALL.map(|face| {
            let font = &faces[face.index()];
            (0..KEPT_CHARACTERS)
                .map(|code| char::from_u32(code).map_or(0, |c| glyph_in(font, c)))
                .collect()
        });
        let advances = Face::ALL.map(|face| {
            let font = &faces[face.index()];
            let per_mille = 1000.0 / f32::from(font.units_per_em());
            (0..font.number_of_glyphs())
                .map(|glyph| {
                    f32::from(font.glyph_hor_advance(GlyphId(glyph)).unwrap_or(0)) * per_mille
                })
                .collect()
        });
        Self {
            faces,
            kept_glyphs,
            advances,
        }
    }

    fn face(&self, face: Face) -> &ttf_parser::Face<'static> {
        &self.faces[face.index()]
    }

    /// The glyph for a character; glyph 0, the font's empty box, for a
    /// character the font does not have.
    pub fn glyph(&self, face: Face, c: char) -> u16 {
        match self.kept_glyphs[face.index()].get(c as usize) {
            Some(glyph) => *glyph,
            None => glyph_in(self.face(face), c),
        }
    }

    /// The glyph a character is drawn with, and `None` for a character
    /// that is not drawn. Where the font has no glyph of its own for it, a
    /// space of any width is drawn as the font's space, and a character
    /// that only changes its neighbours or takes no room is not drawn;
    /// anything else is the font's empty box, glyph 0.
    pub fn shape(&self, face: Face, c: char) -> Option<u16> {
        match self.glyph(face, c) {
            0 if takes_no_room(c) => None,
            0 if c.is_whitespace() => Some(self.glyph(face, ' ')),
            glyph => Some(glyph),
        }
    }

    /// How far a glyph moves the pen, in thousandths of the type size.
    pub fn advance(&self, face: Face, glyph: u16) -> f32 {
        self.advances[face.index()]
            .get(usize::from(glyph))
            .copied()
            .unwrap_or(0.0)
    }

    /// How far `c` moves the pen in `face`, in thousandths of the type
    /// size; nothing for a character that takes no room.
    pub fn advance_of(&self, face: Face, c: char) -> f32 {
        self.shape(face, c)
            .map_or(0.0, |glyph| self.advance(face, glyph))
    }

    /// The width of `text` set in `face` at `size`.
    pub fn width(&self, face: Face, size: f32, text: &str) -> f32 {
        text.chars().map(|c| self.advance_of(face, c)).sum::<f32>() * size / 1000.0
    }

    /// Height above the baseline, in thousandths of the type size.
    pub fn ascent(&self, face: Face) -> f32 {
        self.per_mille(face, self.face(face).ascender())
    }

    /// Depth below the baseline, in thousandths of the type size; negative.
    pub fn descent(&self, face: Face) -> f32 {
        self.per_mille(face, self.face(face).descender())
    }

    /// Height of a capital letter, in thousandths of the type size.
    pub fn cap_height(&self, face: Face) -> f32 {
        self.per_mille(face, self.face(face).capital_height().unwrap_or(0))
    }

    /// The box every glyph fits in, in thousandths of the type size: left,
    /// bottom, right, top.
    pub fn bounds(&self, face: Face) -> [f32; 4] {
        let bounds = self.face(face).global_bounding_box();
        [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max]
            .map(|value| self.per_mille(face, value))
    }

    /// Number of glyphs in the font file.
    pub fn glyphs(&self, face: Face) -> u16 {
        self.face(face).number_of_glyphs()
    }

    fn per_mille(&self, face: Face, units: i16) -> f32 {
        f32::from(units) * 1000.0 / f32::from(self.face(face).units_per_em())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_file_reads_and_has_the_characters_documents_use() {
        let fonts = Fonts::new();
        for face in Face::ALL {
            for c in
                "Rung 0.1.0 [AI] +~\u{2212}\u{b7}\u{203a}\u{2026}\u{e9}\u{fc}\u{df}\u{3a9}\u{416}"
                    .chars()
            {
                assert_ne!(fonts.glyph(face, c), 0, "{face:?} has no {c:?}");
            }
            assert_eq!(fonts.glyph(face, '\u{4e2d}'), 0);
            assert!(fonts.ascent(face) > 700.0 && fonts.descent(face) < -150.0);
        }
    }

    #[test]
    fn a_glyph_and_its_advance_are_the_font_files_own_kept_or_looked_up() {
        let fonts = Fonts::new();
        for face in Face::ALL {
            let font = fonts.face(face);
            for c in (0x20..0x2100).filter_map(char::from_u32) {
                let glyph = glyph_in(font, c);
                assert_eq!(fonts.glyph(face, c), glyph, "{face:?} {c:?}");
                let advance = f32::from(font.glyph_hor_advance(GlyphId(glyph)).unwrap_or(0))
                    * 1000.0
                    / f32::from(font.units_per_em());
                assert_eq!(fonts.advance(face, glyph), advance, "{face:?} {c:?}");
            }
        }
    }

    #[test]
    fn a_space_of_any_width_is_a_space_and_a_character_without_room_is_not_drawn() {
        let fonts = Fonts::new();
        for face in Face::ALL {
            let space = fonts.glyph(face, ' ');
            assert_ne!(space, 0);
            for c in
                "\u{a0}\u{1680}\u{2000}\u{2002}\u{2003}\u{2009}\u{200a}\u{202f}\u{205f}\u{3000}"
                    .chars()
            {
                let glyph = fonts.shape(face, c).unwrap_or_default();
                assert_ne!(glyph, 0, "{face:?} {c:?}");
                assert!(
                    fonts.glyph(face, c) != 0 || glyph == space,
                    "{face:?} {c:?}"
                );
            }
            for c in
                "\u{200b}\u{200c}\u{200d}\u{2060}\u{fe00}\u{fe0e}\u{fe0f}\u{feff}\u{e0100}\u{e01ef}"
                    .chars()
            {
                assert!(
                    fonts.shape(face, c).is_none_or(|glyph| glyph != 0),
                    "{face:?} {c:?}"
                );
            }
            assert_eq!(fonts.shape(face, '\u{4e2d}'), Some(0));
            assert_eq!(
                fonts.width(face, 10.0, "a\u{2003}b\u{fe0f}"),
                fonts.width(face, 10.0, "a b")
            );
        }
    }

    #[test]
    fn the_fixed_width_faces_are_six_tenths_of_their_size_wide() {
        let fonts = Fonts::new();
        for face in [Face::Mono, Face::MonoBold] {
            let width = fonts.width(face, 10.0, "iiiiWWWW");
            assert!((width - 48.0).abs() < 0.1, "{width}");
        }
        assert!(fonts.width(Face::Sans, 10.0, "iiii") < fonts.width(Face::Sans, 10.0, "WWWW"));
    }

    #[test]
    fn tabs_become_spaces_and_control_characters_go() {
        assert_eq!(printable("a\tb\u{1b}[0m\r\n\u{202e}c"), "a    b[0mc");
    }
}
