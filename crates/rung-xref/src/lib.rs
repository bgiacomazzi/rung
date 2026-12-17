//! Cross-reference: where every tag is used, what writes it, what it
//! drives, which routines call which, and search.
//!
//! [`build`] walks a project once and returns an [`Index`]. After that every
//! question is answered from the index alone:
//!
//! * [`Index::lookup`]: every use of a tag, with routine, rung or line,
//!   instruction, and whether it reads or writes. A member or bit
//!   (`Timer1.DN`, `Recipe[Step].Speed`) is filed under its base tag, and a
//!   tag used as an array index is a use too.
//! * [`Index::turns_on`]: the places that write a tag, each with the
//!   conditions in front of it on the rung.
//! * [`Index::drives`]: the rungs where a tag is a condition, each with the
//!   outputs downstream of it.
//! * [`Index::usage`]: unused tags, tags read and never written, names used
//!   and never declared.
//! * [`Index::call_graph`]: `JSR` and its equivalents (a box named after a
//!   block or Add-On Instruction, a call in structured text).
//! * [`Index::search`]: ranked search over tags, descriptions, names,
//!   comments, logic and text.
//! * [`Index::ask`]: everything a name typed by a person can mean. A bare
//!   name several scopes declare gives each scope's tag with its own uses;
//!   `Program.Tag` gives that scope's; the name of a block, data block or
//!   global variable list gives what it declares.
//! * [`TagEntry::bindings`]: for a parameter of a block, the calls that
//!   connect something to it.
//!
//! # What it works from
//!
//! The index works only from the model. Whether an instruction reads or
//! writes an operand comes from the reader that built the project
//! ([`Operand::effective_access`](rung_model::Operand::effective_access));
//! where the reader did not know, the use is listed with
//! [`Access::Unknown`](rung_model::Access::Unknown) and is counted neither
//! as a read nor as a write. Structured text is read by token, never by
//! substring: `Motor` is not found in `Motor1`, in a string or in a comment.
//!
//! # Limits, stated plainly
//!
//! * Content kept as an opaque block (function block diagrams, sequential
//!   function charts, protected routines) is not in the index.
//!   [`Index::unread`] counts it, and a declared tag whose name appears in
//!   such content is noted in [`TagEntry::unread_mentions`] and never called
//!   unused. Nothing is known about protected content.
//! * In structured text, an assignment (`x := ...`), a `FOR` variable and
//!   an output connection (`Q => x`) are writes; a function block instance
//!   that is called is read and written; everything else is a read. An
//!   assignment whose `:=` is on the next line is seen as a read.
//! * In a Siemens statement list the operation says whether its operand is
//!   read or written (`A` reads, `=` writes; the table is in `stl.rs`).
//!   An operation that is not in the table leaves its operand
//!   with unknown access. A write that ends a logic string of plain bit
//!   checks has those checks as its conditions; any other string has none.
//!   IEC instruction list is searched for declared names only, with unknown
//!   access.
//! * A global variable of a CODESYS or TwinCAT list is found under its bare
//!   name unless the list is marked `qualified_only` or the using block
//!   declares the name itself. A name two such lists declare is filed under
//!   neither.
//! * A call binds a parameter only when the called block is in the project
//!   and declares the parameter with the direction the call uses. A call
//!   written over several lines keeps, for each parameter, what is on the
//!   parameter's own line.
//! * Where a reader did not say whether an operand is read or written, a
//!   condition is taken to read its operands and a coil to write its bit;
//!   any other use stays unknown and is never counted as a write.
//! * A name that nothing declares is still indexed, under the name alone,
//!   with no declaration. The exception is the name a function, method or
//!   property accessor assigns its result to, which is not a tag.
//! * Names are compared without regard to letter case in every format.
//! * Alias tags are kept as written: a use of an alias is filed under the
//!   alias. [`TagEntry::aliases`] and [`Index::usage`] tie the two together.
//! * "What does it drive" and the conditions of "what turns this on" are for
//!   ladder. They follow the rung's own wiring: a condition counts for what
//!   is downstream of it, not for a branch leg beside it. They do not look
//!   through a tag from one rung to the next.

mod ask;
mod build;
mod calls;
mod flow;
mod index;
mod names;
mod scan;
mod search;
mod stl;
mod types;
mod usage;

pub use flow::{MAX_FLOW_STEPS, MAX_LISTED};
pub use index::Index;
pub use types::{
    Asked, Binding, BindingDirection, Call, CallGraph, CallKind, Condition, Container, Declaration,
    Driven, EntryKind, HitField, HitKind, Match, Member, Output, OutputTag, Reference, RoutineNode,
    ScopeCount, SearchHit, SearchOptions, TagCard, TagEntry, TagSummary, Unread, UsageReport,
    Writer,
};

use rung_model::Project;

/// True now that the crate does its job. The command line prints a note
/// instead of results while this is false.
pub const IMPLEMENTED: bool = true;

/// Version of the JSON shape of the result types (`rung xref --json`).
/// Raised when a field is removed or changes meaning; adding one does not
/// raise it.
pub const XREF_VERSION: u32 = 1;

/// How many scopes [`Index::ask`] answers in full for one name. A name that
/// more scopes declare gets the rest listed by scope and number of uses.
pub const MAX_SCOPES: usize = 8;

/// How many variables of a block or list [`Index::container`] lists.
pub const MAX_MEMBERS: usize = 200;

/// How many hits [`Index::search`] returns at most.
pub const DEFAULT_SEARCH_LIMIT: usize = 200;

/// Builds the cross-reference index of a project.
///
/// Never fails and never panics, whatever the project holds: what cannot be
/// indexed is counted in [`Index::unread`] or reported in
/// [`Index::diagnostics`]. Time and memory grow in step with the size of the
/// project.
pub fn build(project: &Project) -> Index {
    build::Builder::new(project).run()
}
