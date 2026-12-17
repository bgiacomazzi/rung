//! Drawings for the page, from `rung-render` and nowhere else.
//!
//! `rung-render` writes an SVG that can stand alone: it carries its own
//! style rules, with a theme's colours as the fallback of every `--rung-*`
//! variable. The app's page already has those rules in its style sheet and
//! sets the variables per theme, and its Content-Security-Policy does not
//! allow inline style. So the one `<style>` element is taken out here, by
//! its exact text. Nothing else in the drawing is touched.

use rung_diff::RungPair;
use rung_model::{Convention, Rung};
use rung_render::{DiffLayout, SvgOptions, Theme};
use std::sync::OnceLock;

pub use rung_render::{heading_lines, opaque_notice};

/// The theme whose colours are the fallbacks. The page's own variables
/// decide what is seen, so one theme serves all three.
const THEME: Theme = Theme::Dark;

/// The `<style>` element `rung-render` puts in a standalone SVG.
fn style_element() -> &'static str {
    static STYLE: OnceLock<String> = OnceLock::new();
    STYLE.get_or_init(|| format!("<style>{}</style>", rung_render::standalone_css(THEME)))
}

/// A standalone SVG without its `<style>` element.
///
/// File text cannot imitate the element: every `<` from a file is escaped
/// before it reaches an SVG.
pub fn embed(svg: String) -> String {
    match svg.find(style_element()) {
        Some(at) => {
            let mut out = String::with_capacity(svg.len());
            out.push_str(&svg[..at]);
            out.push_str(&svg[at + style_element().len()..]);
            out
        }
        None => svg,
    }
}

/// One rung, drawn in its vendor's convention.
pub fn rung(rung: &Rung, convention: Convention) -> String {
    let options = SvgOptions {
        theme: THEME,
        convention,
        layout: DiffLayout::SideBySide,
    };
    embed(rung_render::rung_svg(rung, &[], &options))
}

/// One changed rung, old beside new or both in place.
pub fn pair(pair: &RungPair, convention: Convention, layout: DiffLayout) -> String {
    let options = SvgOptions {
        theme: THEME,
        convention,
        layout,
    };
    embed(rung_render::pair_svg(pair, &options))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_model::{Instruction, Node};

    #[test]
    fn the_style_element_is_taken_out_and_nothing_else() {
        let logic = Node::series(vec![
            Instruction::new("XIC").operand("Start").into(),
            Instruction::new("OTE").operand("Run").into(),
        ]);
        let rung = Rung::ladder(3, logic).with_comment("</style><script>alert(1)</script>");
        let options = SvgOptions {
            theme: THEME,
            convention: Convention::Rockwell,
            layout: DiffLayout::SideBySide,
        };
        let standalone = rung_render::rung_svg(&rung, &[], &options);
        assert!(standalone.contains("<style>"));
        let embedded = super::rung(&rung, Convention::Rockwell);
        assert!(!embedded.contains("<style"), "{embedded}");
        assert!(!embedded.contains("<script"));
        assert_eq!(embedded.len() + style_element().len(), standalone.len());
        assert!(embedded.starts_with("<svg") && embedded.ends_with("</svg>"));
        assert!(embedded.contains("data-tag=\"Start\""));
        // Still one well-formed document.
        assert!(rung_safe::xml::parse(&embedded, &rung_safe::xml::XmlLimits::default()).is_ok());
    }

    #[test]
    fn text_without_the_element_is_left_alone() {
        assert_eq!(embed("<svg></svg>".to_string()), "<svg></svg>");
    }
}
