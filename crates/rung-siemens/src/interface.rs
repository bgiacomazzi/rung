//! Block interfaces: `Sections > Section > Member` to model tags.
//!
//! What is kept: name, data type as written (a PLC data type keeps its
//! quotes), section, start value, comment, nested members, and the settings
//! that change behaviour. What is left out: anything marked
//! `Informative="true"` (TIA Portal writes it for reading only and ignores it
//! on import), and settings whose value is the default, so that an export
//! made "with defaults" and one made without compare equal.

use crate::mltext;
use crate::xmlutil::{child, child_text, children_named, elements, is_true, local, text_of, XNode};
use rung_model::{Tag, TagUsage};

/// Members nested deeper than this are not read.
pub(crate) const MAX_MEMBER_DEPTH: usize = 24;

/// Settings about HMI and OPC UA exposure, with the value TIA Portal assumes
/// when the file does not state one.
const EXPOSURE_DEFAULTS: [(&str, bool); 4] = [
    ("ExternalAccessible", true),
    ("ExternalVisible", true),
    ("ExternalWritable", true),
    ("SetPoint", false),
];

/// What reading an interface found besides the tags.
#[derive(Debug, Default)]
pub(crate) struct InterfaceNotes {
    /// Members marked informative and left out.
    pub informative: usize,
    /// True when members were nested too deeply and some were not read.
    pub truncated: bool,
}

/// Reads the members of every section under a `Sections` element.
///
/// `for_type` is true for a PLC data type, whose members are plain members
/// rather than block variables.
pub(crate) fn read_sections(
    sections: XNode<'_, '_>,
    for_type: bool,
    culture: Option<&str>,
    notes: &mut InterfaceNotes,
) -> Vec<Tag> {
    let mut tags = Vec::new();
    for section in children_named(sections, "Section") {
        let usage = match (section.attribute("Name").unwrap_or(""), for_type) {
            (_, true) => TagUsage::Member,
            ("Input", _) => TagUsage::Input,
            ("Output", _) => TagUsage::Output,
            ("InOut", _) => TagUsage::InOut,
            ("Static", _) => TagUsage::Static,
            ("Temp", _) => TagUsage::Temp,
            ("Constant", _) => TagUsage::Constant,
            ("Return", _) => TagUsage::Return,
            ("None" | "", _) => TagUsage::Unspecified,
            (other, _) => TagUsage::Other(other.to_string()),
        };
        for member in children_named(section, "Member") {
            if let Some(tag) = read_member(member, usage.clone(), culture, 0, notes) {
                tags.push(tag);
            }
        }
    }
    tags
}

fn read_member(
    member: XNode<'_, '_>,
    usage: TagUsage,
    culture: Option<&str>,
    depth: usize,
    notes: &mut InterfaceNotes,
) -> Option<Tag> {
    if member.attribute("Informative").is_some_and(is_true) {
        notes.informative += 1;
        return None;
    }
    let mut tag = Tag::new(
        member.attribute("Name").unwrap_or(""),
        member.attribute("Datatype").unwrap_or(""),
    );
    tag.constant = usage == TagUsage::Constant;
    tag.usage = usage;
    tag.description = mltext::comment_text(member, culture);
    tag.initial_value =
        child_text(member, "StartValue").filter(|_| !start_value_is_informative(member));

    if let Some(version) = member.attribute("Version") {
        tag.config.insert("Version".into(), version.to_string());
    }
    // `NonRetain` and `Public` are the schema's defaults.
    if let Some(remanence) = member
        .attribute("Remanence")
        .filter(|value| *value != "NonRetain")
    {
        tag.config.insert("Remanence".into(), remanence.to_string());
    }
    if let Some(accessibility) = member
        .attribute("Accessibility")
        .filter(|value| *value != "Public")
    {
        tag.config
            .insert("Accessibility".into(), accessibility.to_string());
    }

    let mut exposure: Vec<String> = Vec::new();
    if let Some(attributes) = child(member, "AttributeList") {
        for attribute in elements(attributes) {
            if attribute.attribute("Informative").is_some_and(is_true) {
                notes.informative += 1;
                continue;
            }
            let Some(name) = attribute.attribute("Name") else {
                continue;
            };
            let value = text_of(attribute);
            match EXPOSURE_DEFAULTS.iter().find(|(known, _)| *known == name) {
                Some((_, default)) => {
                    if is_true(&value) != *default {
                        exposure.push(format!("{name}={}", value.trim()));
                    }
                }
                None => {
                    tag.config
                        .insert(name.to_string(), value.trim().to_string());
                }
            }
        }
    }
    if !exposure.is_empty() {
        exposure.sort();
        tag.external_access = Some(exposure.join(","));
    }

    // Values and comments of single array elements.
    for element in children_named(member, "Subelement") {
        let path = element.attribute("Path").unwrap_or("");
        if let Some(value) = child_text(element, "StartValue") {
            tag.config.insert(format!("StartValue[{path}]"), value);
        }
        if let Some(comment) = mltext::comment_text(element, culture) {
            tag.comments.push((format!("[{path}]"), comment));
        }
    }

    // Members of a structure, and the expanded members of a block or data
    // type instance (nested `Sections`).
    let nested: Vec<XNode<'_, '_>> = elements(member)
        .flat_map(|node| match local(node) {
            "Member" => vec![node],
            "Sections" => children_named(node, "Section")
                .flat_map(|s| children_named(s, "Member"))
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    if !nested.is_empty() {
        if depth >= MAX_MEMBER_DEPTH {
            notes.truncated = true;
        } else {
            for inner in nested {
                if let Some(inner_tag) =
                    read_member(inner, TagUsage::Member, culture, depth + 1, notes)
                {
                    tag.members.push(inner_tag);
                }
            }
        }
    }
    Some(tag)
}

fn start_value_is_informative(member: XNode<'_, '_>) -> bool {
    child(member, "StartValue")
        .is_some_and(|value| value.attribute("Informative").is_some_and(is_true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_safe::xml::{self, XmlLimits};

    fn read(body: &str, for_type: bool) -> (Vec<Tag>, InterfaceNotes) {
        let text = format!("<Sections xmlns=\"http://www.siemens.com/automation/Openness/SW/Interface/v5\">{body}</Sections>");
        let doc = xml::parse(&text, &XmlLimits::default()).unwrap();
        let mut notes = InterfaceNotes::default();
        let tags = read_sections(doc.root_element(), for_type, Some("en-US"), &mut notes);
        (tags, notes)
    }

    #[test]
    fn sections_types_values_and_comments() {
        let (tags, notes) = read(
            r#"<Section Name="Input">
                 <Member Name="Start" Datatype="Bool" Accessibility="Public" Remanence="NonRetain">
                   <Comment><MultiLanguageText Lang="de-DE">Taster</MultiLanguageText><MultiLanguageText Lang="en-US">Start button</MultiLanguageText></Comment>
                 </Member>
                 <Member Name="Initial_Call" Datatype="Bool" Informative="true"/>
               </Section>
               <Section Name="Static">
                 <Member Name="Delay" Datatype="Time" Remanence="Retain"><StartValue>T#5s</StartValue></Member>
                 <Member Name="Valve" Datatype="&quot;UT_Valve&quot;"/>
                 <Member Name="Timer" Datatype="TON_TIME" Version="1.0"/>
               </Section>
               <Section Name="Constant"><Member Name="K" Datatype="Int"><StartValue>7</StartValue></Member></Section>
               <Section Name="Return"><Member Name="Ret_Val" Datatype="Void"/></Section>"#,
            false,
        );
        let names: Vec<(&str, &str, &TagUsage)> = tags
            .iter()
            .map(|t| (t.name.as_str(), t.data_type.as_str(), &t.usage))
            .collect();
        assert_eq!(
            names,
            vec![
                ("Start", "Bool", &TagUsage::Input),
                ("Delay", "Time", &TagUsage::Static),
                ("Valve", "\"UT_Valve\"", &TagUsage::Static),
                ("Timer", "TON_TIME", &TagUsage::Static),
                ("K", "Int", &TagUsage::Constant),
                ("Ret_Val", "Void", &TagUsage::Return),
            ]
        );
        assert_eq!(tags[0].description.as_deref(), Some("Start button"));
        assert!(
            tags[0].config.is_empty(),
            "defaults are not recorded: {:?}",
            tags[0].config
        );
        assert_eq!(tags[1].initial_value.as_deref(), Some("T#5s"));
        assert_eq!(
            tags[1].config.get("Remanence").map(String::as_str),
            Some("Retain")
        );
        assert_eq!(
            tags[3].config.get("Version").map(String::as_str),
            Some("1.0")
        );
        assert!(tags[4].constant);
        assert_eq!(notes.informative, 1);
    }

    #[test]
    fn exposure_keeps_only_what_differs_from_the_default() {
        let (tags, _) = read(
            r#"<Section Name="None">
                 <Member Name="A" Datatype="Int"><AttributeList>
                   <BooleanAttribute Name="ExternalAccessible" SystemDefined="true">true</BooleanAttribute>
                   <BooleanAttribute Name="ExternalVisible" SystemDefined="true">true</BooleanAttribute>
                   <BooleanAttribute Name="ExternalWritable" SystemDefined="true">false</BooleanAttribute>
                   <BooleanAttribute Name="SetPoint" SystemDefined="true">false</BooleanAttribute>
                 </AttributeList></Member>
                 <Member Name="B" Datatype="Int"><AttributeList>
                   <BooleanAttribute Name="ExternalWritable" SystemDefined="true">false</BooleanAttribute>
                   <StringAttribute Name="S7_HiddenAssignment" SystemDefined="true">HideIfNoParamAssigned</StringAttribute>
                 </AttributeList></Member>
               </Section>"#,
            true,
        );
        assert_eq!(tags[0].usage, TagUsage::Member);
        assert_eq!(
            tags[0].external_access.as_deref(),
            Some("ExternalWritable=false")
        );
        assert_eq!(tags[0].external_access, tags[1].external_access);
        assert_eq!(
            tags[1]
                .config
                .get("S7_HiddenAssignment")
                .map(String::as_str),
            Some("HideIfNoParamAssigned")
        );
    }

    #[test]
    fn structures_arrays_and_instances_nest() {
        let (tags, _) = read(
            r#"<Section Name="Static">
                 <Member Name="Device" Datatype="Struct"><Member Name="Pump" Datatype="Array[1..2] of Int">
                   <Subelement Path="1"><StartValue>4</StartValue><Comment><MultiLanguageText Lang="en-US">first</MultiLanguageText></Comment></Subelement>
                 </Member></Member>
                 <Member Name="T1" Datatype="TON_TIME"><Sections><Section Name="None"><Member Name="PT" Datatype="Time"><StartValue>T#2s</StartValue></Member></Section></Sections></Member>
               </Section>"#,
            false,
        );
        let pump = &tags[0].members[0];
        assert_eq!(pump.usage, TagUsage::Member);
        assert_eq!(
            pump.config.get("StartValue[1]").map(String::as_str),
            Some("4")
        );
        assert_eq!(
            pump.comments,
            vec![("[1]".to_string(), "first".to_string())]
        );
        assert_eq!(tags[1].members[0].initial_value.as_deref(), Some("T#2s"));
    }

    #[test]
    fn deep_nesting_is_cut_and_reported() {
        let mut body = String::from("<Section Name=\"Static\">");
        for _ in 0..40 {
            body.push_str("<Member Name=\"m\" Datatype=\"Struct\">");
        }
        for _ in 0..40 {
            body.push_str("</Member>");
        }
        body.push_str("</Section>");
        let (tags, notes) = read(&body, false);
        assert!(notes.truncated);
        let mut depth = 0;
        let mut tag = &tags[0];
        while let Some(inner) = tag.members.first() {
            depth += 1;
            tag = inner;
        }
        assert_eq!(depth, MAX_MEMBER_DEPTH);
    }
}
