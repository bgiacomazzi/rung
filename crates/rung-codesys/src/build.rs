//! From the members of a project to the model.

use crate::container::{Store, PROFILE, SCHEMA_TABLE, STRING_TABLE};
use crate::kinds::Kind;
use crate::member;
use crate::profile::{self, plain, Profile};
use crate::tables::{Schemas, Strings};
use crate::tree::{Entry, Tree, NO_PARENT};
use crate::value::{shown, Object, Value};
use crate::wire::{Allowance, Bad};
use crate::{body, ID, NAME};
use rung_model::reader::ReadError;
use rung_model::text::{nfc, normalize_block};
use rung_model::{
    Convention, DataType, DataTypeKind, DateKind, Diagnostic, FileDate, FileTime, Location, Module,
    Program, ProgramKind, Project, Routine, RoutineBody, RoutineKind, SourceFormat, Tag, TagUsage,
    Task, TaskKind,
};
use rung_safe::zip::ZipError;
use rung_twincat::iec;
use std::collections::BTreeMap;

/// How many objects that could not be read are named one by one.
const LISTED: usize = 12;

struct Builder<'s, 'a> {
    store: &'s mut Store<'a>,
    strings: Strings,
    schemas: Schemas,
    tree: Tree,
    project: Project,
    unread: Vec<String>,
    /// What the project may still expand to: what the caller allowed for
    /// expanded data, less what opening the file has used.
    allowance: Allowance,
}

fn refused(error: ZipError) -> ReadError {
    crate::container::zip_error(error)
}

/// The error for a project that needs more room than the allowance has.
fn too_large(allowance: &Allowance) -> ReadError {
    ReadError::TooLarge {
        message: format!(
            "the CODESYS project expands to more than {} bytes",
            allowance.total()
        ),
    }
}

/// Reads the project whose members are in `store`.
pub(crate) fn project(store: &mut Store<'_>, file_name: &str) -> Result<Project, ReadError> {
    let mut builder = Builder::open(store, file_name)?;
    builder.fill();
    builder.within_allowance()?;
    Ok(builder.finish())
}

/// When the newest object of the project was last changed, in the file's
/// own unit (100 ns steps since year 1). Used to tell whether an export
/// was made from this state of the project; the project model leaves
/// timestamps out.
pub(crate) fn latest_change(store: &mut Store<'_>) -> Result<Option<FileTime>, ReadError> {
    Ok(newest_time(&Builder::open(store, "")?.tree.entries))
}

/// The newest `Timestamp` among the objects, as a time. `None` when no
/// object has one, and when the newest count is no time at all (not set,
/// or outside the calendar): an older object's time would then be passed
/// off as the project's.
fn newest_time(entries: &[Entry]) -> Option<FileTime> {
    let steps = entries.iter().filter_map(|entry| entry.changed).max()?;
    FileTime::from_year_one(steps, None)
}

/// The one date a project file gives for the project as a whole: the newest
/// `Timestamp` among its objects, which is when the object last changed.
///
/// The file does not say what clock the count is in. It runs with the time
/// the zip container gives its members, which is the clock of the machine
/// that saved the file. So it is given as a clock time with no zone.
fn newest_change(entries: &[Entry]) -> Option<FileDate> {
    Some(FileDate::at(
        DateKind::Modified,
        "newest object Timestamp",
        newest_time(entries)?,
    ))
}

/// A project with no shared tables: the older object form, or not a project.
fn without_tables(store: &mut Store<'_>, profile: &Profile) -> ReadError {
    let first = store
        .names()
        .find(|name| name.ends_with(".object"))
        .map(str::to_string);
    let legacy = first
        .and_then(|name| store.read(&name).ok().flatten())
        .is_some_and(|bytes| bytes.starts_with(&member::LEGACY_MAGIC));
    if legacy {
        let by = profile
            .name
            .clone()
            .map(|name| format!(" (written by {name})"))
            .unwrap_or_default();
        ReadError::unsupported(
            NAME,
            format!(
                "this project{by} stores its objects in the older form used by CODESYS 3.0 to 3.2, which Rung does not read. \
                 Open and save it in a newer CODESYS, or export it as PLCopen XML."
            ),
        )
    } else {
        ReadError::malformed(
            NAME,
            "the project has no shared string table and schema table",
        )
    }
}

fn describe_source(project: &mut Project, profile: &Profile) {
    project.source.software = profile.name.clone();
    project.source.software_version = profile.core_version.clone();
    if let Some(core) = &profile.core_version {
        project
            .source
            .properties
            .insert("core_version".to_string(), core.clone());
        if let Some(release) = profile::codesys_release(core) {
            project
                .source
                .properties
                .insert("codesys_release".to_string(), release);
        }
    }
    project.diagnose(Diagnostic::info(
        "codesys-project-best-effort",
        Location::project(),
        "This is a CODESYS project file. The format has no public description; Rung reads the file format and doesn't use, modify or include any vendor software. \
         POUs, declarations, structured text, data types, variable lists and tasks are read; what was not read is listed below.",
    ));
}

impl<'s, 'a> Builder<'s, 'a> {
    /// The tables and the tree, before any object is read.
    fn open(store: &'s mut Store<'a>, file_name: &str) -> Result<Self, ReadError> {
        let profile = store
            .read(PROFILE)
            .map_err(refused)?
            .map(|bytes| profile::read(&bytes))
            .unwrap_or_default();
        let (Some(strings), Some(schemas)) = (
            store.read(STRING_TABLE).map_err(refused)?,
            store.read(SCHEMA_TABLE).map_err(refused)?,
        ) else {
            return Err(without_tables(store, &profile));
        };
        // The two tables stay in memory for the whole reading, and take
        // several times their size in the file: they come off the allowance.
        let allowance = Allowance::new(store.remaining_bytes());
        let table_error = |table: &str, error: Bad| {
            if allowance.is_spent() {
                too_large(&allowance)
            } else {
                ReadError::malformed(NAME, format!("the {table} table: {error}"))
            }
        };
        let keep = |counted: u64| allowance.take(usize::try_from(counted).unwrap_or(usize::MAX));
        let strings =
            Strings::parse(&strings, &allowance).map_err(|error| table_error("string", error))?;
        keep(strings.counted_bytes());
        let schemas = Schemas::parse(&schemas, &strings, &allowance)
            .map_err(|error| table_error("schema", error))?;
        keep(schemas.counted_bytes());
        if allowance.is_spent() {
            return Err(too_large(&allowance));
        }

        let mut project = Project::new(SourceFormat::Other(NAME.to_string()), Convention::Iec, ID);
        project.source.file_name = Some(file_name.to_string()).filter(|name| !name.is_empty());
        describe_source(&mut project, &profile);

        let mut builder = Builder {
            store,
            strings,
            schemas,
            tree: Tree::default(),
            project,
            unread: Vec::new(),
            allowance,
        };
        builder.read_tree()?;
        builder.within_allowance()?;
        // A project file stores no name of its own, and the file name is
        // not part of the logic: two copies of one project must compare
        // equal. The controller is named after the one device at the top
        // of the tree, when there is exactly one.
        let mut top = builder
            .tree
            .entries
            .iter()
            .filter(|entry| entry.kind == Kind::Device && entry.parent == NO_PARENT);
        if let (Some(only), None) = (top.next(), top.next()) {
            builder.project.controller.name = only.name.clone();
        }
        Ok(builder)
    }

    /// Refuses the project once its strings and kept text have used up the
    /// allowance: what was built after that point is not the project.
    fn within_allowance(&self) -> Result<(), ReadError> {
        if !self.allowance.is_spent() {
            return Ok(());
        }
        Err(too_large(&self.allowance))
    }

    fn read_tree(&mut self) -> Result<(), ReadError> {
        let mut metas: Vec<String> = self
            .store
            .names()
            .filter(|name| !name.contains('/') && name.ends_with(".meta"))
            .map(str::to_string)
            .collect();
        metas.sort();
        let mut entries = Vec::with_capacity(metas.len());
        let mut damaged = 0usize;
        for name in &metas {
            let Some(bytes) = self.store.read(name).map_err(refused)? else {
                continue;
            };
            match member::decode(&bytes, &self.strings, &self.schemas, &self.allowance)
                .ok()
                .as_ref()
                .and_then(Entry::from_meta)
            {
                Some(entry) => entries.push(entry),
                None => damaged += 1,
            }
        }
        // A description there was no room for is not a damaged one: the
        // project is too large, and that is said before anything else.
        self.within_allowance()?;
        if entries.is_empty() {
            return Err(ReadError::malformed(
                NAME,
                "no object of the project could be read",
            ));
        }
        if damaged > 0 {
            self.project.diagnose(Diagnostic::error(
                "objects-unreadable",
                Location::project(),
                format!("{damaged} object(s) have a damaged or unknown description and are missing from the project shown."),
            ));
        }
        self.project.source.omitted.timestamps += entries.len() as u64;
        self.project.source.dates = newest_change(&entries).into_iter().collect();
        self.tree = Tree::new(entries);
        Ok(())
    }

    /// The decoded `.object` member of an entry. A failure is noted once.
    fn object(&mut self, entry: &Entry) -> Option<Object> {
        let name = format!("{}.object", entry.guid);
        let result = match self.store.read(&name) {
            Ok(Some(bytes)) => {
                member::decode(&bytes, &self.strings, &self.schemas, &self.allowance)
                    .map_err(|error| error.0)
            }
            Ok(None) => Err("its content is not in the file".to_string()),
            Err(error) => Err(error.to_string()),
        };
        match result {
            Ok(object) => Some(object),
            Err(reason) => {
                self.unread
                    .push(format!("{} ({reason})", shown(&entry.name)));
                None
            }
        }
    }

    fn fill(&mut self) {
        let entries: Vec<Entry> = self.tree.entries.clone();
        let mut others: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut unknown: BTreeMap<String, usize> = BTreeMap::new();
        for entry in &entries {
            match entry.kind {
                Kind::Pou => {
                    if let Some(program) = self.pou(entry) {
                        self.project.controller.programs.push(program);
                    }
                }
                Kind::Interface => {
                    if let Some(program) = self.interface(entry) {
                        self.project.controller.programs.push(program);
                    }
                }
                Kind::GlobalList | Kind::PersistentList | Kind::NetworkList => {
                    if let Some(program) = self.variable_list(entry) {
                        self.project.controller.programs.push(program);
                    }
                }
                Kind::DataType => {
                    if let Some(data_type) = self.data_type(entry) {
                        self.project.controller.data_types.push(data_type);
                    }
                }
                Kind::Task => {
                    if let Some(task) = self.task(entry) {
                        self.project.controller.tasks.push(task);
                    }
                }
                Kind::Device => self.device(entry),
                Kind::LibraryManager => self.libraries(entry),
                Kind::Other(what) => *others.entry(what).or_default() += 1,
                Kind::Unknown => *unknown.entry(entry.type_id.clone()).or_default() += 1,
                // Members of a POU are read with it; the rest only hold others.
                Kind::Method
                | Kind::InterfaceMethod
                | Kind::Property
                | Kind::Accessor
                | Kind::InterfaceAccessor
                | Kind::Action
                | Kind::Transition
                | Kind::Folder
                | Kind::PlcLogic
                | Kind::Application
                | Kind::TaskConfiguration
                | Kind::ProjectSettings
                | Kind::ProjectInformation => {}
            }
        }
        for (what, count) in others {
            self.project.diagnose(Diagnostic::info(
                "object-kind-not-read",
                Location::project().with_detail(what),
                format!("{count} {what} object(s) are in the project and are not read."),
            ));
        }
        if !unknown.is_empty() {
            let total: usize = unknown.values().sum();
            self.project.diagnose(Diagnostic::warning(
                "object-kind-unknown",
                Location::project(),
                format!(
                    "{total} object(s) of {} kind(s) this reader does not know are in the project and are not read.",
                    unknown.len()
                ),
            ));
        }
    }

    fn finish(mut self) -> Project {
        if !self.unread.is_empty() {
            let listed: Vec<String> = self.unread.iter().take(LISTED).cloned().collect();
            let more = self.unread.len().saturating_sub(LISTED);
            let tail = if more > 0 {
                format!(", and {more} more")
            } else {
                String::new()
            };
            self.project.diagnose(Diagnostic::error(
                "objects-unreadable",
                Location::project(),
                format!(
                    "{} object(s) could not be read and are missing or empty in the project shown: {}{tail}. \
                     An object that is encrypted or signed stays closed.",
                    self.unread.len(),
                    listed.join(", ")
                ),
            ));
        }
        self.project
    }

    fn members(&self, entry: &Entry) -> Vec<Entry> {
        self.tree.children(&entry.guid).cloned().collect()
    }

    fn program(&self, entry: &Entry) -> Program {
        let mut program = Program::new(entry.name.clone());
        program.folder = self.tree.path(entry);
        if entry.excluded {
            program
                .config
                .insert("ExcludeFromBuild".to_string(), "true".to_string());
        }
        program
    }

    fn skipped(&mut self, location: Location, skipped: usize) {
        if skipped > 0 {
            self.project.diagnose(Diagnostic::info(
                "declarations-not-listed",
                location,
                format!(
                    "{skipped} declaration(s) were not understood well enough to list as variables. \
                     The declaration text is complete and is what is compared."
                ),
            ));
        }
    }

    fn pou(&mut self, entry: &Entry) -> Option<Program> {
        let object = self.object(entry)?;
        let mut program = self.program(entry);
        let declaration = declaration(&object, &self.allowance);
        let text = declaration.as_deref().unwrap_or("");
        program.kind =
            iec::program_kind(text).unwrap_or_else(|| ProgramKind::Other("POU".to_string()));
        let variables = iec::variables(text);
        program.tags = variables.tags;
        self.skipped(Location::program(&entry.name), variables.skipped);
        program.declaration = declaration;
        if let Some(special) = object
            .get("SpecialFunc")
            .and_then(Value::as_name)
            .filter(|s| *s != "None" && !s.is_empty())
        {
            program
                .config
                .insert("SpecialFunc".to_string(), special.to_string());
        }
        if object
            .get("Implementation")
            .is_some_and(|value| !value.is_null())
        {
            let routine = self.routine(
                &object,
                &entry.name,
                &entry.name,
                RoutineKind::Routine,
                None,
            );
            program.main_routine = Some(routine.name.clone());
            program.routines.push(routine);
        }
        self.code_members(entry, &mut program);
        Some(program)
    }

    /// Methods, actions, transitions and properties under a POU or interface.
    fn code_members(&mut self, owner: &Entry, program: &mut Program) {
        for child in self.members(owner) {
            let kind = match child.kind {
                Kind::Method | Kind::InterfaceMethod => RoutineKind::Method,
                Kind::Action => RoutineKind::Action,
                Kind::Transition => RoutineKind::Transition,
                Kind::Property => {
                    self.property(owner, &child, program);
                    continue;
                }
                _ => continue,
            };
            let Some(object) = self.object(&child) else {
                continue;
            };
            let own = declaration(&object, &self.allowance);
            program
                .routines
                .push(self.routine(&object, &owner.name, &child.name, kind, own));
        }
    }

    /// A property: its accessors become routines named `Property.Get` and
    /// `Property.Set`, each with the property's declaration in front of its own.
    fn property(&mut self, owner: &Entry, property: &Entry, program: &mut Program) {
        let Some(object) = self.object(property) else {
            return;
        };
        let own = declaration(&object, &self.allowance);
        let mut accessors = 0;
        for child in self.members(property) {
            if !matches!(child.kind, Kind::Accessor | Kind::InterfaceAccessor) {
                continue;
            }
            let Some(accessor) = self.object(&child) else {
                continue;
            };
            let is_get = accessor
                .flag("IsGet")
                .unwrap_or_else(|| child.name.eq_ignore_ascii_case("Get"));
            let (kind, suffix) = if is_get {
                (RoutineKind::PropertyGet, "Get")
            } else {
                (RoutineKind::PropertySet, "Set")
            };
            let joined = match (own.as_deref(), declaration(&accessor, &self.allowance)) {
                (Some(own), Some(inner)) if !inner.is_empty() => Some(format!("{own}\n{inner}")),
                (Some(own), _) => Some(own.to_string()),
                (None, inner) => inner,
            };
            let name = format!("{}.{suffix}", property.name);
            program
                .routines
                .push(self.routine(&accessor, &owner.name, &name, kind, joined));
            accessors += 1;
        }
        if accessors == 0 {
            program.routines.push(Routine {
                name: property.name.clone(),
                kind: RoutineKind::Other("Property".to_string()),
                declaration: own,
                language: rung_model::Language::StructuredText,
                ..Routine::default()
            });
        }
    }

    /// The routine for the `Implementation` of `object`; one that has none
    /// (an interface method) is declared only.
    ///
    /// No folder is set: where the object sits in the project tree is on
    /// its program ([`Builder::program`]), and a routine's own folder would
    /// be one inside the program, which the tree is not read for.
    fn routine(
        &mut self,
        object: &Object,
        program: &str,
        name: &str,
        kind: RoutineKind,
        declaration: Option<String>,
    ) -> Routine {
        let mut routine = Routine {
            name: name.to_string(),
            kind,
            language: rung_model::Language::StructuredText,
            declaration,
            ..Routine::default()
        };
        let Some(implementation) = object.object("Implementation") else {
            return routine;
        };
        let read = body::read(implementation, &self.allowance);
        routine.language = read.language;
        routine.source_language = Some(read.editor);
        routine.body = read.body;
        routine.description = read.description;
        for note in read.notes {
            let mut location = Location::routine(program, name);
            location.rung = note.rung;
            self.project.diagnose(Diagnostic::new(
                note.severity,
                note.code,
                location,
                note.message,
            ));
        }
        routine
    }

    fn interface(&mut self, entry: &Entry) -> Option<Program> {
        let object = self.object(entry)?;
        let mut program = self.program(entry);
        program.kind = ProgramKind::Interface;
        program.declaration = declaration(&object, &self.allowance);
        self.code_members(entry, &mut program);
        Some(program)
    }

    fn variable_list(&mut self, entry: &Entry) -> Option<Program> {
        let object = self.object(entry)?;
        let mut program = self.program(entry);
        program.kind = ProgramKind::DataBlock;
        let text = declaration(&object, &self.allowance);
        let variables = iec::variables(text.as_deref().unwrap_or(""));
        program.tags = variables.tags;
        self.skipped(Location::program(&entry.name), variables.skipped);
        program.qualified_only =
            rung_model::text::has_attribute_pragma(text.as_deref().unwrap_or(""), "qualified_only");
        program.declaration = text;
        if entry.kind == Kind::PersistentList {
            program
                .config
                .insert("list".to_string(), "persistent".to_string());
        }
        Some(program)
    }

    fn data_type(&mut self, entry: &Entry) -> Option<DataType> {
        let object = self.object(entry)?;
        let mut data_type = DataType {
            name: entry.name.clone(),
            declaration: declaration(&object, &self.allowance),
            ..DataType::default()
        };
        let shape = iec::type_shape(data_type.declaration.as_deref().unwrap_or(""));
        data_type.kind = shape
            .kind
            .unwrap_or_else(|| DataTypeKind::Other("DUT".to_string()));
        data_type.base_type = shape.base_type;
        data_type.members = shape.members.tags;
        if data_type.kind == DataTypeKind::Enum {
            let text = data_type.declaration.as_deref().unwrap_or("");
            data_type.members = iec::enum_values(text)
                .into_iter()
                .map(|(name, number)| Tag {
                    name,
                    usage: TagUsage::Member,
                    initial_value: number,
                    ..Tag::default()
                })
                .collect();
        }
        self.skipped(
            Location::project().with_detail(entry.name.clone()),
            shape.members.skipped,
        );
        Some(data_type)
    }

    fn task(&mut self, entry: &Entry) -> Option<Task> {
        let object = self.object(entry)?;
        let mut task = Task {
            name: entry.name.clone(),
            ..Task::default()
        };
        let kind = object
            .get("Kindoftask")
            .and_then(Value::as_name)
            .unwrap_or("");
        task.kind = match kind {
            "Cyclic" => TaskKind::Periodic,
            "Freewheeling" => TaskKind::Continuous,
            "Event" | "ExternalEvent" => TaskKind::Event,
            other => TaskKind::Other(plain(other, 40)),
        };
        task.priority = object.text("Priority").and_then(non_empty);
        let time = |holder: Option<&Object>| {
            holder
                .and_then(|time| time.text("Time"))
                .and_then(non_empty)
        };
        if task.kind == TaskKind::Periodic {
            task.rate = time(object.object("Interval"));
        }
        if let Some(watchdog) = object
            .object("Watchdog")
            .filter(|w| w.flag("Enabled") == Some(true))
        {
            task.watchdog = time(watchdog.object("Time"));
            if let Some(sensitivity) = watchdog.text("Sensitivity").and_then(non_empty) {
                task.config
                    .insert("watchdog_sensitivity".to_string(), sensitivity);
            }
        }
        for (key, field) in [("event", "Event"), ("external_event", "ExternalEvent")] {
            if let Some(value) = object.text(field).and_then(non_empty) {
                task.config.insert(key.to_string(), value);
            }
        }
        for call in object.list("PouList") {
            if let Some(name) = call
                .as_object()
                .and_then(|call| call.text("Name"))
                .and_then(non_empty)
            {
                task.programs.push(name);
            }
        }
        if let Some(path) = self.tree.path(entry) {
            task.config.insert("application".to_string(), path);
        }
        Some(task)
    }

    fn device(&mut self, entry: &Entry) {
        let mut module = Module {
            name: entry.name.clone(),
            ..Module::default()
        };
        module.parent = self
            .tree
            .get(&entry.parent)
            .filter(|parent| parent.guid != NO_PARENT)
            .map(|parent| parent.name.clone());
        if let Some(object) = self.object(entry) {
            if let Some(id) = object.object("Id") {
                module.catalog_number = id.text("Id").and_then(non_empty);
                module.revision = id.text("Version").and_then(non_empty);
                if let Some(kind) = id.get("Type").and_then(Value::as_i64) {
                    module
                        .config
                        .insert("device_type".to_string(), kind.to_string());
                }
            }
            if let Some(info) = object.object("DefaultDeviceInfo") {
                module.description = info.text("Name").and_then(non_empty);
                if let Some(vendor) = info.text("Vendor").and_then(non_empty) {
                    module.config.insert("vendor".to_string(), vendor);
                }
            }
            module.inhibited = object.flag("Disable") == Some(true);
        }
        self.project.controller.modules.push(module);
    }

    /// The libraries a library manager lists, as project settings named
    /// `library.<where>.<name>`.
    fn libraries(&mut self, entry: &Entry) {
        let Some(object) = self.object(entry) else {
            return;
        };
        let scope = self.tree.path(entry).unwrap_or_default();
        for item in object.list("Items") {
            let Some(item) = item.as_object() else {
                continue;
            };
            let name = ["PlaceholderName", "Name", "Namespace"]
                .iter()
                .find_map(|field| item.text(field).and_then(non_empty));
            let resolution = ["DefaultResolution", "Name"]
                .iter()
                .find_map(|field| item.text(field).and_then(non_empty));
            let (Some(name), Some(resolution)) = (name, resolution) else {
                continue;
            };
            let key = if scope.is_empty() {
                format!("library.{name}")
            } else {
                format!("library.{scope}.{name}")
            };
            self.project.controller.config.insert(key, resolution);
        }
    }
}

fn non_empty(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The text of a text document. Older versions store a list of lines, each
/// with a generated id; newer ones store the whole text as one string and
/// keep the line ids in a member of their own.
///
/// A line is a few bytes that refer to a string, and the same short string
/// can be referred to by any number of lines, so every line put into the
/// text is taken from `allowance`. Once it is spent the text stops there;
/// the project is then refused as too large.
pub(crate) fn document_text(holder: &Object, allowance: &Allowance) -> Option<String> {
    let document = holder.object("TextDocument")?;
    if let Some(blob) = document.text("TextBlobForSerialisation") {
        return Some(rung_model::text::normalize_newlines(blob));
    }
    let mut text = String::new();
    for (at, line) in document.list("TextLines").iter().enumerate() {
        let line = line
            .as_object()
            .and_then(|line| line.text("Text"))
            .unwrap_or("");
        if !allowance.take(line.len() + 1) {
            break;
        }
        if at > 0 {
            text.push('\n');
        }
        text.push_str(line);
    }
    Some(text)
}

/// The declaration part of an object, normalised (LF, NFC, no trailing blanks).
fn declaration(object: &Object, allowance: &Allowance) -> Option<String> {
    let text = document_text(object.object("Interface")?, allowance)?;
    Some(normalize_block(&nfc(&text)))
}

/// Used by the body reader for structured text.
pub(crate) fn text_body(holder: &Object, allowance: &Allowance) -> Option<RoutineBody> {
    document_text(holder, allowance)
        .map(|text| RoutineBody::Text(rung_model::text::split_lines(&nfc(&text))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed_at(steps: &[Option<i64>]) -> Vec<Entry> {
        steps
            .iter()
            .map(|changed| Entry {
                guid: String::new(),
                parent: NO_PARENT.to_string(),
                name: String::new(),
                type_id: String::new(),
                kind: Kind::Unknown,
                folder: None,
                excluded: false,
                changed: *changed,
            })
            .collect()
    }

    #[test]
    fn the_newest_object_gives_the_one_date_and_it_has_no_zone() {
        // 2024-03-01 14:49:43 and 18:25:18 in the file's count.
        let (older, newer) = (638_449_013_830_000_000, 638_449_143_180_000_001);
        let date = newest_change(&changed_at(&[Some(older), None, Some(newer), Some(0)])).unwrap();
        assert_eq!(
            (date.kind, date.name.as_str(), date.written.as_str()),
            (
                DateKind::Modified,
                "newest object Timestamp",
                "2024-03-01T18:25:18"
            )
        );
        assert_eq!(date.time.unwrap().offset_minutes, None);
        assert_eq!(
            newest_change(&changed_at(&[Some(older)])).unwrap().written,
            "2024-03-01T14:49:43"
        );
    }

    #[test]
    fn objects_without_a_time_or_with_an_impossible_one_give_no_date() {
        assert_eq!(newest_change(&[]), None);
        assert_eq!(newest_change(&changed_at(&[None, None])), None);
        assert_eq!(
            newest_change(&changed_at(&[Some(0), Some(-5), Some(i64::MIN)])),
            None
        );
        // One object dated past the year 9999 leaves the newest unknown.
        assert_eq!(
            newest_change(&changed_at(&[
                Some(638_449_013_830_000_000),
                Some(i64::MAX)
            ])),
            None
        );
    }
}
