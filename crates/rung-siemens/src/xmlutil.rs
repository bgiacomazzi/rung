//! Small helpers over the read-only XML tree from `rung-safe`.
//!
//! SimaticML puts versioned default namespaces on a few elements (`Sections`,
//! `FlgNet`, `StructuredText`). Everything here matches on the local name, so
//! the namespace version never decides how a file is read.

pub(crate) use rung_safe::xml::elements;
use rung_safe::xml::roxmltree;

/// One node of the parsed document.
pub(crate) type XNode<'a, 'i> = roxmltree::Node<'a, 'i>;

/// Local name of an element; empty for text and comments.
pub(crate) fn local<'a>(node: XNode<'a, '_>) -> &'a str {
    if node.is_element() {
        node.tag_name().name()
    } else {
        ""
    }
}

/// The first element child with this local name.
pub(crate) fn child<'a, 'i>(node: XNode<'a, 'i>, name: &str) -> Option<XNode<'a, 'i>> {
    elements(node).find(|child| child.tag_name().name() == name)
}

/// Every element child with this local name, in order.
pub(crate) fn children_named<'a, 'i: 'a>(
    node: XNode<'a, 'i>,
    name: &'a str,
) -> impl Iterator<Item = XNode<'a, 'i>> + 'a {
    elements(node).filter(move |child| child.tag_name().name() == name)
}

/// The text directly inside an element, all text children joined.
pub(crate) fn text_of(node: XNode<'_, '_>) -> String {
    let mut out = String::new();
    for part in node.children().filter(|child| child.is_text()) {
        out.push_str(part.text().unwrap_or(""));
    }
    out
}

/// Text of the first child element with this name.
pub(crate) fn child_text(node: XNode<'_, '_>, name: &str) -> Option<String> {
    child(node, name).map(text_of)
}

/// The namespace of an element reduced to its last two parts, such as
/// `FlgNet/v4` or `Interface/v5`. `None` when the element has no namespace.
pub(crate) fn schema_tag(node: XNode<'_, '_>) -> Option<String> {
    let uri = node.tag_name().namespace()?;
    let mut parts = uri.trim_end_matches('/').rsplit('/');
    let version = parts.next()?;
    let area = parts.next()?;
    Some(format!("{area}/{version}"))
}

/// True for the text `true` in any letter case, as SimaticML writes booleans.
pub(crate) fn is_true(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case("true")
}
