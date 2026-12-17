//! What the page is given: plain data, ready to show.
//!
//! Every string here is text. The page puts it on screen as text nodes and
//! never as markup. The only markup that crosses is in fields named `svg`,
//! and those hold output of `rung-render`, which escapes everything it takes
//! from a file.

use serde::{Deserialize, Serialize};

/// Where a click should lead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Target {
    /// A routine, and optionally one rung or line of it.
    #[serde(rename_all = "camelCase")]
    Routine {
        /// Routine number in this document.
        routine: u32,
        /// Position of the rung or line to show, counted from 0.
        position: Option<u32>,
    },
    /// A table of tags.
    Tags {
        /// Which tags.
        scope: TagScope,
    },
}

impl Target {
    /// The top of a routine.
    pub fn routine(routine: u32) -> Self {
        Target::Routine {
            routine,
            position: None,
        }
    }
}

/// Which declarations a tag table lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TagScope {
    /// Controller tags, or the global variables of an IEC project.
    Controller,
    /// The tags or interface of one program, block or POU.
    Program {
        /// Position in the project's program list.
        index: u32,
    },
    /// The parameters of an Add-On Instruction.
    Parameters {
        /// Position in the project's Add-On Instruction list.
        index: u32,
    },
    /// The local tags of an Add-On Instruction.
    LocalTags {
        /// Position in the project's Add-On Instruction list.
        index: u32,
    },
    /// The members of a data type.
    DataType {
        /// Position in the project's data type list.
        index: u32,
    },
}

/// One row of the project tree.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeNode {
    /// What the vendor's tree calls it.
    pub label: String,
    /// `group`, `program`, `routine`, `tags`, `type`, `addOn`, `task`,
    /// `module`.
    pub kind: &'static str,
    /// Language badge of a routine: `LD`, `ST`, `FBD`, `SFC`, `IL`.
    pub badge: Option<String>,
    /// Short note at the right: a count, `safety`, `continuous`.
    pub note: Option<String>,
    /// Where a click leads.
    pub target: Option<Target>,
    /// Rows below this one.
    pub children: Vec<TreeNode>,
    /// Shown expanded at first.
    pub open: bool,
}

/// One thing the reader could not read, or read best-effort.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticView {
    /// `error`, `warning` or `info`.
    pub severity: &'static str,
    /// Stable short code.
    pub code: String,
    /// One plain sentence.
    pub message: String,
    /// Where, in words; empty for the whole file.
    pub place: String,
    /// The routine it is about, when it names one.
    pub target: Option<Target>,
}

/// The words a vendor's editor uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Words {
    /// `Rung` or `Network`.
    pub rung: &'static str,
    /// `rungs` or `networks`.
    pub rungs: &'static str,
    /// `program`, `block` or `object`.
    pub program: &'static str,
    /// The plural of that.
    pub programs: &'static str,
}

/// An open file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentView {
    /// Identifies this document in later requests.
    pub id: u32,
    /// File or folder name.
    pub file_name: String,
    /// The folder it is in, for display.
    pub folder: String,
    /// Controller or project name.
    pub title: String,
    /// The file format in words.
    pub format: String,
    /// The software that wrote it and its version, when the file says.
    pub software: Option<String>,
    /// Processor and firmware revision, when the file says.
    pub processor: Option<String>,
    /// A line for the status bar about how it was read.
    pub read_note: Option<String>,
    /// `rockwell`, `iec` or `siemens`.
    pub convention: &'static str,
    /// The vendor's words.
    pub words: Words,
    /// True when the file is part of a project.
    pub partial: bool,
    /// Counts in a sentence.
    pub summary: String,
    /// Logic fingerprint, 64 hexadecimal characters.
    pub fingerprint: String,
    /// The heading over the tree.
    pub tree_title: &'static str,
    /// The tree, in the vendor's own order.
    pub tree: Vec<TreeNode>,
    /// Everything read best-effort.
    pub diagnostics: Vec<DiagnosticView>,
    /// The routine to show first.
    pub first: Option<u32>,
    /// Number of routines.
    pub routines: u32,
}

/// A routine, without its rungs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineView {
    /// Routine number in the document.
    pub id: u32,
    /// Name.
    pub name: String,
    /// The program, block, POU or Add-On Instruction it belongs to.
    pub owner: String,
    /// The path shown above the editor.
    pub crumbs: Vec<String>,
    /// Language in words.
    pub language: String,
    /// Language badge.
    pub badge: String,
    /// Safety routine.
    pub safety: bool,
    /// Description, when there is one.
    pub description: Option<String>,
    /// `rungs`, `text`, `opaque` or `empty`.
    pub body: &'static str,
    /// Number of rungs, or of text lines.
    pub count: u32,
    /// Why an opaque body is not drawn.
    pub notice: Option<String>,
    /// The routine holds online edits that are not assembled.
    pub pending_edits: bool,
    /// Lines of the routine's own declaration part, when it has one.
    pub declaration: Vec<String>,
}

/// One rung, drawn or as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RungView {
    /// The number the vendor editor shows.
    pub number: u32,
    /// Position in the routine, from 0.
    pub position: u32,
    /// The drawing, from `rung-render`. Set for ladder.
    pub svg: Option<String>,
    /// The network as text. Set for a text or opaque network.
    pub text: Option<TextNetwork>,
}

/// A network that is text, or that is kept as text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextNetwork {
    /// Heading lines: network title, label, edit state.
    pub heading: Vec<String>,
    /// Comment.
    pub comment: Option<String>,
    /// Language, or why the content is kept as text.
    pub notice: String,
    /// The lines.
    pub lines: Vec<String>,
    /// How many more lines there are than are listed.
    pub more: u32,
}

/// The facts on a tag's hover card.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoverCard {
    /// Tag or routine name.
    pub name: String,
    /// Data type; empty when the file does not declare the tag.
    pub data_type: String,
    /// Description.
    pub description: Option<String>,
    /// Where it is declared, in words.
    pub scope: String,
    /// `Turned on in` or `Written in`.
    pub writers_label: &'static str,
    /// The first places that write it.
    pub writers: Vec<String>,
    /// How many places write it in all.
    pub writer_count: u32,
    /// How many uses in all.
    pub uses: u32,
    /// True when the project has no declaration for the name.
    pub undeclared: bool,
    /// What an alias points at.
    pub alias_for: Option<String>,
    /// Set when the name is a routine: a click opens it.
    pub routine: Option<Target>,
    /// What a model points the tag out as, when it does.
    pub role: Option<RoleMark>,
}

/// A tag a model points out as protective. Always a suggestion: the page
/// marks every one as made by a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleMark {
    /// The tag, as the drawing or the line writes it.
    pub tag: String,
    /// The kind, as data names it: `trip`, `condition` or `bypass`.
    pub kind: &'static str,
    /// The words the page shows for the kind.
    pub label: &'static str,
}

/// How many tags are pointed out as each kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleCounts {
    /// Trips.
    pub trip: u32,
    /// Interlocks: protective signals and conditions.
    pub condition: u32,
    /// Bypasses.
    pub bypass: u32,
}

/// One kind of protective tag, as a view lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleKind {
    /// The kind, as data names it.
    pub kind: &'static str,
    /// The heading over the tags of the kind.
    pub heading: &'static str,
    /// How many tags are pointed out as the kind.
    pub count: u32,
}

/// One tag a model points out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleRow {
    /// Tag name.
    pub name: String,
    /// The kind, as data names it.
    pub kind: &'static str,
    /// The words the page shows for the kind.
    pub label: &'static str,
    /// Where the tag is declared, in words.
    pub scope: String,
    /// Data type.
    pub data_type: String,
    /// Description.
    pub description: String,
    /// How many times logic uses it.
    pub uses: u32,
    /// The tag written so that the cross-reference finds this one.
    pub reference: String,
}

/// The tags of a file that a model points out as protective.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RolesView {
    /// `working` while the tags are being labelled, `ready` when they are,
    /// `none` when this build has no model, `stopped` when the model did
    /// not get through the tags.
    pub state: &'static str,
    /// Tags labelled so far.
    pub done: u32,
    /// Tags to label.
    pub total: u32,
    /// The model's name.
    pub model: String,
    /// What there is to say of the model, when there is something.
    pub note: Option<String>,
    /// Tags the file declares at controller scope and in its programs.
    pub declared: u32,
    /// Tags the model read, of those: the ones whose uses in logic its
    /// reader found. A view shows the two side by side, so that few tags
    /// pointed out in a file of which little was read is seen as that.
    pub labelled: u32,
    /// Tags pointed out as each kind.
    pub counts: RoleCounts,
    /// The kinds in the order they are listed, each with its heading and
    /// its count.
    pub kinds: Vec<RoleKind>,
    /// The tags, kind by kind, by name within a kind.
    pub rows: Vec<RoleRow>,
    /// How many more tags there are than are listed.
    pub more: u32,
}

/// The protective tags one change of a comparison names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeRoles {
    /// Position of the change in the list.
    pub index: u32,
    /// The tags and their kinds.
    pub marks: Vec<RoleMark>,
    /// How many more there are than are given.
    pub more: u32,
}

/// The changes of a comparison that touch protective logic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareRoles {
    /// `working`, `ready`, `none` or `stopped`, as in [`RolesView`].
    pub state: &'static str,
    /// The changes that name a protective tag, in reading order.
    pub changes: Vec<ChangeRoles>,
}

/// One use of a tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XrefRow {
    /// The reference as written.
    pub operand: String,
    /// Program, block or Add-On Instruction.
    pub owner: String,
    /// Routine.
    pub routine: String,
    /// `Rung 14` or `Line 3`.
    pub place: String,
    /// Instruction mnemonic; empty for text.
    pub instruction: String,
    /// `reads`, `writes`, `reads and writes`, or empty when not known.
    pub access: &'static str,
    /// The instruction or source line as text.
    pub context: String,
    /// Where the row jumps to.
    pub target: Option<Target>,
}

/// The cross-reference of one tag.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XrefView {
    /// The tag as asked for.
    pub asked: String,
    /// Base tag name; empty when nothing was found.
    pub name: String,
    /// Data type.
    pub data_type: String,
    /// Description.
    pub description: Option<String>,
    /// Where it is declared.
    pub scope: String,
    /// Number of uses in all.
    pub total: u32,
    /// The uses, up to a limit.
    pub rows: Vec<XrefRow>,
    /// Every spelling the tag is written with, for marking it in a drawing.
    pub operands: Vec<String>,
    /// Routines and networks that could not be searched.
    pub unread: Option<String>,
    /// Calls that connect something to the tag, when it is a parameter of
    /// a block.
    pub bindings: Vec<XrefBinding>,
    /// Other tags of the same name in other scopes, each with its own uses,
    /// when the tag was asked for by its bare name outside any routine.
    pub also: Vec<XrefAlso>,
    /// How many more scopes have a tag of this name than are shown.
    pub more_scopes: u32,
    /// Set when the name is that of a block, data block or global variable
    /// list.
    pub container: Option<XrefContainer>,
}

/// A call that connects something to a block parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XrefBinding {
    /// Program, block or Add-On Instruction of the call.
    pub owner: String,
    /// Routine of the call.
    pub routine: String,
    /// `Rung 14` or `Line 3`.
    pub place: String,
    /// `bound by caller` or `read by caller`.
    pub word: &'static str,
    /// The connection as written: `bEnable := bEstopOk`.
    pub text: String,
    /// The call as text.
    pub context: String,
    /// Where the row jumps to.
    pub target: Option<Target>,
}

/// Another tag of the same name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XrefAlso {
    /// Tag name.
    pub name: String,
    /// Data type.
    pub data_type: String,
    /// Where it is declared.
    pub scope: String,
    /// Number of uses in all.
    pub total: u32,
    /// The uses, up to a limit.
    pub rows: Vec<XrefRow>,
    /// Calls that connect something to it.
    pub bindings: Vec<XrefBinding>,
}

/// A block or list asked about by its own name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XrefContainer {
    /// Name as declared.
    pub name: String,
    /// What it is: `data block`, `global variable list`.
    pub kind: String,
    /// How many variables it declares.
    pub total: u32,
    /// Its variables, up to a limit.
    pub members: Vec<XrefMember>,
}

/// One variable of a block or list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XrefMember {
    /// Name as declared.
    pub name: String,
    /// Data type.
    pub data_type: String,
    /// Number of uses.
    pub uses: u32,
    /// What to ask for to see its uses: `DB_Motor.Run`.
    pub ask: String,
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HitView {
    /// `tag`, `name`, `logic`, `text` or `comment`.
    pub kind: &'static str,
    /// What matched.
    pub text: String,
    /// The description that goes with it.
    pub detail: Option<String>,
    /// Where, in words.
    pub place: String,
    /// Where a click leads.
    pub target: Option<Target>,
    /// Set for a tag: a click opens its cross-reference.
    pub tag: Option<String>,
}

/// One declaration in a tag table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagRow {
    /// Name; members are indented by `depth`.
    pub name: String,
    /// Nesting below a structured tag.
    pub depth: u32,
    /// Data type with dimensions.
    pub data_type: String,
    /// Usage or kind in words; empty for an ordinary tag.
    pub usage: String,
    /// Alias target, address or initial value, when there is one.
    pub detail: String,
    /// Description.
    pub description: String,
}

/// A page of a tag table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagTable {
    /// Heading.
    pub title: String,
    /// The path shown above the editor.
    pub crumbs: Vec<String>,
    /// Rows in the whole table.
    pub total: u32,
    /// Position of the first row given.
    pub start: u32,
    /// The rows.
    pub rows: Vec<TagRow>,
    /// The declaration as text, where the file keeps it as text.
    pub declaration: Vec<String>,
}

/// One side of a comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SideView {
    /// Document number, for hover cards.
    pub doc: u32,
    /// File name.
    pub file_name: String,
    /// Folder, for display.
    pub folder: String,
    /// Controller name.
    pub title: String,
    /// Format in words.
    pub format: String,
    /// How many things were read best-effort.
    pub diagnostics: u32,
}

/// One change in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeRow {
    /// Position in the list.
    pub index: u32,
    /// `+`, `-`, `~` or `>`.
    pub sign: String,
    /// `added`, `removed`, `changed`, `moved` or `renamed`.
    pub kind: &'static str,
    /// The sentence.
    pub sentence: String,
    /// Where, in words.
    pub place: String,
    /// The exact terms.
    pub terms: Vec<String>,
    /// In a safety routine.
    pub safety: bool,
    /// `logic`, `declaration`, `configuration` or `documentation`.
    pub category: &'static str,
    /// Number of rung pairs to draw.
    pub drawings: u32,
    /// Number of text lines to show.
    pub lines: u32,
}

/// Two files compared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareView {
    /// Identifies this comparison in later requests.
    pub id: u32,
    /// The older file.
    pub old: SideView,
    /// The newer file.
    pub new: SideView,
    /// True when the two logic fingerprints are equal.
    pub identical: bool,
    /// What the two files are to each other and which is the older, one
    /// sentence each.
    pub identity: Vec<String>,
    /// `same`, `related`, `unrelated`, `other_vendor` or `too_little`.
    pub relation: &'static str,
    /// False when the files are two different programs: the changes are
    /// there, and the page lists them only when asked.
    pub comparable: bool,
    /// The sentence shown in place of the changes while they are held
    /// back: the files are two different programs and have changes.
    pub held_back: Option<String>,
    /// Counts in a sentence. Empty when the files were not compared.
    pub summary: String,
    /// What was not compared, one line each.
    pub left_out: Vec<String>,
    /// A caution, such as the two files being in different formats.
    pub note: Option<String>,
    /// The vendor's words, from the newer file.
    pub words: Words,
    /// The changes, in reading order.
    pub changes: Vec<ChangeRow>,
}

/// One line of a text change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineRow {
    /// `+`, `-` or a space.
    pub sign: char,
    /// Line number on its own side.
    pub number: u32,
    /// The line.
    pub text: String,
}

/// The drawing of one change.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeDetail {
    /// One drawing per rung pair, from `rung-render`.
    pub svg: Vec<String>,
    /// How many more rung pairs there are than are drawn.
    pub more_drawings: u32,
    /// Text lines, old against new.
    pub lines: Vec<LineRow>,
    /// How many more lines there are than are listed.
    pub more_lines: u32,
}

/// A file found in a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedFile {
    /// Path below the folder.
    pub name: String,
    /// The format it looks like.
    pub format: String,
}

/// The controller programs in a folder that is not itself a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListingView {
    /// Identifies this listing in later requests.
    pub id: u32,
    /// Folder name.
    pub folder: String,
    /// The files, sorted by path.
    pub files: Vec<ListedFile>,
    /// A note when the folder held more than was looked at.
    pub note: Option<String>,
}

/// A recently opened file, folder or comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentView {
    /// File name, or `old ↔ new`.
    pub name: String,
    /// Format and controller, in words.
    pub detail: String,
    /// The folder, for display.
    pub folder: String,
    /// Seconds since 1970 when it was last opened.
    pub opened: u64,
}

/// What opening something gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[allow(clippy::large_enum_variant)]
pub enum Opened {
    /// A file or project folder.
    Document {
        /// The document.
        document: DocumentView,
    },
    /// Two files compared.
    Comparison {
        /// The comparison.
        comparison: CompareView,
    },
    /// A folder of controller programs.
    Listing {
        /// The listing.
        listing: ListingView,
    },
    /// The person closed the dialog.
    Cancelled,
}

/// What the page needs when it starts.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Start {
    /// App version.
    pub version: &'static str,
    /// Recently opened files.
    pub recent: Vec<RecentView>,
    /// What the command line asked to open, opened.
    pub opened: Option<Opened>,
    /// Why that could not be opened.
    pub problem: Option<String>,
    /// Started with `--check`: the page walks through itself and reports.
    pub check: bool,
}
