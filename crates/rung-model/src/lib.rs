//! The neutral model of a controller program.
//!
//! Every reader (Rockwell L5X and ACD, PLCopen XML, TwinCAT, CODESYS, Siemens
//! exports and TIA Portal projects) turns a
//! vendor file into a [`Project`]. Everything else in Rung (drawing, diff,
//! cross-reference, the command line, and anything built on top) works on this
//! model and never on a vendor file.
//!
//! Three rules shape the model:
//!
//! * Ladder is a tree of [`Node`]s: series, parallel, instruction. Structured
//!   text stays text. Anything a reader does not fully understand becomes an
//!   [`OpaqueBlock`] with a normalised text form and a [`Diagnostic`]. A
//!   reader never guesses.
//! * The model keeps what the vendor editor shows (rung numbers and comments,
//!   tag descriptions and types, routine order, tasks, safety marking) and
//!   leaves out what changes on every export (timestamps, runtime tag values).
//! * [`canonical`] text is deterministic and versioned, and [`Fingerprint`]s
//!   are SHA-256 over it. They must not change between releases without a
//!   bump of [`canonical::CANONICAL_VERSION`].
//!
//! The contract for people writing readers is `docs/ARCHITECTURE.md`.

pub mod canonical;
mod depth;
mod diagnostic;
mod fingerprint;
mod instruction_set;
mod label;
mod ladder;
mod project;
pub mod reader;
mod routine;
mod tag;
pub mod text;
pub mod time;

pub use depth::{TooDeep, MAX_TAG_DEPTH};
pub use diagnostic::{Diagnostic, Location, Severity};
pub use fingerprint::{sha256_hex, Fingerprint};
pub use instruction_set::{InstructionInfo, InstructionSet};
pub use label::{Label, LabelSource, LabelTarget, Labels, LABEL_VERSION};
pub use ladder::{
    Access, Direction, Edge, Instruction, Latch, Node, NodePath, Operand, OperandKind,
    OperandValue, Role, Symbol, MAX_NODE_DEPTH,
};
pub use project::{
    Controller, Convention, ExportKind, Module, Omitted, Program, ProgramKind, Project, RoutineRef,
    SourceFormat, SourceInfo, Task, TaskKind, MODEL_VERSION,
};
pub use routine::{
    Language, OpaqueBlock, OpaqueReason, Routine, RoutineBody, RoutineKind, Rung, RungContent,
};
pub use tag::{AddOn, DataType, DataTypeKind, Tag, TagKind, TagUsage};
pub use time::{DateKind, FileDate, FileTime};

/// String-to-string settings kept as the file wrote them, sorted by key.
///
/// Used for `config` maps: settings that change behaviour but have no field of
/// their own (a Rockwell task's `DisableUpdateOutputs`, a Siemens block's
/// `MemoryLayout`). Everything in a `config` map is part of the canonical text
/// and therefore of the fingerprints, so timestamps, user names, GUIDs and
/// runtime state must never be put in one.
pub type Config = std::collections::BTreeMap<String, String>;
