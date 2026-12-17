//! Text normalisation shared by the canonical writer and the readers.

use unicode_normalization::{is_nfc_quick, IsNormalized, UnicodeNormalization};

/// Unicode NFC form of `s`. Borrowed input that is already NFC is copied once.
pub fn nfc(s: &str) -> String {
    if is_nfc_quick(s.chars()) == IsNormalized::Yes {
        s.to_string()
    } else {
        s.nfc().collect()
    }
}

/// Turns CRLF and lone CR into LF.
pub fn normalize_newlines(s: &str) -> String {
    if !s.contains('\r') {
        return s.to_string();
    }
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// Splits source text into lines the way the model stores structured text:
/// CRLF and CR become LF, a leading byte order mark is dropped, trailing white
/// space is stripped from each line, and one final empty line (the newline at
/// end of file) is dropped. Blank lines inside the text are kept.
pub fn split_lines(s: &str) -> Vec<String> {
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let normalized = normalize_newlines(s);
    let mut lines: Vec<String> = normalized
        .split('\n')
        .map(|line| line.trim_end().to_string())
        .collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// Normalised text form for an [`OpaqueBlock`](crate::OpaqueBlock): NFC, LF
/// line ends, no byte order mark, trailing white space stripped per line, no
/// trailing blank lines.
pub fn normalize_block(s: &str) -> String {
    let mut lines = split_lines(&nfc(s));
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// True when IEC declaration text carries the pragma `{attribute 'name'}`
/// (CODESYS and TwinCAT). Letter case and blanks inside the braces are
/// ignored. Comments are not taken out first, so a pragma that is commented
/// out still counts; callers use this where that is the cautious reading.
pub fn has_attribute_pragma(declaration: &str, name: &str) -> bool {
    let mut rest = declaration;
    while let Some(open) = rest.find('{') {
        let after = rest.get(open + 1..).unwrap_or("");
        let Some(close) = after.find('}') else {
            return false;
        };
        let inner = after.get(..close).unwrap_or("").trim();
        let words = inner
            .get(..9)
            .filter(|head| head.eq_ignore_ascii_case("attribute"));
        if words.is_some() {
            let value = inner.get(9..).unwrap_or("").trim();
            let value = value
                .strip_prefix('\'')
                .and_then(|v| v.strip_suffix('\''))
                .unwrap_or("");
            if value.trim().eq_ignore_ascii_case(name) {
                return true;
            }
        }
        rest = after.get(close + 1..).unwrap_or("");
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_pragmas_are_found() {
        let text = "{attribute 'no_assign'}\n{ Attribute  'Qualified_Only' }\nVAR_GLOBAL\nEND_VAR";
        assert!(has_attribute_pragma(text, "qualified_only"));
        assert!(has_attribute_pragma(text, "no_assign"));
        assert!(!has_attribute_pragma(text, "strict"));
        assert!(!has_attribute_pragma(
            "VAR_GLOBAL x : INT; END_VAR",
            "qualified_only"
        ));
        assert!(!has_attribute_pragma(
            "{attribute 'qualified_only",
            "qualified_only"
        ));
        assert!(!has_attribute_pragma(
            "{é}{attribute qualified_only}",
            "qualified_only"
        ));
    }

    #[test]
    fn nfc_composes() {
        assert_eq!(nfc("Cafe\u{301}"), "Caf\u{e9}");
        assert_eq!(nfc("plain"), "plain");
    }

    #[test]
    fn lines_are_split_and_trimmed() {
        assert_eq!(
            split_lines("\u{feff}a  \r\n\r\n\tb\r"),
            vec!["a", "", "\tb"]
        );
        assert_eq!(split_lines(""), Vec::<String>::new());
        assert_eq!(split_lines("x"), vec!["x"]);
    }

    #[test]
    fn blocks_are_normalised() {
        assert_eq!(normalize_block("a \r\nb\r\n\r\n\r\n"), "a\nb");
    }
}
