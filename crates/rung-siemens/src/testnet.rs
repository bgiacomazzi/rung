//! Test helper: writes `FlgNet` XML from a few lines of text, so tests can
//! state a network the way one would sketch it.
//!
//! ```text
//! acc a #start            an operand; `#x` local, `"x"` global, anything else a literal
//! part c1 Contact         an instruction; options: neg=<pin> tv=<Name>:<value> inst=<name>
//!                         ver=<version> eno=off
//! call f1 FC_Scale FC in:Input out:Output      a block call with its parameters
//! wire rail c1.in c2.in   a wire: source first; `open` is an unused output
//! wire a c1.operand
//! ```
//!
//! `shift` is added to every UId and `reversed` writes parts and wires in
//! the opposite order: two exports of one network must read the same.

use std::collections::HashMap;

pub(crate) fn flgnet_xml(spec: &str, shift: u32, reversed: bool) -> String {
    let mut uid = 21 + shift;
    let mut next = || {
        uid += 1;
        uid - 1
    };
    let mut ids: HashMap<String, u32> = HashMap::new();
    let mut accesses = Vec::new();
    let mut parts = Vec::new();
    let mut wires = Vec::new();
    let mut lines: Vec<&str> = spec
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if reversed {
        lines.reverse();
    }
    // Declarations first so wires can refer to anything.
    for line in &lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["acc", name, text] => {
                let id = next();
                ids.insert(name.to_string(), id);
                accesses.push(access_xml(id, text));
            }
            ["part", name, kind, options @ ..] => {
                let id = next();
                ids.insert(name.to_string(), id);
                let mut attributes = String::new();
                let mut children = String::new();
                for option in options {
                    match option.split_once('=') {
                        Some(("neg", pin)) => children.push_str(&format!("<Negated Name=\"{pin}\"/>")),
                        Some(("tv", pair)) => {
                            let (key, value) = pair.split_once(':').unwrap();
                            children.push_str(&format!("<TemplateValue Name=\"{key}\" Type=\"Type\">{value}</TemplateValue>"));
                        }
                        Some(("inst", instance)) => children.insert_str(
                            0,
                            &format!("<Instance Scope=\"LocalVariable\" UId=\"{}\"><Component Name=\"{instance}\"/></Instance>", next()),
                        ),
                        Some(("ver", version)) => attributes.push_str(&format!(" Version=\"{version}\"")),
                        Some(("eno", "off")) => attributes.push_str(" DisabledENO=\"true\""),
                        _ => panic!("bad option {option}"),
                    }
                }
                parts.push(format!(
                    "<Part Name=\"{kind}\" UId=\"{id}\"{attributes}>{children}</Part>"
                ));
            }
            ["call", name, block, block_type, parameters @ ..] => {
                let id = next();
                ids.insert(name.to_string(), id);
                let parameters: String = parameters
                    .iter()
                    .map(|p| {
                        let (pin, section) = p.split_once(':').unwrap();
                        format!("<Parameter Name=\"{pin}\" Section=\"{section}\" Type=\"Bool\"/>")
                    })
                    .collect();
                parts.push(format!(
                    "<Call UId=\"{id}\"><CallInfo Name=\"{block}\" BlockType=\"{block_type}\">{parameters}</CallInfo></Call>"
                ));
            }
            ["wire", ..] => {}
            _ => panic!("bad line {line}"),
        }
    }
    for line in &lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        let ["wire", ends @ ..] = words.as_slice() else {
            continue;
        };
        let id = next();
        let ends: String = ends
            .iter()
            .map(|end| match (*end, end.split_once('.')) {
                ("rail", _) => "<Powerrail/>".to_string(),
                ("open", _) => format!("<OpenCon UId=\"{}\"/>", next()),
                ("branch", _) => "<Openbranch/>".to_string(),
                (_, Some((part, pin))) => {
                    format!(
                        "<NameCon UId=\"{}\" Name=\"{pin}\"/>",
                        ids.get(part).copied().unwrap_or(9999)
                    )
                }
                (name, None) => format!(
                    "<IdentCon UId=\"{}\"/>",
                    ids.get(name).copied().unwrap_or(9999)
                ),
            })
            .collect();
        wires.push(format!("<Wire UId=\"{id}\">{ends}</Wire>"));
    }
    format!(
        "<FlgNet xmlns=\"http://www.siemens.com/automation/Openness/SW/NetworkSource/FlgNet/v4\"><Parts>{}{}</Parts><Wires>{}</Wires></FlgNet>",
        accesses.concat(),
        parts.concat(),
        wires.concat()
    )
}

fn access_xml(id: u32, text: &str) -> String {
    let symbol = |path: &str| -> String {
        path.split('.')
            .map(|name| format!("<Component Name=\"{name}\"/>"))
            .collect()
    };
    if let Some(path) = text.strip_prefix('#') {
        format!(
            "<Access Scope=\"LocalVariable\" UId=\"{id}\"><Symbol>{}</Symbol></Access>",
            symbol(path)
        )
    } else if let Some(path) = text.strip_prefix('"') {
        format!(
            "<Access Scope=\"GlobalVariable\" UId=\"{id}\"><Symbol>{}</Symbol></Access>",
            symbol(&path.replace('"', ""))
        )
    } else {
        format!(
            "<Access Scope=\"LiteralConstant\" UId=\"{id}\"><Constant><ConstantType>Int</ConstantType><ConstantValue>{text}</ConstantValue></Constant></Access>"
        )
    }
}

/// A whole SimaticML document around some networks: `(language, source XML)`.
pub(crate) fn block_xml(kind: &str, language: &str, networks: &[(&str, String)]) -> String {
    let mut units = String::new();
    for (index, (network_language, source)) in networks.iter().enumerate() {
        units.push_str(&format!(
            "<SW.Blocks.CompileUnit ID=\"{}\" CompositionName=\"CompileUnits\"><AttributeList><NetworkSource>{source}</NetworkSource><ProgrammingLanguage>{network_language}</ProgrammingLanguage></AttributeList></SW.Blocks.CompileUnit>",
            index + 3
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><Document><Engineering version=\"V16\"/><{kind} ID=\"0\"><AttributeList><Name>Block</Name><Number>1</Number><ProgrammingLanguage>{language}</ProgrammingLanguage></AttributeList><ObjectList>{units}</ObjectList></{kind}></Document>"
    )
}
