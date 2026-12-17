//! Name folding and the words that are never tags.

/// Folds a name for lookup.
///
/// Lookups ignore letter case in every format: Logix and IEC 61131-3 names
/// are not case sensitive, and Siemens names are treated the same way.
/// Displayed names keep the file's spelling.
pub(crate) fn fold(name: &str) -> String {
    if name
        .bytes()
        .all(|b| !b.is_ascii_uppercase() && b.is_ascii())
    {
        return name.to_string();
    }
    name.to_lowercase()
}

/// Folds a whole tag path for comparing two ways of writing it: lower case,
/// white space removed, the Siemens `#` and quotes removed.
pub(crate) fn fold_path(path: &str) -> String {
    path.chars()
        .filter(|c| !c.is_whitespace() && *c != '"' && *c != '#')
        .flat_map(char::to_lowercase)
        .collect()
}

/// Words of structured text that are never tag names. Lower case, sorted.
///
/// Statement and operator keywords of IEC 61131-3 structured text, the
/// TwinCAT and CODESYS additions (`AND_THEN`, `OR_ELSE`, `CONTINUE`), and
/// the SCL words `REGION`, `END_REGION` and `GOTO`. `THIS` and `SUPER` are
/// handled apart ([`is_self_word`]) because a member may follow them.
const KEYWORDS: &[&str] = &[
    "and",
    "and_then",
    "by",
    "case",
    "continue",
    "do",
    "else",
    "elsif",
    "end_case",
    "end_for",
    "end_if",
    "end_region",
    "end_repeat",
    "end_while",
    "exit",
    "false",
    "for",
    "goto",
    "if",
    "mod",
    "not",
    "null",
    "of",
    "or",
    "or_else",
    "region",
    "repeat",
    "return",
    "then",
    "to",
    "true",
    "until",
    "while",
    "xor",
];

/// True for a structured text keyword. `folded` must be lower case.
pub(crate) fn is_keyword(folded: &str) -> bool {
    KEYWORDS.binary_search(&folded).is_ok()
}

/// True for the words that mean "this instance" in front of a member.
pub(crate) fn is_self_word(folded: &str) -> bool {
    folded == "this" || folded == "super"
}

/// Shortens text for a result row without cutting a character in half.
pub(crate) fn clip(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => {
            let mut out = text.get(..end).unwrap_or(text).to_string();
            out.push('…');
            out
        }
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_are_sorted_for_the_binary_search() {
        let mut sorted = KEYWORDS.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, KEYWORDS);
        assert!(is_keyword("end_if") && is_keyword("and") && is_keyword("xor"));
        assert!(!is_keyword("motor"));
    }

    #[test]
    fn folding() {
        assert_eq!(fold("Motor1_Run"), "motor1_run");
        assert_eq!(fold("already"), "already");
        assert_eq!(fold("Ärger"), "ärger");
        assert_eq!(fold_path("\"HMI_DB\" . Start"), "hmi_db.start");
        assert_eq!(fold_path("#Run"), "run");
    }

    #[test]
    fn clipping_keeps_whole_characters() {
        assert_eq!(clip("héllo", 10), "héllo");
        assert_eq!(clip("héllo", 2), "hé…");
        assert_eq!(clip("", 0), "");
    }
}
