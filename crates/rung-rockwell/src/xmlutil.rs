//! Small helpers over the parsed XML tree.

pub(crate) use rung_safe::xml::elements;
use rung_safe::xml::roxmltree::Node;

/// The first child element with this name.
pub(crate) fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

/// Every child element with this name, in file order.
pub(crate) fn children<'a, 'input: 'a>(
    node: Node<'a, 'input>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
    node.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}

/// An attribute as an owned string, when present.
pub(crate) fn attr(node: Node<'_, '_>, name: &str) -> Option<String> {
    node.attribute(name).map(str::to_string)
}

/// An attribute that is present and not empty.
pub(crate) fn attr_nonempty(node: Node<'_, '_>, name: &str) -> Option<String> {
    node.attribute(name)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// L5X writes booleans as `true` / `false`; a few attributes use `1` / `0`.
/// Anything else, and a missing attribute, is false.
pub(crate) fn flag(node: Node<'_, '_>, name: &str) -> bool {
    node.attribute(name)
        .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1")
}

/// The text of an element that holds text only, exactly as written.
///
/// L5X puts text in CDATA sections, usually with a line break either side:
///
/// ```text
/// <Line Number="2">
/// <![CDATA[    Motor1_Starts := Motor1_Starts + 1;]]>
/// </Line>
/// ```
///
/// The line breaks are layout; the spaces inside the section are the text.
/// The XML tree merges the two, so when the element has CDATA sections their
/// contents are read from the source and joined (an editor splits a section
/// in two when the text itself contains `]]>`). Without CDATA the element's
/// own text is used, trimmed.
pub(crate) fn text_of(node: Node<'_, '_>) -> String {
    let has_child_elements = node.children().any(|c| c.is_element());
    if !has_child_elements {
        let source = node.document().input_text();
        if let Some(joined) = source.get(node.range()).and_then(join_cdata) {
            return rung_model::text::normalize_newlines(&joined);
        }
    }
    let own: String = node
        .children()
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
        .collect();
    rung_model::text::normalize_newlines(own.trim())
}

fn join_cdata(raw: &str) -> Option<String> {
    const OPEN: &str = "<![CDATA[";
    const CLOSE: &str = "]]>";
    let mut joined: Option<String> = None;
    let mut rest = raw;
    while let Some(start) = rest.find(OPEN) {
        let after = rest.get(start + OPEN.len()..)?;
        let end = after.find(CLOSE)?;
        joined
            .get_or_insert_with(String::new)
            .push_str(after.get(..end)?);
        rest = after.get(end + CLOSE.len()..)?;
    }
    joined
}

/// Text meant for people (a description, a comment): the element's text, or
/// the text of its first child element when the file keeps one copy per
/// language. Outer white space is dropped; `None` when nothing is left.
///
/// Per-language copies are read from child elements that hold the text the
/// same way. Only the first is shown.
pub(crate) fn documentation(node: Node<'_, '_>) -> Option<String> {
    let holder = node.children().find(|c| c.is_element()).unwrap_or(node);
    let text = text_of(holder);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// The description child of an element, if it has one with text in it.
pub(crate) fn description(node: Node<'_, '_>) -> Option<String> {
    child(node, "Description").and_then(documentation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_safe::xml::{parse, XmlLimits};

    fn with_root<T>(xml: &str, f: impl FnOnce(Node<'_, '_>) -> T) -> T {
        let document = parse(xml, &XmlLimits::default()).unwrap();
        f(document.root_element())
    }

    #[test]
    fn cdata_is_taken_exactly_and_layout_around_it_is_dropped() {
        let text = with_root("<Line>\n<![CDATA[    a := 1;  ]]>\n</Line>", text_of);
        assert_eq!(text, "    a := 1;  ");
    }

    #[test]
    fn split_cdata_sections_are_joined() {
        let text = with_root("<T><![CDATA[a[b]]]]><![CDATA[>c]]></T>", text_of);
        assert_eq!(text, "a[b]]>c");
    }

    #[test]
    fn plain_text_is_trimmed_and_entities_are_decoded() {
        assert_eq!(with_root("<T>\n  a &lt; b \n</T>", text_of), "a < b");
        assert_eq!(with_root("<T/>", text_of), "");
        assert_eq!(with_root("<T><![CDATA[]]></T>", text_of), "");
    }

    #[test]
    fn line_ends_become_lf() {
        assert_eq!(
            with_root("<T><![CDATA[a\r\nb\rc]]></T>", text_of),
            "a\nb\nc"
        );
    }

    #[test]
    fn documentation_reads_through_one_language_wrapper() {
        let xml = "<Description><LocalizedDescription Lang=\"en-US\"><![CDATA[ Pump ]]></LocalizedDescription><LocalizedDescription Lang=\"de-DE\"><![CDATA[Pumpe]]></LocalizedDescription></Description>";
        assert_eq!(with_root(xml, documentation), Some("Pump".to_string()));
        assert_eq!(
            with_root(
                "<Description>\n<![CDATA[\n]]>\n</Description>",
                documentation
            ),
            None
        );
    }

    #[test]
    fn flags_accept_both_spellings() {
        with_root(
            "<T a=\"true\" b=\"1\" c=\"false\" d=\"0\" e=\"TRUE\" f=\"yes\"/>",
            |node| {
                assert!(flag(node, "a") && flag(node, "b") && flag(node, "e"));
                assert!(
                    !flag(node, "c")
                        && !flag(node, "d")
                        && !flag(node, "f")
                        && !flag(node, "missing")
                );
            },
        );
    }
}
