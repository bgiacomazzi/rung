//! Declarations, tasks, and the bodies that are not ladder.

mod support;

use rung_model::{
    DataTypeKind, Language, OpaqueReason, ProgramKind, RoutineBody, RoutineKind, Severity,
    TagUsage, TaskKind,
};
use support::*;

fn variable(name: &str, type_xml: &str, rest: &str) -> String {
    format!(r#"<variable name="{name}"><type>{type_xml}</type>{rest}</variable>"#)
}

#[test]
fn types_are_written_as_iec_text() {
    let variables = [
        variable("a", "<BOOL/>", ""),
        variable("b", r#"<derived name="FB_Valve"/>"#, ""),
        variable("c", r#"<string length="80"/>"#, ""),
        variable("d", "<wstring/>", ""),
        variable("e", r#"<array><dimension lower="0" upper="9"/><dimension lower="-1" upper="1"/><baseType><INT/></baseType></array>"#, ""),
        variable("f", r#"<pointer><baseType><derived name="ST_Node"/></baseType></pointer>"#, ""),
        variable("g", r#"<subrangeSigned><range lower="-10" upper="10"/><baseType><INT/></baseType></subrangeSigned>"#, ""),
        variable("h", r#"<enum><values><value name="Off"/><value name="On" value="5"/></values><baseType><UINT/></baseType></enum>"#, ""),
        variable("i", r#"<struct><variable name="x"><type><REAL/></type></variable><variable name="y"><type><array><dimension lower="1" upper="2"/><baseType><BOOL/></baseType></array></type></variable></struct>"#, ""),
        variable("j", r#"<array><dimension lower="0" upper="1"/><baseType><array><dimension lower="0" upper="2"/><baseType><string/></baseType></array></baseType></array>"#, ""),
    ]
    .concat();
    let project = read_str(&project(&format!(
        r#"<dataTypes/><pous><pou name="P" pouType="functionBlock"><interface><localVars>{variables}</localVars></interface><body><ST><xhtml:p>;</xhtml:p></ST></body></pou></pous>"#
    )));
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
    let program = &project.controller.programs[0];
    assert_eq!(program.kind, ProgramKind::FunctionBlock);
    let types: Vec<&str> = program.tags.iter().map(|t| t.data_type.as_str()).collect();
    assert_eq!(
        types,
        vec![
            "BOOL",
            "FB_Valve",
            "STRING[80]",
            "WSTRING",
            "ARRAY[0..9,-1..1] OF INT",
            "POINTER TO ST_Node",
            "INT(-10..10)",
            "(Off, On := 5) UINT",
            "STRUCT x : REAL; y : ARRAY[1..2] OF BOOL; END_STRUCT",
            "ARRAY[0..1] OF ARRAY[0..2] OF STRING",
        ]
    );
}

#[test]
fn an_unknown_type_is_kept_as_an_outline_with_a_diagnostic() {
    let project = read_str(&project(&format!(
        r#"<dataTypes/><pous><pou name="P" pouType="program"><interface><localVars>{}{}</localVars></interface><body><ST><xhtml:p>;</xhtml:p></ST></body></pou></pous>"#,
        variable(
            "odd",
            r#"<matrix rows="3"><baseType><INT/></baseType></matrix>"#,
            ""
        ),
        r#"<variable name="bare"/>"#,
    )));
    let tags = &project.controller.programs[0].tags;
    assert_eq!(tags[0].data_type, "matrix rows=\"3\"\n  baseType\n    INT");
    assert_eq!(tags[1].data_type, "");
    assert_eq!(
        codes(&project),
        vec!["declaration-unrecognised", "declaration-unrecognised"]
    );
    assert_eq!(
        project.diagnostics[0].location.program.as_deref(),
        Some("P")
    );
    assert_eq!(
        project.diagnostics[0].location.detail.as_deref(),
        Some("odd")
    );
}

#[test]
fn variable_sections_addresses_values_and_notes() {
    let interface = format!(
        r#"<interface>
          <returnType><INT/></returnType>
          <inputVars>{}</inputVars>
          <outputVars retain="true">{}</outputVars>
          <inOutVars>{}</inOutVars>
          <localVars constant="true">{}</localVars>
          <tempVars>{}</tempVars>
          <externalVars>{}</externalVars>
          <globalVars persistent="1">{}</globalVars>
          <accessVars>{}</accessVars>
        </interface>"#,
        variable(
            "in1",
            "<BOOL/>",
            r#"<documentation><xhtml:p><![CDATA[ Start button ]]></xhtml:p></documentation>"#
        ),
        variable("out1", "<BOOL/>", ""),
        variable("io1", "<INT/>", ""),
        variable(
            "limit",
            "<INT/>",
            r#"<initialValue><simpleValue value="100"/></initialValue>"#
        ),
        variable("tmp", "<INT/>", ""),
        variable("ext", "<INT/>", ""),
        variable("glob", "<INT/>", ""),
        variable("acc", "<INT/>", ""),
    )
    .replace(
        r#"<variable name="out1">"#,
        r#"<variable name="out1" address="%QX0.1">"#,
    );
    let project = read_str(&project(&format!(
        r#"<dataTypes/><pous><pou name="F" pouType="function">{interface}<body><ST><xhtml:p>F := 1;</xhtml:p></ST></body><documentation><xhtml:p>Adds things.</xhtml:p></documentation></pou></pous>"#
    )));
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
    let program = &project.controller.programs[0];
    assert_eq!(program.description.as_deref(), Some("Adds things."));
    let usages: Vec<(&str, &TagUsage)> = program
        .tags
        .iter()
        .map(|t| (t.name.as_str(), &t.usage))
        .collect();
    assert_eq!(
        usages,
        vec![
            ("F", &TagUsage::Return),
            ("in1", &TagUsage::Input),
            ("out1", &TagUsage::Output),
            ("io1", &TagUsage::InOut),
            ("limit", &TagUsage::Local),
            ("tmp", &TagUsage::Temp),
            ("ext", &TagUsage::External),
            ("glob", &TagUsage::Global),
            ("acc", &TagUsage::Other("access".into())),
        ]
    );
    let tag = |name: &str| program.tags.iter().find(|t| t.name == name).unwrap();
    assert_eq!(tag("in1").description.as_deref(), Some("Start button"));
    assert_eq!(tag("out1").address.as_deref(), Some("%QX0.1"));
    assert_eq!(
        tag("out1").config.get("retain").map(String::as_str),
        Some("true")
    );
    assert!(tag("limit").constant);
    assert_eq!(tag("limit").initial_value.as_deref(), Some("100"));
    assert!(!tag("tmp").constant);
    assert_eq!(
        tag("glob").config.get("persistent").map(String::as_str),
        Some("true")
    );
}

#[test]
fn initial_values_of_arrays_and_structures() {
    let array = r#"<initialValue><arrayValue><value><simpleValue value="1"/></value><value repetitionValue="3"><simpleValue value="0"/></value><value repetitionValue="1"><structValue><value member="x"><simpleValue value="2.5"/></value><value member="on"><simpleValue value="TRUE"/></value></structValue></value></arrayValue></initialValue>"#;
    let project = read_str(&project(&format!(
        r#"<dataTypes/><pous><pou name="P" pouType="program"><interface><localVars>{}</localVars></interface><body><ST><xhtml:p>;</xhtml:p></ST></body></pou></pous>"#,
        variable("a", "<INT/>", array)
    )));
    assert_eq!(
        project.controller.programs[0].tags[0]
            .initial_value
            .as_deref(),
        Some("[1, 3(0), (x := 2.5, on := TRUE)]")
    );
}

#[test]
fn data_types_structures_enumerations_and_aliases() {
    let types = r#"<dataTypes>
        <dataType name="ST_Motor"><baseType><struct>
            <variable name="Run"><type><BOOL/></type><documentation><xhtml:p>Run command</xhtml:p></documentation></variable>
            <variable name="Speed"><type><REAL/></type><initialValue><simpleValue value="1.5"/></initialValue></variable>
        </struct></baseType><documentation><xhtml:p>One motor.</xhtml:p></documentation></dataType>
        <dataType name="E_Mode"><baseType><enum><values><value name="Manual"/><value name="Auto" value="10"/></values><baseType><INT/></baseType></enum></baseType><initialValue><simpleValue value="Auto"/></initialValue></dataType>
        <dataType name="T_Samples"><baseType><array><dimension lower="0" upper="99"/><baseType><derived name="ST_Motor"/></baseType></array></baseType></dataType>
        <dataType name="T_Percent"><baseType><subrangeUnsigned><range lower="0" upper="100"/><baseType><USINT/></baseType></subrangeUnsigned></baseType></dataType>
      </dataTypes><pous/>"#;
    let project = read_str(&project(types));
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
    let all = &project.controller.data_types;
    assert_eq!(
        all.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        vec!["ST_Motor", "E_Mode", "T_Samples", "T_Percent"]
    );

    assert_eq!(all[0].kind, DataTypeKind::Struct);
    assert_eq!(all[0].description.as_deref(), Some("One motor."));
    assert_eq!(all[0].members.len(), 2);
    assert_eq!(all[0].members[0].usage, TagUsage::Member);
    assert_eq!(
        all[0].members[0].description.as_deref(),
        Some("Run command")
    );
    assert_eq!(all[0].members[1].data_type, "REAL");
    assert_eq!(all[0].members[1].initial_value.as_deref(), Some("1.5"));

    assert_eq!(all[1].kind, DataTypeKind::Enum);
    assert_eq!(all[1].base_type.as_deref(), Some("INT"));
    assert_eq!(all[1].members[0].name, "Manual");
    assert_eq!(all[1].members[0].initial_value, None);
    assert_eq!(all[1].members[1].initial_value.as_deref(), Some("10"));
    assert_eq!(
        all[1].config.get("initialValue").map(String::as_str),
        Some("Auto")
    );

    assert_eq!(all[2].kind, DataTypeKind::Alias);
    assert_eq!(
        all[2].base_type.as_deref(),
        Some("ARRAY[0..99] OF ST_Motor")
    );
    assert_eq!(all[3].base_type.as_deref(), Some("USINT(0..100)"));
}

#[test]
fn global_variables_tasks_and_instances() {
    let instances = format!(
        r#"<configurations><configuration name="Config0">
            <resource name="Res0">
              <task name="Fast" interval="T#10ms" priority="1"><pouInstance name="I1" typeName="Main"/><pouInstance name="I2" typeName="Aux"/></task>
              <task name="OnAlarm" single="AlarmBit" priority="0"/>
              <task name="Idle" priority="9"/>
              <globalVars name="GVL_Res">{}</globalVars>
              <pouInstance name="Free" typeName="Background"/>
            </resource>
            <globalVars>{}</globalVars>
            <globalVars name="GVL" constant="true">{}</globalVars>
            <globalVars name="GVL">{}</globalVars>
          </configuration></configurations>"#,
        variable("ResCount", "<INT/>", ""),
        variable("Plain", "<BOOL/>", ""),
        variable(
            "MAX",
            "<INT/>",
            r#"<initialValue><simpleValue value="8"/></initialValue>"#
        ),
        variable("Shared", "<REAL/>", ""),
    );
    let project = read_str(&project_in(NS_0201, "<dataTypes/><pous/>", &instances));
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);

    let tasks = &project.controller.tasks;
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[0].kind, TaskKind::Periodic);
    assert_eq!(tasks[0].programs, vec!["Main", "Aux"]);
    assert_eq!(
        tasks[0].config.get("instance.I2").map(String::as_str),
        Some("Aux")
    );
    assert_eq!(
        tasks[0].config.get("resource").map(String::as_str),
        Some("Res0")
    );
    assert_eq!(
        tasks[0].config.get("configuration").map(String::as_str),
        Some("Config0")
    );
    assert_eq!(tasks[1].kind, TaskKind::Event);
    assert_eq!(
        tasks[1].config.get("single").map(String::as_str),
        Some("AlarmBit")
    );
    assert_eq!(tasks[2].kind, TaskKind::Other("unspecified".into()));
    assert_eq!(tasks[2].rate, None);
    assert_eq!(
        project
            .controller
            .config
            .get("instance.Config0.Res0.Free")
            .map(String::as_str),
        Some("Background")
    );

    // An unnamed list is the project's own tags.
    assert_eq!(project.controller.tags.len(), 1);
    assert_eq!(project.controller.tags[0].name, "Plain");
    assert_eq!(project.controller.tags[0].usage, TagUsage::Global);

    // Named lists are declaration-only blocks; the two halves of GVL are one.
    let blocks = &project.controller.programs;
    assert_eq!(
        blocks.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
        vec!["GVL_Res", "GVL"]
    );
    assert!(blocks
        .iter()
        .all(|b| b.kind == ProgramKind::DataBlock && b.routines.is_empty()));
    assert_eq!(blocks[0].folder.as_deref(), Some("Config0/Res0"));
    assert_eq!(blocks[1].folder.as_deref(), Some("Config0"));
    let gvl: Vec<(&str, bool)> = blocks[1]
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.constant))
        .collect();
    assert_eq!(gvl, vec![("MAX", true), ("Shared", false)]);
    assert!(blocks.iter().all(|b| !b.qualified_only));
}

#[test]
fn a_list_with_the_qualified_only_attribute_is_marked() {
    // The form CODESYS writes: an attribute list as vendor data on the list.
    let attributes = r#"<addData><data name="http://www.3s-software.com/plcopenxml/attributes" handleUnknown="implementation">
        <Attributes><Attribute Name="qualified_only" Value="" /></Attributes></data></addData>"#;
    let other = r#"<addData><data name="http://www.3s-software.com/plcopenxml/attributes" handleUnknown="implementation">
        <Attributes><Attribute Name="hide" Value="" /></Attributes></data></addData>"#;
    let instances = format!(
        r#"<configurations><configuration name="Config0"><resource name="Res0">
              <globalVars name="GVL_Open">{}{other}</globalVars>
              <globalVars name="GVL_Closed">{}{attributes}</globalVars>
              <globalVars name="GVL_Halves" constant="true">{}{attributes}</globalVars>
              <globalVars name="GVL_Halves">{}</globalVars>
            </resource></configuration></configurations>"#,
        variable("A", "<INT/>", ""),
        variable("B", "<INT/>", ""),
        variable("C", "<INT/>", ""),
        variable("D", "<INT/>", ""),
    );
    let with = read_str(&project_in(NS_0201, "<dataTypes/><pous/>", &instances));
    let marked: Vec<(&str, bool)> = with
        .controller
        .programs
        .iter()
        .map(|b| (b.name.as_str(), b.qualified_only))
        .collect();
    assert_eq!(
        marked,
        vec![
            ("GVL_Open", false),
            ("GVL_Closed", true),
            ("GVL_Halves", true)
        ]
    );

    // The mark is a hint for the cross-reference: it is not in the
    // canonical text, so the fingerprint of the list is what it was.
    let mut without = with.clone();
    for block in &mut without.controller.programs {
        block.qualified_only = false;
    }
    assert_eq!(with.canonical_text(), without.canonical_text());
    assert_eq!(with.fingerprint(), without.fingerprint());
}

#[test]
fn actions_transitions_worksheets_and_instruction_list() {
    let pou = r#"<dataTypes/><pous>
      <pou name="Seq" pouType="program">
        <actions>
          <action name="Reset"><body><ST><xhtml xmlns="http://www.w3.org/1999/xhtml">Count := 0;
Done := FALSE;
</xhtml></ST></body><documentation><xhtml:p>Clears the counter.</xhtml:p></documentation></action>
          <action name="Nothing"/>
        </actions>
        <transitions><transition name="Ready"><body><IL><xhtml:p><![CDATA[LD Start
ANDN Stop]]></xhtml:p></IL></body></transition></transitions>
        <body WorksheetName="First"><ST><xhtml:p>a := 1;</xhtml:p></ST></body>
        <body><ST><xhtml:p>b := 2;</xhtml:p></ST></body>
      </pou></pous>"#;
    let project = read_str(&project(pou));
    let routines = &project.controller.programs[0].routines;
    let shown: Vec<(&str, &RoutineKind, &Language)> = routines
        .iter()
        .map(|r| (r.name.as_str(), &r.kind, &r.language))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("First", &RoutineKind::Routine, &Language::StructuredText),
            ("Seq#2", &RoutineKind::Routine, &Language::StructuredText),
            ("Reset", &RoutineKind::Action, &Language::StructuredText),
            (
                "Nothing",
                &RoutineKind::Action,
                &Language::Other("unknown".into())
            ),
            (
                "Ready",
                &RoutineKind::Transition,
                &Language::InstructionList
            ),
        ]
    );
    assert_eq!(routines[2].lines(), ["Count := 0;", "Done := FALSE;"]);
    assert_eq!(
        routines[2].description.as_deref(),
        Some("Clears the counter.")
    );
    assert_eq!(routines[4].lines(), ["LD Start", "ANDN Stop"]);
    assert_eq!(routines[3].body, RoutineBody::Empty);
    assert_eq!(codes(&project), vec!["body-empty"]);
    assert_eq!(
        project.diagnostics[0].location.routine.as_deref(),
        Some("Nothing")
    );
}

fn fbd(ids: [u32; 4], x: u32) -> String {
    let [a, b, add, out] = ids;
    program(&format!(
        r#"<FBD>
          <comment localId="900" height="5" width="5"><position x="1" y="1"/><content><xhtml:p>Adds a and b.</xhtml:p></content></comment>
          <outVariable localId="{out}" executionOrderId="2"><position x="{x}" y="3"/><connectionPointIn><connection refLocalId="{add}" formalParameter="OUT"><position x="1" y="2"/><position x="3" y="4"/></connection></connectionPointIn><expression>c</expression></outVariable>
          <inVariable localId="{a}"><position x="{x}" y="1"/><connectionPointOut/><expression>a</expression></inVariable>
          <inVariable localId="{b}" negated="true"><position x="{x}" y="2"/><connectionPointOut/><expression>b</expression></inVariable>
          <block localId="{add}" typeName="ADD" executionOrderId="1" height="40" width="30"><position x="{x}" y="1"/>
            <inputVariables>
              <variable formalParameter="IN1"><connectionPointIn><relPosition x="0" y="5"/><connection refLocalId="{a}"/></connectionPointIn></variable>
              <variable formalParameter="IN2" negated="true"><connectionPointIn><connection refLocalId="{b}"/></connectionPointIn></variable>
            </inputVariables><inOutVariables/>
            <outputVariables><variable formalParameter="OUT"><connectionPointOut/></variable></outputVariables>
          </block>
        </FBD>"#
    ))
}

#[test]
fn a_function_block_diagram_is_an_opaque_netlist() {
    let project = read_str(&fbd([1, 2, 3, 4], 10));
    let routine = routine(&project, "P", "P");
    assert_eq!(routine.language, Language::FunctionBlock);
    let RoutineBody::Opaque(block) = &routine.body else {
        panic!("expected an opaque body")
    };
    assert_eq!(block.kind, "FBD");
    assert_eq!(block.reason, OpaqueReason::Unsupported);
    assert_eq!(
        block.text,
        "n1 inVariable a\nn2 inVariable{negated=true} b\nn3 block{order=1} ADD\n  in IN1 <- n1\n  in IN2{negated=true} <- n2\n  out OUT\nn4 outVariable{order=2} c <- n3.\"OUT\""
    );
    assert_eq!(routine.description.as_deref(), Some("Adds a and b."));
    assert_eq!(codes(&project), vec!["opaque-fbd"]);
    assert_eq!(project.diagnostics[0].severity, Severity::Warning);

    // Other ids and another place on the sheet: the same text.
    let moved = read_str(&fbd([70, 60, 50, 40], 444));
    assert_eq!(project.fingerprint(), moved.fingerprint());
    // Another execution order is another program.
    let reordered = read_str(
        &fbd([1, 2, 3, 4], 10).replace(r#"executionOrderId="1""#, r#"executionOrderId="5""#),
    );
    assert_ne!(project.fingerprint(), reordered.fingerprint());
}

#[test]
fn a_sequential_function_chart_is_an_opaque_outline() {
    let sfc = |first: u32, x: u32| {
        program(&format!(
            r#"<SFC>
              <step localId="{first}" name="Init" initialStep="true" height="20" width="40"><position x="{x}" y="0"/><connectionPointOut formalParameter=""><relPosition x="1" y="1"/></connectionPointOut></step>
              <transition localId="{}" height="2" width="20"><position x="{x}" y="40"/><connectionPointIn><connection refLocalId="{first}"/></connectionPointIn><connectionPointOut/><condition><inline name=""><ST><xhtml:p><![CDATA[Start AND
  NOT Stop]]></xhtml:p></ST></inline></condition></transition>
            </SFC>"#,
            first + 1
        ))
    };
    let project = read_str(&sfc(1, 0));
    let routine = routine(&project, "P", "P");
    assert_eq!(routine.language, Language::SequentialChart);
    let RoutineBody::Opaque(block) = &routine.body else {
        panic!("expected an opaque body")
    };
    assert_eq!(block.kind, "SFC");
    assert_eq!(
        block.text,
        "step id=n1 initialStep=\"true\" name=\"Init\"\n  connectionPointOut formalParameter=\"\"\ntransition id=n2\n  connectionPointIn\n    connection ref=n1\n  connectionPointOut\n  condition\n    inline name=\"\"\n      ST\n        p\n          | Start AND\n          |   NOT Stop"
    );
    assert_eq!(codes(&project), vec!["opaque-sfc"]);
    assert_eq!(project.fingerprint(), read_str(&sfc(500, 77)).fingerprint());
}

#[test]
fn empty_graphical_bodies_are_empty_routines() {
    for (body, language) in [
        ("<FBD/>", Language::FunctionBlock),
        ("<SFC/>", Language::SequentialChart),
        ("<LD/>", Language::Ladder),
    ] {
        let project = read_str(&program(body));
        let routine = routine(&project, "P", "P");
        assert_eq!(routine.language, language);
        assert!(routine.rungs().is_empty());
        assert!(!matches!(routine.body, RoutineBody::Opaque(_)));
        assert!(project.diagnostics.is_empty());
    }
}

#[test]
fn a_body_in_no_standard_language_is_kept_and_reported() {
    let project = read_str(&program(r#"<CFC version="2"><node id="7">x</node></CFC>"#));
    let routine = routine(&project, "P", "P");
    assert_eq!(routine.language, Language::Other("CFC".into()));
    let RoutineBody::Opaque(block) = &routine.body else {
        panic!("expected an opaque body")
    };
    assert_eq!(block.reason, OpaqueReason::Unrecognised);
    assert_eq!(block.text, "CFC version=\"2\"\n  node id=\"7\"\n    | x");
    assert_eq!(codes(&project), vec!["opaque-body"]);

    let project = read_str(&program(
        r#"<addData><data name="urn:vendor:chart" handleUnknown="implementation"><chart xmlns=""/></data></addData>"#,
    ));
    assert_eq!(codes(&project), vec!["body-empty", "vendor-data"]);
}

#[test]
fn standard_objects_inside_vendor_data_are_read() {
    let instances = r#"<configurations><configuration name="Device"><resource name="Application">
        <addData>
          <data name="urn:vendor:pou" handleUnknown="implementation">
            <pou name="Nested" pouType="program"><body><ST><xhtml xmlns="http://www.w3.org/1999/xhtml">x := 1;</xhtml></ST></body></pou>
          </data>
          <data name="urn:vendor:globalvars" handleUnknown="implementation">
            <globalVars name="GVL"><variable name="g"><type><INT/></type></variable></globalVars>
          </data>
        </addData>
      </resource></configuration></configurations>"#;
    let project = read_str(&project_in(NS_0200, "<dataTypes/><pous/>", instances));
    assert_eq!(routine(&project, "Nested", "Nested").lines(), ["x := 1;"]);
    let gvl = project
        .controller
        .programs
        .iter()
        .find(|p| p.name == "GVL")
        .unwrap();
    assert_eq!(gvl.tags[0].name, "g");
    assert_eq!(gvl.folder.as_deref(), Some("Device/Application"));
    assert_eq!(
        codes(&project),
        vec!["vendor-nested-objects", "vendor-data", "vendor-data"]
    );
    assert_eq!(project.diagnostics[0].severity, Severity::Info);
    assert!(project.diagnostics[0]
        .message
        .starts_with("1 POUs, 0 data types and 1 global variable lists"));
}

#[test]
fn many_kinds_of_vendor_data_are_summarised() {
    let data: String = (0..25)
        .map(|i| {
            format!(r#"<data name="urn:kind:{i:02}" handleUnknown="discard"><x xmlns=""/></data>"#)
        })
        .collect();
    let xml = project("<dataTypes/><pous/>").replace(
        "</project>",
        &format!("<addData>{data}</addData></project>"),
    );
    let project = read_str(&xml);
    assert_eq!(project.diagnostics.len(), 21);
    assert!(project.diagnostics[20].message.contains("5 more kinds"));
}

#[test]
fn both_namespaces_read_the_same_and_others_are_flagged() {
    let body = r#"<dataTypes/><pous><pou name="P" pouType="program"><body><ST><xhtml:p>a := 1;</xhtml:p></ST></body></pou></pous>"#;
    let v200 = read_str(&project_in(NS_0200, body, "<configurations/>"));
    let v201 = read_str(&project_in(NS_0201, body, "<configurations/>"));
    assert_eq!(v200.fingerprint(), v201.fingerprint());
    assert!(v200.diagnostics.is_empty() && v201.diagnostics.is_empty());
    assert_eq!(v200.source.schema_version.as_deref(), Some("tc6_0200"));

    let later = read_str(&project_in(
        "http://www.plcopen.org/xml/tc6_0300",
        body,
        "<configurations/>",
    ));
    assert_eq!(codes(&later), vec!["untested-version"]);
    assert_eq!(later.fingerprint(), v201.fingerprint());
}

#[test]
fn codesys_methods_actions_interfaces_and_charts_in_vendor_data_are_read() {
    const D: &str = "http://www.3s-software.com/plcopenxml/";
    let st = |text: &str| {
        format!(
            r#"<body><ST><xhtml xmlns="http://www.w3.org/1999/xhtml">{text}</xhtml></ST></body>"#
        )
    };
    let pous = format!(
        r#"<dataTypes/><pous>
        <pou name="FB_Valve" pouType="functionBlock">
          <interface><inputVars><variable name="open"><type><BOOL/></type></variable></inputVars></interface>
          {body}
          <addData>
            <data name="{D}method" handleUnknown="implementation">
              <Method name="Reset" ObjectId="0">
                <interface><returnType><BOOL/></returnType>
                  <addData><data name="{D}interfaceasplaintext" handleUnknown="implementation">
                    <InterfaceAsPlainText><xhtml xmlns="http://www.w3.org/1999/xhtml">METHOD Reset : BOOL</xhtml></InterfaceAsPlainText>
                  </data></addData>
                </interface>
                {method}
              </Method>
            </data>
            <data name="{D}action" handleUnknown="implementation"><action name="Close">{action}</action></data>
            <data name="{D}property" handleUnknown="implementation"><Property name="State"/></data>
          </addData>
        </pou>
        <pou name="Chart" pouType="program">
          <body><ST><xhtml xmlns="http://www.w3.org/1999/xhtml"/></ST>
            <addData><data name="{D}cfc" handleUnknown="implementation"><CFC><inVariable localId="2"><expression>a</expression></inVariable></CFC></data></addData>
          </body>
        </pou></pous>"#,
        body = st("open := FALSE;"),
        method = st("Reset := TRUE;"),
        action = st("open := FALSE;"),
    );
    let instances = format!(
        r#"<configurations><configuration name="Device"><resource name="Application">
          <task name="Main" interval="PT0.02S" priority="1"><pouInstance name="Chart" typeName=""><documentation><xhtml xmlns="http://www.w3.org/1999/xhtml"/></documentation></pouInstance></task>
          <addData><data name="{D}interface" handleUnknown="implementation">
            <Interface name="I_Valve" ObjectId="0"><Methods><Method name="Reset" ObjectId="0"><interface><returnType><BOOL/></returnType></interface></Method></Methods></Interface>
          </data></addData>
        </resource></configuration></configurations>"#
    );
    let project = read_str(&project_in(NS_0200, &pous, &instances));

    let valve = project
        .controller
        .programs
        .iter()
        .find(|p| p.name == "FB_Valve")
        .unwrap();
    let names: Vec<(&str, &RoutineKind)> = valve
        .routines
        .iter()
        .map(|r| (r.name.as_str(), &r.kind))
        .collect();
    assert_eq!(
        names,
        vec![
            ("FB_Valve", &RoutineKind::Routine),
            ("Reset", &RoutineKind::Method),
            ("Close", &RoutineKind::Action)
        ]
    );
    assert_eq!(
        routine(&project, "FB_Valve", "Reset").lines(),
        ["Reset := TRUE;"]
    );
    assert_eq!(
        routine(&project, "FB_Valve", "Reset")
            .declaration
            .as_deref(),
        Some("METHOD Reset : BOOL")
    );

    let chart = routine(&project, "Chart", "Chart");
    assert_eq!(chart.language, Language::Other("CFC".into()));
    let RoutineBody::Opaque(block) = &chart.body else {
        panic!("expected an opaque body")
    };
    assert_eq!(block.reason, OpaqueReason::Unsupported);

    let interface = project
        .controller
        .programs
        .iter()
        .find(|p| p.name == "I_Valve")
        .unwrap();
    assert_eq!(interface.kind, ProgramKind::Interface);
    assert_eq!(interface.folder.as_deref(), Some("Device/Application"));
    assert_eq!(interface.routines.len(), 1);
    assert_eq!(interface.routines[0].body, RoutineBody::Empty);

    // The program a task calls is in `name`; CODESYS leaves `typeName` empty.
    assert_eq!(project.controller.tasks[0].programs, vec!["Chart"]);
    // A property is still vendor data this reader does not read, and says so.
    assert_eq!(codes(&project), vec!["opaque-cfc", "vendor-data"]);
    assert!(project.diagnostics[1].message.contains("property"));
}

#[test]
fn a_codesys_list_with_constant_and_plain_sections_is_read_once() {
    const D: &str = "http://www.3s-software.com/plcopenxml/";
    let var = |name: &str| format!(r#"<variable name="{name}"><type><INT/></type></variable>"#);
    let instances = format!(
        r#"<configurations><configuration name="Device"><resource name="Application">
          <globalVars name="GVL" constant="true">{a}{b}
            <addData><data name="{D}mixedattrsvarlist" handleUnknown="implementation"><MixedAttrsVarList>
              <globalVars name="GVL" constant="true">{a}</globalVars>
              <globalVars name="GVL">{b}</globalVars>
            </MixedAttrsVarList></data></addData>
          </globalVars>
        </resource></configuration>
        <configuration name="Other"><resource name="Application"><globalVars name="GVL">{a}</globalVars></resource></configuration>
        </configurations>"#,
        a = var("limit"),
        b = var("count"),
    );
    let project = read_str(&project_in(NS_0200, "<dataTypes/><pous/>", &instances));
    let lists: Vec<_> = project
        .controller
        .programs
        .iter()
        .filter(|p| p.name == "GVL")
        .collect();
    assert_eq!(lists.len(), 2, "one list per device");
    assert_eq!(lists[0].folder.as_deref(), Some("Device/Application"));
    let tags: Vec<(&str, bool)> = lists[0]
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.constant))
        .collect();
    assert_eq!(tags, vec![("limit", true), ("count", false)]);
    assert_eq!(lists[1].tags.len(), 1);
    assert!(project.diagnostics.is_empty(), "{:?}", project.diagnostics);
}
