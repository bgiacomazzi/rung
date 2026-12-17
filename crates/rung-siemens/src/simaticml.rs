//! SimaticML: one exported object per XML document.
//!
//! ```text
//! Document
//!   Engineering version="V16"
//!   DocumentInfo                       when and with what it was exported
//!   SW.Blocks.OB | FB | FC             a code block: interface + networks
//!   SW.Blocks.GlobalDB | InstanceDB | ArrayDB     a data block
//!   SW.Types.PlcStruct                 a PLC data type
//!   SW.Tags.PlcTagTable                a tag table
//! ```
//!
//! A block becomes one [`Program`] holding one [`Routine`] named after the
//! block, with one [`Rung`] per `CompileUnit` (network), numbered from 1 as
//! TIA Portal does.

use crate::flgnet::{self, NetError};
use crate::interface::{self, InterfaceNotes};
use crate::xmlutil::{
    child, child_text, children_named, elements, is_true, local, schema_tag, text_of, XNode,
};
use crate::{ladder, mltext, opaque, scl, stl, NAME};
use rung_model::reader::ReadError;
use rung_model::{
    Config, DataType, DataTypeKind, Diagnostic, InstructionSet, Language, Location, Node,
    OpaqueBlock, OpaqueReason, Program, ProgramKind, Routine, RoutineBody, Rung, RungContent, Tag,
    TagUsage,
};
use rung_safe::xml::{self, XmlLimits};
use std::collections::{BTreeMap, BTreeSet};

/// TIA Portal versions this reader knows.
pub(crate) const KNOWN_VERSIONS: [&str; 2] = ["V16", "V21"];

/// Block attributes that change behaviour and are compared. Everything else
/// in a block's `AttributeList` (dates, compile state, author fields) is
/// left out.
const BLOCK_SETTINGS: [&str; 10] = [
    "AutoNumber",
    "InstanceOfName",
    "InstanceOfType",
    "IsIECCheckEnabled",
    "MemoryLayout",
    "Number",
    "OfSystemLibElement",
    "OfSystemLibVersion",
    "SecondaryType",
    "SetENOAutomatically",
];

/// How one document is to be read.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Settings<'a> {
    /// File name for diagnostics, when reading a folder.
    pub file: Option<&'a str>,
    /// Language to prefer for titles and comments.
    pub culture: Option<&'a str>,
    /// Group folder shown in the project tree.
    pub folder: Option<&'a str>,
}

/// Everything one document holds.
#[derive(Debug, Default)]
pub(crate) struct Loaded {
    pub programs: Vec<Program>,
    pub data_types: Vec<DataType>,
    pub tags: Vec<Tag>,
    pub diagnostics: Vec<Diagnostic>,
    /// `Engineering version`, such as `V16`.
    pub engineering: Option<String>,
    /// Namespace versions met, such as `FlgNet/v4`.
    pub schemas: BTreeSet<String>,
    /// The `SW.*` objects found, as the file names them.
    pub kinds: Vec<String>,
    /// Facts about the export worth showing, never compared.
    pub properties: Config,
    /// Timestamps present in the file and left out.
    pub timestamps: u64,
    /// `DocumentInfo Created` as written: when the file was exported.
    pub created: Option<String>,
}

/// True when the start of a file looks like a SimaticML document.
pub(crate) fn looks_like(head: &str) -> bool {
    let head = head.trim_start_matches('\u{feff}');
    let Some(position) = head.find("<Document") else {
        return false;
    };
    let after = head.get(position + "<Document".len()..).unwrap_or("");
    let is_root =
        after.starts_with('>') || after.starts_with(char::is_whitespace) || after.starts_with('/');
    // Only declarations and comments may come before the root element.
    let before = head.get(..position).unwrap_or("");
    let clean_start = !before.contains("<")
        || before.trim_start().starts_with("<?")
        || before.trim_start().starts_with("<!--");
    is_root
        && clean_start
        && (after.contains("<Engineering")
            || after.contains("<SW.")
            || after.contains("<DocumentInfo"))
}

/// Parses and reads one SimaticML document.
pub(crate) fn load(
    text: &str,
    settings: &Settings<'_>,
    table: &InstructionSet,
) -> Result<Loaded, ReadError> {
    let document = xml::parse(text, &XmlLimits::default()).map_err(|error| match error {
        rung_safe::SafeError::Xml { message } => ReadError::malformed(NAME, message),
        other => ReadError::refused(NAME, other.to_string()),
    })?;
    let root = document.root_element();
    if local(root) != "Document" {
        return Err(ReadError::malformed(
            NAME,
            format!(
                "the root element is `{}`, not the `Document` of a SimaticML export",
                local(root)
            ),
        ));
    }
    let mut reader = DocumentReader {
        settings,
        table,
        loaded: Loaded::default(),
    };
    for item in elements(root) {
        match local(item) {
            "Engineering" => reader.loaded.engineering = item.attribute("version").map(str::to_string),
            "DocumentInfo" => reader.document_info(item),
            name if name.starts_with("SW.") => {
                reader.loaded.kinds.push(name.to_string());
                reader.object(item);
            }
            other => reader.warn(
                "unrecognised-element",
                Location::project(),
                format!("The file holds a `{other}` section that this reader does not know. It was not read."),
            ),
        }
    }
    Ok(reader.loaded)
}

struct DocumentReader<'s> {
    settings: &'s Settings<'s>,
    table: &'s InstructionSet,
    loaded: Loaded,
}

/// The pieces of a block object every kind shares.
struct Header<'a, 'i> {
    name: String,
    attributes: BTreeMap<&'a str, XNode<'a, 'i>>,
    objects: Option<XNode<'a, 'i>>,
}

impl DocumentReader<'_> {
    fn locate(&self, location: Location) -> Location {
        match self.settings.file {
            Some(file) => location.with_file(file),
            None => location,
        }
    }

    fn warn(&mut self, code: &str, location: Location, message: String) {
        let location = self.locate(location);
        self.loaded
            .diagnostics
            .push(Diagnostic::warning(code, location, message));
    }

    fn info(&mut self, code: &str, location: Location, message: String) {
        let location = self.locate(location);
        self.loaded
            .diagnostics
            .push(Diagnostic::info(code, location, message));
    }

    /// Export date and installed products: shown, never compared.
    fn document_info(&mut self, info: XNode<'_, '_>) {
        if let Some(created) = child_text(info, "Created") {
            self.loaded
                .properties
                .insert("Created".into(), created.trim().to_string());
            self.loaded.timestamps += 1;
            self.loaded.created =
                Some(created.trim().to_string()).filter(|created| !created.is_empty());
        }
        if let Some(setting) = child_text(info, "ExportSetting") {
            self.loaded
                .properties
                .insert("ExportSetting".into(), setting.trim().to_string());
        }
        let mut products = Vec::new();
        if let Some(installed) = child(info, "InstalledProducts") {
            for product in elements(installed).take(64) {
                let name = child_text(product, "DisplayName").unwrap_or_default();
                let version = child_text(product, "DisplayVersion").unwrap_or_default();
                products.push(
                    format!("{} {}", name.trim(), version.trim())
                        .trim()
                        .to_string(),
                );
            }
        }
        if !products.is_empty() {
            self.loaded
                .properties
                .insert("InstalledProducts".into(), products.join("; "));
        }
    }

    fn header<'a, 'i>(&mut self, object: XNode<'a, 'i>) -> Header<'a, 'i> {
        let mut attributes = BTreeMap::new();
        if let Some(list) = child(object, "AttributeList") {
            for attribute in elements(list) {
                let name = local(attribute);
                if name.ends_with("Date") {
                    self.loaded.timestamps += 1;
                }
                attributes.insert(name, attribute);
            }
        }
        let name = attributes
            .get("Name")
            .map(|node| text_of(*node).trim().to_string())
            .filter(|name| !name.is_empty())
            .or_else(|| {
                self.settings.file.map(|file| {
                    file.rsplit_once('.')
                        .map(|(stem, _)| stem)
                        .unwrap_or(file)
                        .to_string()
                })
            })
            .unwrap_or_default();
        Header {
            name,
            attributes,
            objects: child(object, "ObjectList"),
        }
    }

    fn object(&mut self, object: XNode<'_, '_>) {
        let kind = local(object);
        match kind {
            "SW.Blocks.OB" => self.block(object, ProgramKind::OrganizationBlock, true),
            "SW.Blocks.FB" => self.block(object, ProgramKind::FunctionBlock, true),
            "SW.Blocks.FC" => self.block(object, ProgramKind::Function, true),
            "SW.Blocks.GlobalDB" | "SW.Blocks.InstanceDB" | "SW.Blocks.ArrayDB" => {
                self.block(object, ProgramKind::DataBlock, false)
            }
            "SW.Types.PlcStruct" => self.data_type(object),
            "SW.Tags.PlcTagTable" => self.tag_table(object),
            other => self.warn(
                "unsupported-object",
                Location::project(),
                format!("The file holds a `{other}` object. This reader handles blocks, PLC data types and tag tables; the object was not read."),
            ),
        }
    }

    /// Title and comment of a block or type as one description.
    fn description(&self, objects: Option<XNode<'_, '_>>) -> Option<String> {
        let title = mltext::object_text(objects, "Title", self.settings.culture);
        let comment = mltext::object_text(objects, "Comment", self.settings.culture);
        match (title, comment) {
            (Some(title), Some(comment)) => Some(format!("{title}\n{comment}")),
            (title, comment) => title.or(comment),
        }
    }

    fn members(&mut self, header: &Header<'_, '_>, for_type: bool, owner: &str) -> Vec<Tag> {
        let Some(sections) = header
            .attributes
            .get("Interface")
            .and_then(|node| child(*node, "Sections"))
        else {
            return Vec::new();
        };
        if let Some(schema) = schema_tag(sections) {
            self.loaded.schemas.insert(schema);
        }
        let mut notes = InterfaceNotes::default();
        let tags = interface::read_sections(sections, for_type, self.settings.culture, &mut notes);
        if notes.truncated {
            self.warn(
                "members-too-deep",
                Location::program(owner),
                format!("Members of `{owner}` are nested deeper than {} levels. The deepest ones were not read.", interface::MAX_MEMBER_DEPTH),
            );
        }
        tags
    }

    fn block(&mut self, object: XNode<'_, '_>, kind: ProgramKind, has_code: bool) {
        let header = self.header(object);
        let name = header.name.clone();
        let language = header
            .attributes
            .get("ProgrammingLanguage")
            .map(|node| text_of(*node).trim().to_string());
        let mut program = Program::new(name.clone());
        program.kind = kind;
        program.folder = self.settings.folder.map(str::to_string);
        program.description = self.description(header.objects);
        program.tags = self.members(&header, false, &name);
        for key in BLOCK_SETTINGS {
            if let Some(node) = header.attributes.get(key) {
                program
                    .config
                    .insert(key.to_string(), text_of(*node).trim().to_string());
            }
        }
        program.safety = language.as_deref().is_some_and(is_safety_language);

        if has_code {
            let marked_protected = header
                .attributes
                .get("IsKnowHowProtected")
                .is_some_and(|node| is_true(&text_of(*node)));
            let routine = self.routine(&header, language.as_deref(), marked_protected);
            program.safety = program.safety || routine.safety;
            program.routines.push(routine);
        }
        self.loaded.programs.push(program);
    }

    fn routine(
        &mut self,
        header: &Header<'_, '_>,
        language: Option<&str>,
        marked_protected: bool,
    ) -> Routine {
        let name = header.name.as_str();
        let mut routine = Routine {
            name: name.to_string(),
            language: model_language(language.unwrap_or("")),
            source_language: language.map(str::to_string),
            safety: language.is_some_and(is_safety_language),
            ..Routine::default()
        };
        let units: Vec<XNode<'_, '_>> = header
            .objects
            .map(|list| children_named(list, "SW.Blocks.CompileUnit").collect())
            .unwrap_or_default();

        if units.is_empty() {
            // TIA Portal writes only the interface of a know-how-protected
            // block that was not unlocked for the export.
            routine.body = RoutineBody::Opaque(OpaqueBlock::new(
                "KnowHowProtected",
                OpaqueReason::Protected,
                "",
            ));
            let why = if marked_protected {
                "is marked know-how protected and the file holds no networks for it"
            } else {
                "has an interface but no networks in this file, which is what TIA Portal writes for a know-how-protected block that was not unlocked"
            };
            self.warn(
                "protected-routine",
                Location::routine(name, name),
                format!("`{name}` {why}. Its logic is not in the file, so it cannot be shown or compared."),
            );
            return routine;
        }
        if marked_protected {
            self.info(
                "protected-routine",
                Location::routine(name, name),
                format!("`{name}` is marked know-how protected. The file was exported with the block unlocked, so its networks are shown."),
            );
        }

        let mut tally = Tally::default();
        let mut rungs = Vec::with_capacity(units.len().min(4096));
        for (index, unit) in units.into_iter().enumerate() {
            let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
            let rung = self.network(unit, number, name, language, &mut tally);
            rungs.push(rung);
        }
        routine.safety = routine.safety || tally.safety;
        routine.body = match rungs.as_mut_slice() {
            // An SCL block is one piece of text in the editor, not a network.
            [Rung {
                content:
                    RungContent::Text {
                        language: Language::StructuredText,
                        lines,
                    },
                label: None,
                ..
            }] if routine.language == Language::StructuredText => {
                RoutineBody::Text(std::mem::take(lines))
            }
            _ => RoutineBody::Rungs(rungs),
        };
        self.report(name, &tally);
        routine
    }

    fn network(
        &mut self,
        unit: XNode<'_, '_>,
        number: u32,
        block: &str,
        block_language: Option<&str>,
        tally: &mut Tally,
    ) -> Rung {
        let attributes = child(unit, "AttributeList");
        let language = attributes
            .and_then(|list| child_text(list, "ProgrammingLanguage"))
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .or_else(|| block_language.map(str::to_string))
            .unwrap_or_default();
        tally.safety = tally.safety || is_safety_language(&language);
        let source = attributes
            .and_then(|list| child(list, "NetworkSource"))
            .and_then(|node| elements(node).next());
        let objects = child(unit, "ObjectList");
        let location = Location::routine(block, block).with_rung(number);

        let mut rung = Rung {
            number,
            title: mltext::object_text(objects, "Title", self.settings.culture),
            comment: mltext::object_text(objects, "Comment", self.settings.culture),
            ..Rung::default()
        };
        let plain = language.strip_prefix("F_").unwrap_or(&language);
        let Some(source) = source else {
            match plain {
                "FBD" => tally.fbd += 1,
                "GRAPH" => tally.graph += 1,
                _ => {}
            }
            rung.content = empty_network(plain, &language);
            return rung;
        };
        if let Some(schema) = schema_tag(source) {
            self.loaded.schemas.insert(schema);
        }

        rung.content = match local(source) {
            "FlgNet" => {
                let parsed = flgnet::parse(source)
                    .and_then(|net| flgnet::classify(&net).map(|wiring| (net, wiring)));
                match parsed {
                    Ok((net, wiring)) => {
                        if net.labels.len() > 1 {
                            self.warn(
                                "several-labels",
                                location.clone(),
                                format!("Network {number} of `{block}` declares {} jump labels. Only the first is shown.", net.labels.len()),
                            );
                        }
                        rung.label = net.labels.first().cloned();
                        if plain == "LAD" {
                            match ladder::build(&net, &wiring, self.table) {
                                Ok(tree) => RungContent::Ladder(tree),
                                Err(error) => {
                                    let text = opaque::graph_text(&net, &wiring, self.table);
                                    self.opaque_network(
                                        &language, &text, error, location, block, number,
                                    )
                                }
                            }
                        } else {
                            if plain == "FBD" {
                                tally.fbd += 1;
                            } else {
                                tally.other.insert(language.clone());
                            }
                            let text = opaque::graph_text(&net, &wiring, self.table);
                            RungContent::Opaque(OpaqueBlock::new(
                                language.clone(),
                                OpaqueReason::Unsupported,
                                &text,
                            ))
                        }
                    }
                    Err(error) => {
                        let text = opaque::xml_outline(source, true, self.table);
                        self.opaque_network(&language, &text, error, location, block, number)
                    }
                }
            }
            "StructuredText" => match scl::reconstruct(source) {
                Ok(rebuilt) => {
                    tally.scl_notes.extend(rebuilt.notes);
                    RungContent::Text {
                        language: Language::StructuredText,
                        lines: rung_model::text::split_lines(&rebuilt.text),
                    }
                }
                Err(error) => {
                    let text = opaque::xml_outline(source, false, self.table);
                    self.opaque_network(&language, &text, error, location, block, number)
                }
            },
            "StatementList" => match stl::render(source) {
                Ok(lines) => {
                    tally.stl += 1;
                    RungContent::Text {
                        language: Language::InstructionList,
                        lines,
                    }
                }
                Err(error) => {
                    let text = opaque::xml_outline(source, false, self.table);
                    self.opaque_network(&language, &text, error, location, block, number)
                }
            },
            "Graph" => {
                tally.graph += 1;
                let text = opaque::xml_outline(source, false, self.table);
                RungContent::Opaque(OpaqueBlock::new("GRAPH", OpaqueReason::Unsupported, &text))
            }
            other => {
                let text = opaque::xml_outline(source, false, self.table);
                let error = NetError::Unrecognised(format!("a network source named `{other}`"));
                self.opaque_network(&language, &text, error, location, block, number)
            }
        };
        rung
    }

    /// Keeps a network as an opaque block and says why.
    fn opaque_network(
        &mut self,
        language: &str,
        text: &str,
        error: NetError,
        location: Location,
        block: &str,
        number: u32,
    ) -> RungContent {
        let (reason, code, lead) = match &error {
            NetError::Malformed(_) => (
                OpaqueReason::Unrecognised,
                "malformed-network",
                "is damaged",
            ),
            NetError::Unrecognised(_) => (
                OpaqueReason::Unrecognised,
                "unrecognised-network",
                "holds something this reader does not draw",
            ),
            NetError::NotSeriesParallel(_) => (
                OpaqueReason::NotSeriesParallel,
                "not-series-parallel",
                "is not a plain series and parallel circuit",
            ),
        };
        self.warn(
            code,
            location,
            format!(
                "Network {number} of `{block}` {lead}: {}. It is kept as text and compared as text, not drawn.",
                error.message()
            ),
        );
        let kind = if language.is_empty() {
            "Network"
        } else {
            language
        };
        RungContent::Opaque(OpaqueBlock::new(kind, reason, text))
    }

    /// One diagnostic per block for each kind of network kept as text.
    fn report(&mut self, block: &str, tally: &Tally) {
        let location = Location::routine(block, block);
        if tally.fbd > 0 {
            self.warn(
                "opaque-fbd",
                location.clone(),
                format!("`{block}` has {} function block diagram network(s). They are not drawn yet; each is kept as a list of instructions and connections and compared as text.", tally.fbd),
            );
        }
        if tally.graph > 0 {
            self.warn(
                "opaque-graph",
                location.clone(),
                format!("`{block}` is a GRAPH sequencer. It is not drawn yet; it is kept as an outline of the file's content and compared as text."),
            );
        }
        if tally.stl > 0 {
            self.warn(
                "stl-best-effort",
                location.clone(),
                format!("`{block}` has {} statement list network(s). They are written as lines in international mnemonics, a call with one line per parameter; the layout is best-effort.", tally.stl),
            );
        }
        for language in &tally.other {
            self.warn(
                "opaque-network-language",
                location.clone(),
                format!("`{block}` has networks in `{language}`, which this reader does not draw. They are kept as a list of instructions and connections."),
            );
        }
        if !tally.scl_notes.is_empty() {
            let notes: Vec<&str> = tally.scl_notes.iter().map(String::as_str).take(8).collect();
            self.info(
                "scl-best-effort",
                location,
                format!("The SCL text of `{block}` was rebuilt from tokens and is best-effort where it holds: {}.", notes.join("; ")),
            );
        }
    }

    fn data_type(&mut self, object: XNode<'_, '_>) {
        let header = self.header(object);
        let name = header.name.clone();
        let data_type = DataType {
            name: name.clone(),
            description: self.description(header.objects),
            kind: DataTypeKind::Struct,
            members: self.members(&header, true, &name),
            safety: header
                .attributes
                .get("IsFailsafeCompliant")
                .is_some_and(|node| is_true(&text_of(*node))),
            ..DataType::default()
        };
        self.loaded.data_types.push(data_type);
    }

    fn tag_table(&mut self, object: XNode<'_, '_>) {
        let header = self.header(object);
        let table_name = header.name.clone();
        let Some(objects) = header.objects else {
            return;
        };
        let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
        for entry in elements(objects) {
            match local(entry) {
                "SW.Tags.PlcTag" => {
                    let Some(attributes) = child(entry, "AttributeList") else {
                        continue;
                    };
                    let field = |name: &str| {
                        child_text(attributes, name).map(|text| text.trim().to_string())
                    };
                    let mut tag = Tag::new(
                        field("Name").unwrap_or_default(),
                        field("DataTypeName").unwrap_or_default(),
                    );
                    tag.usage = TagUsage::Global;
                    tag.address = field("LogicalAddress").filter(|address| !address.is_empty());
                    tag.description = mltext::object_text(
                        child(entry, "ObjectList"),
                        "Comment",
                        self.settings.culture,
                    );
                    let mut exposure = Vec::new();
                    for name in ["ExternalAccessible", "ExternalVisible", "ExternalWritable"] {
                        // All three default to true.
                        if let Some(value) = field(name).filter(|value| !is_true(value)) {
                            exposure.push(format!("{name}={value}"));
                        }
                    }
                    if !exposure.is_empty() {
                        tag.external_access = Some(exposure.join(","));
                    }
                    self.loaded.tags.push(tag);
                }
                "MultilingualText" => {}
                other => *skipped.entry(other.to_string()).or_default() += 1,
            }
        }
        for (kind, count) in skipped {
            self.loaded.diagnostics.push(Diagnostic::error(
                "tag-table-entry-not-read",
                self.locate(Location::project().with_detail(table_name.clone())),
                format!("The tag table `{table_name}` holds {count} `{kind}` entr{}. This reader lists PLC tags only; these were not read.", if count == 1 { "y" } else { "ies" }),
            ));
        }
    }
}

/// What a block's networks held that is worth one diagnostic each.
#[derive(Default)]
struct Tally {
    fbd: usize,
    graph: usize,
    stl: usize,
    other: BTreeSet<String>,
    scl_notes: BTreeSet<String>,
    safety: bool,
}

/// Fail-safe blocks have a programming language that starts with `F_`.
pub(crate) fn is_safety_language(language: &str) -> bool {
    language.starts_with("F_")
}

/// The model language for a TIA Portal language name.
pub(crate) fn model_language(language: &str) -> Language {
    match language.strip_prefix("F_").unwrap_or(language) {
        "LAD" => Language::Ladder,
        "FBD" => Language::FunctionBlock,
        "SCL" => Language::StructuredText,
        "STL" => Language::InstructionList,
        "GRAPH" => Language::SequentialChart,
        _ => Language::Other(language.to_string()),
    }
}

/// A network with nothing in it.
fn empty_network(plain_language: &str, language: &str) -> RungContent {
    match plain_language {
        "LAD" | "" => RungContent::Ladder(Node::wire()),
        "SCL" => RungContent::Text {
            language: Language::StructuredText,
            lines: Vec::new(),
        },
        "STL" => RungContent::Text {
            language: Language::InstructionList,
            lines: Vec::new(),
        },
        _ => RungContent::Opaque(OpaqueBlock::new(language, OpaqueReason::Unsupported, "")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testnet::{block_xml, flgnet_xml};
    use rung_model::Severity;

    fn read(text: &str) -> Loaded {
        load(text, &Settings::default(), &crate::instructions::table()).unwrap()
    }

    fn codes(loaded: &Loaded) -> Vec<&str> {
        loaded.diagnostics.iter().map(|d| d.code.as_str()).collect()
    }

    fn rungs(loaded: &Loaded) -> &[Rung] {
        loaded.programs[0].routines[0].rungs()
    }

    const CHAIN: &str = "acc a #a\nacc b #b\npart c Contact\npart k Coil\nwire rail c.in\nwire a c.operand\nwire c.out k.in\nwire b k.operand";
    const BRIDGE: &str = "acc a #a\nacc b #b\nacc x #x\nacc y #y
        part c1 Contact\npart c2 Contact\npart o O\npart k1 Coil\npart k2 Coil
        wire rail c1.in c2.in\nwire a c1.operand\nwire b c2.operand
        wire c1.out o.in1 k2.in\nwire c2.out o.in2\nwire o.out k1.in\nwire x k1.operand\nwire y k2.operand";

    #[test]
    fn recognising_a_document() {
        assert!(looks_like("\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<Document>\r\n  <Engineering version=\"V16\" />"));
        assert!(looks_like("<Document><SW.Blocks.FC ID=\"0\">"));
        assert!(!looks_like(
            "<?xml version=\"1.0\"?><project xmlns=\"http://www.plcopen.org/xml/tc6_0201\">"
        ));
        assert!(!looks_like("<RSLogix5000Content><Document><Engineering/>"));
        assert!(!looks_like("<Documents><Engineering/>"));
        assert!(!looks_like("<Document><Other/></Document>"));
        assert!(!looks_like(""));
    }

    #[test]
    fn another_root_element_is_an_error() {
        let table = crate::instructions::table();
        for text in [
            "<Other/>",
            "<Document",
            "",
            "<!DOCTYPE x [<!ENTITY a \"b\">]><Document/>",
        ] {
            assert!(load(text, &Settings::default(), &table).is_err(), "{text}");
        }
    }

    #[test]
    fn ladder_networks_become_trees_numbered_from_one() {
        let loaded = read(&block_xml(
            "SW.Blocks.FC",
            "LAD",
            &[
                ("LAD", flgnet_xml(CHAIN, 0, false)),
                ("LAD", String::new()),
                ("LAD", flgnet_xml(CHAIN, 0, false)),
            ],
        ));
        let program = &loaded.programs[0];
        assert_eq!(
            (program.name.as_str(), &program.kind),
            ("Block", &ProgramKind::Function)
        );
        assert_eq!(program.config.get("Number").map(String::as_str), Some("1"));
        let routine = &program.routines[0];
        assert_eq!(
            (routine.name.as_str(), &routine.language),
            ("Block", &Language::Ladder)
        );
        assert_eq!(routine.source_language.as_deref(), Some("LAD"));
        let lines: Vec<(u32, String)> = routine
            .rungs()
            .iter()
            .map(|r| (r.number, r.canonical_line()))
            .collect();
        assert_eq!(
            lines,
            vec![
                (1, "Contact(#a) Coil(#b)".to_string()),
                (2, String::new()),
                (3, "Contact(#a) Coil(#b)".to_string())
            ]
        );
        assert!(loaded.diagnostics.is_empty());
        assert_eq!(loaded.schemas.iter().collect::<Vec<_>>(), vec!["FlgNet/v4"]);
        assert_eq!(loaded.engineering.as_deref(), Some("V16"));
    }

    #[test]
    fn function_block_diagrams_are_kept_opaque_with_a_diagnostic() {
        let fbd = "acc a #a\nacc b #b\nacc q #q\npart and A\npart out Coil\nwire a and.in1\nwire b and.in2\nwire and.out out.in\nwire q out.operand";
        let first = read(&block_xml(
            "SW.Blocks.FB",
            "FBD",
            &[("FBD", flgnet_xml(fbd, 0, false))],
        ));
        let RungContent::Opaque(block) = &rungs(&first)[0].content else {
            panic!("not opaque")
        };
        assert_eq!(
            (block.kind.as_str(), block.reason),
            ("FBD", OpaqueReason::Unsupported)
        );
        assert_eq!(
            block.text,
            "n1 A(in1:=#a,in2:=#b)\nn2 Coil(#q)\nn1.out -> n2.in"
        );
        assert_eq!(codes(&first), vec!["opaque-fbd"]);
        assert_eq!(
            first.programs[0].routines[0].language,
            Language::FunctionBlock
        );
        // A second export with other counters and order compares equal.
        let second = read(&block_xml(
            "SW.Blocks.FB",
            "FBD",
            &[("FBD", flgnet_xml(fbd, 90, true))],
        ));
        assert_eq!(
            rungs(&first)[0].fingerprint(),
            rungs(&second)[0].fingerprint()
        );
    }

    #[test]
    fn a_network_that_is_not_series_parallel_is_kept_opaque() {
        let loaded = read(&block_xml(
            "SW.Blocks.FC",
            "LAD",
            &[("LAD", flgnet_xml(BRIDGE, 0, false))],
        ));
        let RungContent::Opaque(block) = &rungs(&loaded)[0].content else {
            panic!("not opaque")
        };
        assert_eq!(
            (block.kind.as_str(), block.reason),
            ("LAD", OpaqueReason::NotSeriesParallel)
        );
        assert!(
            block
                .text
                .contains("rail -> n3.in\nrail -> n4.in\nn3.out -> n2.in"),
            "{}",
            block.text
        );
        assert_eq!(codes(&loaded), vec!["not-series-parallel"]);
        assert_eq!(loaded.diagnostics[0].severity, Severity::Warning);
        assert_eq!(loaded.diagnostics[0].location.rung, Some(1));
        let again = read(&block_xml(
            "SW.Blocks.FC",
            "LAD",
            &[("LAD", flgnet_xml(BRIDGE, 33, true))],
        ));
        assert_eq!(
            rungs(&loaded)[0].fingerprint(),
            rungs(&again)[0].fingerprint()
        );
    }

    #[test]
    fn a_damaged_network_is_kept_and_reported_never_dropped() {
        let dangling = flgnet_xml(
            "part c Contact\nwire rail c.in\nwire c.out ghost.in",
            0,
            false,
        );
        let unknown_operand = flgnet_xml(CHAIN, 0, false).replace("LocalVariable", "Statusword");
        let loaded = read(&block_xml(
            "SW.Blocks.FC",
            "LAD",
            &[
                ("LAD", dangling),
                ("LAD", unknown_operand),
                ("LAD", "<Mystery><X UId=\"4\"/></Mystery>".to_string()),
            ],
        ));
        assert_eq!(
            codes(&loaded),
            vec![
                "malformed-network",
                "unrecognised-network",
                "unrecognised-network"
            ]
        );
        for rung in rungs(&loaded) {
            let RungContent::Opaque(block) = &rung.content else {
                panic!("not opaque")
            };
            assert_eq!(block.reason, OpaqueReason::Unrecognised);
            assert!(!block.text.is_empty());
        }
        let RungContent::Opaque(first) = &rungs(&loaded)[0].content else {
            panic!()
        };
        assert!(first.text.contains("UId=\"9999\""), "{}", first.text);
    }

    #[test]
    fn safety_blocks_are_marked_from_the_f_language() {
        let loaded = read(&block_xml(
            "SW.Blocks.FB",
            "F_LAD",
            &[("F_LAD", flgnet_xml(CHAIN, 0, false))],
        ));
        let program = &loaded.programs[0];
        assert!(program.safety && program.routines[0].safety);
        assert_eq!(program.routines[0].language, Language::Ladder);
        assert_eq!(
            program.routines[0].source_language.as_deref(),
            Some("F_LAD")
        );
        assert_eq!(rungs(&loaded)[0].canonical_line(), "Contact(#a) Coil(#b)");
        // A standard block with one fail-safe network is still marked.
        let mixed = read(&block_xml(
            "SW.Blocks.FB",
            "LAD",
            &[("F_FBD", String::new())],
        ));
        assert!(mixed.programs[0].safety);
        let standard = read(&block_xml(
            "SW.Blocks.FB",
            "LAD",
            &[("LAD", flgnet_xml(CHAIN, 0, false))],
        ));
        assert!(!standard.programs[0].safety);
        assert_ne!(
            standard.programs[0].routines[0].fingerprint(),
            program.routines[0].fingerprint()
        );
    }

    #[test]
    fn a_block_without_networks_is_protected_and_stays_closed() {
        let interface_only = block_xml("SW.Blocks.FB", "LAD", &[]);
        let loaded = read(&interface_only);
        let routine = &loaded.programs[0].routines[0];
        assert!(routine.is_protected());
        assert_eq!(codes(&loaded), vec!["protected-routine"]);
        assert_eq!(loaded.diagnostics[0].severity, Severity::Warning);

        let marked = interface_only.replace(
            "<Number>",
            "<IsKnowHowProtected>true</IsKnowHowProtected><Number>",
        );
        assert!(read(&marked).diagnostics[0]
            .message
            .contains("marked know-how protected"));

        let unlocked = block_xml(
            "SW.Blocks.FB",
            "LAD",
            &[("LAD", flgnet_xml(CHAIN, 0, false))],
        )
        .replace(
            "<Number>",
            "<IsKnowHowProtected>true</IsKnowHowProtected><Number>",
        );
        let loaded = read(&unlocked);
        assert!(!loaded.programs[0].routines[0].is_protected());
        assert_eq!(loaded.diagnostics[0].severity, Severity::Info);
        // Data blocks have no networks and are not "protected".
        let db = read(&block_xml("SW.Blocks.GlobalDB", "DB", &[]));
        assert!(db.programs[0].routines.is_empty() && db.diagnostics.is_empty());
        assert_eq!(db.programs[0].kind, ProgramKind::DataBlock);
    }

    #[test]
    fn scl_stl_and_graph_networks() {
        let scl = r##"<StructuredText xmlns="http://www.siemens.com/automation/Openness/SW/NetworkSource/StructuredText/v3"><Access Scope="LocalVariable" UId="21"><Symbol UId="22"><Component Name="x" UId="23"/></Symbol></Access><Blank UId="24"/><Token Text=":=" UId="25"/><Blank UId="26"/><Access Scope="LiteralConstant" UId="27"><Constant UId="28"><ConstantValue UId="29">1</ConstantValue></Constant></Access><Token Text=";" UId="30"/><NewLine UId="31"/><Token Text="RETURN" UId="32"/><Token Text=";" UId="33"/></StructuredText>"##;
        // A block written in SCL is one text, not a list of networks.
        let whole = read(&block_xml(
            "SW.Blocks.FC",
            "SCL",
            &[("SCL", scl.to_string())],
        ));
        assert_eq!(
            whole.programs[0].routines[0].lines(),
            ["#x := 1;", "RETURN;"]
        );
        assert_eq!(
            whole.programs[0].routines[0].language,
            Language::StructuredText
        );
        assert!(whole.schemas.contains("StructuredText/v3"));

        let stl = r##"<StatementList xmlns="http://www.siemens.com/automation/Openness/SW/NetworkSource/StatementList/v4"><StlStatement UId="21"><StlToken Text="A" UId="22"/><Access Scope="LocalVariable" UId="23"><Symbol><Component Name="x"/></Symbol></Access></StlStatement></StatementList>"##;
        let graph = r##"<Graph xmlns="http://www.siemens.com/automation/Openness/SW/NetworkSource/Graph/v5"><Sequence><Steps><Step Number="1" Init="true" Name="Step1"/></Steps></Sequence></Graph>"##;
        let mixed = read(&block_xml(
            "SW.Blocks.FB",
            "LAD",
            &[
                ("SCL", scl.to_string()),
                ("STL", stl.to_string()),
                ("GRAPH", graph.to_string()),
                ("SCL", String::new()),
            ],
        ));
        let lines: Vec<String> = rungs(&mixed).iter().map(Rung::canonical_line).collect();
        assert_eq!(
            lines,
            vec![
                "text st `#x := 1;\\nRETURN;`",
                "text il `A #x`",
                "opaque GRAPH unsupported `Graph\\n  Sequence\\n    Steps\\n      Step Init=\"true\" Name=\"Step1\" Number=\"1\"`",
                "text st ``",
            ]
        );
        assert_eq!(codes(&mixed), vec!["opaque-graph", "stl-best-effort"]);
    }

    #[test]
    fn titles_comments_and_volatile_attributes() {
        let text = block_xml(
            "SW.Blocks.FC",
            "LAD",
            &[("LAD", flgnet_xml(CHAIN, 0, false))],
        );
        let titled = text.replace(
            "</AttributeList></SW.Blocks.CompileUnit>",
            r#"</AttributeList><ObjectList>
              <MultilingualText ID="4" CompositionName="Comment"><ObjectList><MultilingualTextItem ID="5" CompositionName="Items"><AttributeList><Culture>en-US</Culture><Text>Why it is here</Text></AttributeList></MultilingualTextItem></ObjectList></MultilingualText>
              <MultilingualText ID="6" CompositionName="Title"><ObjectList>
                <MultilingualTextItem ID="7" CompositionName="Items"><AttributeList><Culture>de-DE</Culture><Text>Anlauf</Text></AttributeList></MultilingualTextItem>
                <MultilingualTextItem ID="8" CompositionName="Items"><AttributeList><Culture>en-US</Culture><Text>Start</Text></AttributeList></MultilingualTextItem>
              </ObjectList></MultilingualText></ObjectList></SW.Blocks.CompileUnit>"#,
        );
        let english = read(&titled);
        assert_eq!(rungs(&english)[0].title.as_deref(), Some("Start"));
        assert_eq!(
            rungs(&english)[0].comment.as_deref(),
            Some("Why it is here")
        );
        let table = crate::instructions::table();
        let german = load(
            &titled,
            &Settings {
                culture: Some("de-DE"),
                ..Settings::default()
            },
            &table,
        )
        .unwrap();
        assert_eq!(rungs(&german)[0].title.as_deref(), Some("Anlauf"));

        // Dates, compile state and author fields do not reach the model.
        let stamped = titled.replace(
            "<Number>",
            "<CompileDate>2026-01-01T00:00:00Z</CompileDate><ModifiedDate>2026-01-02T00:00:00Z</ModifiedDate><IsConsistent>true</IsConsistent><HeaderAuthor>someone</HeaderAuthor><Number>",
        );
        let with_stamps = read(&stamped);
        assert_eq!(with_stamps.timestamps, 2);
        assert_eq!(with_stamps.programs[0].config, english.programs[0].config);
        assert_eq!(
            with_stamps.programs[0].routines[0].fingerprint(),
            english.programs[0].routines[0].fingerprint()
        );
        // Titles and comments are documentation: the plain block has the same logic.
        assert_eq!(
            read(&text).programs[0].routines[0].fingerprint(),
            english.programs[0].routines[0].fingerprint()
        );
    }

    #[test]
    fn data_types_and_tag_tables() {
        let udt = r#"<Document><Engineering version="V21"/><SW.Types.PlcStruct ID="0"><AttributeList>
            <Interface><Sections xmlns="http://www.siemens.com/automation/Openness/SW/Interface/v5"><Section Name="None"><Member Name="Speed" Datatype="Real"/></Section></Sections></Interface>
            <IsFailsafeCompliant>true</IsFailsafeCompliant><Name>UT_Drive</Name></AttributeList></SW.Types.PlcStruct></Document>"#;
        let loaded = read(udt);
        let data_type = &loaded.data_types[0];
        assert_eq!(
            (
                data_type.name.as_str(),
                data_type.safety,
                data_type.members.len()
            ),
            ("UT_Drive", true, 1)
        );
        assert_eq!(data_type.members[0].usage, TagUsage::Member);
        assert!(loaded.schemas.contains("Interface/v5"));

        let table = r#"<Document><Engineering version="V16"/><SW.Tags.PlcTagTable ID="0"><AttributeList><Name>IO</Name></AttributeList><ObjectList>
            <SW.Tags.PlcTag ID="1" CompositionName="Tags"><AttributeList><DataTypeName>Bool</DataTypeName><ExternalAccessible>true</ExternalAccessible><ExternalVisible>true</ExternalVisible><ExternalWritable>false</ExternalWritable><LogicalAddress>%I0.0</LogicalAddress><Name>Start_PB</Name></AttributeList>
              <ObjectList><MultilingualText ID="2" CompositionName="Comment"><ObjectList><MultilingualTextItem ID="3" CompositionName="Items"><AttributeList><Culture>en-US</Culture><Text>Start button</Text></AttributeList></MultilingualTextItem></ObjectList></MultilingualText></ObjectList></SW.Tags.PlcTag>
            <SW.Tags.PlcUserConstant ID="4" CompositionName="UserConstants"><AttributeList><DataTypeName>Int</DataTypeName><Name>MAX</Name><Value>5</Value></AttributeList></SW.Tags.PlcUserConstant>
            </ObjectList></SW.Tags.PlcTagTable></Document>"#;
        let loaded = read(table);
        let tag = &loaded.tags[0];
        assert_eq!(
            (tag.name.as_str(), tag.data_type.as_str(), &tag.usage),
            ("Start_PB", "Bool", &TagUsage::Global)
        );
        assert_eq!(tag.address.as_deref(), Some("%I0.0"));
        assert_eq!(tag.description.as_deref(), Some("Start button"));
        assert_eq!(
            tag.external_access.as_deref(),
            Some("ExternalWritable=false")
        );
        assert_eq!(codes(&loaded), vec!["tag-table-entry-not-read"]);
        assert_eq!(loaded.diagnostics[0].severity, Severity::Error);
    }

    #[test]
    fn objects_this_reader_does_not_know_are_reported() {
        let loaded = read(
            r#"<Document><Engineering version="V16"/><SW.TechnologicalObjects.TechnologicalInstanceDB ID="0"/><Odd/></Document>"#,
        );
        assert_eq!(
            codes(&loaded),
            vec!["unsupported-object", "unrecognised-element"]
        );
        assert!(loaded.programs.is_empty());
        assert_eq!(loaded.kinds.len(), 1);
    }
}
