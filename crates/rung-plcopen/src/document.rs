//! The whole `project` element as a model project.
//!
//! The document is walked once. Standard objects are read wherever they are:
//! a CODESYS export may place the POUs and global variable lists of an
//! application inside `addData` under `instances` rather than under `types`,
//! and a `pou`, `dataType` or `globalVars` element in the PLCopen namespace
//! means the same thing in either place. CODESYS keeps methods, some actions,
//! interfaces and CFC bodies in `addData` as well; those are read. Other
//! vendor data is counted and reported, never interpreted.

use crate::body;
use crate::dom::{self, Ns, Xml};
use crate::ld::index::{vendor_data, CODESYS_DATA};
use crate::types::{self, Notes};
use rung_model::{
    Convention, DateKind, Diagnostic, FileDate, Language, Location, Program, ProgramKind, Project,
    Routine, RoutineKind, SourceFormat, Tag, TagUsage, Task, TaskKind,
};
use std::collections::{BTreeMap, HashMap};

/// The reader's identifier in `SourceInfo::reader`.
pub(crate) const READER_ID: &str = "plcopen-xml";

/// CODESYS `addData` entries this reader understands or knowingly leaves
/// out: the declaration text, methods, actions, interfaces and CFC bodies,
/// the network markers and branch records (read with the ladder), and
/// identifiers and folder layout that say nothing about the logic.
const KNOWN_CODESYS_DATA: [&str; 13] = [
    "interfaceasplaintext",
    "method",
    "action",
    "interface",
    "cfc",
    "pathstructure",
    "mixedattrsvarlist",
    "fbdelementtype",
    "fbdcalltype",
    "ldparallelbranch",
    "objectid",
    "projectstructure",
    "projectinformation",
];

/// How many kinds of unread vendor data are listed one by one.
const VENDOR_DATA_LISTED: usize = 20;

/// Reads the `project` element `root`, whose namespace is `ns`.
pub(crate) fn read(ns: Ns<'_>, root: Xml<'_, '_>) -> Project {
    let mut project = Project::new(SourceFormat::PlcopenXml, Convention::Iec, READER_ID);
    project.source.schema_version = ns.0.rsplit('/').next().map(str::to_string);
    read_headers(ns, root, &mut project);

    let mut diagnostics = Vec::new();
    let mut vendor_data_seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut global_lists: HashMap<String, usize> = HashMap::new();
    let mut nested = [0usize; 3];

    for node in root.descendants() {
        if !ns.owns(node) {
            continue;
        }
        match dom::local_name(node) {
            "pou" => {
                nested[0] += usize::from(inside_add_data(ns, node));
                project
                    .controller
                    .programs
                    .push(read_pou(ns, node, &mut diagnostics));
            }
            "dataType" => {
                nested[1] += usize::from(inside_add_data(ns, node));
                project
                    .controller
                    .data_types
                    .push(types::data_type(ns, node, &mut diagnostics));
            }
            // A CODESYS list with constant and plain sections is written
            // twice: once flat, and once inside its own vendor data, split
            // by section. The split copy is the one read; it follows below.
            "globalVars"
                if vendor_data(ns, node, &format!("{CODESYS_DATA}mixedattrsvarlist")).is_some() => {
            }
            "globalVars"
                if !node
                    .parent()
                    .is_some_and(|parent| ns.is(parent, "interface")) =>
            {
                nested[2] += usize::from(inside_resource_data(ns, node));
                read_global_list(ns, node, &mut project, &mut global_lists, &mut diagnostics);
            }
            "task" => project.controller.tasks.push(read_task(ns, node)),
            "Interface"
                if node
                    .parent()
                    .is_some_and(|parent| is_codesys_data(ns, parent, "interface")) =>
            {
                project
                    .controller
                    .programs
                    .push(read_interface(ns, node, &mut diagnostics));
            }
            "pouInstance"
                if node
                    .parent()
                    .is_some_and(|parent| ns.is(parent, "resource")) =>
            {
                // A program instance that runs without a task.
                let (configuration, resource) = scope_names(ns, node);
                let key = format!(
                    "instance.{configuration}.{resource}.{}",
                    dom::attr(node, "name").unwrap_or("")
                );
                project
                    .controller
                    .config
                    .insert(key, dom::attr(node, "typeName").unwrap_or("").to_string());
            }
            "data" if node.parent().is_some_and(|parent| ns.is(parent, "addData")) => {
                let name = dom::attr(node, "name").unwrap_or("");
                let known = name
                    .strip_prefix(CODESYS_DATA)
                    .is_some_and(|rest| KNOWN_CODESYS_DATA.contains(&rest));
                if !known {
                    *vendor_data_seen.entry(name.to_string()).or_default() += 1;
                }
            }
            _ => {}
        }
    }

    if nested.iter().any(|count| *count > 0) {
        diagnostics.push(Diagnostic::info(
            "vendor-nested-objects",
            Location::project(),
            format!(
                "{} POUs, {} data types and {} global variable lists were found inside vendor data and read as standard PLCopen objects.",
                nested[0], nested[1], nested[2]
            ),
        ));
    }
    report_vendor_data(&vendor_data_seen, &mut diagnostics);
    project.diagnostics = diagnostics;
    project
}

fn read_headers(ns: Ns<'_>, root: Xml<'_, '_>, project: &mut Project) {
    let mut keep = |node: Xml<'_, '_>, names: &[&str]| {
        for name in names {
            if let Some(value) = dom::attr_text(node, name) {
                project.source.properties.insert((*name).to_string(), value);
            }
        }
    };
    let mut dates = Vec::new();
    if let Some(header) = ns.child(root, "fileHeader") {
        keep(
            header,
            &[
                "companyName",
                "companyURL",
                "productRelease",
                "contentDescription",
                "creationDateTime",
            ],
        );
        project.source.software = dom::attr_text(header, "productName");
        project.source.software_version = dom::attr_text(header, "productVersion");
        project.source.omitted.timestamps +=
            u64::from(dom::attr(header, "creationDateTime").is_some());
        // When the file was made. An editor that keeps its project in this
        // file wrote it once, at the start; an editor that exports to this
        // file writes the moment of the export.
        if let Some(written) = dom::attr_text(header, "creationDateTime") {
            dates.push(FileDate::new(
                DateKind::Created,
                "fileHeader creationDateTime",
                written,
            ));
        }
    }
    if let Some(header) = ns.child(root, "contentHeader") {
        keep(
            header,
            &[
                "version",
                "organization",
                "author",
                "language",
                "modificationDateTime",
            ],
        );
        project.controller.name = dom::attr(header, "name").unwrap_or("").to_string();
        project.controller.description = ns.child(header, "Comment").and_then(|comment| {
            let text = dom::text(comment);
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_string())
        });
        project.source.omitted.timestamps +=
            u64::from(dom::attr(header, "modificationDateTime").is_some());
        if let Some(written) = dom::attr_text(header, "modificationDateTime") {
            dates.push(FileDate::new(
                DateKind::Modified,
                "contentHeader modificationDateTime",
                written,
            ));
        }
    }
    project.source.dates = dates;
}

/// True for a list kept as vendor data of something other than a list.
fn inside_resource_data(ns: Ns<'_>, node: Xml<'_, '_>) -> bool {
    inside_add_data(ns, node)
        && !node
            .ancestors()
            .skip(1)
            .any(|ancestor| ns.is(ancestor, "globalVars"))
}

fn inside_add_data(ns: Ns<'_>, node: Xml<'_, '_>) -> bool {
    node.ancestors()
        .skip(1)
        .any(|ancestor| ns.is(ancestor, "addData"))
}

/// The names of the configuration and resource a node sits in; empty where
/// it sits in neither.
fn scope_names(ns: Ns<'_>, node: Xml<'_, '_>) -> (String, String) {
    let mut configuration = "";
    let mut resource = "";
    for ancestor in node.ancestors().skip(1) {
        if resource.is_empty() && ns.is(ancestor, "resource") {
            resource = dom::attr(ancestor, "name").unwrap_or("");
        } else if ns.is(ancestor, "configuration") {
            configuration = dom::attr(ancestor, "name").unwrap_or("");
            break;
        }
    }
    (configuration.to_string(), resource.to_string())
}

fn read_pou(ns: Ns<'_>, pou: Xml<'_, '_>, diagnostics: &mut Vec<Diagnostic>) -> Program {
    let name = dom::attr(pou, "name").unwrap_or("");
    let mut program = Program::new(name);
    program.kind = match dom::attr(pou, "pouType").unwrap_or("") {
        "program" => ProgramKind::Program,
        "functionBlock" => ProgramKind::FunctionBlock,
        "function" => ProgramKind::Function,
        other => ProgramKind::Other(other.to_string()),
    };
    program.description = ns.child(pou, "documentation").and_then(dom::formatted_note);
    program.folder = scope_folder(ns, pou);

    if let Some(interface) = ns.child(pou, "interface") {
        let mut notes = Notes {
            scope: format!("POU \"{name}\""),
            location: Location::program(name),
            diagnostics,
        };
        for section in ns.children(interface) {
            let section_name = dom::local_name(section);
            if section_name == "returnType" {
                let mut tag = Tag::new(name, types::type_text(ns, section, name, &mut notes));
                tag.usage = TagUsage::Return;
                program.tags.push(tag);
            } else if let Some(usage) = types::usage_of_list(section_name) {
                program
                    .tags
                    .extend(types::variables(ns, section, &usage, &mut notes));
            }
        }
    }

    program.declaration = plain_declaration(ns, pou);

    // Version 2.0 allowed several worksheets per POU.
    let bodies: Vec<Xml<'_, '_>> = ns.named(pou, "body").collect();
    let several = bodies.len() > 1;
    for (position, body_node) in bodies.into_iter().enumerate() {
        let routine_name = if !several {
            name.to_string()
        } else {
            match dom::attr_text(body_node, "WorksheetName") {
                Some(sheet) => sheet,
                None => format!("{name}#{}", position + 1),
            }
        };
        program.routines.push(body::read(
            ns,
            body_node,
            name,
            &routine_name,
            RoutineKind::Routine,
            diagnostics,
        ));
    }
    for (list, item, kind) in [
        ("actions", "action", RoutineKind::Action),
        ("transitions", "transition", RoutineKind::Transition),
    ] {
        let Some(list) = ns.child(pou, list) else {
            continue;
        };
        for node in ns.named(list, item) {
            program.routines.push(member_routine(
                ns,
                node,
                name,
                kind.clone(),
                true,
                diagnostics,
            ));
        }
    }
    // CODESYS keeps methods, and the actions of a POU whose body is not a
    // chart, as vendor data on the POU.
    for node in codesys_members(ns, pou) {
        let kind = match dom::local_name(node) {
            "Method" => RoutineKind::Method,
            "action" => RoutineKind::Action,
            _ => continue,
        };
        program
            .routines
            .push(member_routine(ns, node, name, kind, true, diagnostics));
    }
    program
}

/// The elements CODESYS keeps as vendor data directly on `owner`.
fn codesys_members<'d, 'i: 'd>(ns: Ns<'_>, owner: Xml<'d, 'i>) -> Vec<Xml<'d, 'i>> {
    let Some(add_data) = ns.child(owner, "addData") else {
        return Vec::new();
    };
    add_data
        .children()
        .filter(|data| {
            ns.is(*data, "data")
                && dom::attr(*data, "name").is_some_and(|name| name.starts_with(CODESYS_DATA))
        })
        .flat_map(dom::elements)
        .collect()
}

/// True when `node` is the CODESYS vendor data entry called `name`.
fn is_codesys_data(ns: Ns<'_>, node: Xml<'_, '_>, name: &str) -> bool {
    ns.is(node, "data")
        && dom::attr(node, "name").and_then(|full| full.strip_prefix(CODESYS_DATA)) == Some(name)
}

/// The declaration as the text the user typed, which CODESYS can store
/// beside the structured interface. It keeps comments, pragmas and order.
fn plain_declaration(ns: Ns<'_>, owner: Xml<'_, '_>) -> Option<String> {
    let holder = ns.child(owner, "interface").and_then(|interface| {
        vendor_data(
            ns,
            interface,
            &format!("{CODESYS_DATA}interfaceasplaintext"),
        )
    });
    let plain = holder
        .or_else(|| vendor_data(ns, owner, &format!("{CODESYS_DATA}interfaceasplaintext")))
        .filter(|node| dom::local_name(*node) == "InterfaceAsPlainText")?;
    let text = rung_model::text::normalize_newlines(&dom::text(plain));
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The configuration and resource a nested object sits in, as a folder.
fn scope_folder(ns: Ns<'_>, node: Xml<'_, '_>) -> Option<String> {
    let (configuration, resource) = scope_names(ns, node);
    let folder: Vec<String> = [configuration, resource]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    (!folder.is_empty()).then(|| folder.join("/"))
}

/// An action, transition or method of the POU or interface `owner`. One
/// without a body is a warning when `wants_body`; an interface method has none.
fn member_routine(
    ns: Ns<'_>,
    node: Xml<'_, '_>,
    owner: &str,
    kind: RoutineKind,
    wants_body: bool,
    diagnostics: &mut Vec<Diagnostic>,
) -> Routine {
    let routine_name = dom::attr(node, "name").unwrap_or("");
    let mut routine = match ns.child(node, "body") {
        Some(body_node) => body::read(ns, body_node, owner, routine_name, kind, diagnostics),
        None => {
            if wants_body {
                diagnostics.push(Diagnostic::warning(
                    "body-empty",
                    Location::routine(owner, routine_name),
                    "This routine has no body in the file.",
                ));
            }
            Routine {
                name: routine_name.to_string(),
                kind,
                language: Language::Other("unknown".to_string()),
                ..Routine::default()
            }
        }
    };
    routine.declaration = plain_declaration(ns, node);
    if let Some(note) = ns
        .child(node, "documentation")
        .and_then(dom::formatted_note)
    {
        routine.description = Some(match routine.description.take() {
            Some(existing) => format!("{note}\n\n{existing}"),
            None => note,
        });
    }
    routine
}

/// A CODESYS interface, kept as vendor data: its name and its methods,
/// which are declarations without bodies.
fn read_interface(
    ns: Ns<'_>,
    interface: Xml<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Program {
    let name = dom::attr(interface, "name").unwrap_or("");
    let mut program = Program::new(name);
    program.kind = ProgramKind::Interface;
    program.description = ns
        .child(interface, "documentation")
        .and_then(dom::formatted_note);
    program.folder = scope_folder(ns, interface);
    program.declaration = plain_declaration(ns, interface);
    let methods = dom::elements(interface).filter(|child| dom::local_name(*child) == "Methods");
    for method in methods
        .flat_map(dom::elements)
        .filter(|child| dom::local_name(*child) == "Method")
    {
        program.routines.push(member_routine(
            ns,
            method,
            name,
            RoutineKind::Method,
            false,
            diagnostics,
        ));
    }
    program
}

/// A `globalVars` list outside a POU interface. A named list is shown as a
/// declarations-only block (a CODESYS GVL); lists with the same name, such
/// as the constant and the plain half of one GVL, are one block when they
/// sit in the same configuration and resource. An unnamed
/// list goes to the project's own tags.
fn read_global_list(
    ns: Ns<'_>,
    list: Xml<'_, '_>,
    project: &mut Project,
    lists: &mut HashMap<String, usize>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let name = dom::attr(list, "name").unwrap_or("");
    let (scope, location) = if name.is_empty() {
        ("the global variables".to_string(), Location::project())
    } else {
        (
            format!("global variable list \"{name}\""),
            Location::program(name),
        )
    };
    let mut notes = Notes {
        scope,
        location,
        diagnostics,
    };
    let tags = types::variables(ns, list, &TagUsage::Global, &mut notes);
    if name.is_empty() {
        project.controller.tags.extend(tags);
        return;
    }
    // Two devices or applications may each have a list of this name.
    let folder = scope_folder(ns, list);
    let key = format!("{}\n{name}", folder.as_deref().unwrap_or(""));
    let at = *lists.entry(key).or_insert_with(|| {
        let mut block = Program::new(name);
        block.kind = ProgramKind::DataBlock;
        block.folder = folder;
        project.controller.programs.push(block);
        project.controller.programs.len() - 1
    });
    if let Some(block) = project.controller.programs.get_mut(at) {
        block.tags.extend(tags);
        block.qualified_only |= is_qualified_only(ns, list);
    }
}

/// True when CODESYS wrote the attribute `qualified_only` on a list: an
/// `Attribute` named so in the `attributes` vendor data of the list.
fn is_qualified_only(ns: Ns<'_>, list: Xml<'_, '_>) -> bool {
    vendor_data(ns, list, &format!("{CODESYS_DATA}attributes")).is_some_and(|attributes| {
        dom::elements(attributes).any(|attribute| {
            dom::local_name(attribute) == "Attribute"
                && dom::attr(attribute, "Name")
                    .is_some_and(|name| name.eq_ignore_ascii_case("qualified_only"))
        })
    })
}

fn read_task(ns: Ns<'_>, task: Xml<'_, '_>) -> Task {
    let mut out = Task {
        name: dom::attr(task, "name").unwrap_or("").to_string(),
        ..Task::default()
    };
    out.rate = dom::attr_text(task, "interval");
    out.priority = dom::attr_text(task, "priority");
    out.description = ns
        .child(task, "documentation")
        .and_then(dom::formatted_note);
    let single = dom::attr_text(task, "single");
    // The file states an interval, a trigger variable, both or neither. It
    // does not name a kind, so none is invented for "neither".
    out.kind = match (&out.rate, &single) {
        (Some(_), _) => TaskKind::Periodic,
        (None, Some(_)) => TaskKind::Event,
        (None, None) => TaskKind::Other("unspecified".to_string()),
    };
    if let Some(single) = single {
        out.config.insert("single".to_string(), single);
    }
    let (configuration, resource) = scope_names(ns, task);
    if !configuration.is_empty() {
        out.config
            .insert("configuration".to_string(), configuration);
    }
    if !resource.is_empty() {
        out.config.insert("resource".to_string(), resource);
    }
    for instance in ns.named(task, "pouInstance") {
        // CODESYS writes the program called in `name` and leaves `typeName` empty.
        let name = dom::attr(instance, "name").unwrap_or("");
        let type_name = dom::attr(instance, "typeName").unwrap_or("");
        out.programs.push(
            if type_name.is_empty() {
                name
            } else {
                type_name
            }
            .to_string(),
        );
        out.config
            .insert(format!("instance.{name}"), type_name.to_string());
    }
    out
}

fn report_vendor_data(seen: &BTreeMap<String, usize>, diagnostics: &mut Vec<Diagnostic>) {
    for (name, count) in seen.iter().take(VENDOR_DATA_LISTED) {
        diagnostics.push(Diagnostic::warning(
            "vendor-data",
            Location::project().with_detail(name.clone()),
            format!(
                "The file carries vendor data \"{name}\" in {count} {}. Rung does not read it: anything stored only there (in CODESYS exports that can be methods, properties, visualisations or device settings) is not shown and not compared.",
                if *count == 1 { "place" } else { "places" }
            ),
        ));
    }
    if seen.len() > VENDOR_DATA_LISTED {
        diagnostics.push(Diagnostic::warning(
            "vendor-data",
            Location::project(),
            format!(
                "The file carries {} more kinds of vendor data that Rung does not read.",
                seen.len() - VENDOR_DATA_LISTED
            ),
        ));
    }
}
