//! Declarations: types, initial values, variable lists and data types.
//!
//! PLCopen stores a type as a tree of elements (`<array><dimension/>
//! <baseType><INT/></baseType></array>`). The model keeps a type as the text
//! an IEC 61131-3 editor shows (`ARRAY[0..9] OF INT`), so this module writes
//! that text. Recursion here is as deep as the XML, which
//! `rung_safe::xml::parse` caps.

use crate::dom::{self, Ns, Xml};
use crate::outline;
use rung_model::{DataType, DataTypeKind, Diagnostic, Location, Tag, TagUsage};

/// Collects diagnostics for one declaration scope.
pub(crate) struct Notes<'a> {
    /// The scope in words, for messages: `POU "Main"`, `data type "ST_Motor"`.
    pub scope: String,
    /// Where the declarations are.
    pub location: Location,
    /// Where diagnostics go.
    pub diagnostics: &'a mut Vec<Diagnostic>,
}

impl Notes<'_> {
    fn unrecognised(&mut self, what: &str, name: &str) {
        self.diagnostics.push(Diagnostic::warning(
            "declaration-unrecognised",
            self.location.clone().with_detail(name.to_string()),
            format!(
                "In {}, the {what} \"{name}\" is written in a way Rung does not know. It is kept as an outline of the file's own elements.",
                self.scope
            ),
        ));
    }
}

/// The single element inside a `type`, `baseType` or `returnType`.
fn only_child<'d, 'i: 'd>(holder: Xml<'d, 'i>) -> Option<Xml<'d, 'i>> {
    dom::elements(holder).next()
}

/// A type as IEC text. `holder` is the `type`, `baseType` or `returnType`
/// element that wraps the type element.
pub(crate) fn type_text(
    ns: Ns<'_>,
    holder: Xml<'_, '_>,
    owner: &str,
    notes: &mut Notes<'_>,
) -> String {
    let Some(element) = only_child(holder) else {
        notes.unrecognised("type of", owner);
        return String::new();
    };
    type_element_text(ns, element, owner, notes)
}

fn type_element_text(
    ns: Ns<'_>,
    element: Xml<'_, '_>,
    owner: &str,
    notes: &mut Notes<'_>,
) -> String {
    let name = dom::local_name(element);
    if !ns.owns(element) {
        notes.unrecognised("type of", owner);
        return outline::of_element(element).trim_end().to_string();
    }
    let base = |notes: &mut Notes<'_>| match ns.child(element, "baseType") {
        Some(base) => type_text(ns, base, owner, notes),
        None => String::new(),
    };
    match name {
        "derived" => dom::attr(element, "name").unwrap_or("").to_string(),
        "string" | "wstring" => {
            let keyword = if name == "string" {
                "STRING"
            } else {
                "WSTRING"
            };
            match dom::attr(element, "length") {
                Some(length) if !length.is_empty() => format!("{keyword}[{length}]"),
                _ => keyword.to_string(),
            }
        }
        "array" => {
            let dimensions: Vec<String> = ns
                .named(element, "dimension")
                .map(|d| {
                    format!(
                        "{}..{}",
                        dom::attr(d, "lower").unwrap_or(""),
                        dom::attr(d, "upper").unwrap_or("")
                    )
                })
                .collect();
            format!("ARRAY[{}] OF {}", dimensions.join(","), base(notes))
        }
        "pointer" => format!("POINTER TO {}", base(notes)),
        "subrangeSigned" | "subrangeUnsigned" => {
            let range = ns.child(element, "range");
            let bound = |name: &str| range.and_then(|r| dom::attr(r, name)).unwrap_or("");
            format!("{}({}..{})", base(notes), bound("lower"), bound("upper"))
        }
        "enum" => {
            let values: Vec<String> = enum_values(ns, element)
                .into_iter()
                .map(|(name, value)| match value {
                    Some(value) => format!("{name} := {value}"),
                    None => name,
                })
                .collect();
            let base = base(notes);
            if base.is_empty() {
                format!("({})", values.join(", "))
            } else {
                format!("({}) {base}", values.join(", "))
            }
        }
        "struct" => {
            let mut text = String::from("STRUCT ");
            for member in ns.named(element, "variable") {
                let member_name = dom::attr(member, "name").unwrap_or("");
                let member_type = match ns.child(member, "type") {
                    Some(holder) => type_text(ns, holder, member_name, notes),
                    None => String::new(),
                };
                text.push_str(&format!("{member_name} : {member_type}; "));
            }
            text.push_str("END_STRUCT");
            text
        }
        _ => {
            // Elementary types are elements named after the IEC keyword
            // (`BOOL`, `TIME`, `ANY_NUM`); they have no content. Anything
            // with content that is not listed above is not understood.
            if dom::elements(element).next().is_none() && element.attributes().len() == 0 {
                name.to_string()
            } else {
                notes.unrecognised("type of", owner);
                outline::of_element(element).trim_end().to_string()
            }
        }
    }
}

/// The values of an `enum` type element: name and optional number.
fn enum_values(ns: Ns<'_>, element: Xml<'_, '_>) -> Vec<(String, Option<String>)> {
    let Some(values) = ns.child(element, "values") else {
        return Vec::new();
    };
    ns.named(values, "value")
        .map(|value| {
            (
                dom::attr(value, "name").unwrap_or("").to_string(),
                dom::attr_text(value, "value"),
            )
        })
        .collect()
}

/// An initial value as IEC text. `holder` is an `initialValue` element or a
/// `value` inside an array or structure value.
pub(crate) fn value_text(ns: Ns<'_>, holder: Xml<'_, '_>) -> String {
    let Some(element) = only_child(holder) else {
        return String::new();
    };
    if !ns.owns(element) {
        return outline::of_element(element).trim_end().to_string();
    }
    match dom::local_name(element) {
        "simpleValue" => dom::attr(element, "value").unwrap_or("").to_string(),
        "arrayValue" => {
            let items: Vec<String> = ns
                .named(element, "value")
                .map(|value| {
                    let text = value_text(ns, value);
                    match dom::attr(value, "repetitionValue") {
                        Some(count) if !count.is_empty() && count != "1" => {
                            format!("{count}({text})")
                        }
                        _ => text,
                    }
                })
                .collect();
            format!("[{}]", items.join(", "))
        }
        "structValue" => {
            let items: Vec<String> = ns
                .named(element, "value")
                .map(|value| {
                    format!(
                        "{} := {}",
                        dom::attr(value, "member").unwrap_or(""),
                        value_text(ns, value)
                    )
                })
                .collect();
            format!("({})", items.join(", "))
        }
        _ => outline::of_element(element).trim_end().to_string(),
    }
}

/// The section a variable list declares, from its element name.
pub(crate) fn usage_of_list(name: &str) -> Option<TagUsage> {
    Some(match name {
        "localVars" => TagUsage::Local,
        "tempVars" => TagUsage::Temp,
        "inputVars" => TagUsage::Input,
        "outputVars" => TagUsage::Output,
        "inOutVars" => TagUsage::InOut,
        "externalVars" => TagUsage::External,
        "globalVars" => TagUsage::Global,
        "accessVars" => TagUsage::Other("access".to_string()),
        "configVars" => TagUsage::Other("config".to_string()),
        _ => return None,
    })
}

/// The variables of one variable list as tags.
pub(crate) fn variables(
    ns: Ns<'_>,
    list: Xml<'_, '_>,
    usage: &TagUsage,
    notes: &mut Notes<'_>,
) -> Vec<Tag> {
    let flag = |name: &str| dom::attr(list, name).is_some_and(is_true);
    let constant = flag("constant");
    let mut tags = Vec::new();
    for variable in ns.named(list, "variable") {
        let mut tag = variable_tag(ns, variable, notes);
        tag.usage = usage.clone();
        tag.constant = constant;
        for qualifier in ["retain", "nonretain", "persistent", "nonpersistent"] {
            if flag(qualifier) {
                tag.config.insert(qualifier.to_string(), "true".to_string());
            }
        }
        tags.push(tag);
    }
    tags
}

fn variable_tag(ns: Ns<'_>, variable: Xml<'_, '_>, notes: &mut Notes<'_>) -> Tag {
    let name = dom::attr(variable, "name").unwrap_or("");
    let data_type = match ns.child(variable, "type") {
        Some(holder) => type_text(ns, holder, name, notes),
        None => {
            notes.unrecognised("type of", name);
            String::new()
        }
    };
    let mut tag = Tag::new(name, data_type);
    tag.address = dom::attr_text(variable, "address");
    tag.initial_value = ns
        .child(variable, "initialValue")
        .map(|holder| value_text(ns, holder))
        .filter(|text| !text.is_empty());
    tag.description = ns
        .child(variable, "documentation")
        .and_then(dom::formatted_note);
    tag
}

/// One `dataType` element.
pub(crate) fn data_type(
    ns: Ns<'_>,
    element: Xml<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> DataType {
    let name = dom::attr(element, "name").unwrap_or("");
    let mut notes = Notes {
        scope: format!("data type \"{name}\""),
        location: Location::project(),
        diagnostics,
    };
    let mut out = DataType {
        name: name.to_string(),
        ..DataType::default()
    };
    out.description = ns
        .child(element, "documentation")
        .and_then(dom::formatted_note);
    if let Some(holder) = ns.child(element, "initialValue") {
        let text = value_text(ns, holder);
        if !text.is_empty() {
            out.config.insert("initialValue".to_string(), text);
        }
    }
    let inner = ns.child(element, "baseType").and_then(only_child);
    match inner {
        Some(inner) if ns.is(inner, "struct") => {
            out.kind = DataTypeKind::Struct;
            out.members = variables(ns, inner, &TagUsage::Member, &mut notes);
        }
        Some(inner) if ns.is(inner, "enum") => {
            out.kind = DataTypeKind::Enum;
            out.base_type = ns
                .child(inner, "baseType")
                .map(|base| type_text(ns, base, name, &mut notes))
                .filter(|text| !text.is_empty());
            out.members = enum_values(ns, inner)
                .into_iter()
                .map(|(value_name, number)| Tag {
                    name: value_name,
                    usage: TagUsage::Member,
                    initial_value: number,
                    ..Tag::default()
                })
                .collect();
        }
        Some(inner) => {
            out.kind = DataTypeKind::Alias;
            out.base_type = Some(type_element_text(ns, inner, name, &mut notes));
        }
        None => {
            out.kind = DataTypeKind::Alias;
            notes.unrecognised("base type of", name);
        }
    }
    out
}

/// An `xsd:boolean` attribute value that is true.
pub(crate) fn is_true(value: &str) -> bool {
    matches!(value.trim(), "true" | "1")
}
