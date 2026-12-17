//! Turns an L5X document into the neutral model.
//!
//! What is read and what is left out:
//!
//! * Kept: rung text, structured text lines, charts as normalised text, rung
//!   types, tasks and their schedules, program and controller settings that
//!   change behaviour, tag declarations, data types, Add-On Instruction
//!   definitions, the module tree, safety marking, descriptions and comments.
//! * Left out and counted: tag values (except constants and Add-On
//!   Instruction defaults, which are part of the program) and timestamps.
//! * Left out: who exported the file and from which workstation, the path to
//!   the controller, trends and watch lists, lock state and passwords.
//!
//! Settings go into `config` maps only from fixed lists of attribute names.
//! An attribute this reader does not know is not copied anywhere: it might be
//! a timestamp or a counter, and everything in a `config` map is part of the
//! fingerprint.

use crate::instructions::{AddOnSignatures, Known, LogixInstructions};
use crate::neutral::{parse_rung_with, RungTextError};
use crate::opaque::{chart_text, decorated_text, encoded_identity, subtree_text};
use crate::presets;
use crate::xmlutil::{
    attr, attr_nonempty, child, children, description, documentation, elements, flag, text_of,
};
use crate::NAME;
use rung_model::reader::{ReadError, ReadOptions};
use rung_model::{
    AddOn, Config, Convention, DataType, DataTypeKind, DateKind, Diagnostic, ExportKind, FileDate,
    Language, Location, Module, OpaqueBlock, OpaqueReason, Program, ProgramKind, Project, Routine,
    RoutineBody, Rung, RungContent, SourceFormat, Tag, TagKind, TagUsage, Task, TaskKind,
};
use rung_safe::xml::roxmltree::Node;
use rung_safe::xml::XmlLimits;
use rung_safe::SafeError;
use std::collections::{BTreeMap, BTreeSet};

/// The newest Logix Designer version this reader knows.
const NEWEST_KNOWN_MAJOR: u32 = 38;

/// Attributes that hold a date or time. They never reach a `config` map;
/// they are counted in `source.omitted.timestamps`, and the three that date
/// the project as a whole are shown in `source.dates`.
const TIMESTAMP_ATTRIBUTES: &[&str] = &[
    "ExportDate",
    "ProjectCreationDate",
    "LastModifiedDate",
    "CreatedDate",
    "EditedDate",
    "Timestamp",
    "SignatureTimestamp",
    "SafetySignatureTimestamp",
];

/// Root attributes shown with the file and never compared.
const ROOT_PROPERTIES: &[&str] = &[
    "TargetName",
    "TargetType",
    "TargetCount",
    "ContainsContext",
    "Owner",
    "ExportDate",
    "ExportOptions",
];

/// Controller attributes that say which controller or workstation the file
/// came from. Shown, never compared.
const CONTROLLER_PROPERTIES: &[&str] = &[
    "ProjectCreationDate",
    "LastModifiedDate",
    "ProjectSN",
    "CommPath",
    "CommDriver",
    "MatchProjectToController",
    "DataExchangeId",
];

/// Controller attributes that change how the program runs.
const CONTROLLER_CONFIG: &[&str] = &[
    "TimeSlice",
    "ShareUnusedTimeSlice",
    "PowerLossProgram",
    "MajorFaultProgram",
    "SFCExecutionControl",
    "SFCRestartPosition",
    "SFCLastScan",
    "InhibitAutomaticFirmwareUpdate",
    "CanUseRPIFromProducer",
    "PassThroughConfiguration",
    "DownloadProjectDocumentationAndExtendedProperties",
    "DownloadCustomProperties",
    "DownloadProjectCustomProperties",
    "EtherNetIPMode",
    "ReportMinorOverflow",
    "AutoDiagsEnabled",
    "WebServerEnabled",
];

const SAFETY_INFO_CONFIG: &[&str] = &[
    "ConfigureSafetyIOAlways",
    "SignatureRunModeProtect",
    "SafetyEnabled",
];
const MODULE_CONFIG: &[&str] = &[
    "Vendor",
    "ProductType",
    "ProductCode",
    "ParentModPortId",
    "MajorFault",
];
const ADD_ON_CONFIG: &[&str] = &["ExecutePrescan", "ExecutePostscan", "ExecuteEnableInFalse"];
const MEMBER_CONFIG: &[&str] = &["Hidden", "Target", "BitNumber"];
const PARAMETER_CONFIG: &[&str] = &["Required", "Visible"];

/// How a produced or consumed tag is shared, from its `ProduceInfo` or
/// `ConsumeInfo` element. `MaxObservedNetworkDelay` of a safety connection is
/// not here: it is what the controller measured, not what was set.
const SHARING_CONFIG: &[&str] = &[
    "Producer",
    "RemoteTag",
    "RemoteInstance",
    "RPI",
    "Unicast",
    "TimeoutMultiplier",
    "NetworkDelayMultiplier",
    "ReactionTimeLimit",
    "ProduceCount",
    "ProgrammaticallySend",
    "ProgrammaticallySendEventTrigger",
    "ProgrammaticallyReceive",
    "UnicastPermitted",
    "MinimumRPI",
    "MaximumRPI",
    "DefaultRPI",
    "PLCMappingFile",
    "PLCdataType",
];

/// Where a tag declaration sits, which decides what its data means.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TagScope {
    /// Controller or program tag: its data is whatever it held when the file
    /// was saved.
    Runtime,
    /// Add-On Instruction parameter: its data is the declared default.
    Parameter,
    /// Add-On Instruction local tag: its data is the declared default.
    Local,
}

/// Reads one L5X file.
pub(crate) fn read(bytes: &[u8], options: &ReadOptions) -> Result<Project, ReadError> {
    let limits = XmlLimits::for_file(options.max_file_bytes);
    let text = rung_safe::xml::decode(bytes, &limits).map_err(safe_error)?;
    if text.trim().is_empty() {
        return Err(ReadError::malformed(NAME, "the file is empty"));
    }
    let document = rung_safe::xml::parse(&text, &limits).map_err(safe_error)?;
    let root = document.root_element();
    if root.tag_name().name() != "RSLogix5000Content" {
        return Err(ReadError::malformed(
            NAME,
            format!(
                "the outermost element is {}, and an L5X file starts with RSLogix5000Content",
                root.tag_name().name()
            ),
        ));
    }
    let Some(controller) = child(root, "Controller") else {
        return Err(ReadError::malformed(
            NAME,
            "there is no Controller element in the file",
        ));
    };

    let mut reader = L5x {
        project: Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, ""),
        table: LogixInstructions::new(),
        add_ons: AddOnSignatures::new(),
        unknown_instructions: BTreeSet::new(),
        forced_tags: 0,
        tags_with_presets_left_out: 0,
    };
    reader.source(root);
    reader.count_timestamps(root);
    reader.collect_add_on_signatures(controller);
    reader.controller(controller);
    reader.project.source.dates = file_dates(root, controller);
    presets::show(&mut reader.project);
    reader.closing_diagnostics();
    Ok(reader.project)
}

/// The dates the file states about the project as a whole, in the order
/// created, changed, exported. Logix Designer writes each as the clock time
/// of the workstation that exported the file, with no zone. A partial
/// export has `ExportDate` and, as a rule, no controller dates.
fn file_dates(root: Node<'_, '_>, controller: Node<'_, '_>) -> Vec<FileDate> {
    [
        (
            DateKind::Created,
            "Controller ProjectCreationDate",
            attr_nonempty(controller, "ProjectCreationDate"),
        ),
        (
            DateKind::Modified,
            "Controller LastModifiedDate",
            attr_nonempty(controller, "LastModifiedDate"),
        ),
        (
            DateKind::Exported,
            "RSLogix5000Content ExportDate",
            attr_nonempty(root, "ExportDate"),
        ),
    ]
    .into_iter()
    .filter_map(|(kind, name, written)| Some(FileDate::new(kind, name, written?)))
    .collect()
}

fn safe_error(error: SafeError) -> ReadError {
    match error {
        SafeError::TooLarge { .. } => ReadError::TooLarge {
            message: error.to_string(),
        },
        SafeError::Xml { .. } | SafeError::Encoding { .. } => {
            ReadError::malformed(NAME, error.to_string())
        }
        other => ReadError::refused(NAME, other.to_string()),
    }
}

struct L5x {
    project: Project,
    table: LogixInstructions,
    add_ons: AddOnSignatures,
    /// Mnemonics that are neither in the table nor defined in the file.
    unknown_instructions: BTreeSet<String>,
    /// Tags that carry force data.
    forced_tags: u64,
    /// Tags whose value held more timer and counter presets than are kept.
    tags_with_presets_left_out: u64,
}

/// The routines of one program or Add-On Instruction, as they are read.
struct Owner<'a> {
    name: &'a str,
    safety: bool,
}

impl L5x {
    fn warn(&mut self, code: &str, location: Location, message: String) {
        self.project
            .diagnose(Diagnostic::warning(code, location, message));
    }

    fn info(&mut self, code: &str, location: Location, message: String) {
        self.project
            .diagnose(Diagnostic::info(code, location, message));
    }

    // ----- file level -------------------------------------------------------

    fn source(&mut self, root: Node<'_, '_>) {
        let target_type = root.attribute("TargetType").unwrap_or("");
        let contains_context = flag(root, "ContainsContext");
        let full = !contains_context && (target_type.is_empty() || target_type == "Controller");

        let source = &mut self.project.source;
        source.software = Some("Logix Designer".to_string());
        source.software_version = attr_nonempty(root, "SoftwareRevision");
        source.schema_version = attr_nonempty(root, "SchemaRevision");
        for name in ROOT_PROPERTIES {
            if let Some(value) = root.attribute(*name) {
                source
                    .properties
                    .insert((*name).to_string(), value.to_string());
            }
        }
        if !full {
            let kind = if target_type.is_empty() {
                "Unknown"
            } else {
                target_type
            };
            source.export = ExportKind::Partial(kind.to_string());
            let target = root
                .attribute("TargetName")
                .map(|n| format!(" {n}"))
                .unwrap_or_default();
            self.info(
                "partial-export",
                Location::project(),
                format!(
                    "This file is a partial export ({kind}{target}), not a whole controller. Tags, data types and other items around the exported part are copies for context and may be incomplete."
                ),
            );
        }

        let major = root
            .attribute("SoftwareRevision")
            .and_then(|v| v.split('.').next())
            .and_then(|v| v.trim().parse::<u32>().ok());
        if let Some(major) = major.filter(|m| *m > NEWEST_KNOWN_MAJOR) {
            self.warn(
                "untested-version",
                Location::project(),
                format!(
                    "This file was written by Logix Designer version {major}. That version is outside what this reader knows, so treat what is shown as best-effort."
                ),
            );
        }
    }

    fn count_timestamps(&mut self, root: Node<'_, '_>) {
        let mut count: u64 = 0;
        for node in root.descendants().filter(Node::is_element) {
            for attribute in node.attributes() {
                if TIMESTAMP_ATTRIBUTES.contains(&attribute.name()) {
                    count = count.saturating_add(1);
                }
            }
        }
        self.project.source.omitted.timestamps = count;
    }

    /// Add-On Instruction calls on rungs are recognised by name, so the names
    /// and required parameters are collected before any rung is read.
    fn collect_add_on_signatures(&mut self, controller: Node<'_, '_>) {
        let Some(definitions) = child(controller, "AddOnInstructionDefinitions") else {
            return;
        };
        for node in elements(definitions) {
            let Some(name) = node.attribute("Name") else {
                continue;
            };
            if is_add_on_definition(node) {
                let required = child(node, "Parameters")
                    .map(|parameters| {
                        children(parameters, "Parameter")
                            .filter(|p| flag(*p, "Required"))
                            .map(|p| {
                                (
                                    attr(p, "Name").unwrap_or_default(),
                                    usage(p.attribute("Usage")),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.add_ons.define(name, required);
            } else if is_encoded(node, "AddOnInstructionDefinition") {
                self.add_ons.define_closed(name);
            }
        }
    }

    fn closing_diagnostics(&mut self) {
        if self.forced_tags > 0 {
            let count = self.forced_tags;
            self.warn(
                "forces-present",
                Location::project(),
                format!(
                    "{count} tag(s) carry force data. Forces change what the machine does but are not part of the program, so they are not read or compared."
                ),
            );
        }
        if self.tags_with_presets_left_out > 0 {
            let count = self.tags_with_presets_left_out;
            self.warn(
                "presets-left-out",
                Location::project(),
                format!(
                    "{count} tag(s) hold more timer and counter presets than this reader keeps for one tag. The presets past the first ones are not shown on rungs and a change to them is not compared."
                ),
            );
        }
        if !self.unknown_instructions.is_empty() {
            let count = self.unknown_instructions.len();
            let mut names: Vec<&str> = self
                .unknown_instructions
                .iter()
                .take(20)
                .map(String::as_str)
                .collect();
            if count > names.len() {
                names.push("...");
            }
            let list = names.join(", ");
            self.info(
                "instruction-unknown",
                Location::project(),
                format!(
                    "{count} instruction name(s) are not in Rung's table and are not Add-On Instructions defined in this file. They are drawn as plain boxes with their operands as written: {list}."
                ),
            );
        }
    }

    // ----- controller -------------------------------------------------------

    fn controller(&mut self, node: Node<'_, '_>) {
        for name in CONTROLLER_PROPERTIES {
            if let Some(value) = node.attribute(*name) {
                self.project
                    .source
                    .properties
                    .insert((*name).to_string(), value.to_string());
            }
        }

        let mut config = Config::new();
        copy_attributes(node, CONTROLLER_CONFIG, "", &mut config);
        if let Some(security) = child(node, "Security") {
            copy_attributes(security, &["ChangesToDetect"], "Security.", &mut config);
        }
        let mut safety_signature = None;
        if let Some(safety) = child(node, "SafetyInfo") {
            copy_attributes(safety, SAFETY_INFO_CONFIG, "SafetyInfo.", &mut config);
            if let Some(map) = child(safety, "SafetyTagMap").and_then(documentation) {
                config.insert("SafetyInfo.SafetyTagMap".to_string(), map);
            }
            // "B3CC8FA3 - ... - 36CBACCC, 02/23/2023, 02:41:57.402 PM": the
            // signature is kept, the date and time after it are not.
            if let Some(signature) = safety.attribute("SafetySignature") {
                let (value, date) = match signature.split_once(',') {
                    Some((value, _)) => (value, true),
                    None => (signature, false),
                };
                if date {
                    let omitted = &mut self.project.source.omitted;
                    omitted.timestamps = omitted.timestamps.saturating_add(1);
                }
                if !value.trim().is_empty() {
                    safety_signature = Some(value.trim().to_string());
                }
            }
        }

        let data_types = child(node, "DataTypes")
            .map(|list| children(list, "DataType").map(data_type).collect())
            .unwrap_or_default();
        let modules = child(node, "Modules")
            .map(|list| children(list, "Module").map(|m| self.module(m)).collect())
            .unwrap_or_default();
        let add_ons = child(node, "AddOnInstructionDefinitions")
            .map(|list| self.add_on_definitions(list))
            .unwrap_or_default();
        let tags = child(node, "Tags")
            .map(|list| self.tags(list, "Tag", TagScope::Runtime))
            .unwrap_or_default();
        let mut programs: Vec<Program> = child(node, "Programs")
            .map(|list| children(list, "Program").map(|p| self.program(p)).collect())
            .unwrap_or_default();
        set_program_folders(&mut programs);
        let tasks = child(node, "Tasks")
            .map(|list| children(list, "Task").map(task).collect())
            .unwrap_or_default();

        let controller = &mut self.project.controller;
        controller.name = attr(node, "Name").unwrap_or_default();
        controller.description = description(node);
        controller.processor = attr_nonempty(node, "ProcessorType");
        controller.revision = revision(node.attribute("MajorRev"), node.attribute("MinorRev"));
        controller.safety_signature = safety_signature;
        controller.config = config;
        controller.data_types = data_types;
        controller.modules = modules;
        controller.add_ons = add_ons;
        controller.tags = tags;
        controller.programs = programs;
        controller.tasks = tasks;
    }

    fn module(&mut self, node: Node<'_, '_>) -> Module {
        let mut config = Config::new();
        copy_attributes(node, MODULE_CONFIG, "", &mut config);
        if let Some(key) = child(node, "EKey") {
            copy_attributes(key, &["State"], "EKey.", &mut config);
        }
        // Module configuration, input and output tags hold data too. It is
        // not read; say how much was passed over.
        let with_data = node
            .descendants()
            .filter(|n| n.is_element())
            .filter(|n| matches!(n.tag_name().name(), "ConfigTag" | "InputTag" | "OutputTag"))
            .filter(|n| child(*n, "Data").is_some())
            .count();
        self.skip_values(with_data);
        Module {
            name: attr(node, "Name").unwrap_or_default(),
            catalog_number: attr_nonempty(node, "CatalogNumber"),
            revision: revision(node.attribute("Major"), node.attribute("Minor")),
            parent: attr_nonempty(node, "ParentModule"),
            inhibited: flag(node, "Inhibited"),
            description: description(node),
            config,
        }
    }

    fn skip_values(&mut self, count: usize) {
        let omitted = &mut self.project.source.omitted;
        omitted.tag_values = omitted
            .tag_values
            .saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
    }

    // ----- tags -------------------------------------------------------------

    fn tags(&mut self, list: Node<'_, '_>, element: &str, scope: TagScope) -> Vec<Tag> {
        let nodes: Vec<Node<'_, '_>> = children(list, element).collect();
        nodes
            .into_iter()
            .map(|node| self.tag(node, scope))
            .collect()
    }

    fn tag(&mut self, node: Node<'_, '_>, scope: TagScope) -> Tag {
        let mut tag = Tag::new(
            attr(node, "Name").unwrap_or_default(),
            attr(node, "DataType").unwrap_or_default(),
        );
        tag.dimensions = attr_nonempty(node, "Dimensions").filter(|d| d != "0");
        tag.description = description(node);
        tag.usage = match (node.attribute("Usage"), scope) {
            (Some(written), _) => usage(Some(written)),
            (None, TagScope::Local) => TagUsage::Local,
            (None, _) => TagUsage::Unspecified,
        };
        tag.kind = match node.attribute("TagType") {
            None | Some("Base") => TagKind::Base,
            Some("Alias") => TagKind::Alias,
            Some("Produced") => TagKind::Produced,
            Some("Consumed") => TagKind::Consumed,
            Some(other) => TagKind::Other(other.to_string()),
        };
        tag.alias_for = attr_nonempty(node, "AliasFor");
        tag.constant = flag(node, "Constant");
        tag.safety = node.attribute("Class") == Some("Safety");
        tag.external_access = attr_nonempty(node, "ExternalAccess");
        if let Some(comments) = child(node, "Comments") {
            for comment in children(comments, "Comment") {
                if let Some(text) = documentation(comment) {
                    tag.comments
                        .push((attr(comment, "Operand").unwrap_or_default(), text));
                }
            }
        }
        if scope == TagScope::Parameter {
            copy_attributes(node, PARAMETER_CONFIG, "", &mut tag.config);
        }
        for info in ["ConsumeInfo", "ProduceInfo"] {
            if let Some(element) = child(node, info) {
                copy_attributes(
                    element,
                    SHARING_CONFIG,
                    &format!("{info}."),
                    &mut tag.config,
                );
            }
        }

        // A value is part of the program only when nothing can change it at
        // run time: a constant tag, or a default in an Add-On Instruction
        // definition. Every other value is what the tag happened to hold.
        let data_element = if scope == TagScope::Runtime {
            "Data"
        } else {
            "DefaultData"
        };
        let data: Vec<Node<'_, '_>> = children(node, data_element).collect();
        if !data.is_empty() {
            if scope != TagScope::Runtime || tag.constant {
                tag.initial_value = value_text(&data);
            } else {
                // Timer and counter presets are what the editor draws in the
                // box; the rest of the value is left out.
                if let Some(decorated) = data
                    .iter()
                    .find(|d| d.attribute("Format") == Some("Decorated"))
                {
                    let presets = presets::read(*decorated);
                    for (key, value) in presets.found {
                        tag.config.insert(key, value);
                    }
                    if presets.cut_short {
                        self.tags_with_presets_left_out =
                            self.tags_with_presets_left_out.saturating_add(1);
                    }
                }
                self.skip_values(1);
            }
        }
        if child(node, "ForceData").is_some() {
            self.forced_tags = self.forced_tags.saturating_add(1);
        }
        tag
    }

    // ----- Add-On Instructions ---------------------------------------------

    fn add_on_definitions(&mut self, list: Node<'_, '_>) -> Vec<AddOn> {
        let mut out = Vec::new();
        for node in elements(list) {
            if is_add_on_definition(node) {
                out.push(self.add_on(node));
            } else if is_encoded(node, "AddOnInstructionDefinition") {
                out.push(self.encoded_add_on(node));
            }
        }
        out
    }

    fn add_on(&mut self, node: Node<'_, '_>) -> AddOn {
        let name = attr(node, "Name").unwrap_or_default();
        let safety = node.attribute("Class") == Some("Safety");
        let mut add_on = AddOn {
            name: name.clone(),
            description: description(node),
            revision: attr_nonempty(node, "Revision"),
            vendor: attr_nonempty(node, "Vendor"),
            safety,
            signature: attr_nonempty(node, "SignatureID"),
            ..AddOn::default()
        };
        copy_attributes(node, ADD_ON_CONFIG, "", &mut add_on.config);
        if node.tag_name().name() != "AddOnInstructionDefinition" {
            self.info(
                "aoi-element-name",
                Location::program(name.clone()),
                format!(
                    "Add-On Instruction {name} is written in an element named {}, where Logix Designer writes AddOnInstructionDefinition. It was read the same way; the file was probably not written by Logix Designer.",
                    node.tag_name().name()
                ),
            );
        }
        if let Some(parameters) = child(node, "Parameters") {
            add_on.parameters = self.tags(parameters, "Parameter", TagScope::Parameter);
        }
        if let Some(locals) = child(node, "LocalTags") {
            add_on.local_tags = self.tags(locals, "LocalTag", TagScope::Local);
        }
        let owner = Owner {
            name: &name,
            safety,
        };
        if let Some(routines) = child(node, "Routines") {
            add_on.routines = self.routines(routines, &owner);
        }
        // Licence-based protection keeps the definition element and encrypts
        // what is inside it.
        if let Some(encrypted) = encrypted_child(node) {
            add_on.protected = true;
            add_on.config.insert(
                "protected_identity".to_string(),
                encoded_identity(encrypted),
            );
            self.protected_add_on_diagnostic(&name, add_on.signature.is_some());
        }
        add_on
    }

    fn encoded_add_on(&mut self, node: Node<'_, '_>) -> AddOn {
        let name = attr(node, "Name").unwrap_or_default();
        let signature = attr_nonempty(node, "SignatureID");
        let mut add_on = AddOn {
            name: name.clone(),
            description: description(node),
            safety: node.attribute("Class") == Some("Safety"),
            protected: true,
            signature: signature.clone(),
            ..AddOn::default()
        };
        // A sealed instruction's signature id is Rockwell's own fingerprint of
        // its configuration; it is the better identity when there is one.
        let identity = match &signature {
            Some(id) => format!("SignatureID:{id}"),
            None => encoded_identity(node),
        };
        add_on
            .config
            .insert("protected_identity".to_string(), identity);
        self.protected_add_on_diagnostic(&name, signature.is_some());
        add_on
    }

    fn protected_add_on_diagnostic(&mut self, name: &str, sealed: bool) {
        let compared = if sealed {
            "It is compared by its signature id."
        } else {
            "It is compared by a hash of the encoded text; Rockwell does not say whether two exports of unchanged content give the same text, so it may show as changed when it is not."
        };
        self.warn(
            "protected-aoi",
            Location::program(name),
            format!("Add-On Instruction {name} is source-protected. Rung does not open protected content, so its logic is not shown. {compared}"),
        );
    }

    // ----- programs and tasks ----------------------------------------------

    fn program(&mut self, node: Node<'_, '_>) -> Program {
        let name = attr(node, "Name").unwrap_or_default();
        let safety = node.attribute("Class") == Some("Safety");
        let mut program = Program::new(name.clone());
        program.description = description(node);
        program.kind = match node.attribute("Type") {
            None | Some("Normal") => ProgramKind::Program,
            Some("EquipmentPhase") => ProgramKind::EquipmentPhase,
            Some("Sequence") => ProgramKind::Sequence,
            Some(other) => ProgramKind::Other(other.to_string()),
        };
        program.safety = safety;
        program.disabled = flag(node, "Disabled");
        program.main_routine = attr_nonempty(node, "MainRoutineName");
        program.fault_routine = attr_nonempty(node, "FaultRoutineName");
        program.signature = attr_nonempty(node, "SafetySignature");
        copy_attributes(node, &["UseAsFolder"], "", &mut program.config);
        if let Some(list) = child(node, "ChildPrograms") {
            program.children = children(list, "ChildProgram")
                .filter_map(|c| attr(c, "Name"))
                .collect();
        }
        if let Some(list) = child(node, "Tags") {
            program.tags = self.tags(list, "Tag", TagScope::Runtime);
        }
        let owner = Owner {
            name: &name,
            safety,
        };
        if let Some(list) = child(node, "Routines") {
            program.routines = self.routines(list, &owner);
        }
        if flag(node, "TestEdits") {
            self.warn(
                "online-edits",
                Location::program(name.clone()),
                format!("Program {name} was saved while online edits were being tested. What the controller runs may differ from what is shown."),
            );
        }
        program
    }

    // ----- routines ---------------------------------------------------------

    fn routines(&mut self, list: Node<'_, '_>, owner: &Owner<'_>) -> Vec<Routine> {
        let mut out = Vec::new();
        for node in elements(list) {
            match node.tag_name().name() {
                "Routine" => out.push(self.routine(node, owner)),
                "EncodedData" if is_encoded(node, "Routine") => {
                    out.push(self.encoded_routine(node, owner, node));
                }
                _ => {}
            }
        }
        out
    }

    fn routine(&mut self, node: Node<'_, '_>, owner: &Owner<'_>) -> Routine {
        let name = attr(node, "Name").unwrap_or_default();
        let written_type = node.attribute("Type").unwrap_or("");
        let location = Location::routine(owner.name, name.clone());

        // Licence-based protection keeps the routine element and encrypts
        // what is inside it.
        if let Some(encrypted) = encrypted_child(node) {
            return self.encoded_routine(node, owner, encrypted);
        }
        let contents: Vec<Node<'_, '_>> = elements(node)
            .filter(|c| c.tag_name().name().ends_with("Content"))
            .collect();

        let mut routine = Routine {
            name: name.clone(),
            language: language_of(written_type),
            source_language: attr_nonempty(node, "Type"),
            safety: owner.safety,
            description: description(node),
            signature: attr_nonempty(node, "SafetySignature"),
            ..Routine::default()
        };

        // With online edits in progress a routine carries one content element
        // per state. The one shown is the content with no state, or else the
        // original; the others are kept beside it so that nothing is dropped.
        let shown = contents
            .iter()
            .position(|c| c.attribute("OnlineEditType").is_none())
            .or_else(|| {
                contents
                    .iter()
                    .position(|c| c.attribute("OnlineEditType") == Some("Original"))
            })
            .or(if contents.is_empty() { None } else { Some(0) });
        let mut edit_states: Vec<String> = Vec::new();
        let mut last_numbered = BTreeMap::new();
        for (index, content) in contents.iter().enumerate() {
            let state = content.attribute("OnlineEditType");
            if let Some(state) = state {
                edit_states.push(state.to_string());
            }
            if Some(index) == shown {
                let (language, body) = self.content(*content, owner, &name);
                routine.language = language;
                routine.body = body;
            } else {
                let key = format!("online_edit.{}", state.unwrap_or("other"));
                let key = unused_key(&routine.config, key, &mut last_numbered);
                let (_, body) = self.content(*content, owner, &name);
                routine.config.insert(key, body_as_text(&body));
            }
        }
        if contents.is_empty() && matches!(routine.language, Language::Other(_)) {
            self.warn(
                "routine-type-unknown",
                location.clone(),
                format!("Routine {name} has the type \"{written_type}\", which Rung does not know, and no content it can keep."),
            );
        }

        let edited_rungs: BTreeSet<&str> = routine
            .rungs()
            .iter()
            .filter_map(|r| r.edit_state.as_deref())
            .collect();
        if !edited_rungs.is_empty() {
            let count = routine
                .rungs()
                .iter()
                .filter(|r| r.edit_state.is_some())
                .count();
            let types = edited_rungs.into_iter().collect::<Vec<_>>().join(", ");
            routine.pending_edits = true;
            self.warn(
                "online-edits",
                location.clone(),
                format!(
                    "Routine {name} has {count} rung(s) with online edits that were not finished when the file was saved (rung types {types}). All of them are shown; which ones the controller runs is not stated in the file."
                ),
            );
        }
        if contents.len() > 1 || !edit_states.is_empty() {
            routine.pending_edits = true;
            let states = if edit_states.is_empty() {
                "none named".to_string()
            } else {
                edit_states.join(", ")
            };
            self.warn(
                "online-edits",
                location,
                format!(
                    "Routine {name} was saved with online edits in progress (states: {states}). The accepted or original content is shown; the other states are kept with the routine's settings and compared, not drawn."
                ),
            );
        }
        routine
    }

    /// Reads one `RLLContent`, `STContent`, `FBDContent` or `SFCContent`.
    fn content(
        &mut self,
        content: Node<'_, '_>,
        owner: &Owner<'_>,
        routine: &str,
    ) -> (Language, RoutineBody) {
        let location = Location::routine(owner.name, routine);
        match content.tag_name().name() {
            "RLLContent" => {
                let rungs: Vec<Node<'_, '_>> = children(content, "Rung").collect();
                let rungs: Vec<Rung> = rungs
                    .into_iter()
                    .enumerate()
                    .map(|(index, rung)| self.rung(rung, index, &location))
                    .collect();
                // Logix Designer numbers rungs 0, 1, 2 and so on. A file whose
                // numbers repeat or go backwards was edited by hand, and
                // "rung 3" then means something else than it does in the editor.
                // Rungs with online edits pending are not checked: how the
                // editor numbers those is not something this reader knows.
                let settled = rungs.iter().all(|rung| rung.edit_state.is_none());
                let out_of_step = rungs
                    .windows(2)
                    .find(|pair| pair[1].number <= pair[0].number)
                    .filter(|_| settled);
                if let Some(pair) = out_of_step {
                    self.warn(
                        "rung-numbers",
                        location.with_rung(pair[1].number),
                        format!(
                            "Routine {routine} has rung number {} after rung number {}. The numbers are shown as the file has them, and they will not match what Logix Designer shows.",
                            pair[1].number, pair[0].number
                        ),
                    );
                }
                (Language::Ladder, RoutineBody::Rungs(rungs))
            }
            "STContent" => {
                let mut lines = Vec::new();
                for line in children(content, "Line") {
                    let text = text_of(line);
                    let mut split = rung_model::text::split_lines(&text);
                    if split.is_empty() {
                        split.push(String::new());
                    }
                    lines.append(&mut split);
                }
                (Language::StructuredText, RoutineBody::Text(lines))
            }
            "FBDContent" => {
                self.warn(
                    "opaque-fbd",
                    location,
                    format!("Routine {routine} is a function block diagram. It is not drawn yet; it is kept and compared as text, without positions on the sheet. If the editor renumbers the blocks, it can show as changed when the logic is the same."),
                );
                let block =
                    OpaqueBlock::new("FBD", OpaqueReason::Unsupported, &chart_text(content));
                (Language::FunctionBlock, RoutineBody::Opaque(block))
            }
            "SFCContent" => {
                self.warn(
                    "opaque-sfc",
                    location,
                    format!("Routine {routine} is a sequential function chart. It is not drawn yet; it is kept and compared as text, without positions on the sheet. If the editor renumbers the steps, it can show as changed when the logic is the same."),
                );
                let block =
                    OpaqueBlock::new("SFC", OpaqueReason::Unsupported, &chart_text(content));
                (Language::SequentialChart, RoutineBody::Opaque(block))
            }
            other => {
                self.warn(
                    "routine-content-unknown",
                    location,
                    format!("Routine {routine} has content of a kind Rung does not know ({other}). It is kept and compared as text."),
                );
                let block =
                    OpaqueBlock::new(other, OpaqueReason::Unrecognised, &subtree_text(content));
                (
                    Language::Other(other.to_string()),
                    RoutineBody::Opaque(block),
                )
            }
        }
    }

    fn rung(&mut self, node: Node<'_, '_>, index: usize, routine: &Location) -> Rung {
        let position = u32::try_from(index).unwrap_or(u32::MAX);
        let number = node
            .attribute("Number")
            .and_then(|n| n.trim().parse::<u32>().ok())
            .unwrap_or(position);
        let mut rung = Rung {
            number,
            ..Rung::default()
        };
        rung.comment = child(node, "Comment").and_then(documentation);
        rung.edit_state = node
            .attribute("Type")
            .filter(|t| *t != "N" && !t.is_empty())
            .map(str::to_string);

        let Some(text_node) = child(node, "Text") else {
            self.warn(
                "rung-no-text",
                routine.clone().with_rung(number),
                format!(
                    "Rung {number} has no logic text in the file. It is kept as an empty block."
                ),
            );
            rung.content =
                RungContent::Opaque(OpaqueBlock::new("RLL", OpaqueReason::Unrecognised, ""));
            return rung;
        };
        let text = text_of(text_node);
        let table = &self.table;
        let add_ons = &self.add_ons;
        let unknown = &mut self.unknown_instructions;
        let parsed = parse_rung_with(&text, |mnemonic, operands| {
            let (instruction, known) = table.build(mnemonic, operands, add_ons);
            if known == Known::Unknown && unknown.len() < 1000 {
                unknown.insert(mnemonic.to_string());
            }
            instruction
        });
        match parsed {
            Ok(logic) => rung.content = RungContent::Ladder(logic),
            Err(error) => {
                let code = match error {
                    RungTextError::TooDeep { .. } => "rung-too-deep",
                    RungTextError::Syntax { .. } => "rung-not-parsed",
                };
                self.warn(
                    code,
                    routine.clone().with_rung(number),
                    format!("Rung {number} could not be read as ladder: {error}. Its text is kept and compared as written, and it is not drawn."),
                );
                rung.content = RungContent::Opaque(OpaqueBlock::new(
                    "RLL",
                    OpaqueReason::Unrecognised,
                    text.trim(),
                ));
            }
        }
        rung
    }

    /// A routine whose content is encoded. `node` carries the name and type;
    /// `encoded` is the element whose text stands in for the logic.
    fn encoded_routine(
        &mut self,
        node: Node<'_, '_>,
        owner: &Owner<'_>,
        encoded: Node<'_, '_>,
    ) -> Routine {
        let name = attr(node, "Name").unwrap_or_default();
        self.warn(
            "protected-routine",
            Location::routine(owner.name, name.clone()),
            format!("Routine {name} is source-protected. Rung does not open protected content, so its logic is not shown. It is compared by a hash of the encoded text; Rockwell does not say whether two exports of unchanged content give the same text, so it may show as changed when it is not."),
        );
        Routine {
            name,
            language: language_of(node.attribute("Type").unwrap_or("")),
            source_language: attr_nonempty(node, "Type"),
            safety: owner.safety,
            description: description(node),
            signature: attr_nonempty(node, "SafetySignature")
                .or_else(|| attr_nonempty(node, "SafetySignatureID")),
            pending_edits: node.attribute("OnlineEditType").is_some(),
            body: RoutineBody::Opaque(OpaqueBlock::new(
                "EncodedData",
                OpaqueReason::Protected,
                &encoded_identity(encoded),
            )),
            ..Routine::default()
        }
    }
}

// ----- free helpers ---------------------------------------------------------

fn is_add_on_definition(node: Node<'_, '_>) -> bool {
    // "AddOnInstruction" is not the documented name, but files written by
    // other tools use it for the same content.
    matches!(
        node.tag_name().name(),
        "AddOnInstructionDefinition" | "AddOnInstruction"
    )
}

fn is_encoded(node: Node<'_, '_>, kind: &str) -> bool {
    node.tag_name().name() == "EncodedData" && node.attribute("EncodedType") == Some(kind)
}

/// The element that holds licence-protected content, if this element has one.
fn encrypted_child<'a, 'input>(node: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    elements(node).find(|c| {
        matches!(
            c.tag_name().name(),
            "EncryptedContent" | "EncryptedSegments" | "EncryptedAOIContent"
        )
    })
}

fn language_of(routine_type: &str) -> Language {
    match routine_type {
        "RLL" | "" => Language::Ladder,
        "ST" => Language::StructuredText,
        "FBD" => Language::FunctionBlock,
        "SFC" => Language::SequentialChart,
        other => Language::Other(other.to_string()),
    }
}

fn usage(written: Option<&str>) -> TagUsage {
    match written {
        None | Some("") => TagUsage::Unspecified,
        Some("Input") => TagUsage::Input,
        Some("Output") => TagUsage::Output,
        Some("InOut") => TagUsage::InOut,
        Some("Local") => TagUsage::Local,
        Some(other) => TagUsage::Other(other.to_string()),
    }
}

fn revision(major: Option<&str>, minor: Option<&str>) -> Option<String> {
    match (major, minor) {
        (Some(major), Some(minor)) => Some(format!("{major}.{minor}")),
        (Some(major), None) => Some(major.to_string()),
        _ => None,
    }
}

fn copy_attributes(node: Node<'_, '_>, names: &[&str], prefix: &str, config: &mut Config) {
    for name in names {
        if let Some(value) = node.attribute(*name) {
            config.insert(format!("{prefix}{name}"), value.to_string());
        }
    }
}

/// `key`, or `key.2`, `key.3` and so on: the first that `config` does not
/// have. `last_numbered` remembers per key the number last given out, so
/// that the thousandth content of one state does not try the 999 before it.
fn unused_key(config: &Config, key: String, last_numbered: &mut BTreeMap<String, u32>) -> String {
    if !config.contains_key(&key) {
        return key;
    }
    let mut n: u32 = last_numbered
        .get(&key)
        .map_or(2, |last| last.saturating_add(1));
    loop {
        let candidate = format!("{key}.{n}");
        if !config.contains_key(&candidate) {
            last_numbered.insert(key, n);
            return candidate;
        }
        n = n.saturating_add(1);
    }
}

/// The content of an online-edit state as one string for a `config` value.
fn body_as_text(body: &RoutineBody) -> String {
    match body {
        RoutineBody::Empty => String::new(),
        RoutineBody::Text(lines) => lines.join("\n"),
        RoutineBody::Opaque(block) => block.text.clone(),
        RoutineBody::Rungs(rungs) => rungs
            .iter()
            .map(Rung::canonical_line)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// A tag value that is part of the program, as one string. The L5K form is
/// preferred because it is one short line; then a string value, the
/// decorated form, raw bytes, and last whatever else the file has.
fn value_text(data: &[Node<'_, '_>]) -> Option<String> {
    let with_format = |format: Option<&str>| data.iter().find(|d| d.attribute("Format") == format);
    let text = if let Some(node) = with_format(Some("L5K")) {
        text_of(*node).trim().to_string()
    } else if let Some(node) = with_format(Some("String")) {
        text_of(*node).trim().to_string()
    } else if let Some(node) = with_format(Some("Decorated")) {
        elements(*node)
            .next()
            .map(decorated_text)
            .unwrap_or_default()
    } else if let Some(node) = with_format(None) {
        text_of(*node)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        data.first()
            .map(|node| subtree_text(*node).trim_end().to_string())
            .unwrap_or_default()
    };
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn data_type(node: Node<'_, '_>) -> DataType {
    let members = child(node, "Members")
        .map(|list| {
            children(list, "Member")
                .map(|member| {
                    let mut tag = Tag::new(
                        attr(member, "Name").unwrap_or_default(),
                        attr(member, "DataType").unwrap_or_default(),
                    );
                    tag.dimensions = attr_nonempty(member, "Dimension").filter(|d| d != "0");
                    tag.description = description(member);
                    tag.usage = TagUsage::Member;
                    tag.external_access = attr_nonempty(member, "ExternalAccess");
                    copy_attributes(member, MEMBER_CONFIG, "", &mut tag.config);
                    tag
                })
                .collect()
        })
        .unwrap_or_default();
    DataType {
        name: attr(node, "Name").unwrap_or_default(),
        description: description(node),
        kind: if node.attribute("Family") == Some("StringFamily") {
            DataTypeKind::String
        } else {
            DataTypeKind::Struct
        },
        members,
        ..DataType::default()
    }
}

fn task(node: Node<'_, '_>) -> Task {
    let kind = match node
        .attribute("Type")
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        None | Some("CONTINUOUS") => TaskKind::Continuous,
        Some("PERIODIC") => TaskKind::Periodic,
        Some("EVENT") => TaskKind::Event,
        Some(_) => TaskKind::Other(node.attribute("Type").unwrap_or("").to_string()),
    };
    let mut config = Config::new();
    copy_attributes(node, &["DisableUpdateOutputs"], "", &mut config);
    Task {
        name: attr(node, "Name").unwrap_or_default(),
        description: description(node),
        kind,
        rate: attr_nonempty(node, "Rate"),
        priority: attr_nonempty(node, "Priority"),
        watchdog: attr_nonempty(node, "Watchdog"),
        safety: node.attribute("Class") == Some("Safety"),
        inhibited: flag(node, "InhibitTask"),
        programs: child(node, "ScheduledPrograms")
            .map(|list| {
                children(list, "ScheduledProgram")
                    .filter_map(|p| attr(p, "Name"))
                    .collect()
            })
            .unwrap_or_default(),
        config,
    }
}

/// A program listed as another program's child is shown inside it. When a
/// damaged file lists a program under several parents the first one is used;
/// a program listed under itself is ignored.
fn set_program_folders(programs: &mut [Program]) {
    let mut parent_of: BTreeMap<String, String> = BTreeMap::new();
    for parent in programs.iter() {
        for child_name in parent.children.iter().filter(|c| **c != parent.name) {
            parent_of
                .entry(child_name.clone())
                .or_insert_with(|| parent.name.clone());
        }
    }
    for program in programs {
        program.folder = parent_of.get(&program.name).cloned();
    }
}
