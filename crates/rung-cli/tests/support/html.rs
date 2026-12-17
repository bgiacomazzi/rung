//! A small well-formedness check for the HTML pages Rung writes.
//!
//! The pages are written by our own code in a narrow dialect: lower-case
//! tags, double-quoted attributes, every element closed except the HTML void
//! elements, text escaped. This checker holds a page to exactly that, so a
//! name or comment from a file that got through unescaped breaks a test.

/// Elements that have no closing tag in HTML.
const VOID: &[&str] = &["meta", "input", "br", "hr", "img", "link"];

/// What a page contains, for assertions.
#[derive(Debug, Default)]
pub(crate) struct Page {
    /// Every element name that was opened, in order.
    pub elements: Vec<String>,
    /// Every attribute as (element, name, value), value still escaped.
    pub attributes: Vec<(String, String, String)>,
    /// All text outside tags and outside `<style>`, still escaped.
    pub text: String,
}

fn entity_ok(rest: &str) -> bool {
    let Some(end) = rest.find(';') else {
        return false;
    };
    let name = &rest[..end];
    matches!(name, "amp" | "lt" | "gt" | "quot" | "apos")
        || name
            .strip_prefix("#x")
            .is_some_and(|hex| !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()))
        || name
            .strip_prefix('#')
            .is_some_and(|dec| !dec.is_empty() && dec.chars().all(|c| c.is_ascii_digit()))
}

fn check_text(text: &str, context: &str) -> Result<(), String> {
    for (index, c) in text.char_indices() {
        if c == '&' && !entity_ok(&text[index + 1..]) {
            return Err(format!(
                "a bare & in {context}: {:?}",
                &text[index..text.len().min(index + 40)]
            ));
        }
        if c.is_control() && !matches!(c, '\n' | '\t' | '\r') {
            return Err(format!("control character U+{:04X} in {context}", c as u32));
        }
    }
    Ok(())
}

/// Checks that `html` is a well-formed page in Rung's dialect.
pub(crate) fn check(html: &str) -> Result<Page, String> {
    let mut page = Page::default();
    let mut stack: Vec<String> = Vec::new();
    let mut rest = html
        .strip_prefix("<!doctype html>")
        .ok_or_else(|| "the page does not start with <!doctype html>".to_string())?;
    while !rest.is_empty() {
        let Some(open) = rest.find('<') else {
            check_text(rest, "text")?;
            page.text.push_str(rest);
            break;
        };
        let text = &rest[..open];
        if text.contains('>') {
            return Err(format!(
                "a bare > in text: {:?}",
                &text[..text.len().min(60)]
            ));
        }
        check_text(text, "text")?;
        page.text.push_str(text);
        rest = &rest[open + 1..];

        if let Some(after) = rest.strip_prefix('/') {
            let end = after.find('>').ok_or("an unclosed closing tag")?;
            let name = &after[..end];
            match stack.pop() {
                Some(top) if top == name => {}
                Some(top) => return Err(format!("</{name}> closes <{top}>")),
                None => return Err(format!("</{name}> closes nothing")),
            }
            rest = &after[end + 1..];
            continue;
        }

        let name_end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .ok_or("a tag is cut off")?;
        let name = &rest[..name_end];
        if name.is_empty() || name != name.to_ascii_lowercase() && !matches!(name, "foreignObject")
        {
            // SVG has mixed-case names, none of which Rung writes.
            return Err(format!(
                "unexpected tag start <{}",
                &rest[..rest.len().min(30)]
            ));
        }
        page.elements.push(name.to_string());
        rest = &rest[name_end..];

        // Attributes.
        let self_closed = loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix("/>") {
                rest = after;
                break true;
            }
            if let Some(after) = rest.strip_prefix('>') {
                rest = after;
                break false;
            }
            let attr_end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == ':'))
                .ok_or_else(|| format!("<{name}> is cut off"))?;
            let attribute = &rest[..attr_end];
            if attribute.is_empty() {
                return Err(format!(
                    "stray character in <{name}>: {:?}",
                    &rest[..rest.len().min(30)]
                ));
            }
            rest = &rest[attr_end..];
            let mut value = "";
            if let Some(after) = rest.strip_prefix("=\"") {
                let end = after
                    .find('"')
                    .ok_or_else(|| format!("unclosed value of {attribute} in <{name}>"))?;
                value = &after[..end];
                if value.contains('<') || value.contains('>') {
                    return Err(format!("< or > inside {attribute} of <{name}>: {value:?}"));
                }
                check_text(value, "an attribute")?;
                rest = &after[end + 1..];
            } else if rest.starts_with('=') {
                return Err(format!("unquoted value of {attribute} in <{name}>"));
            }
            page.attributes
                .push((name.to_string(), attribute.to_string(), value.to_string()));
        };

        if name == "style" && !self_closed {
            let end = rest.find("</style>").ok_or("unclosed <style>")?;
            if rest[..end].contains('<') {
                return Err("a < inside <style>".to_string());
            }
            rest = &rest[end + "</style>".len()..];
            continue;
        }
        if !self_closed && !VOID.contains(&name) {
            stack.push(name.to_string());
        }
    }
    match stack.pop() {
        Some(open) => Err(format!("<{open}> is never closed")),
        None => Ok(page),
    }
}

/// Every `<svg ...>...</svg>` in a page, each of which must also be
/// well-formed XML on its own.
pub(crate) fn svgs(html: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<svg") {
        let Some(length) = rest[start..].find("</svg>") else {
            break;
        };
        let end = start + length + "</svg>".len();
        out.push(&rest[start..end]);
        rest = &rest[end..];
    }
    out
}

/// Asserts a page is well formed, carries the no-script policy, and holds
/// nothing that runs or loads: no script, no event handler attributes, no
/// links out, no embedded frames or objects.
pub(crate) fn assert_safe_page(html: &str) -> Page {
    let page = check(html).unwrap_or_else(|error| panic!("the page is not well formed: {error}"));
    assert!(
        html.contains("Content-Security-Policy"),
        "no Content-Security-Policy"
    );
    assert!(
        html.contains("default-src 'none'"),
        "the policy does not start from nothing allowed"
    );
    for forbidden in [
        "script",
        "iframe",
        "object",
        "embed",
        "foreignObject",
        "link",
        "img",
        "form",
        "base",
    ] {
        assert!(
            !page.elements.iter().any(|name| name == forbidden),
            "the page has a <{forbidden}> element"
        );
    }
    for (element, attribute, value) in &page.attributes {
        assert!(
            !attribute.starts_with("on"),
            "<{element}> has an event attribute {attribute}"
        );
        if matches!(attribute.as_str(), "href" | "src" | "xlink:href" | "action") {
            assert!(
                value.starts_with('#'),
                "<{element} {attribute}> points outside the page: {value}"
            );
        }
        assert!(
            !value.to_ascii_lowercase().contains("javascript:"),
            "<{element} {attribute}> has a script URL"
        );
    }
    for svg in svgs(html) {
        let limits = rung_safe::xml::XmlLimits::default();
        if let Err(error) = rung_safe::xml::parse(svg, &limits) {
            panic!(
                "a drawing is not well-formed XML: {error}\n{}",
                &svg[..svg.len().min(300)]
            );
        }
    }
    page
}
