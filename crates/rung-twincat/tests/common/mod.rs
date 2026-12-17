//! Helpers shared by the integration tests.
#![allow(dead_code)]

use rung_model::reader::{ReadError, ReadOptions, Reader, Source};
use rung_model::{Project, Routine};
use rung_twincat::TwincatReader;
use std::path::{Path, PathBuf};

pub(crate) fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

pub(crate) fn bytes_of(relative: &str) -> Vec<u8> {
    let path = fixtures().join(relative);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub(crate) fn read_bytes(name: &str, bytes: &[u8]) -> Result<Project, ReadError> {
    TwincatReader.read(&Source::File { name, bytes }, &ReadOptions::default())
}

pub(crate) fn read_fixture(relative: &str) -> Project {
    let name = relative.rsplit('/').next().unwrap();
    read_bytes(name, &bytes_of(relative)).unwrap_or_else(|e| panic!("{relative}: {e}"))
}

pub(crate) fn read_folder(path: &Path) -> Result<Project, ReadError> {
    TwincatReader.read(&Source::Folder { path }, &ReadOptions::default())
}

pub(crate) fn routine<'a>(project: &'a Project, program: &str, name: &str) -> &'a Routine {
    project
        .controller
        .programs
        .iter()
        .find(|p| p.name == program)
        .and_then(|p| p.routine(name))
        .unwrap_or_else(|| panic!("no routine {program}/{name}"))
}

pub(crate) fn rung_lines(routine: &Routine) -> Vec<String> {
    routine.rungs().iter().map(|r| r.canonical_line()).collect()
}

pub(crate) fn codes(project: &Project) -> Vec<&str> {
    project
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}

/// A POU file around one implementation body.
pub(crate) fn pou(name: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<TcPlcObject Version=\"1.1.0.1\">\
         <POU Name=\"{name}\" Id=\"{{00000000-0000-0000-0000-000000000001}}\" SpecialFunc=\"None\">\
         <Declaration><![CDATA[PROGRAM {name}\nVAR\nEND_VAR\n]]></Declaration>\
         <Implementation>{body}</Implementation></POU></TcPlcObject>"
    )
}

/// A build-4026 ladder body around the JSON of its networks.
pub(crate) fn ladder_body(networks_json: &str) -> String {
    let json = format!("{{\"$type\": \"LadderDataModel\", \"Networks\": [{networks_json}]}}")
        .replace('&', "&amp;")
        .replace('<', "&lt;");
    format!(
        "<LADDER><XmlArchive><Data><o xml:space=\"preserve\" t=\"LadderImplementationObject\">\
         <v n=\"ModelJson\">\"{json}\"</v></o></Data><TypeList>\
         <Type n=\"LadderImplementationObject\">{{f0fda5b8-8c48-4377-bbd5-c49444e4d26e}}</Type>\
         <Type n=\"String\">System.String</Type></TypeList></XmlArchive></LADDER>"
    )
}

/// A classic network-editor body around the XML of its networks.
pub(crate) fn nwl_body(view: &str, networks_xml: &str) -> String {
    format!(
        "<NWL><XmlArchive><Data><o xml:space=\"preserve\" t=\"NWLImplementationObject\">\
         <v n=\"NetworkListComment\">\"\"</v><v n=\"DefaultViewMode\">\"{view}\"</v>\
         <l2 n=\"NetworkList\" cet=\"Network\">{networks_xml}</l2>\
         <v n=\"BranchCounter\">0</v><v n=\"ValidIds\">true</v></o></Data>\
         <TypeList><Type n=\"Network\">{{d9a99d73-b633-47db-b876-a752acb25871}}</Type></TypeList></XmlArchive></NWL>"
    )
}

/// One classic network around its `NetworkItems` list and `Connectors` content.
pub(crate) fn nwl_network(items: &str, connectors: &str, extra: &str) -> String {
    format!(
        "<o><v n=\"ILActive\">false</v><v n=\"FBDValid\">false</v><v n=\"ILValid\">false</v><l2 n=\"ILLines\" />\
         <v n=\"Comment\">\"why\"</v><v n=\"Title\">\"\"</v><v n=\"Label\">\"\"</v>{extra}\
         {items}<l2 n=\"Connectors\">{connectors}</l2><v n=\"Id\">7L</v></o>"
    )
}

/// An archive `Operand` object.
pub(crate) fn nwl_operand(field: &str, text: &str, boolean: bool, flags: i64) -> String {
    let named = if field.is_empty() {
        String::new()
    } else {
        format!(" n=\"{field}\" t=\"Operand\"")
    };
    format!(
        "<o{named}><v n=\"Operand\">\"{text}\"</v><v n=\"Type\">\"BOOL\"</v><v n=\"Comment\">\"\"</v>\
         <v n=\"SymbolComment\">\"\"</v><v n=\"Address\">\"\"</v>\
         <o n=\"Flags\" t=\"Flags\"><v n=\"Flags\">{flags}</v><v n=\"Fixed\">false</v><v n=\"Extensible\">false</v></o>\
         <v n=\"LValue\">false</v><v n=\"Boolean\">{boolean}</v><v n=\"IsInstance\">false</v><v n=\"Id\">9L</v></o>"
    )
}

/// A `BoxTreeOperand` item (untyped, for a list whose `cet` says the type).
pub(crate) fn nwl_operand_item(type_attr: &str, text: &str, boolean: bool, flags: i64) -> String {
    format!(
        "<o{type_attr}>{}<v n=\"Id\">8L</v></o>",
        nwl_operand("Operand", text, boolean, flags)
    )
}

/// `condition -> coil` as a `BoxTreeAssign` network item list.
pub(crate) fn nwl_assign(
    rvalue: &str,
    coil_text: &str,
    coil_flags: i64,
    assign_flags: i64,
) -> String {
    format!(
        "<l2 n=\"NetworkItems\" cet=\"BoxTreeAssign\"><o>\
         <o n=\"OutputItems\" t=\"OutputItemList\"><l2 n=\"OutputItems\" cet=\"Operand\">{}</l2></o>\
         <o n=\"Flags\" t=\"Flags\"><v n=\"Flags\">{assign_flags}</v><v n=\"Fixed\">false</v><v n=\"Extensible\">false</v></o>\
         {rvalue}<v n=\"Id\">11L</v></o></l2>",
        nwl_operand("", coil_text, true, coil_flags)
    )
}

/// A `BoxTreeBox` with the given attributes on its `o`, inputs and call type.
pub(crate) fn nwl_box(
    attrs: &str,
    box_type: &str,
    call_type: &str,
    names: &[&str],
    inputs: &str,
) -> String {
    let names: String = names.iter().map(|n| format!("<v>{n}</v>")).collect();
    format!(
        "<o{attrs}><v n=\"BoxType\">\"{box_type}\"</v>\
         <o n=\"Instance\" t=\"Operand\"><n n=\"Operand\" /><v n=\"Type\">\"\"</v>\
         <o n=\"Flags\" t=\"Flags\"><v n=\"Flags\">0</v><v n=\"Fixed\">false</v><v n=\"Extensible\">false</v></o>\
         <v n=\"LValue\">false</v><v n=\"Boolean\">false</v><v n=\"IsInstance\">true</v><v n=\"Id\">3L</v></o>\
         <o n=\"OutputItems\" t=\"OutputItemList\"><l2 n=\"OutputItems\" /></o>\
         <o n=\"Flags\" t=\"Flags\"><v n=\"Flags\">0</v><v n=\"Fixed\">false</v><v n=\"Extensible\">false</v></o>\
         <n n=\"InputFlags\" /><l2 n=\"InputItems\">{inputs}</l2>\
         <o n=\"InputParam\" t=\"ParamList\"><l2 n=\"Names\" cet=\"String\">{names}</l2><l2 n=\"Types\" /></o>\
         <o n=\"OutputParam\" t=\"ParamList\"><l2 n=\"Names\" /><l2 n=\"Types\" /></o>\
         <v n=\"CallType\" t=\"Operator\">{call_type}</v><n n=\"EN\" /><n n=\"ENO\" /><n n=\"STSnippet\" />\
         <v n=\"ContainsExtensibleInputs\">false</v><v n=\"ProvidesSTSnippet\">false</v><v n=\"Id\">4L</v></o>"
    )
}
