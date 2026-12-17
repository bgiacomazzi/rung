//! Operands: turning an `Access` element into the text TIA Portal shows.
//!
//! The XML holds only names. The prefixes are TIA Portal's display
//! convention: `#a.b` for a block's own variables, `"DB".a.b` for global
//! ones, a constant as written. Anything this module is not sure how to
//! write is an error, and the network that holds it is kept as an opaque
//! block instead: an operand is never guessed.

use crate::xmlutil::{child, child_text, elements, is_true, local, XNode};
use rung_model::OperandKind;

/// Array indexes nested inside array indexes deeper than this are refused.
const MAX_INDEX_DEPTH: usize = 16;

/// An operand as text, with what kind of thing it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rendered {
    pub text: String,
    pub kind: OperandKind,
}

/// Renders one `Access` element.
pub(crate) fn render_access(access: XNode<'_, '_>) -> Result<Rendered, String> {
    render_access_at(access, 0)
}

fn render_access_at(access: XNode<'_, '_>, depth: usize) -> Result<Rendered, String> {
    if depth > MAX_INDEX_DEPTH {
        return Err("array indexes are nested too deeply".to_string());
    }
    let scope = access.attribute("Scope").unwrap_or("");
    if let Some(symbol) = child(access, "Symbol") {
        let text = render_path(scope, symbol, depth)?;
        return Ok(Rendered {
            text,
            kind: OperandKind::Tag,
        });
    }
    if let Some(constant) = child(access, "Constant") {
        return render_constant(scope, constant);
    }
    if let Some(address) = child(access, "Address") {
        let text = render_address(address)?;
        return Ok(Rendered {
            text,
            kind: OperandKind::Tag,
        });
    }
    if let Some(label) = child(access, "Label") {
        let name = label.attribute("Name").ok_or("a label without a name")?;
        return Ok(Rendered {
            text: name.to_string(),
            kind: OperandKind::Name,
        });
    }
    Err(format!(
        "an operand of scope `{scope}` that this reader does not know how to write"
    ))
}

/// Renders the `Component` children of a `Symbol` or an `Instance` with the
/// prefix its scope calls for.
pub(crate) fn render_path(
    scope: &str,
    owner: XNode<'_, '_>,
    depth: usize,
) -> Result<String, String> {
    let global = match scope {
        "LocalVariable" => false,
        "GlobalVariable" => true,
        other => return Err(format!("a symbol of scope `{other}`")),
    };
    let mut out = String::new();
    if !global {
        out.push('#');
    }
    let mut count = 0usize;
    for part in elements(owner) {
        if local(part) != "Component" {
            return Err(format!("`{}` inside a symbol", local(part)));
        }
        if count > 0 {
            out.push('.');
        }
        out.push_str(&render_component(part, global && count == 0, depth)?);
        count += 1;
    }
    if count == 0 {
        return Err("a symbol with no components".to_string());
    }
    Ok(out)
}

fn render_component(
    component: XNode<'_, '_>,
    always_quoted: bool,
    depth: usize,
) -> Result<String, String> {
    let name = component
        .attribute("Name")
        .ok_or("a symbol component without a name")?;
    let mut out = String::new();
    if always_quoted || has_quotes(component) || needs_quotes(name) {
        out.push('"');
        out.push_str(name);
        out.push('"');
    } else {
        out.push_str(name);
    }

    let indexes: Vec<XNode<'_, '_>> = elements(component)
        .filter(|node| local(*node) == "Access")
        .collect();
    match component.attribute("AccessModifier").unwrap_or("None") {
        "None" => {
            if !indexes.is_empty() {
                return Err(format!(
                    "`{name}` has indexes but is not marked as an array access"
                ));
            }
        }
        "Array" => {
            if indexes.is_empty() {
                return Err(format!("`{name}` is an array access with no index"));
            }
            let mut rendered = Vec::with_capacity(indexes.len());
            for index in indexes {
                rendered.push(render_access_at(index, depth + 1)?.text);
            }
            out.push('[');
            out.push_str(&rendered.join(","));
            out.push(']');
        }
        other => return Err(format!("access modifier `{other}` on `{name}`")),
    }

    match component
        .attribute("SliceAccessModifier")
        .unwrap_or("undef")
    {
        "undef" => {}
        slice => out.push_str(&render_slice(slice).ok_or(format!("slice `{slice}` on `{name}`"))?),
    }
    match component
        .attribute("SimpleAccessModifier")
        .unwrap_or("None")
    {
        "None" => {}
        "Periphery" => out.push_str(":P"),
        other => return Err(format!("access modifier `{other}` on `{name}`")),
    }
    Ok(out)
}

/// `x0` becomes `.%X0`: a bit, byte, word or double word out of a variable.
fn render_slice(slice: &str) -> Option<String> {
    let mut chars = slice.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let digits = chars.as_str();
    let known = matches!(letter, 'X' | 'B' | 'W' | 'D');
    let numeric =
        !digits.is_empty() && digits.len() <= 6 && digits.bytes().all(|b| b.is_ascii_digit());
    (known && numeric).then(|| format!(".%{letter}{digits}"))
}

/// SCL exports say when a name was written between quotes.
pub(crate) fn has_quotes(component: XNode<'_, '_>) -> bool {
    elements(component).any(|node| {
        local(node) == "BooleanAttribute"
            && node.attribute("Name") == Some("HasQuotes")
            && is_true(node.text().unwrap_or(""))
    })
}

/// A name that is not a plain identifier is shown between quotes, as TIA
/// Portal does, so that `a.b` the path and `"a.b"` the name stay apart.
fn needs_quotes(name: &str) -> bool {
    name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn render_constant(scope: &str, constant: XNode<'_, '_>) -> Result<Rendered, String> {
    let value = child_text(constant, "ConstantValue");
    let name = constant.attribute("Name");
    match scope {
        "LiteralConstant" | "TypedConstant" => {
            let value = value.ok_or("a constant without a value")?;
            Ok(Rendered {
                text: value,
                kind: OperandKind::Literal,
            })
        }
        "LocalConstant" => {
            let name = name.ok_or("a local constant without a name")?;
            Ok(Rendered {
                text: format!("#{name}"),
                kind: OperandKind::Tag,
            })
        }
        "GlobalConstant" => {
            let name = name.ok_or("a global constant without a name")?;
            Ok(Rendered {
                text: format!("\"{name}\""),
                kind: OperandKind::Tag,
            })
        }
        other => Err(format!("a constant of scope `{other}`")),
    }
}

/// An absolute address: `%I0.1`, `%QB4`, `%MW100`, `%DB3.DBX0.1`,
/// `%DB3.DBW4`, `%DBD8` and `%DIB10` (the open data block), `%L0.0`. Every
/// other area or type is refused, so the network stays opaque rather than
/// showing a made-up address.
pub(crate) fn render_address(address: XNode<'_, '_>) -> Result<String, String> {
    let area = address.attribute("Area").unwrap_or("");
    let kind = address.attribute("Type").unwrap_or("");
    let refuse = || format!("an absolute address in area `{area}` of type `{kind}`");
    let letters = match area {
        "Input" => "I",
        "Output" => "Q",
        "Memory" => "M",
        "Local" => "L",
        "DB" => "DB",
        "DI" => "DI",
        _ => return Err(refuse()),
    };
    let in_block = matches!(area, "DB" | "DI");
    let block = match address.attribute("BlockNumber") {
        Some(number) if area == "DB" => {
            format!("DB{}.", number.trim().parse::<u32>().map_err(|_| refuse())?)
        }
        Some(_) => return Err(refuse()),
        None => String::new(),
    };
    let offset: u64 = address
        .attribute("BitOffset")
        .and_then(|text| text.trim().parse().ok())
        .ok_or_else(refuse)?;
    let (byte, bit) = (offset / 8, offset % 8);
    let whole_byte = |size: &str| {
        if bit == 0 {
            Ok(format!("%{block}{letters}{size}{byte}"))
        } else {
            Err(refuse())
        }
    };
    match kind {
        // A bit in a data block is `DBX`; elsewhere the area letter alone.
        "Bool" => Ok(format!(
            "%{block}{letters}{}{byte}.{bit}",
            if in_block { "X" } else { "" }
        )),
        "Byte" => whole_byte("B"),
        "Word" => whole_byte("W"),
        "DWord" => whole_byte("D"),
        _ => Err(refuse()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_safe::xml::{self, XmlLimits};

    fn render(xml_text: &str) -> Result<Rendered, String> {
        let doc = xml::parse(xml_text, &XmlLimits::default()).unwrap();
        render_access(doc.root_element())
    }

    fn text(xml_text: &str) -> String {
        render(xml_text).unwrap().text
    }

    #[test]
    fn local_and_global_symbols() {
        assert_eq!(
            text(
                r#"<Access Scope="LocalVariable"><Symbol><Component Name="DYN"/><Component Name="Fault"/></Symbol></Access>"#
            ),
            "#DYN.Fault"
        );
        assert_eq!(
            text(
                r#"<Access Scope="GlobalVariable"><Symbol><Component Name="HMI_DB"/><Component Name="Start"/></Symbol></Access>"#
            ),
            "\"HMI_DB\".Start"
        );
        assert_eq!(
            text(
                r#"<Access Scope="LocalVariable"><Symbol><Component Name="my var"/></Symbol></Access>"#
            ),
            "#\"my var\""
        );
    }

    #[test]
    fn arrays_slices_and_periphery() {
        assert_eq!(
            text(
                r#"<Access Scope="GlobalVariable"><Symbol><Component Name="DB"/><Component Name="On" AccessModifier="Array">
                <Access Scope="LiteralConstant"><Constant><ConstantType>DInt</ConstantType><ConstantValue>1</ConstantValue></Constant></Access>
                <Access Scope="LocalVariable"><Symbol><Component Name="i"/></Symbol></Access>
                </Component></Symbol></Access>"#
            ),
            "\"DB\".On[1,#i]"
        );
        assert_eq!(
            text(
                r#"<Access Scope="LocalVariable"><Symbol><Component Name="CLOCK" SliceAccessModifier="x0"/></Symbol></Access>"#
            ),
            "#CLOCK.%X0"
        );
        assert_eq!(
            text(
                r#"<Access Scope="GlobalVariable"><Symbol><Component Name="In1" SimpleAccessModifier="Periphery"/></Symbol></Access>"#
            ),
            "\"In1\":P"
        );
    }

    #[test]
    fn constants() {
        let literal = render(r#"<Access Scope="LiteralConstant"><Constant><ConstantType>Int</ConstantType><ConstantValue>0</ConstantValue></Constant></Access>"#).unwrap();
        assert_eq!(
            (literal.text.as_str(), literal.kind),
            ("0", OperandKind::Literal)
        );
        assert_eq!(
            text(
                r#"<Access Scope="TypedConstant"><Constant><ConstantValue>T#500ms</ConstantValue></Constant></Access>"#
            ),
            "T#500ms"
        );
        assert_eq!(
            text(r#"<Access Scope="LocalConstant"><Constant Name="k_MIN"/></Access>"#),
            "#k_MIN"
        );
        assert_eq!(
            text(r#"<Access Scope="GlobalConstant"><Constant Name="PI"/></Access>"#),
            "\"PI\""
        );
    }

    #[test]
    fn addresses() {
        assert_eq!(
            text(
                r#"<Access Scope="Address"><Address Area="Memory" Type="Word" BitOffset="800"/></Access>"#
            ),
            "%MW100"
        );
        assert_eq!(
            text(
                r#"<Access Scope="Address"><Address Area="Input" Type="Bool" BitOffset="11"/></Access>"#
            ),
            "%I1.3"
        );
        assert_eq!(
            text(
                r#"<Access Scope="Address"><Address Area="DB" Type="Word" BitOffset="32" BlockNumber="3"/></Access>"#
            ),
            "%DB3.DBW4"
        );
        assert_eq!(
            text(
                r#"<Access Scope="Address"><Address Area="DB" Type="Bool" BitOffset="33" BlockNumber="3"/></Access>"#
            ),
            "%DB3.DBX4.1"
        );
        assert_eq!(
            text(
                r#"<Access Scope="Address"><Address Area="DI" Type="Byte" BitOffset="80"/></Access>"#
            ),
            "%DIB10"
        );
        assert!(render(
            r#"<Access Scope="Address"><Address Area="Timer" Type="Word" BitOffset="0"/></Access>"#
        )
        .is_err());
        assert!(render(r#"<Access Scope="Address"><Address Area="Memory" Type="Word" BitOffset="0" BlockNumber="3"/></Access>"#).is_err());
        assert!(render(
            r#"<Access Scope="Address"><Address Area="Memory" Type="Word" BitOffset="3"/></Access>"#
        )
        .is_err());
        assert!(render(r#"<Access Scope="Address"><Address Area="Memory" Type="Word" BitOffset="-8"/></Access>"#).is_err());
    }

    #[test]
    fn what_is_not_understood_is_refused() {
        for bad in [
            r#"<Access Scope="LocalVariable"/>"#,
            r#"<Access Scope="LocalVariable"><Symbol/></Access>"#,
            r#"<Access Scope="Statusword"><Symbol><Component Name="OV"/></Symbol></Access>"#,
            r#"<Access Scope="LocalVariable"><Symbol><Component Name="p" AccessModifier="Reference"/></Symbol></Access>"#,
            r#"<Access Scope="LocalVariable"><Symbol><Component Name="a" AccessModifier="Array"/></Symbol></Access>"#,
            r#"<Access Scope="LocalVariable"><Symbol><Component Name="a" SliceAccessModifier="q9"/></Symbol></Access>"#,
            r#"<Access Scope="LiteralConstant"><Constant/></Access>"#,
            r#"<Access Scope="LocalVariable"><Symbol><Component/></Symbol></Access>"#,
        ] {
            assert!(render(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn index_nesting_is_bounded() {
        let mut xml_text = String::new();
        for _ in 0..40 {
            xml_text.push_str(r#"<Access Scope="LocalVariable"><Symbol><Component Name="a" AccessModifier="Array">"#);
        }
        xml_text.push_str(r#"<Access Scope="LiteralConstant"><Constant><ConstantValue>1</ConstantValue></Constant></Access>"#);
        for _ in 0..40 {
            xml_text.push_str("</Component></Symbol></Access>");
        }
        assert!(render(&xml_text).is_err());
    }
}
