//! One TwinCAT PLC object file (`TcPlcObject`): a POU, data type, global
//! variable list, interface or task, read into the model.

use crate::archive::{self, child, elements, tag, text_of};
use crate::note::{non_empty, Converted, Note};
use crate::{decl, ladder, nwl, NAME};
use rung_model::reader::ReadError;
use rung_model::text::normalize_block;
use rung_model::{
    DataType, DataTypeKind, Diagnostic, Language, Location, OpaqueBlock, OpaqueReason, Program,
    ProgramKind, Project, Routine, RoutineBody, RoutineKind, Task, TaskKind,
};
use rung_safe::xml::roxmltree::Node;

/// The file version this reader knows (object content as XML).
pub(crate) const KNOWN_FILE_VERSION: &str = "1.1.0.1";

/// Where an object file sits, for diagnostics and folders.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Origin<'a> {
    /// File name or path below the project folder, as shown to the user.
    pub file: &'a str,
    /// Folder of the object in the project tree, when read from a project.
    pub folder: Option<&'a str>,
}

/// What the envelope of an object file says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Envelope {
    pub file_version: Option<String>,
    pub product_version: Option<String>,
    /// Element name and `Name` of each object read (`POU`, `MAIN`).
    pub objects: Vec<(String, String)>,
}

/// Reads the objects under a `TcPlcObject` root into `project`.
pub(crate) fn read(
    root: Node<'_, '_>,
    origin: Origin<'_>,
    project: &mut Project,
) -> Result<Envelope, ReadError> {
    if tag(root) != "TcPlcObject" {
        return Err(ReadError::malformed(
            NAME,
            format!("{}: the root element is not TcPlcObject", origin.file),
        ));
    }
    let mut envelope = Envelope {
        file_version: root.attribute("Version").map(str::to_string),
        product_version: root.attribute("ProductVersion").map(str::to_string),
        objects: Vec::new(),
    };
    if let Some(version) = envelope
        .file_version
        .as_deref()
        .filter(|v| *v != KNOWN_FILE_VERSION)
    {
        project.diagnose(Diagnostic::warning(
            "untested-version",
            Location::file(origin.file),
            format!(
                "This file is in TwinCAT file version {version}. That version is outside what this reader knows, so treat what is shown as best-effort. \
                 Graphical content stored another way (Base64) is kept as text."
            ),
        ));
    }
    for object in elements(root) {
        let kind = tag(object);
        let name = object.attribute("Name").unwrap_or("").to_string();
        if name.is_empty() {
            project.diagnose(Diagnostic::error(
                "unnamed-object",
                Location::file(origin.file),
                format!("A {kind} object has no name and was not read."),
            ));
            continue;
        }
        match kind {
            "POU" | "GVL" | "Itf" => {
                let program = program(object, kind, &name, origin, project);
                project.controller.programs.push(program);
            }
            "DUT" | "EnumerationTextList" => {
                let data_type = data_type(object, kind, &name, origin, project);
                project.controller.data_types.push(data_type);
            }
            "Task" => {
                let task = task(object, &name, origin, project);
                project.controller.tasks.push(task);
            }
            other => {
                project.diagnose(Diagnostic::warning(
                    "unsupported-object",
                    Location::file(origin.file),
                    format!(
                        "{other} objects are not read; {name} is missing from the project shown."
                    ),
                ));
                continue;
            }
        }
        envelope.objects.push((kind.to_string(), name));
    }
    if envelope.objects.is_empty() {
        return Err(ReadError::unsupported(
            NAME,
            format!(
                "{}: the file holds no POU, data type, variable list, interface or task",
                origin.file
            ),
        ));
    }
    Ok(envelope)
}

/// The declaration text of an object, normalised (LF, NFC, no trailing
/// blanks), or `None` when the element is missing.
fn declaration(object: Node<'_, '_>) -> Option<String> {
    child(object, "Declaration").map(|d| normalize_block(&text_of(d)))
}

fn folder_path(node: Node<'_, '_>) -> Option<String> {
    let path = node.attribute("FolderPath")?.replace('\\', "/");
    non_empty(path.trim_matches('/'))
}

struct Context<'a> {
    origin: Origin<'a>,
    program: &'a str,
}

impl Context<'_> {
    fn location(&self, routine: Option<&str>) -> Location {
        let location = match routine {
            Some(routine) => Location::routine(self.program, routine),
            None => Location::program(self.program),
        };
        location.with_file(self.origin.file)
    }

    fn report(&self, project: &mut Project, routine: &str, notes: Vec<Note>) {
        for note in notes {
            let mut location = self.location(Some(routine));
            location.rung = note.rung;
            project.diagnose(Diagnostic::new(
                note.severity,
                note.code,
                location,
                note.message,
            ));
        }
    }
}

fn skipped_declarations(project: &mut Project, location: Location, skipped: usize) {
    if skipped > 0 {
        project.diagnose(Diagnostic::info(
            "declarations-not-listed",
            location,
            format!(
                "{skipped} declaration(s) were not understood well enough to list as variables. \
                 The declaration text is complete and is what is compared."
            ),
        ));
    }
}

fn program(
    object: Node<'_, '_>,
    kind: &str,
    name: &str,
    origin: Origin<'_>,
    project: &mut Project,
) -> Program {
    let context = Context {
        origin,
        program: name,
    };
    let mut program = Program::new(name);
    program.folder = origin.folder.and_then(non_empty);
    program.declaration = declaration(object);
    let text = program.declaration.as_deref().unwrap_or("");
    program.kind = match kind {
        "GVL" => ProgramKind::Other("GVL".into()),
        "Itf" => ProgramKind::Interface,
        _ => decl::program_kind(text).unwrap_or_else(|| {
            project.diagnose(Diagnostic::info(
                "pou-kind-unknown",
                context.location(None),
                "The declaration does not start with PROGRAM, FUNCTION_BLOCK or FUNCTION, so the kind of this POU is not known.",
            ));
            ProgramKind::Other("POU".into())
        }),
    };
    // Beckhoff: with this attribute above VAR_GLOBAL, the list's variables
    // are only reached as `List.x` (see rung-xref).
    program.qualified_only =
        kind == "GVL" && rung_model::text::has_attribute_pragma(text, "qualified_only");
    if let Some(special) = object
        .attribute("SpecialFunc")
        .filter(|s| *s != "None" && !s.is_empty())
    {
        program
            .config
            .insert("SpecialFunc".into(), special.to_string());
    }
    let variables = decl::variables(text);
    program.tags = variables.tags;
    skipped_declarations(project, context.location(None), variables.skipped);

    if child(object, "Implementation").is_some() {
        let routine = routine(object, name, RoutineKind::Routine, None, &context, project);
        program.main_routine = Some(routine.name.clone());
        program.routines.push(routine);
    }
    for part in elements(object) {
        let part_name = part.attribute("Name").unwrap_or("");
        let routine_kind = match tag(part) {
            // Folders only organise the tree (members name theirs in
            // FolderPath); line ids are breakpoint bookkeeping that changes
            // without any visible change. Neither is logic.
            "Declaration" | "Implementation" | "Folder" | "LineIds" => continue,
            "Action" => RoutineKind::Action,
            "Method" => RoutineKind::Method,
            "Transition" => RoutineKind::Transition,
            "Property" => {
                property(part, &context, project, &mut program);
                continue;
            }
            other => {
                let shown_name = if part_name.is_empty() {
                    other
                } else {
                    part_name
                };
                let mut unknown = Routine::opaque(
                    shown_name,
                    Language::Other(other.to_string()),
                    OpaqueBlock::new(
                        other,
                        OpaqueReason::Unrecognised,
                        &archive::stable_dump(part),
                    ),
                );
                unknown.kind = RoutineKind::Other(other.to_string());
                unknown.folder = folder_path(part);
                project.diagnose(Diagnostic::warning(
                    "unknown-element",
                    context.location(Some(shown_name)),
                    format!(
                        "This reader does not know {other} elements. The content is kept as text."
                    ),
                ));
                program.routines.push(unknown);
                continue;
            }
        };
        if part_name.is_empty() {
            project.diagnose(Diagnostic::error(
                "unnamed-object",
                context.location(None),
                format!(
                    "A {} of this object has no name and was not read.",
                    tag(part)
                ),
            ));
            continue;
        }
        let routine = routine(
            part,
            part_name,
            routine_kind,
            declaration(part),
            &context,
            project,
        );
        program.routines.push(routine);
    }
    program
}

/// A property: its accessors become routines named `Property.Get` and
/// `Property.Set`. The property's own declaration (name and type) is put in
/// front of each accessor's declaration so that it is compared too.
fn property(
    part: Node<'_, '_>,
    context: &Context<'_>,
    project: &mut Project,
    program: &mut Program,
) {
    let name = part.attribute("Name").unwrap_or("");
    if name.is_empty() {
        project.diagnose(Diagnostic::error(
            "unnamed-object",
            context.location(None),
            "A property of this object has no name and was not read.",
        ));
        return;
    }
    let own = declaration(part);
    let mut accessors = 0;
    for accessor in elements(part) {
        let kind = match tag(accessor) {
            "Get" => RoutineKind::PropertyGet,
            "Set" => RoutineKind::PropertySet,
            "Declaration" => continue,
            other => {
                project.diagnose(Diagnostic::warning(
                    "unknown-element",
                    context.location(Some(name)),
                    format!("This reader does not know {other} elements inside a property; it was not read."),
                ));
                continue;
            }
        };
        accessors += 1;
        let joined = match (own.as_deref(), declaration(accessor)) {
            (Some(own), Some(inner)) if !inner.is_empty() => Some(format!("{own}\n{inner}")),
            (Some(own), _) => Some(own.to_string()),
            (None, inner) => inner,
        };
        let routine_name = format!("{name}.{}", tag(accessor));
        let mut routine = routine(accessor, &routine_name, kind, joined, context, project);
        routine.folder = folder_path(part);
        program.routines.push(routine);
    }
    if accessors == 0 {
        program.routines.push(Routine {
            name: name.to_string(),
            kind: RoutineKind::Other("Property".into()),
            language: Language::StructuredText,
            declaration: own,
            folder: folder_path(part),
            ..Routine::default()
        });
    }
}

/// Builds the routine for the `Implementation` of `owner` (a POU, action,
/// method, transition or property accessor).
fn routine(
    owner: Node<'_, '_>,
    name: &str,
    kind: RoutineKind,
    declaration: Option<String>,
    context: &Context<'_>,
    project: &mut Project,
) -> Routine {
    let mut routine = Routine {
        name: name.to_string(),
        kind,
        language: Language::StructuredText,
        declaration,
        folder: folder_path(owner),
        ..Routine::default()
    };
    let Some(body) = child(owner, "Implementation").and_then(|i| elements(i).next()) else {
        // Declared only (an interface method) or an empty implementation.
        return routine;
    };
    let editor = tag(body);
    routine.source_language = Some(editor.to_string());
    let converted = match editor {
        "ST" => Converted {
            body: RoutineBody::Text(rung_model::text::split_lines(&rung_model::text::nfc(
                &text_of(body),
            ))),
            ..Converted::default()
        },
        "LADDER" => {
            routine.language = Language::Ladder;
            ladder::convert(body)
        }
        "NWL" => {
            routine.language = match nwl::view_mode(body).as_deref() {
                Some("Ld") => Language::Ladder,
                Some("Fbd") => Language::FunctionBlock,
                Some("Il") => Language::InstructionList,
                _ => Language::Other("NWL".into()),
            };
            nwl::convert(body)
        }
        other => {
            routine.language = match other {
                "SFC" => Language::SequentialChart,
                "CFC" | "FBD" => Language::FunctionBlock,
                "IL" => Language::InstructionList,
                _ => Language::Other(other.to_string()),
            };
            Converted {
                body: RoutineBody::Opaque(OpaqueBlock::new(
                    other,
                    OpaqueReason::Unsupported,
                    &archive::stable_dump(body),
                )),
                description: None,
                notes: vec![Note::warning(
                    "opaque-body",
                    None,
                    format!(
                        "{other} bodies are not drawn. The routine is kept and compared as text, with generated ids left out; \
                         the text may still differ between two saves of unchanged logic."
                    ),
                )],
            }
        }
    };
    routine.body = converted.body;
    routine.description = converted.description;
    context.report(project, name, converted.notes);
    routine
}

fn data_type(
    object: Node<'_, '_>,
    kind: &str,
    name: &str,
    origin: Origin<'_>,
    project: &mut Project,
) -> DataType {
    let location = Location::file(origin.file).with_detail(name.to_string());
    let mut data_type = DataType {
        name: name.to_string(),
        declaration: declaration(object),
        ..DataType::default()
    };
    let shape = decl::type_shape(data_type.declaration.as_deref().unwrap_or(""));
    data_type.kind = shape
        .kind
        .unwrap_or_else(|| DataTypeKind::Other(kind.to_string()));
    data_type.base_type = shape.base_type;
    data_type.members = shape.members.tags;
    skipped_declarations(project, location.clone(), shape.members.skipped);
    if kind == "EnumerationTextList" {
        project.diagnose(Diagnostic::info(
            "text-list-not-read",
            location,
            "The text list attached to this enumeration is not read; its declaration is.",
        ));
    }
    data_type
}

fn task(object: Node<'_, '_>, name: &str, origin: Origin<'_>, project: &mut Project) -> Task {
    let mut task = Task {
        name: name.to_string(),
        kind: TaskKind::Other("Task".into()),
        ..Task::default()
    };
    let mut unknown = Vec::new();
    for part in elements(object) {
        let text = text_of(part);
        let text = text.trim();
        match tag(part) {
            // In microseconds, as a comment in the file says.
            "CycleTime" => {
                task.rate = non_empty(text);
                task.kind = TaskKind::Periodic;
            }
            "Priority" => task.priority = non_empty(text),
            "PouCall" => {
                let called = child(part, "Name")
                    .map(|n| text_of(n).trim().to_string())
                    .unwrap_or_default();
                if !called.is_empty() {
                    task.programs.push(called);
                }
            }
            // Generated identifiers of the implicit task objects.
            "TaskFBGuid" | "Fb_init" | "Fb_exit" | "CycleUpdate" | "PostCycleUpdate" => {}
            other => unknown.push(other.to_string()),
        }
    }
    if !unknown.is_empty() {
        unknown.sort();
        unknown.dedup();
        project.diagnose(Diagnostic::info(
            "task-settings-not-read",
            Location::file(origin.file).with_detail(name.to_string()),
            format!(
                "Task settings this reader does not know were not read: {}.",
                unknown.join(", ")
            ),
        ));
    }
    task
}
