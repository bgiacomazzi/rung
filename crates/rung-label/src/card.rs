//! The card of a tag: what a reader, or a model, is given to say what the
//! tag is for.
//!
//! A card is plain text. Every line starts with a fixed label or an indent,
//! so nothing from a file can pose as another line of the card:
//!
//! ```text
//! id: 3f2a9c0d11ab/program:Mixer/Start_PB
//! tag: Start_PB
//! scope: program Mixer
//! controller: Line4 (1756-L83E)
//! type: BOOL
//! description: Operator start push button
//! uses in logic: 2, in 2 rungs or lines
//! read: XIC 2
//! never written in logic
//! shown: 2 of 2 places
//! [reads] Mixer / Main rung 0
//!     comment: Start and stop
//!     XIC(Start_PB) XIO(Stop_PB) OTE(Run)
//! [reads] Mixer / Sequence line 12
//!       IF Ready THEN
//!     > Step := Step + BOOL_TO_INT(Start_PB);
//!       END_IF;
//! ```
//!
//! The text is what the label models are trained on. Its layout comes from
//! the training pipeline's first card writer, oddities included; each is
//! marked "As the pipeline" where it is kept. Changing any of it changes
//! the model's input: see [`CARD_VERSION`](crate::CARD_VERSION).
//!
//! The lines that count uses (`read:`, `written:`, `members:`) name each
//! instruction as the rung lines below them do: by its canonical mnemonic,
//! written as [`canonical::node_text`] writes it.

use crate::index::{Entry, Index, OwnerKind, Unit, UnitLogic};
use crate::text::{clean, clean_some, clean_to, head, lower, strip};
use rung_model::{canonical, Access, Convention, DataType, Node, Project, Tag, TagKind, TagUsage};
use rung_xref::{Binding, Reference};
use std::collections::{HashMap, HashSet};

/// Places shown on one card at most.
const MAX_USES_SHOWN: usize = 6;
/// The longest rung or text line shown whole, in characters.
const RUNG_CHARS: usize = 400;
/// What is kept of a long rung at its start and at its end.
const RUNG_EDGE_CHARS: usize = 110;
/// The longest line shown above or below a text line.
const NEIGHBOUR_CHARS: usize = 160;
/// How many lines above and below a text line are looked at for a
/// neighbour that is not blank.
const NEIGHBOUR_REACH: usize = 3;
const COMMENT_CHARS: usize = 200;
const DESCRIPTION_CHARS: usize = 300;
/// Calls shown for a parameter of a block at most.
const MAX_CALLS_SHOWN: usize = 3;
/// The longest connection shown for a call.
const CALL_CHARS: usize = 120;
/// Characters of the project identifier that go on the `id:` line.
const PROJECT_ID_CHARS: usize = 12;

/// Which tag: its program (`None` at controller scope) and its name, both
/// exactly as the file writes them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TagRef {
    /// The program that declares the tag; `None` for a controller tag.
    pub program: Option<String>,
    /// The tag's name.
    pub name: String,
}

impl TagRef {
    /// A controller-scope tag.
    pub fn controller(name: impl Into<String>) -> Self {
        Self {
            program: None,
            name: name.into(),
        }
    }

    /// A program-scope tag.
    pub fn program(program: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            program: Some(program.into()),
            name: name.into(),
        }
    }
}

/// The cards of one project.
///
/// Building it reads the whole project once; after that each card is made
/// from memory. Controller-scope and program-scope tags have cards. Add-On
/// Instruction parameters and local tags have none.
pub struct Cards<'p> {
    index: Index<'p>,
    /// Cleaned controller name and processor, for the `controller:` line.
    controller_name: String,
    processor: String,
    /// The user data types by name. As the pipeline: of two data types
    /// with one name, the later one.
    user_types: HashMap<&'p str, &'p DataType>,
    /// Names of the Add-On Instructions.
    add_ons: HashSet<&'p str>,
    /// Outside Logix, what each program, block or list is, in the
    /// cross-reference's words (`data block`, `global variable list`).
    /// Empty for a Logix project: its cards say `scope: program X` of every
    /// scope that is not the controller's.
    owner_words: HashMap<&'p str, String>,
    /// The entries that have a card, in project order, each with its id.
    carded: Vec<(usize, String)>,
    /// Where each tag that has a card stands in `carded`, by its scope and
    /// name as the file writes them; the first of two with the same.
    place_of: HashMap<(Option<&'p str>, &'p str), usize>,
}

/// Text that many cards of one project share, kept while several cards
/// are written so that it is made once: a rung is shown on the card of
/// every tag it uses, and an instruction is named on the card of every tag
/// it is used with. What is kept is exactly what would be made again.
#[derive(Default)]
struct Shared<'a> {
    /// The line of a ladder rung, by the number of its unit.
    rungs: HashMap<usize, String>,
    /// An instruction's name as a card shows it, by its name in the file.
    instructions: HashMap<&'a str, String>,
}

impl<'a> Shared<'a> {
    /// The rung of unit `unit` on one line, cleaned.
    fn rung(&mut self, unit: usize, node: &Node) -> &str {
        self.rungs
            .entry(unit)
            .or_insert_with(|| clean(&canonical::node_text(node)))
    }

    /// [`instruction_shown`] of `name`.
    fn instruction(&mut self, name: &'a str) -> &str {
        self.instructions
            .entry(name)
            .or_insert_with(|| instruction_shown(name))
    }
}

impl<'p> Cards<'p> {
    /// Reads `project`. `project_id` tells projects apart on the `id:` line;
    /// the pipeline uses the SHA-256 of the file in hex, of which the first
    /// 12 characters are kept.
    pub fn new(project: &'p Project, project_id: &str) -> Self {
        let controller = &project.controller;
        let index = Index::new(project);
        let project_id = head(&clean(project_id), PROJECT_ID_CHARS).to_string();
        let logix = project.source.convention == Convention::Rockwell;
        let mut owner_words = HashMap::new();
        if !logix {
            for program in &controller.programs {
                if let Some(container) = index.filed.container(&program.name) {
                    owner_words
                        .entry(program.name.as_str())
                        .or_insert_with(|| clean_to(&container.kind, 40));
                }
            }
        }

        let mut carded = Vec::new();
        let mut place_of = HashMap::new();
        let mut seen = HashSet::new();
        for (number, entry) in index.entries.iter().enumerate() {
            if entry.owner_kind == OwnerKind::AddOn {
                continue;
            }
            // As the pipeline: two tags whose cleaned names and scopes are
            // the same share an id, and only the first has a card.
            let id = format!(
                "{project_id}/{}/{}",
                scope_word(entry),
                clean_to(&entry.tag.name, 120)
            );
            if seen.insert(id.clone()) {
                place_of
                    .entry((entry.scope, entry.tag.name.as_str()))
                    .or_insert(carded.len());
                carded.push((number, id));
            }
        }
        Self {
            controller_name: clean_to(&controller.name, 80),
            processor: clean_to(controller.processor.as_deref().unwrap_or(""), 40),
            // Collected in file order, so a later type of the same name
            // takes the place of an earlier one.
            user_types: controller
                .data_types
                .iter()
                .map(|d| (d.name.as_str(), d))
                .collect(),
            add_ons: controller.add_ons.iter().map(|a| a.name.as_str()).collect(),
            index,
            owner_words,
            carded,
            place_of,
        }
    }

    /// Every tag that has a card, in the order the pipeline writes them:
    /// controller tags, then each program's tags, in file order.
    pub fn tags(&self) -> Vec<TagRef> {
        self.carded
            .iter()
            .filter_map(|(number, _)| self.index.entries.get(*number))
            .map(tag_ref)
            .collect()
    }

    /// The card of one tag; `None` when the project declares no such tag
    /// with a card.
    pub fn card(&self, tag: &TagRef) -> Option<String> {
        let place = self
            .place_of
            .get(&(tag.program.as_deref(), tag.name.as_str()))?;
        let (number, id) = self.carded.get(*place)?;
        Some(self.render(*number, id, &mut Shared::default()))
    }

    /// Every card, in the order of [`Cards::tags`].
    pub fn all(&self) -> Vec<(TagRef, String)> {
        let mut shared = Shared::default();
        self.carded
            .iter()
            .filter_map(|(number, id)| {
                let entry = self.index.entries.get(*number)?;
                Some((tag_ref(entry), self.render(*number, id, &mut shared)))
            })
            .collect()
    }

    fn render<'a>(&'a self, number: usize, id: &str, shared: &mut Shared<'a>) -> String {
        let Some(entry) = self.index.entries.get(number) else {
            return String::new();
        };
        let tag = entry.tag;
        let name = clean_to(&tag.name, 120);
        let mut lines = vec![format!("id: {id}"), format!("tag: {name}")];
        lines.push(self.scope_line(entry));
        lines.push(self.controller_line());
        lines.push(self.type_line(tag));
        lines.extend(self.type_members_line(tag));
        lines.extend(kind_line(tag));
        let filed = self.index.filed_entry(entry);
        let aliases = filed.map(|filed| filed.aliases.as_slice()).unwrap_or(&[]);
        if !aliases.is_empty() {
            let shown: Vec<String> = aliases
                .iter()
                .take(6)
                .map(|alias| clean_to(alias, 60))
                .collect();
            lines.push(format!("aliased by: {}", shown.join(", ")));
        }
        let description = clean_some(tag.description.as_deref(), DESCRIPTION_CHARS);
        lines.push(format!(
            "description: {}",
            description.as_deref().unwrap_or("(none)")
        ));
        lines.extend(member_comments_line(tag));

        let references = filed
            .map(|filed| filed.references.as_slice())
            .unwrap_or(&[]);
        let usage = Usage::of(entry, references, shared);
        lines.extend(usage.summary_lines());
        let mentions = filed.map_or(0, |filed| filed.unread_mentions.len());
        if mentions > 0 {
            lines.push(format!(
                "also named in {mentions} function block or chart routines that are not read"
            ));
        }
        lines.extend(call_lines(
            filed.map(|filed| filed.bindings.as_slice()).unwrap_or(&[]),
        ));
        let shown = usage.places_to_show();
        if !shown.is_empty() {
            lines.push(format!(
                "shown: {} of {} places",
                shown.len(),
                usage.places.len()
            ));
        }
        for place in shown {
            if let Some(unit) = self.index.units.get(place.unit) {
                place_lines(&mut lines, place, unit, shared);
            }
        }
        lines.join("\n")
    }

    /// The `scope:` line. A Logix card says `program` of every scope but the
    /// controller's, as versions 1 and 2 did; any other card says what
    /// declares the tag: a data block, a global variable list, a function
    /// block.
    fn scope_line(&self, entry: &Entry<'_>) -> String {
        let Some(owner) = entry.scope else {
            return "scope: controller".to_string();
        };
        let words = self
            .owner_words
            .get(owner)
            .map(String::as_str)
            .filter(|words| !words.is_empty());
        format!(
            "scope: {} {}",
            words.unwrap_or("program"),
            clean_to(owner, 80)
        )
    }

    fn controller_line(&self) -> String {
        let name = if self.controller_name.is_empty() {
            "(no name)"
        } else {
            &self.controller_name
        };
        if self.processor.is_empty() {
            format!("controller: {name}")
        } else {
            format!("controller: {name} ({})", self.processor)
        }
    }

    fn type_line(&self, tag: &Tag) -> String {
        let mut data_type = clean_to(&tag.data_type, 80);
        if data_type.is_empty() {
            data_type.push_str("(not given)");
        }
        if let Some(dimensions) = clean_some(tag.dimensions.as_deref(), 40) {
            if !data_type.contains('[') {
                data_type = format!("{data_type}[{dimensions}]");
            }
        }
        match self.type_note(tag) {
            Some(note) => format!("type: {data_type} ({note})"),
            None => format!("type: {data_type}"),
        }
    }

    /// What kind of type the tag has, when the type's name alone does not
    /// say. As the pipeline: an alias, produced or consumed tag gets no
    /// note, and neither does a type that shares its name with an elementary
    /// or built-in type.
    fn type_note(&self, tag: &Tag) -> Option<&'static str> {
        const BUILT_IN: &[&str] = &[
            "BOOL", "BIT", "SINT", "INT", "DINT", "LINT", "USINT", "UINT", "UDINT", "ULINT",
            "REAL", "LREAL", "TIMER", "COUNTER", "STRING", "CONTROL", "MESSAGE", "PID",
        ];
        if tag.kind != TagKind::Base {
            return None;
        }
        // The type as written, before any cleaning.
        let base = strip(tag.data_type.split('[').next().unwrap_or(""));
        if BUILT_IN.contains(&base.to_uppercase().as_str()) {
            None
        } else if base.contains(':') {
            Some("a module's own data type")
        } else if self.add_ons.contains(base) {
            Some("an Add-On Instruction instance")
        } else if self.user_types.contains_key(base) {
            Some("a user data type")
        } else {
            None
        }
    }

    /// The first members of the tag's user data type.
    fn type_members_line(&self, tag: &Tag) -> Option<String> {
        let data_type = clean_to(&tag.data_type, 80);
        let base = strip(data_type.split('[').next().unwrap_or(""));
        let declared = self.user_types.get(base)?;
        let first: Vec<String> = declared
            .members
            .iter()
            .take(14)
            .map(|m| format!("{} {}", m.name, m.data_type))
            .collect();
        let mut members = clean_to(&first.join(", "), 260);
        if declared.members.len() > 14 {
            members.push_str(&format!(" (+{} more)", declared.members.len() - 14));
        }
        (!members.is_empty()).then(|| format!("type members: {members}"))
    }
}

/// The card of one tag of `project`; see [`Cards::new`] for `project_id`.
///
/// Reads the whole project each time it is called. For more than a few tags
/// build a [`Cards`] once.
pub fn card(project: &Project, tag: &TagRef, project_id: &str) -> Option<String> {
    Cards::new(project, project_id).card(tag)
}

fn tag_ref(entry: &Entry<'_>) -> TagRef {
    TagRef {
        program: entry.scope.map(str::to_string),
        name: entry.tag.name.clone(),
    }
}

/// The scope part of a card's id.
fn scope_word(entry: &Entry<'_>) -> String {
    match entry.scope {
        None => "controller".to_string(),
        Some(program) => format!("program:{}", clean_to(program, 80)),
    }
}

/// The model's word for a tag kind, as its JSON form has it.
fn kind_word(kind: &TagKind) -> Option<String> {
    match kind {
        TagKind::Base => Some("base".to_string()),
        TagKind::Alias => Some("alias".to_string()),
        TagKind::Produced => Some("produced".to_string()),
        TagKind::Consumed => Some("consumed".to_string()),
        TagKind::Other(word) => Some(lower(&clean_to(word, 30))).filter(|word| !word.is_empty()),
    }
}

/// The model's word for a tag usage, as its JSON form has it.
fn usage_word(usage: &TagUsage) -> Option<String> {
    let word = match usage {
        TagUsage::Unspecified => "unspecified",
        TagUsage::Global => "global",
        TagUsage::Local => "local",
        TagUsage::Input => "input",
        TagUsage::Output => "output",
        TagUsage::InOut => "in_out",
        TagUsage::Static => "static",
        TagUsage::Temp => "temp",
        TagUsage::Constant => "constant",
        TagUsage::Return => "return",
        TagUsage::External => "external",
        TagUsage::Member => "member",
        TagUsage::Other(word) => {
            return Some(lower(&clean_to(word, 30))).filter(|word| !word.is_empty())
        }
    };
    Some(word.to_string())
}

/// The `kind:` line: what sets the tag apart from an ordinary one.
fn kind_line(tag: &Tag) -> Option<String> {
    let mut kind = Vec::new();
    let word = kind_word(&tag.kind);
    if let Some(target) = clean_some(tag.alias_for.as_deref(), 120) {
        kind.push(format!("alias of {target}"));
    } else if let Some(word) = word.filter(|word| word != "base") {
        kind.push(word);
    }
    // As the pipeline: every usage but "unspecified" and "local" is called a
    // parameter, so a global variable reads "global parameter".
    if let Some(usage) =
        usage_word(&tag.usage).filter(|word| word != "unspecified" && word != "local")
    {
        kind.push(format!("{usage} parameter"));
    }
    if tag.constant {
        kind.push("constant".to_string());
    }
    if tag.safety {
        kind.push("safety tag".to_string());
    }
    if let Some(address) = clean_some(tag.address.as_deref(), 60) {
        kind.push(format!("address {address}"));
    }
    if let Some(access) =
        clean_some(tag.external_access.as_deref(), 20).filter(|access| access != "Read/Write")
    {
        kind.push(format!("external access {access}"));
    }
    (!kind.is_empty()).then(|| format!("kind: {}", kind.join("; ")))
}

fn member_comments_line(tag: &Tag) -> Option<String> {
    if tag.comments.is_empty() {
        return None;
    }
    let shown: Vec<String> = tag
        .comments
        .iter()
        .take(5)
        .map(|(member, text)| format!("{} = {}", clean_to(member, 40), clean_to(text, 80)))
        .collect();
    let more = tag.comments.len() - shown.len();
    let mut line = format!("member descriptions: {}", shown.join("; "));
    if more > 0 {
        line.push_str(&format!(" (+{more} more)"));
    }
    Some(line)
}

/// The access words the pipeline sorts and counts by.
fn access_word(access: Access) -> &'static str {
    match access {
        Access::Read => "read",
        Access::Write => "write",
        Access::ReadWrite => "read_write",
        Access::Unknown => "unknown",
    }
}

fn writes(access: Access) -> bool {
    matches!(access, Access::Write | Access::ReadWrite)
}

/// How often each instruction uses the tag one way, by the instruction's
/// name as the card shows it.
type Counts = HashMap<String, usize>;

/// The instruction on the use-count lines, spelled as on the rung lines;
/// `text` for a use in a text routine that no instruction owns, and for a
/// name of which cleaning leaves nothing.
fn instruction_shown(name: &str) -> String {
    let shown = if name.is_empty() {
        String::new()
    } else {
        clean(&canonical::name_atom(name))
    };
    if shown.is_empty() {
        "text".to_string()
    } else {
        shown
    }
}

/// One rung or line that uses the tag.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place<'a> {
    unit: usize,
    read: bool,
    write: bool,
    read_write: bool,
    /// The reference a long rung is cut around: the first one written
    /// here, else the first one.
    needle: &'a str,
}

impl Place<'_> {
    fn is_writer(&self) -> bool {
        self.write || self.read_write
    }

    fn mark(&self) -> &'static str {
        if self.read_write || (self.read && self.write) {
            "reads+writes"
        } else if self.write {
            "writes"
        } else if self.read {
            "reads"
        } else {
            "uses"
        }
    }
}

/// Everything a card says about how its tag is used.
struct Usage<'a> {
    uses: usize,
    read: Counts,
    written: Counts,
    read_written: Counts,
    unknown: Counts,
    /// (member suffix, access word, instruction) and how often, most first.
    members: Vec<((String, &'static str, String), usize)>,
    /// In the order the tag is first used in each.
    places: Vec<Place<'a>>,
}

impl<'a> Usage<'a> {
    fn of(entry: &Entry<'a>, references: &'a [Reference], shared: &mut Shared<'a>) -> Self {
        let mut usage = Self {
            uses: entry.uses.len(),
            read: Counts::new(),
            written: Counts::new(),
            read_written: Counts::new(),
            unknown: Counts::new(),
            members: Vec::new(),
            places: Vec::new(),
        };
        let mut members: HashMap<(String, &'static str, String), usize> = HashMap::new();
        let mut place_of: HashMap<usize, usize> = HashMap::new();
        for used in &entry.uses {
            let Some(reference) = references.get(used.reference) else {
                continue;
            };
            let written = reference.operand.as_str();
            let shown = shared.instruction(used.canonical.unwrap_or(&reference.instruction));
            let counts = match reference.access {
                Access::Read => &mut usage.read,
                Access::Write => &mut usage.written,
                Access::ReadWrite => &mut usage.read_written,
                Access::Unknown => &mut usage.unknown,
            };
            match counts.get_mut(shown) {
                Some(count) => *count += 1,
                None => {
                    counts.insert(shown.to_string(), 1);
                }
            }
            *members
                .entry((
                    suffix(&reference.member),
                    access_word(reference.access),
                    shown.to_string(),
                ))
                .or_default() += 1;

            let at = *place_of.entry(used.unit).or_insert_with(|| {
                usage.places.push(Place {
                    unit: used.unit,
                    read: false,
                    write: false,
                    read_write: false,
                    needle: written,
                });
                usage.places.len() - 1
            });
            let Some(place) = usage.places.get_mut(at) else {
                continue;
            };
            if writes(reference.access) && !place.is_writer() {
                place.needle = written;
            }
            match reference.access {
                Access::Read => place.read = true,
                Access::Write => place.write = true,
                Access::ReadWrite => place.read_write = true,
                Access::Unknown => {}
            }
        }
        usage.members = members.into_iter().collect();
        usage
            .members
            .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        usage
    }

    fn summary_lines(&self) -> Vec<String> {
        if self.uses == 0 {
            return vec!["uses in logic: none".to_string()];
        }
        let mut lines = vec![format!(
            "uses in logic: {}, in {} rungs or lines",
            self.uses,
            self.places.len()
        )];
        for (label, counts) in [
            ("read", &self.read),
            ("written", &self.written),
            ("read and written", &self.read_written),
            ("used, access not known", &self.unknown),
        ] {
            if !counts.is_empty() {
                lines.push(format!("{label}: {}", counts_line(counts)));
            }
        }
        let is_written = !self.written.is_empty() || !self.read_written.is_empty();
        let is_read = !self.read.is_empty() || !self.read_written.is_empty();
        if !is_written && self.unknown.is_empty() {
            lines.push("never written in logic".to_string());
        }
        if !is_read && self.unknown.is_empty() {
            lines.push("never read in logic".to_string());
        }
        // As the pipeline: the 40 most frequent rows are kept first, and only
        // then are the rows without a member (the tag used whole) left out.
        let with_member: Vec<String> = self
            .members
            .iter()
            .take(40)
            .filter(|((suffix, _, _), _)| !suffix.is_empty())
            .map(|((suffix, access, mnemonic), count)| {
                let verb = match *access {
                    "read" => "read",
                    "write" => "written",
                    "read_write" => "read+written",
                    _ => "used",
                };
                format!("{suffix} {verb} {mnemonic} {count}")
            })
            .collect();
        if !with_member.is_empty() {
            let shown: Vec<&str> = with_member.iter().take(8).map(String::as_str).collect();
            let mut line = format!("members: {}", shown.join("; "));
            if with_member.len() > 8 {
                line.push_str(&format!(" (+{} more)", with_member.len() - 8));
            }
            lines.push(line);
        }
        lines
    }

    /// Up to [`MAX_USES_SHOWN`] places: at least three of those that write
    /// the tag when there are that many, the rest read it, each group spread
    /// evenly over the project.
    fn places_to_show(&self) -> Vec<&Place<'a>> {
        let writers: Vec<&Place<'a>> = self.places.iter().filter(|p| p.is_writer()).collect();
        let readers: Vec<&Place<'a>> = self.places.iter().filter(|p| !p.is_writer()).collect();
        let writers_shown = writers
            .len()
            .min(MAX_USES_SHOWN.saturating_sub(readers.len()).max(3));
        let mut chosen = spread(&writers, writers_shown);
        chosen.extend(spread(
            &readers,
            MAX_USES_SHOWN.saturating_sub(chosen.len()),
        ));
        if chosen.len() < MAX_USES_SHOWN && writers.len() > writers_shown {
            let rest: Vec<&Place<'a>> = writers
                .iter()
                .copied()
                .filter(|w| !chosen.iter().any(|c| c.unit == w.unit))
                .collect();
            chosen.extend(spread(&rest, MAX_USES_SHOWN - chosen.len()));
        }
        chosen
    }
}

/// `name count` for the 12 most frequent, most first, then by name.
fn counts_line(counts: &Counts) -> String {
    let mut rows: Vec<(&str, usize)> = counts
        .iter()
        .map(|(name, count)| (name.as_str(), *count))
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let shown: Vec<String> = rows
        .iter()
        .take(12)
        .map(|(name, count)| format!("{name} {count}"))
        .collect();
    shown.join(", ")
}

/// `count` of `items`, evenly spaced from the first to the last.
fn spread<T: Copy>(items: &[T], count: usize) -> Vec<T> {
    if count == 0 {
        return Vec::new();
    }
    if items.len() <= count {
        return items.to_vec();
    }
    if count == 1 {
        return items.first().copied().into_iter().collect();
    }
    let last = (items.len() - 1) as f64;
    (0..count)
        .filter_map(|i| {
            // As the pipeline (Python's `round`): halves go to the even side.
            let at = (i as f64 * last / (count - 1) as f64).round_ties_even();
            items.get(at as usize).copied()
        })
        .collect()
}

/// The part of a reference after the tag's own name (`.DN`, `[3].Speed`),
/// as the cross-reference gives it, with array indexes that are not plain
/// numbers shown as `[..]`.
fn suffix(member: &str) -> String {
    let mut out = String::with_capacity(member.len());
    let mut left = member;
    while let Some(open) = left.find('[') {
        let Some(close) = left
            .get(open..)
            .and_then(|from| from.find(']'))
            .map(|at| open + at)
        else {
            break;
        };
        out.push_str(left.get(..open).unwrap_or(""));
        let inner = strip(left.get(open + 1..close).unwrap_or(""));
        if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
            out.push_str(left.get(open..=close).unwrap_or(""));
        } else {
            out.push_str("[..]");
        }
        left = left.get(close + 1..).unwrap_or("");
    }
    out.push_str(left);
    clean_to(&out, 40)
}

/// For a parameter of a block: how many calls connect something to it,
/// and the first of them that differ, each as the instance or block called
/// and the connection (`fbValve1: bEnable := bEstopOk`). For a block's
/// input this is what says where its value comes from.
fn call_lines(bindings: &[Binding]) -> Vec<String> {
    if bindings.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![format!("connected at calls: {}", bindings.len())];
    let mut shown: Vec<String> = Vec::new();
    for binding in bindings {
        let line = format!(
            "    {}: {}",
            clean_to(&binding.callee, 60),
            clean_to(&binding.text(), CALL_CHARS)
        );
        if !shown.contains(&line) {
            shown.push(line);
        }
        if shown.len() == MAX_CALLS_SHOWN {
            break;
        }
    }
    lines.extend(shown);
    lines
}

/// The lines of one place: where, the rung comment, and the logic.
fn place_lines(
    lines: &mut Vec<String>,
    place: &Place<'_>,
    unit: &Unit<'_>,
    shared: &mut Shared<'_>,
) {
    let mut at = format!(
        "{} / {}",
        clean_to(unit.program, 80),
        clean_to(unit.routine, 80)
    );
    if let Some(rung) = unit.rung {
        at.push_str(&format!(" rung {rung}"));
    }
    if let UnitLogic::Text { at: line, .. } = unit.logic {
        at.push_str(&format!(" line {}", line + 1));
    }
    lines.push(format!("[{}] {at}", place.mark()));
    if let Some(comment) = clean_some(unit.comment, COMMENT_CHARS) {
        lines.push(format!("    comment: {comment}"));
    }
    match unit.logic {
        UnitLogic::Ladder(node) => {
            lines.push(format!(
                "    {}",
                cut_around(shared.rung(place.unit, node), place.needle)
            ));
        }
        UnitLogic::Text { lines: source, at } => {
            let above = (at.saturating_sub(NEIGHBOUR_REACH)..at).rev();
            let below = at + 1..source.len().min(at + 1 + NEIGHBOUR_REACH);
            // As the pipeline: the nearest line that is not blank is taken
            // even when cleaning it leaves nothing, and then none is shown.
            let neighbour = |mut range: Box<dyn Iterator<Item = usize>>| {
                range
                    .find_map(|i| source.get(i).filter(|line| !strip(line).is_empty()))
                    .map(|line| clean_to(line, NEIGHBOUR_CHARS))
                    .filter(|line| !line.is_empty())
            };
            if let Some(before) = neighbour(Box::new(above)) {
                lines.push(format!("      {before}"));
            }
            let line = source.get(at).map(String::as_str).unwrap_or("");
            lines.push(format!("    > {}", clean_to(line, RUNG_CHARS)));
            if let Some(after) = neighbour(Box::new(below)) {
                lines.push(format!("      {after}"));
            }
        }
    }
}

/// A long rung cut to its start, the part around the tag, and its end.
fn cut_around(text: &str, needle: &str) -> String {
    // Most rungs are short: they are counted before they are taken apart.
    if text.chars().count() <= RUNG_CHARS {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let length = chars.len();
    let part = |from: usize, to: usize| -> String {
        chars
            .get(from.min(length)..to.min(length))
            .unwrap_or(&[])
            .iter()
            .collect()
    };
    let edge = RUNG_EDGE_CHARS;
    let window = RUNG_CHARS - 2 * edge;
    let end = part(length - edge, length);
    match find_reference(&chars, needle) {
        Some(at) if at >= edge && at <= length - edge - window / 2 => {
            let start = edge.max(at - window / 2);
            format!(
                "{} … {} … {}",
                part(0, edge).trim_end(),
                part(start, start + window).trim(),
                end.trim_start()
            )
        }
        Some(at) if at >= edge => {
            format!(
                "{} … {}",
                part(0, edge).trim_end(),
                part(length - (RUNG_CHARS - edge), length).trim_start()
            )
        }
        _ => format!(
            "{} … {}",
            part(0, RUNG_CHARS - edge).trim_end(),
            end.trim_start()
        ),
    }
}

/// Where `needle` first stands in `text` as a reference of its own: not
/// inside a longer name, letter case ignored.
fn find_reference(text: &[char], needle: &str) -> Option<usize> {
    let needle: Vec<char> = needle.chars().collect();
    if needle.is_empty() || needle.len() > text.len() {
        return None;
    }
    (0..=text.len() - needle.len()).find(|&at| {
        let end = at + needle.len();
        let before = at.checked_sub(1).and_then(|i| text.get(i));
        let inside = before.is_some_and(|c| is_name_char(*c))
            || text.get(end).is_some_and(|c| is_name_char(*c));
        !inside
            && text
                .get(at..end)
                .is_some_and(|found| found.iter().zip(&needle).all(|(a, b)| same_letter(*a, *b)))
    })
}

/// A character that continues a name: an ASCII letter, digit or `_`, or a
/// letter that is one of those when case is ignored (İ, ı, ſ, the Kelvin
/// sign), because the pipeline's test ignores case.
fn is_name_char(c: char) -> bool {
    let folded = fold_letter(c);
    folded.is_ascii_alphanumeric() || folded == '_'
}

fn same_letter(a: char, b: char) -> bool {
    a == b || fold_letter(a) == fold_letter(b)
}

/// One character with case ignored, as Python's `re.IGNORECASE` ignores it:
/// the one-character lower-case form, and one spelling for the letters that
/// have two lower-case forms.
fn fold_letter(c: char) -> char {
    let mut lowered = c.to_lowercase();
    let lowered = match (lowered.next(), lowered.next()) {
        (Some(one), None) => one,
        // İ is the one letter whose lower case is two characters.
        _ if c == '\u{130}' => 'i',
        _ => c,
    };
    match lowered {
        '\u{131}' => 'i',
        '\u{17f}' => 's',
        '\u{b5}' => '\u{3bc}',
        '\u{345}' | '\u{1fbe}' => '\u{3b9}',
        '\u{1fd3}' => '\u{390}',
        '\u{1fe3}' => '\u{3b0}',
        '\u{3d0}' => '\u{3b2}',
        '\u{3f5}' => '\u{3b5}',
        '\u{3d1}' => '\u{3b8}',
        '\u{3f0}' => '\u{3ba}',
        '\u{3d6}' => '\u{3c0}',
        '\u{3f1}' => '\u{3c1}',
        '\u{3c2}' => '\u{3c3}',
        '\u{3d5}' => '\u{3c6}',
        '\u{1e9b}' => '\u{1e61}',
        '\u{fb05}' => '\u{fb06}',
        '\u{1c80}' => '\u{432}',
        '\u{1c81}' => '\u{434}',
        '\u{1c82}' => '\u{43e}',
        '\u{1c83}' => '\u{441}',
        '\u{1c84}' | '\u{1c85}' => '\u{442}',
        '\u{1c86}' => '\u{44a}',
        '\u{1c87}' => '\u{463}',
        '\u{1c88}' => '\u{a64b}',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreading_picks_evenly_and_rounds_halves_to_even() {
        let items: Vec<usize> = (0..10).collect();
        assert_eq!(spread(&items, 0), Vec::<usize>::new());
        assert_eq!(spread(&items, 1), vec![0]);
        assert_eq!(spread(&items, 3), vec![0, 4, 9]);
        assert_eq!(spread(&items, 12), items);
        // 0, 2.5, 5, 7.5, 10: the halves go to 2 and 8.
        let eleven: Vec<usize> = (0..11).collect();
        assert_eq!(spread(&eleven, 5), vec![0, 2, 5, 8, 10]);
    }

    #[test]
    fn an_instruction_is_named_as_the_rung_text_names_it() {
        assert_eq!(instruction_shown("MOV"), "MOV");
        assert_eq!(instruction_shown("weird name"), "`weird name`");
        assert_eq!(instruction_shown("a\u{7}b\r\nc"), "`a\\u{7}b\\nc`");
        assert_eq!(instruction_shown(""), "text");
        assert_eq!(instruction_shown("\u{a0}"), "text");
    }

    #[test]
    fn a_suffix_keeps_plain_indexes_and_hides_the_others() {
        assert_eq!(suffix(".DN"), ".DN");
        assert_eq!(suffix(""), "");
        assert_eq!(suffix("[Step].Speed"), "[..].Speed");
        assert_eq!(suffix("[ 3 ].Speed[x,1]"), "[ 3 ].Speed[..]");
        assert_eq!(suffix("[1"), "[1");
    }

    #[test]
    fn calls_are_counted_and_the_first_that_differ_are_shown() {
        let call = |callee: &str, actual: &str| Binding {
            parameter: "bEnable".to_string(),
            actual: actual.to_string(),
            callee: callee.to_string(),
            ..Binding::default()
        };
        assert!(call_lines(&[]).is_empty());
        let lines = call_lines(&[call("fbA", "bOk"), call("fbA", "bOk"), call("fbB", "TRUE")]);
        assert_eq!(
            lines,
            [
                "connected at calls: 3",
                "    fbA: bEnable := bOk",
                "    fbB: bEnable := TRUE"
            ]
        );
    }

    #[test]
    fn a_long_rung_keeps_its_ends_and_the_part_around_the_tag() {
        let short = "XIC(a) OTE(b)";
        assert_eq!(cut_around(short, "b"), short);
        let long = format!(
            "{} OTE(Target) {}",
            "XIC(a) ".repeat(60),
            "XIC(b) ".repeat(60)
        );
        let cut = cut_around(&long, "target");
        assert!(
            cut.contains("OTE(Target)") && cut.matches(" … ").count() == 2,
            "{cut}"
        );
        assert!(cut.chars().count() <= RUNG_CHARS + 6);
        let missing = cut_around(&long, "Elsewhere");
        assert_eq!(missing.matches(" … ").count(), 1);
        assert!(find_reference(&"XIC(Target1)".chars().collect::<Vec<_>>(), "Target").is_none());
    }
}
