//! Small helpers over the parsed XML tree.
//!
//! PLCopen files come in two namespaces (`tc6_0200` and `tc6_0201`) that are
//! the same format. The namespace is read once from the root element and
//! every lookup of a PLCopen element goes through [`Ns`], so neither is
//! hard-coded and a prefix (`p:pou`) makes no difference.

pub(crate) use rung_safe::xml::elements;
use rung_safe::xml::roxmltree;

/// An XML node of the document being read.
pub(crate) type Xml<'d, 'i> = roxmltree::Node<'d, 'i>;

/// The PLCopen namespace of the document being read.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ns<'n>(pub &'n str);

impl<'n> Ns<'n> {
    /// True when `node` is the PLCopen element `name`.
    pub(crate) fn is(self, node: Xml<'_, '_>, name: &str) -> bool {
        node.is_element()
            && node.tag_name().name() == name
            && node.tag_name().namespace() == Some(self.0)
    }

    /// True when `node` is any PLCopen element.
    pub(crate) fn owns(self, node: Xml<'_, '_>) -> bool {
        node.is_element() && node.tag_name().namespace() == Some(self.0)
    }

    /// The PLCopen element children of `node`, in order.
    pub(crate) fn children<'d, 'i: 'd>(
        self,
        node: Xml<'d, 'i>,
    ) -> impl Iterator<Item = Xml<'d, 'i>> + 'n
    where
        'd: 'n,
    {
        node.children().filter(move |child| self.owns(*child))
    }

    /// The PLCopen element children of `node` called `name`, in order.
    pub(crate) fn named<'d, 'i: 'd>(
        self,
        node: Xml<'d, 'i>,
        name: &'n str,
    ) -> impl Iterator<Item = Xml<'d, 'i>> + 'n
    where
        'd: 'n,
    {
        node.children().filter(move |child| self.is(*child, name))
    }

    /// The first PLCopen element child of `node` called `name`.
    pub(crate) fn child<'d, 'i: 'd>(self, node: Xml<'d, 'i>, name: &str) -> Option<Xml<'d, 'i>> {
        node.children().find(|child| self.is(*child, name))
    }
}

/// An attribute without a namespace.
pub(crate) fn attr<'d>(node: Xml<'d, '_>, name: &str) -> Option<&'d str> {
    node.attribute(name)
}

/// An attribute without a namespace, as an owned string when it is not empty.
pub(crate) fn attr_text(node: Xml<'_, '_>, name: &str) -> Option<String> {
    attr(node, name)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// The local name of an element; empty for anything else.
pub(crate) fn local_name<'i>(node: Xml<'_, 'i>) -> &'i str {
    if node.is_element() {
        node.tag_name().name()
    } else {
        ""
    }
}

/// All text inside `node`, in document order, exactly as written.
pub(crate) fn text(node: Xml<'_, '_>) -> String {
    let mut out = String::new();
    for descendant in node.descendants() {
        if descendant.is_text() {
            if let Some(piece) = descendant.text() {
                out.push_str(piece);
            }
        }
    }
    out
}

/// The text of a PLCopen `formattedText` element (`ST`, `IL`, `documentation`,
/// `content`): the text inside its element children, whatever they are
/// called. Beremiz writes `<xhtml:p><![CDATA[...]]></xhtml:p>`, CODESYS writes
/// `<xhtml xmlns="http://www.w3.org/1999/xhtml">...</xhtml>`. White space
/// between the wrapper tags is layout and is not part of the text. A
/// `formattedText` with no wrapper element at all is read as its own text.
pub(crate) fn formatted_text(node: Xml<'_, '_>) -> String {
    let mut out = String::new();
    let mut wrapped = false;
    for child in elements(node) {
        wrapped = true;
        out.push_str(&text(child));
    }
    if wrapped {
        out
    } else {
        text(node)
    }
}

/// [`formatted_text`] trimmed, or `None` when nothing is left.
pub(crate) fn formatted_note(node: Xml<'_, '_>) -> Option<String> {
    let text = rung_model::text::normalize_newlines(&formatted_text(node));
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}
