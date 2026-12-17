//! The result types. Everything here serialises to JSON.

use rung_model::{Access, Location, NodePath, Role, TagKind, TagUsage};
use serde::{Deserialize, Serialize};

/// One use of a tag.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reference {
    /// The tag reference exactly as written at this use
    /// (`Motor1_StartDelay.DN`). When the operand is an expression that
    /// names several tags, this is the part that names this one.
    pub operand: String,
    /// Program, routine and rung or line. Lines are counted from 1.
    pub location: Location,
    /// Mnemonic of the instruction that uses it, as the file writes it. Empty
    /// for a use in structured text. In a Siemens statement list the
    /// operation (`A`, `=`), and `CALL` for a parameter line of a call.
    pub instruction: String,
    /// Read, write or both; [`Access::Unknown`] when it cannot be told.
    pub access: Access,
    /// The instruction as text (`TON(Motor1_StartDelay,?,?)`), or the source
    /// line of a text routine, for the result row.
    pub context: String,
    /// The instruction's role on the rung. [`Role::Block`] for text.
    pub role: Role,
    /// Where the instruction sits in the rung's tree (`Node::get`). An
    /// instruction on a sub-rung wired into a box pin has the box's path.
    /// Empty for text.
    pub path: NodePath,
    /// What the operand says after the tag's own name: `.DN` for
    /// `Timer1.DN`, `[3].Speed` for `Recipe[3].Speed`, nothing for a use of
    /// the whole tag, and nothing for `GVL.Start` or `"DB".Start`, where
    /// the first part names the list or block and `Start` is the tag.
    pub member: String,
}

impl Reference {
    /// True when this use writes the tag.
    pub fn writes(&self) -> bool {
        matches!(self.access, Access::Write | Access::ReadWrite)
    }

    /// True when this use reads the tag.
    pub fn reads(&self) -> bool {
        matches!(self.access, Access::Read | Access::ReadWrite)
    }

    /// True when this use is of the member or bit `member` (`.DN`,
    /// `[3].Speed`) or of something below it. An empty `member` is the
    /// whole tag: every use. Letter case and white space are ignored.
    pub fn is_of_member(&self, member: &str) -> bool {
        let wanted = crate::names::fold_path(member);
        let wanted = wanted.trim_end_matches('.');
        if wanted.is_empty() {
            return true;
        }
        let written = crate::names::fold_path(&self.member);
        match written.strip_prefix(wanted) {
            Some(rest) => rest.is_empty() || rest.starts_with(['.', '[', '^']),
            None => false,
        }
    }
}

/// Which way a value passes at a block call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingDirection {
    /// The caller gives the parameter its value (`IN := Start`, an input pin).
    #[default]
    In,
    /// The caller takes the parameter's value (`Q => Done`, an output pin).
    Out,
    /// An in-out parameter: the block works on the caller's variable.
    InOut,
}

/// A place where a caller connects something to a parameter of a block:
/// `fbValve(bEnable := bEstopOk)` binds `bEnable` of the block `fbValve` is
/// an instance of. Bindings are kept apart from [`TagEntry::references`],
/// which are the uses in the block's own logic.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Binding {
    /// The calling program, routine and rung or line.
    pub location: Location,
    /// The parameter as the call names it.
    pub parameter: String,
    /// What is connected, as written. For a call that goes on over several
    /// lines, the part on the parameter's own line. For a pin fed by a
    /// sub-rung, that sub-rung as text.
    pub actual: String,
    /// Which way the value passes.
    pub direction: BindingDirection,
    /// The instance or block called, as written.
    pub callee: String,
    /// The call: the instruction as text, or the source line.
    pub context: String,
}

impl Binding {
    /// The connection as one would write it: `bEnable := bEstopOk`,
    /// `bOpened => bOpen`.
    pub fn text(&self) -> String {
        let sign = match self.direction {
            BindingDirection::Out => "=>",
            _ => ":=",
        };
        format!("{} {sign} {}", self.parameter, self.actual)
    }

    /// True when the caller gives the parameter its value.
    pub fn writes(&self) -> bool {
        self.direction != BindingDirection::Out
    }

    /// True when the caller takes the parameter's value.
    pub fn reads(&self) -> bool {
        self.direction != BindingDirection::In
    }
}

/// What is known about a tag's declaration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Declaration {
    /// Name as declared.
    pub name: String,
    /// Data type as written.
    pub data_type: String,
    /// Description, if any.
    pub description: Option<String>,
    /// Where it is declared: controller scope (an empty location) or the
    /// program, block or Add-On Instruction named in `program`.
    pub scope: Location,
    /// Scope or interface section as the reader recorded it.
    pub usage: TagUsage,
    /// What an alias tag points at, as written.
    pub alias_for: Option<String>,
    /// Hardware address, as written.
    pub address: Option<String>,
    /// Declared constant.
    pub constant: bool,
    /// Base, alias, produced or consumed.
    pub kind: TagKind,
}

/// Everything about one tag.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TagEntry {
    /// The base tag name: as declared, or as first written when the project
    /// has no declaration for it.
    pub name: String,
    /// Its declaration, when the project has one.
    pub declaration: Option<Declaration>,
    /// Every use, in project order.
    pub references: Vec<Reference>,
    /// Alias tags that point at this tag or at part of it.
    pub aliases: Vec<String>,
    /// Places where the name appears as a whole word in content that could
    /// not be read as logic (a function block diagram kept as text, for
    /// example). These are not uses anyone can vouch for, but a tag with any
    /// is never reported as unused.
    pub unread_mentions: Vec<Location>,
    /// For a parameter of a block or Add-On Instruction: the calls that
    /// connect something to it, in project order.
    pub bindings: Vec<Binding>,
}

impl TagEntry {
    /// The uses that write the tag.
    pub fn writers(&self) -> Vec<&Reference> {
        self.references.iter().filter(|r| r.writes()).collect()
    }

    /// The uses that read the tag.
    pub fn readers(&self) -> Vec<&Reference> {
        self.references.iter().filter(|r| r.reads()).collect()
    }

    /// The uses of one member or bit: `Timer1.DN` gives the uses written
    /// `Timer1.DN` and anything below it, not `Timer1.TT`. A bare base name
    /// gives every use. Letter case and white space are ignored.
    pub fn references_to(&self, path: &str) -> Vec<&Reference> {
        let wanted = crate::names::fold_path(path);
        self.references
            .iter()
            .filter(|r| {
                let written = crate::names::fold_path(&r.operand);
                match written.strip_prefix(wanted.as_str()) {
                    Some(rest) => rest.is_empty() || rest.starts_with(['.', '[', '^']),
                    None => false,
                }
            })
            .collect()
    }
}

/// One variable of a [`Container`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    /// Name as declared.
    pub name: String,
    /// Data type as written.
    pub data_type: String,
    /// Number of uses.
    pub uses: usize,
    /// Number of uses that read it.
    pub reads: usize,
    /// Number of uses that write it.
    pub writes: usize,
}

/// A program, block, data block, global variable list or Add-On
/// Instruction asked about by its own name: what it is and what it declares.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Container {
    /// Name as declared.
    pub name: String,
    /// What it is, in plain words: `data block`, `global variable list`,
    /// `function block`, `program`.
    pub kind: String,
    /// True for a global variable list whose variables must be named with
    /// the list in front.
    pub qualified_only: bool,
    /// Its variables in declaration order, up to
    /// [`MAX_MEMBERS`](crate::MAX_MEMBERS).
    pub members: Vec<Member>,
    /// How many more it declares than are listed.
    pub members_omitted: usize,
}

/// One tag that a typed name can mean, with everything asked about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Match<'a> {
    /// The tag.
    pub entry: &'a TagEntry,
    /// The member or bit asked about (`.DN`); empty for the whole tag.
    pub member: String,
    /// The uses asked about: all of them, or those of `member`.
    pub references: Vec<&'a Reference>,
    /// The places that write the tag, with their conditions.
    pub writers: Vec<Writer>,
    /// The rungs where the tag is a condition.
    pub drives: Vec<Driven>,
}

/// Another scope that declares or uses the name, beyond the ones shown.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScopeCount {
    /// The scope: a program or block, or empty for controller scope and
    /// for a name nothing declares.
    pub scope: Location,
    /// True when the scope declares the name.
    pub declared: bool,
    /// Number of uses there.
    pub uses: usize,
}

/// The answer to a name typed by a person ([`Index::ask`](crate::Index::ask)).
///
/// A bare name that several scopes declare gives one [`Match`] per scope, so
/// no use is left out because another block happens to share the name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Asked<'a> {
    /// The tags the name can mean: controller scope first, then the scopes
    /// in project order. At most [`MAX_SCOPES`](crate::MAX_SCOPES).
    pub matches: Vec<Match<'a>>,
    /// How many tags the name can mean in all.
    pub scopes: usize,
    /// The scopes beyond those in `matches`, by name and number of uses, up
    /// to [`MAX_LISTED`](crate::MAX_LISTED).
    pub more_scopes: Vec<ScopeCount>,
    /// How many scopes are neither in `matches` nor in `more_scopes`.
    pub scopes_omitted: usize,
    /// Set when the name is that of a program, block, data block, global
    /// variable list or Add-On Instruction.
    pub container: Option<Container>,
}

/// A condition on a rung: an instruction that passes or blocks power.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Condition {
    /// Mnemonic as written (`XIC`, `contact`, `GRT`).
    pub instruction: String,
    /// The instruction as text.
    pub context: String,
    /// True for a normally closed contact: the condition holds when the tag
    /// is off.
    pub negated: bool,
    /// The operands that name tags, as written.
    pub operands: Vec<String>,
    /// Base names of the tags it looks at.
    pub tags: Vec<String>,
}

/// One answer to "what turns this on": a place that writes the tag.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Writer {
    /// Program, routine and rung or line.
    pub location: Location,
    /// Mnemonic of the writing instruction; empty for text.
    pub instruction: String,
    /// The tag reference as written.
    pub operand: String,
    /// [`Access::Write`] or [`Access::ReadWrite`].
    pub access: Access,
    /// The instruction or source line as text.
    pub context: String,
    /// The conditions between the left rail and this instruction, left to
    /// right. Conditions on branch legs beside it are not listed. Empty for
    /// structured text: statements are not analysed for what guards them.
    /// In a Siemens statement list, the bit checks of the logic string the
    /// write ends, where the string is nothing but such checks.
    pub conditions: Vec<Condition>,
    /// How many more conditions there are than the
    /// [`MAX_LISTED`](crate::MAX_LISTED) listed. 0 on any ordinary rung.
    pub conditions_omitted: usize,
    /// True when the rung has more than
    /// [`MAX_FLOW_STEPS`](crate::MAX_FLOW_STEPS) instructions and its
    /// conditions were not worked out.
    pub flow_skipped: bool,
}

/// A tag written by an output instruction.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputTag {
    /// The reference as written.
    pub operand: String,
    /// Base tag name.
    pub tag: String,
    /// [`Access::Write`] or [`Access::ReadWrite`].
    pub access: Access,
}

/// An instruction that a condition feeds.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    /// Mnemonic as written.
    pub instruction: String,
    /// The instruction as text.
    pub context: String,
    /// Action, or block when the reader did not know the instruction.
    pub role: Role,
    /// The tags it writes. Empty for an instruction that acts without
    /// writing a tag (a jump, a subroutine call) or whose operands the reader
    /// could not classify.
    pub writes: Vec<OutputTag>,
}

/// One answer to "what does it drive": a rung where the tag is a condition.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Driven {
    /// Program, routine and rung.
    pub location: Location,
    /// The tag's own condition uses on this rung.
    pub conditions: Vec<Condition>,
    /// How many more of those there are than the
    /// [`MAX_LISTED`](crate::MAX_LISTED) listed.
    pub conditions_omitted: usize,
    /// The instructions downstream of at least one of those conditions, left
    /// to right. An output on a branch leg beside the condition is not listed.
    pub outputs: Vec<Output>,
    /// How many more outputs there are than the
    /// [`MAX_LISTED`](crate::MAX_LISTED) listed.
    pub outputs_omitted: usize,
    /// True when the rung has more than
    /// [`MAX_FLOW_STEPS`](crate::MAX_FLOW_STEPS) instructions and its
    /// outputs were not worked out.
    pub flow_skipped: bool,
}

/// The few facts a hover card shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TagCard {
    /// Base tag name.
    pub name: String,
    /// Declaration, when there is one.
    pub declaration: Option<Declaration>,
    /// Number of uses.
    pub uses: usize,
    /// Number of uses that read it.
    pub reads: usize,
    /// Number of uses that write it.
    pub writes: usize,
    /// Number of uses whose access is not known.
    pub unknown: usize,
    /// The first few places that write it, with their conditions.
    pub turned_on_by: Vec<Writer>,
    /// How many places write it in all.
    pub writer_count: usize,
    /// How many rungs it is a condition on.
    pub drives: usize,
    /// How many calls give it a value (a block input bound by the caller).
    pub bound_by_callers: usize,
}

/// What a search hit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitKind {
    /// A tag: its name or its description.
    Tag,
    /// A program, routine, data type, Add-On Instruction or task: its name or
    /// its description.
    Name,
    /// The logic of a rung, as canonical text.
    Logic,
    /// A line of a text routine or text network.
    Text,
    /// A rung comment or network title.
    Comment,
}

/// Which part of a search document matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitField {
    /// [`SearchHit::text`].
    #[default]
    Text,
    /// [`SearchHit::detail`].
    Detail,
    /// Some words in one and some in the other.
    Both,
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    /// What was matched.
    pub kind: HitKind,
    /// Where. For a tag the tag's scope, with the tag name in `detail`.
    pub location: Location,
    /// The name, comment, rung or line.
    pub text: String,
    /// The description that goes with a name, when there is one.
    #[serde(default)]
    pub detail: Option<String>,
    /// Which of the two matched.
    #[serde(default)]
    pub matched: HitField,
    /// Higher is better. Only meaningful for ordering hits of one search.
    #[serde(default)]
    pub score: u32,
}

/// Limits and filters for [`Index::search_with`](crate::Index::search_with).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    /// The most hits to return. The best ones are kept.
    pub limit: usize,
    /// Only these kinds; `None` for all.
    pub kinds: Option<Vec<HitKind>>,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            limit: crate::DEFAULT_SEARCH_LIMIT,
            kinds: None,
        }
    }
}

/// What a call points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallKind {
    /// A routine, action or method of the same program.
    #[default]
    Routine,
    /// Another program, function block or function.
    Program,
    /// An Add-On Instruction.
    AddOn,
    /// A subroutine call whose target is not in the project.
    Unresolved,
}

/// One call from a routine.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Call {
    /// The calling program, routine and rung or line.
    pub from: Location,
    /// Mnemonic of the calling instruction (`JSR`, an Add-On Instruction or
    /// block name); empty for a call in text.
    pub instruction: String,
    /// The target's name as written at the call.
    pub name: String,
    /// What kind of thing is called.
    pub kind: CallKind,
    /// The called program, block or Add-On Instruction, as declared.
    pub program: Option<String>,
    /// The called routine, as declared. For a call of a program or block this
    /// is its body routine when it can be told which that is.
    pub routine: Option<String>,
}

/// Why a routine runs without being called by another routine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// The program's main routine.
    Main,
    /// The program's fault routine.
    Fault,
    /// The body of a program or block that a task runs.
    Task,
    /// The body of an organization block.
    OrganizationBlock,
    /// A routine of an Add-On Instruction; it runs when the instruction does.
    AddOn,
}

/// One routine in the call graph.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RoutineNode {
    /// Owning program, block or Add-On Instruction.
    pub program: String,
    /// Routine name.
    pub routine: String,
    /// True when the owner is an Add-On Instruction.
    pub in_add_on: bool,
    /// Set when the routine runs without being called.
    pub entry: Option<EntryKind>,
    /// Number of calls found that point at it.
    pub callers: usize,
    /// Number of calls it makes.
    pub calls: usize,
}

/// Which routines call which.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CallGraph {
    /// Every routine, in project order.
    pub routines: Vec<RoutineNode>,
    /// Every call found, in project order.
    pub calls: Vec<Call>,
}

/// A tag in a usage report.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TagSummary {
    /// Tag name.
    pub name: String,
    /// Scope: empty for controller scope, otherwise the program.
    pub scope: Location,
    /// Data type as written; empty when the tag has no declaration.
    pub data_type: String,
    /// Description.
    pub description: Option<String>,
    /// Number of uses.
    pub uses: usize,
    /// A fact from the declaration that may explain the finding: an input
    /// parameter or a tag with a hardware address is written from outside
    /// the logic, a constant is never meant to be written.
    pub note: Option<String>,
}

/// How much of the project could not be read as logic. Tags used only there
/// cannot be seen, so the lists in a [`UsageReport`] are only as complete as
/// these counts are small.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Unread {
    /// Routines kept whole as an opaque block.
    pub routines: usize,
    /// Rungs and networks kept as an opaque block.
    pub rungs: usize,
    /// How many of those are protected: nothing at all is known about what
    /// they use.
    pub protected: usize,
}

/// Unused and never-written tags.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageReport {
    /// Declared tags with no use anywhere, neither directly nor through an
    /// alias, and no mention in unread content.
    pub unused: Vec<TagSummary>,
    /// Declared tags that are read and that nothing in the logic writes.
    /// Tags with a use whose access is unknown are left out, because that
    /// use may be the write.
    pub never_written: Vec<TagSummary>,
    /// Declared tags whose only trace is in content that could not be read.
    pub mentioned_only_in_unread: Vec<TagSummary>,
    /// Names used in logic that the project does not declare.
    pub undeclared: Vec<TagSummary>,
    /// What could not be read.
    pub unread: Unread,
    /// True when the file is part of a project. Declarations in a partial
    /// export are context, and logic elsewhere may use them.
    pub partial: bool,
}
