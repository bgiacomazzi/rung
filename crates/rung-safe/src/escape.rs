//! Making text from files safe to print and to embed.
//!
//! Rung comments, tag names and descriptions come from whoever wrote the
//! file. Printed raw, an escape sequence in a comment can move the cursor,
//! forge output or write the clipboard; embedded raw, a `<script>` in a tag
//! description runs in the HTML export. Every printer and renderer passes file
//! text through one of these functions.

/// A Content-Security-Policy for a self-contained HTML export with no
/// scripts at all: inline styles and inline (`data:`) images only, nothing
/// loaded from anywhere, no forms, no base URL.
pub const CSP_NO_SCRIPT: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'";

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn is_control(c: char) -> bool {
    let code = c as u32;
    code < 0x20 || (0x7f..=0x9f).contains(&code)
}

/// Text safe to print to a terminal, line breaks kept.
///
/// Removes every C0 control character except LF and tab (so ESC, BEL, CR and
/// backspace go), DEL, the C1 controls U+0080 to U+009F, and the
/// bidirectional override and isolate characters that can reorder what is
/// shown. An escape sequence loses its ESC and prints as harmless text.
pub fn terminal(text: &str) -> String {
    text.chars()
        .filter(|&c| c == '\n' || c == '\t' || !(is_control(c) || is_bidi_control(c)))
        .collect()
}

/// Like [`terminal`], for a value that must stay on one line: line breaks and
/// tabs become single spaces.
pub fn terminal_line(text: &str) -> String {
    terminal(text)
        .chars()
        .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
        .collect()
}

/// Serialised JSON made safe to print to a terminal, still the same JSON.
///
/// A JSON writer escapes the C0 controls but may write DEL, the C1 controls
/// (U+009B is a one-character CSI on some terminals) and the bidirectional
/// controls as they are. Inside JSON those characters can only occur in
/// strings, so each is replaced by its `\uXXXX` escape: a parser reads back
/// exactly the same value.
pub fn json_line(serialised: &str) -> String {
    let mut out = String::with_capacity(serialised.len());
    for c in serialised.chars() {
        if (is_control(c) && c != '\n') || is_bidi_control(c) {
            out.push_str(&format!("\\u{:04x}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// Text safe inside HTML and SVG, as element content or inside a quoted
/// attribute value.
///
/// `&`, `<`, `>`, `"` and `'` become character references. Characters that
/// are not allowed in XML 1.0 (control characters other than tab and LF,
/// U+FFFE, U+FFFF) are dropped, so an SVG built from the result is always
/// well formed. CR is dropped too.
pub fn markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' | '\t' => out.push(c),
            '\u{fffe}' | '\u{ffff}' => {}
            c if is_control(c) => {}
            c => out.push(c),
        }
    }
    out
}

/// [`markup`], named for HTML call sites.
pub fn html(text: &str) -> String {
    markup(text)
}

/// [`markup`], named for SVG call sites.
pub fn svg(text: &str) -> String {
    markup(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_keeps_its_value_and_loses_raw_controls() {
        let written = "{\"name\":\"a\u{9b}31m\u{202e}b\u{7f}\",\"n\":1}";
        let safe = json_line(written);
        assert_eq!(safe, "{\"name\":\"a\\u009b31m\\u202eb\\u007f\",\"n\":1}");
        assert!(safe.is_ascii());
        // Ordinary text, including non-ASCII, is untouched.
        assert_eq!(
            json_line("{\"t\":\"Kühlwasser 冷却\"}"),
            "{\"t\":\"Kühlwasser 冷却\"}"
        );
    }

    #[test]
    fn osc_52_clipboard_write_prints_inert() {
        let comment = "Check valve\u{1b}]52;c;ZWNobyBwd25lZA==\u{07} before start";
        let shown = terminal(comment);
        assert!(!shown.contains('\u{1b}'));
        assert!(!shown.contains('\u{07}'));
        assert_eq!(shown, "Check valve]52;c;ZWNobyBwd25lZA== before start");
    }

    #[test]
    fn cursor_and_colour_sequences_lose_their_escape() {
        assert_eq!(
            terminal("ok\u{1b}[2J\u{1b}[1;1Hfake prompt$ "),
            "ok[2J[1;1Hfake prompt$ "
        );
        assert_eq!(terminal("a\rb\u{8}c\u{7f}d\u{9b}31me\u{0}"), "abcd31me");
        assert_eq!(terminal("line 1\n\tline 2"), "line 1\n\tline 2");
    }

    #[test]
    fn bidi_overrides_are_removed() {
        assert_eq!(terminal("abc\u{202e}def\u{2066}g"), "abcdefg");
    }

    #[test]
    fn one_line_form() {
        assert_eq!(terminal_line("a\nb\tc\u{1b}[0m"), "a b c[0m");
    }

    #[test]
    fn ordinary_text_is_untouched() {
        let text = "Größe 25 °C — ok ✓ 温度";
        assert_eq!(terminal(text), text);
        assert_eq!(markup(text), text);
    }

    #[test]
    fn script_in_a_comment_renders_as_text() {
        let comment = "<script>alert(1)</script>";
        assert_eq!(html(comment), "&lt;script&gt;alert(1)&lt;/script&gt;");
        assert!(!html(comment).contains('<'));
    }

    #[test]
    fn attribute_breakout_is_escaped() {
        let name = "x\" onload=\"alert(1)";
        let attribute = format!("<text data-tag=\"{}\">", svg(name));
        assert_eq!(
            attribute,
            "<text data-tag=\"x&quot; onload=&quot;alert(1)\">"
        );
        assert_eq!(svg("a'b&c"), "a&#39;b&amp;c");
    }

    #[test]
    fn svg_text_is_always_well_formed_xml() {
        let hostile = "a\u{0}b\u{1b}c\u{ffff}d\r\n]]>&#x0;";
        let document = format!("<svg><text>{}</text></svg>", svg(hostile));
        let parsed = crate::xml::parse(&document, &crate::xml::XmlLimits::default()).unwrap();
        assert_eq!(
            parsed.root_element().first_element_child().unwrap().text(),
            Some("abcd\n]]>&#x0;")
        );
    }

    #[test]
    fn csp_allows_no_script_and_no_remote_content() {
        assert!(CSP_NO_SCRIPT.starts_with("default-src 'none'"));
        assert!(!CSP_NO_SCRIPT.contains("script-src"));
        assert!(!CSP_NO_SCRIPT.contains("http"));
    }
}
