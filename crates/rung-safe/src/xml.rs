//! XML loading for hostile files.
//!
//! ```
//! use rung_safe::xml::{self, XmlLimits};
//! let limits = XmlLimits::default();
//! let text = xml::decode(b"\xEF\xBB\xBF<Root><Child a='1'/></Root>", &limits).unwrap();
//! let doc = xml::parse(&text, &limits).unwrap();
//! assert_eq!(doc.root_element().tag_name().name(), "Root");
//! ```
//!
//! Two layers refuse dangerous documents. First [`check`] scans the text
//! itself: any markup declaration (`<!DOCTYPE`, `<!ENTITY`, ...) is refused,
//! and nesting depth, element count, the attributes of one element and the
//! namespace declarations in force at one element are capped before a tree
//! is built.
//! Then `roxmltree` parses with its own DTD refusal left on. `roxmltree`
//! builds a read-only tree, never fetches anything, and has no entity
//! expansion without a DTD.

pub use roxmltree;

use crate::SafeError;

/// Limits for one XML document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlLimits {
    /// Largest document in bytes.
    pub max_bytes: usize,
    /// Deepest element nesting.
    pub max_depth: usize,
    /// Most elements. Comments, CDATA sections and processing instructions
    /// are held to the same number together with the elements: each of them
    /// is a node of the tree that is built, and takes as much room as one.
    pub max_elements: usize,
}

impl Default for XmlLimits {
    /// 256 MB, 128 levels, 8 million elements: far above what a controller
    /// export needs, below what exhausts a laptop.
    fn default() -> Self {
        Self {
            max_bytes: 256 * 1024 * 1024,
            max_depth: 128,
            max_elements: 8_000_000,
        }
    }
}

impl XmlLimits {
    /// The default limits, with the document held to a caller's own cap on
    /// file size when that is the smaller.
    pub fn for_file(max_file_bytes: u64) -> Self {
        let defaults = Self::default();
        Self {
            max_bytes: usize::try_from(max_file_bytes)
                .unwrap_or(usize::MAX)
                .min(defaults.max_bytes),
            ..defaults
        }
    }
}

/// Most attributes of one element. The parser looks at every earlier
/// attribute of an element for each one it reads, so an element with a
/// million of them would not be read in any reasonable time. The cap is far
/// above what a controller export uses.
pub const MAX_ATTRIBUTES: usize = 1024;

/// Most namespace declarations in force at one element: its own and those
/// of the elements around it. The parser copies the list for every element
/// that adds to it, so a long list under a root with many children is
/// memory many times the size of the file. The cap is far above what a
/// controller export declares.
pub const MAX_NAMESPACES: usize = 64;

/// True where an attribute named `xmlns` or `xmlns:prefix` starts at `at`.
fn declares_namespace(bytes: &[u8], at: usize) -> bool {
    let starts_a_name = at
        .checked_sub(1)
        .and_then(|before| bytes.get(before))
        .is_some_and(u8::is_ascii_whitespace);
    let rest = bytes.get(at..).unwrap_or_default();
    starts_a_name
        && rest.starts_with(b"xmlns")
        && rest
            .get(5)
            .is_some_and(|next| matches!(next, b'=' | b':') || next.is_ascii_whitespace())
}

/// What [`check`] counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XmlStats {
    /// Number of elements.
    pub elements: usize,
    /// Deepest nesting reached; 1 for a document with only a root element.
    pub depth: usize,
}

/// Turns file bytes into text.
///
/// Accepts UTF-8 with or without a byte order mark and UTF-16 (either byte
/// order) with a byte order mark. The mark is removed. Anything else is an
/// error; nothing is guessed or replaced.
pub fn decode(bytes: &[u8], limits: &XmlLimits) -> Result<String, SafeError> {
    if bytes.len() > limits.max_bytes {
        return Err(SafeError::TooLarge {
            what: "XML document",
            limit: limits.max_bytes as u64,
        });
    }
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return utf8(rest);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        return utf16(rest, u16::from_be_bytes);
    }
    utf8(bytes)
}

fn utf8(bytes: &[u8]) -> Result<String, SafeError> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_string()),
        Err(error) => Err(SafeError::Encoding {
            message: format!("not valid UTF-8 at byte {}", error.valid_up_to()),
        }),
    }
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Result<String, SafeError> {
    if bytes.len() % 2 != 0 {
        return Err(SafeError::Encoding {
            message: "UTF-16 text with an odd number of bytes".into(),
        });
    }
    let units = bytes.chunks_exact(2).map(|pair| unit([pair[0], pair[1]]));
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|_| SafeError::Encoding {
            message: "not valid UTF-16".into(),
        })
}

fn find(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from > haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn unterminated(what: &str) -> SafeError {
    SafeError::Xml {
        message: format!("{what} is not closed"),
    }
}

/// Scans XML text without building anything and enforces the limits.
///
/// Refuses every markup declaration: `<!` followed by anything other than a
/// comment or a CDATA section. That covers `DOCTYPE`, `ENTITY`, `ELEMENT`,
/// `ATTLIST` and `NOTATION`, in any letter case.
pub fn check(text: &str, limits: &XmlLimits) -> Result<XmlStats, SafeError> {
    let bytes = text.as_bytes();
    if bytes.len() > limits.max_bytes {
        return Err(SafeError::TooLarge {
            what: "XML document",
            limit: limits.max_bytes as u64,
        });
    }
    let mut stats = XmlStats {
        elements: 0,
        depth: 0,
    };
    let mut depth: usize = 0;
    // Comments, CDATA sections and processing instructions: no elements,
    // but nodes of the tree all the same.
    let mut others: usize = 0;
    let too_many = SafeError::TooManyElements {
        limit: limits.max_elements,
    };
    // The namespace declarations of each open element, and of all of them.
    let mut declared_by: Vec<usize> = Vec::new();
    let mut in_force: usize = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &bytes[i..];
        if rest.starts_with(b"<!--") || rest.starts_with(b"<![CDATA[") || rest.starts_with(b"<?") {
            others += 1;
            if others > limits.max_elements.saturating_sub(stats.elements) {
                return Err(too_many);
            }
        }
        if rest.starts_with(b"<!--") {
            i = find(bytes, i + 4, b"-->").ok_or_else(|| unterminated("a comment"))? + 3;
        } else if rest.starts_with(b"<![CDATA[") {
            i = find(bytes, i + 9, b"]]>").ok_or_else(|| unterminated("a CDATA section"))? + 3;
        } else if rest.starts_with(b"<?") {
            i = find(bytes, i + 2, b"?>")
                .ok_or_else(|| unterminated("a processing instruction"))?
                + 2;
        } else if rest.starts_with(b"<!") {
            return Err(SafeError::Doctype);
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            in_force -= declared_by.pop().unwrap_or(0);
            i = find(bytes, i + 2, b">").ok_or_else(|| unterminated("an end tag"))? + 1;
        } else {
            let mut j = i + 1;
            let mut quote: Option<u8> = None;
            let (mut attributes, mut declared) = (0usize, 0usize);
            loop {
                let Some(&c) = bytes.get(j) else {
                    return Err(unterminated("a start tag"));
                };
                match quote {
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None if c == b'"' || c == b'\'' => quote = Some(c),
                    None if c == b'>' => break,
                    None if c == b'=' => attributes += 1,
                    None if c == b'x' && declares_namespace(bytes, j) => declared += 1,
                    None => {}
                }
                j += 1;
            }
            if attributes > MAX_ATTRIBUTES {
                return Err(SafeError::TooManyAttributes {
                    limit: MAX_ATTRIBUTES,
                });
            }
            if in_force + declared > MAX_NAMESPACES {
                return Err(SafeError::TooManyNamespaces {
                    limit: MAX_NAMESPACES,
                });
            }
            stats.elements += 1;
            if stats.elements > limits.max_elements.saturating_sub(others) {
                return Err(too_many);
            }
            let self_closing = bytes[j - 1] == b'/';
            if !self_closing {
                depth += 1;
                if depth > limits.max_depth {
                    return Err(SafeError::TooDeep {
                        limit: limits.max_depth,
                    });
                }
                declared_by.push(declared);
                in_force += declared;
            }
            stats.depth = stats
                .depth
                .max(if self_closing { depth + 1 } else { depth });
            if stats.depth > limits.max_depth {
                return Err(SafeError::TooDeep {
                    limit: limits.max_depth,
                });
            }
            i = j + 1;
        }
    }
    Ok(stats)
}

/// Checks and parses XML text into a read-only tree.
///
/// The tree borrows `text`. Use [`decode`] first to get the text from bytes.
pub fn parse<'a>(text: &'a str, limits: &XmlLimits) -> Result<roxmltree::Document<'a>, SafeError> {
    check(text, limits)?;
    // roxmltree counts every node: elements, the text between them, comments
    // and processing instructions. `check` has held all but the text to the
    // element cap, and there is at most one text between two of them; this
    // second cap is a backstop that is not reached.
    let nodes_limit = limits.max_elements.saturating_mul(4).saturating_add(1024);
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: u32::try_from(nodes_limit).unwrap_or(u32::MAX),
        ..roxmltree::ParsingOptions::default()
    };
    roxmltree::Document::parse_with_options(text, options).map_err(|error| match error {
        roxmltree::Error::DtdDetected => SafeError::Doctype,
        roxmltree::Error::NodesLimitReached => SafeError::TooManyElements {
            limit: limits.max_elements,
        },
        other => SafeError::Xml {
            message: other.to_string(),
        },
    })
}

/// The child elements of a node, without the text and comments between them.
pub fn elements<'a, 'i>(
    node: roxmltree::Node<'a, 'i>,
) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> {
    node.children().filter(roxmltree::Node::is_element)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> XmlLimits {
        XmlLimits::default()
    }

    #[test]
    fn plain_document_parses() {
        let text = "<?xml version=\"1.0\"?><!-- c --><a x=\"1>2\"><b/><c><![CDATA[<d>]]></c></a>";
        assert_eq!(
            check(text, &limits()).unwrap(),
            XmlStats {
                elements: 3,
                depth: 2
            }
        );
        let doc = parse(text, &limits()).unwrap();
        assert_eq!(doc.root_element().attribute("x"), Some("1>2"));
        assert_eq!(doc.descendants().filter(|n| n.is_element()).count(), 3);
    }

    #[test]
    fn doctype_is_refused() {
        for text in [
            "<!DOCTYPE a><a/>",
            "<?xml version=\"1.0\"?>\n<!DOCTYPE a [<!ENTITY x \"y\">]><a>&x;</a>",
            "<!doctype html><a/>",
            "<a><!ENTITY x SYSTEM \"file:///etc/passwd\"></a>",
            "<!DOCTYPE a SYSTEM \"http://example.invalid/a.dtd\"><a/>",
        ] {
            assert_eq!(
                parse(text, &limits()).unwrap_err(),
                SafeError::Doctype,
                "{text}"
            );
        }
    }

    #[test]
    fn billion_laughs_is_refused_before_parsing() {
        let text = "<?xml version=\"1.0\"?><!DOCTYPE lolz [<!ENTITY lol \"lol\"><!ENTITY lol2 \"&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;\"><!ENTITY lol3 \"&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;\">]><lolz>&lol3;</lolz>";
        assert_eq!(check(text, &limits()).unwrap_err(), SafeError::Doctype);
    }

    #[test]
    fn undeclared_entities_are_an_error_not_an_expansion() {
        let error = parse("<a>&xxe;</a>", &limits()).unwrap_err();
        assert!(matches!(error, SafeError::Xml { .. }), "{error:?}");
        let doc = parse("<a>&lt;&amp;&#65;</a>", &limits()).unwrap();
        assert_eq!(doc.root_element().text(), Some("<&A"));
    }

    #[test]
    fn a_doctype_inside_a_comment_or_cdata_is_just_text() {
        let text = "<a><!-- <!DOCTYPE x> --><![CDATA[<!ENTITY y>]]></a>";
        assert!(parse(text, &limits()).is_ok());
    }

    #[test]
    fn depth_is_capped() {
        let small = XmlLimits {
            max_depth: 4,
            ..limits()
        };
        assert!(parse("<a><b><c><d/></c></b></a>", &small).is_ok());
        assert_eq!(
            parse("<a><b><c><d><e/></d></c></b></a>", &small).unwrap_err(),
            SafeError::TooDeep { limit: 4 }
        );
        let deep = "<a>".repeat(100_000);
        assert_eq!(
            parse(&deep, &limits()).unwrap_err(),
            SafeError::TooDeep { limit: 128 }
        );
    }

    #[test]
    fn element_count_is_capped() {
        let small = XmlLimits {
            max_elements: 3,
            ..limits()
        };
        assert!(parse("<a><b/><c/></a>", &small).is_ok());
        assert_eq!(
            parse("<a><b/><c/><d/></a>", &small).unwrap_err(),
            SafeError::TooManyElements { limit: 3 }
        );
    }

    #[test]
    fn the_attributes_of_one_element_are_capped() {
        let element = |count: usize| {
            format!(
                "<a {}/>",
                (0..count)
                    .map(|n| format!("b{n}='='"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        };
        assert!(parse(&element(MAX_ATTRIBUTES), &limits()).is_ok());
        assert_eq!(
            parse(&element(MAX_ATTRIBUTES + 1), &limits()).unwrap_err(),
            SafeError::TooManyAttributes {
                limit: MAX_ATTRIBUTES
            }
        );
        // Many elements with a few attributes each are no more than that.
        assert!(parse(
            &format!("<a>{}</a>", "<b c='1' d='2'/>".repeat(MAX_ATTRIBUTES)),
            &limits()
        )
        .is_ok());
    }

    #[test]
    fn the_namespace_declarations_in_force_at_one_element_are_capped() {
        let declarations = |from: usize, count: usize| {
            (from..from + count)
                .map(|n| format!(" xmlns:n{n}='u{n}'"))
                .collect::<String>()
        };
        // On one element, and on an element and one inside it.
        assert!(parse(
            &format!("<a{}/>", declarations(0, MAX_NAMESPACES)),
            &limits()
        )
        .is_ok());
        assert!(parse(
            &format!(
                "<a{}><b xmlns='u'/></a>",
                declarations(0, MAX_NAMESPACES - 1)
            ),
            &limits()
        )
        .is_ok());
        for text in [
            format!("<a{}/>", declarations(0, MAX_NAMESPACES + 1)),
            format!("<a{}><b{}/></a>", declarations(0, 40), declarations(40, 25)),
        ] {
            assert_eq!(
                parse(&text, &limits()).unwrap_err(),
                SafeError::TooManyNamespaces {
                    limit: MAX_NAMESPACES
                }
            );
        }
        // A declaration is in force only inside its element; a value or a
        // text that says xmlns declares nothing.
        let siblings = format!(
            "<a>{}</a>",
            "<b xmlns:n='u' c=' xmlns:m= '> xmlns:t='u' </b>".repeat(MAX_NAMESPACES * 2)
        );
        assert!(parse(&siblings, &limits()).is_ok());
    }

    #[test]
    fn text_does_not_count_as_an_element() {
        let small = XmlLimits {
            max_elements: 2,
            ..limits()
        };
        let text = format!("<a>{}<b/></a>", "x".repeat(200));
        assert_eq!(
            check(&text, &small).unwrap(),
            XmlStats {
                elements: 2,
                depth: 2
            }
        );
        assert!(parse(&text, &small).is_ok());
    }

    #[test]
    fn comments_and_their_like_are_capped_with_the_elements() {
        // Each is a node of the tree: a file of nothing but comments must
        // not build a tree many times larger than the element cap allows.
        let small = XmlLimits {
            max_elements: 10,
            ..limits()
        };
        for filler in ["<!--c-->", "<![CDATA[c]]>", "<?p c?>"] {
            let within = format!("<a>{}<b/></a>", filler.repeat(8));
            assert_eq!(check(&within, &small).unwrap().elements, 2, "{filler}");
            assert!(parse(&within, &small).is_ok(), "{filler}");
            for text in [
                format!("<a>{}<b/></a>", filler.repeat(9)),
                format!("<a><b/>{}</a>", filler.repeat(9)),
            ] {
                assert_eq!(
                    check(&text, &small).unwrap_err(),
                    SafeError::TooManyElements { limit: 10 },
                    "{filler}"
                );
            }
        }
        // The tree that is built stays within twice the cap and a little.
        let text = format!("<a>{}</a>", "<!--c-->x".repeat(9));
        let doc = parse(&text, &small).unwrap();
        assert!(doc.descendants().count() <= 2 * 10 + 2);
    }

    #[test]
    fn size_is_capped() {
        let small = XmlLimits {
            max_bytes: 8,
            ..limits()
        };
        assert!(matches!(
            decode(b"<a>123456</a>", &small),
            Err(SafeError::TooLarge { .. })
        ));
        assert!(matches!(
            check("<a>123456</a>", &small),
            Err(SafeError::TooLarge { .. })
        ));
    }

    #[test]
    fn malformed_input_is_an_error() {
        for text in [
            "",
            "<a",
            "<a><b></a>",
            "<a x=\"1></a>",
            "<!-- open",
            "<a><![CDATA[x</a>",
            "</a>",
            "text",
        ] {
            assert!(parse(text, &limits()).is_err(), "{text:?} should not parse");
        }
    }

    #[test]
    fn encodings() {
        assert_eq!(decode(b"\xef\xbb\xbf<a/>", &limits()).unwrap(), "<a/>");
        assert_eq!(decode(b"<a/>", &limits()).unwrap(), "<a/>");
        let le: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain("<a/>".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let be: Vec<u8> = [0xfe, 0xff]
            .into_iter()
            .chain("<a/>".encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        assert_eq!(decode(&le, &limits()).unwrap(), "<a/>");
        assert_eq!(decode(&be, &limits()).unwrap(), "<a/>");
        assert!(matches!(
            decode(b"<a>\xff</a>", &limits()),
            Err(SafeError::Encoding { .. })
        ));
        assert!(matches!(
            decode(&[0xff, 0xfe, 0x3c], &limits()),
            Err(SafeError::Encoding { .. })
        ));
        assert!(matches!(
            decode(&[0xff, 0xfe, 0x00, 0xd8], &limits()),
            Err(SafeError::Encoding { .. })
        ));
    }
}
