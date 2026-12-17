//! Routines, rungs and opaque blocks.

use crate::canonical;
use crate::{Config, Fingerprint, Node};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The language a routine or network is written in.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// Ladder diagram (Rockwell RLL, IEC LD, TIA LAD).
    #[default]
    Ladder,
    /// Structured text (ST, TIA SCL).
    StructuredText,
    /// Function block diagram.
    FunctionBlock,
    /// Sequential function chart (SFC, TIA GRAPH).
    SequentialChart,
    /// Instruction list (IEC IL, TIA STL).
    InstructionList,
    /// Anything else, named as the file names it (`CFC`).
    Other(String),
}

impl Language {
    /// The token used in canonical text and on the command line.
    pub fn token(&self) -> &str {
        match self {
            Language::Ladder => "ladder",
            Language::StructuredText => "st",
            Language::FunctionBlock => "fbd",
            Language::SequentialChart => "sfc",
            Language::InstructionList => "il",
            Language::Other(name) => name,
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Language::Ladder => "Ladder",
            Language::StructuredText => "Structured text",
            Language::FunctionBlock => "Function block diagram",
            Language::SequentialChart => "Sequential function chart",
            Language::InstructionList => "Instruction list",
            Language::Other(name) => name,
        })
    }
}

/// Why something is an opaque block instead of a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpaqueReason {
    /// The language or layout is not drawn by this version (FBD, SFC, CFC).
    #[default]
    Unsupported,
    /// Source-protected or know-how-protected. The content stays closed.
    Protected,
    /// A ladder network that is not a series/parallel circuit (a bridge).
    NotSeriesParallel,
    /// The reader met something it did not recognise and would not guess.
    Unrecognised,
}

impl OpaqueReason {
    /// The token used in canonical text.
    pub fn token(&self) -> &'static str {
        match self {
            OpaqueReason::Unsupported => "unsupported",
            OpaqueReason::Protected => "protected",
            OpaqueReason::NotSeriesParallel => "not-series-parallel",
            OpaqueReason::Unrecognised => "unrecognised",
        }
    }
}

/// Content that is kept and compared but not drawn.
///
/// A reader that makes one also adds a [`Diagnostic`](crate::Diagnostic)
/// saying what and why.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OpaqueBlock {
    /// What it is, in the vendor's word: `FBD`, `SFC`, `EncodedData`, `NWL`, `Graph`.
    pub kind: String,
    /// Why it is opaque.
    pub reason: OpaqueReason,
    /// A normalised text form of the content: deterministic for the same
    /// logic, with layout coordinates, generated ids and timestamps removed.
    /// Two exports of unchanged logic should give the same text; where a
    /// reader cannot promise that, its diagnostic says so. Use
    /// [`text::normalize_block`](crate::text::normalize_block) as the last step.
    /// For protected content this is whatever stable identity the file
    /// offers (never decrypted content), or empty.
    pub text: String,
}

impl OpaqueBlock {
    /// A new opaque block; `text` is passed through
    /// [`text::normalize_block`](crate::text::normalize_block).
    pub fn new(kind: impl Into<String>, reason: OpaqueReason, text: &str) -> Self {
        Self {
            kind: kind.into(),
            reason,
            text: crate::text::normalize_block(text),
        }
    }
}

/// What one rung or network holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RungContent {
    /// Ladder logic as a tree.
    Ladder(Node),
    /// A text network inside a network-based block (an SCL or STL network in
    /// a TIA block).
    Text {
        /// Language of this network.
        language: Language,
        /// Source lines; see [`text::split_lines`](crate::text::split_lines).
        lines: Vec<String>,
    },
    /// A network kept as an opaque block.
    Opaque(OpaqueBlock),
}

impl Default for RungContent {
    fn default() -> Self {
        RungContent::Ladder(Node::wire())
    }
}

/// One rung (Rockwell) or network (IEC, Siemens).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rung {
    /// The number the vendor editor shows: from 0 in Logix, from 1 in TIA and
    /// CODESYS. Position only; never part of a fingerprint.
    pub number: u32,
    /// Jump label on the network (IEC, Siemens). Part of the logic.
    pub label: Option<String>,
    /// Network title. Documentation; not fingerprinted.
    pub title: Option<String>,
    /// Rung or network comment. Documentation; not fingerprinted.
    pub comment: Option<String>,
    /// Online-edit state as the file writes it, when the rung is not a normal
    /// assembled rung (Rockwell rung `Type` other than `N`). Fingerprinted,
    /// because such a rung may or may not be what the controller runs.
    pub edit_state: Option<String>,
    /// An identifier the file gives the rung, if any (TwinCAT network `Id`).
    /// May help pair rungs in a diff; not fingerprinted.
    pub source_id: Option<String>,
    /// The logic.
    pub content: RungContent,
}

impl Rung {
    /// A ladder rung.
    pub fn ladder(number: u32, logic: Node) -> Self {
        Self {
            number,
            content: RungContent::Ladder(logic),
            ..Self::default()
        }
    }

    /// A rung kept as an opaque block.
    pub fn opaque(number: u32, block: OpaqueBlock) -> Self {
        Self {
            number,
            content: RungContent::Opaque(block),
            ..Self::default()
        }
    }

    /// Sets the comment.
    pub fn with_comment(mut self, comment: impl Into<String>) -> Self {
        self.comment = Some(comment.into());
        self
    }

    /// Sets the title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// The ladder tree, when this rung is ladder.
    pub fn logic(&self) -> Option<&Node> {
        match &self.content {
            RungContent::Ladder(node) => Some(node),
            _ => None,
        }
    }

    /// The rung on one line of canonical text; see [`canonical::rung_line`].
    pub fn canonical_line(&self) -> String {
        canonical::rung_line(self)
    }

    /// SHA-256 over the rung's canonical line. Number, title and comment are
    /// not part of it, so an inserted rung does not change the fingerprint of
    /// the rungs after it.
    pub fn fingerprint(&self) -> Fingerprint {
        canonical::rung_fingerprint(self)
    }
}

/// The logic of a routine.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineBody {
    /// The routine exists and has no logic.
    #[default]
    Empty,
    /// Rungs or networks, in order.
    Rungs(Vec<Rung>),
    /// Text, one entry per source line; see
    /// [`text::split_lines`](crate::text::split_lines).
    Text(Vec<String>),
    /// The whole routine is kept as an opaque block (FBD, SFC, protected).
    Opaque(OpaqueBlock),
}

/// What kind of code object a routine is inside its program.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineKind {
    /// A Rockwell routine, or the single body of a POU or block.
    #[default]
    Routine,
    /// An IEC action.
    Action,
    /// A method.
    Method,
    /// A property getter.
    PropertyGet,
    /// A property setter.
    PropertySet,
    /// An SFC transition.
    Transition,
    /// Anything else, as the file names it.
    Other(String),
}

/// One routine: a Rockwell routine, the body of an IEC POU, an action or
/// method, or the networks of a TIA block.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Routine {
    /// Name as written. The body of an IEC POU or TIA block takes the POU or
    /// block name.
    pub name: String,
    /// Routine, action, method and so on.
    pub kind: RoutineKind,
    /// Language of the routine. For a TIA block with networks in several
    /// languages this is the block's language; each [`RungContent::Text`]
    /// network carries its own.
    pub language: Language,
    /// The language exactly as the file names it (`RLL`, `LAD`, `F_LAD`).
    pub source_language: Option<String>,
    /// Safety routine. Readers set it from the file's own marking (the
    /// program's `Class="Safety"`, a TIA `F_` language).
    pub safety: bool,
    /// Description. Documentation; not fingerprinted.
    pub description: Option<String>,
    /// The declaration part as text, where the routine has its own (a
    /// TwinCAT method). Fingerprinted.
    pub declaration: Option<String>,
    /// The vendor's own signature of the routine (a GuardLogix v36 routine
    /// safety signature), without its timestamp. Not fingerprinted.
    pub signature: Option<String>,
    /// True when the file holds online edits for this routine that are not
    /// assembled (extra `OnlineEditType` content in an L5X). Readers also add
    /// a diagnostic. Fingerprinted.
    pub pending_edits: bool,
    /// Folder path shown in the vendor's tree (TwinCAT `FolderPath`).
    /// Organisational; not fingerprinted.
    pub folder: Option<String>,
    /// The logic.
    pub body: RoutineBody,
    /// Other settings that change behaviour. Fingerprinted.
    pub config: Config,
}

impl Routine {
    /// A ladder routine with these rungs.
    pub fn ladder(name: impl Into<String>, rungs: Vec<Rung>) -> Self {
        Self {
            name: name.into(),
            language: Language::Ladder,
            body: RoutineBody::Rungs(rungs),
            ..Self::default()
        }
    }

    /// A structured text routine from source text.
    pub fn structured_text(name: impl Into<String>, source: &str) -> Self {
        Self {
            name: name.into(),
            language: Language::StructuredText,
            body: RoutineBody::Text(crate::text::split_lines(source)),
            ..Self::default()
        }
    }

    /// A routine kept whole as an opaque block.
    pub fn opaque(name: impl Into<String>, language: Language, block: OpaqueBlock) -> Self {
        Self {
            name: name.into(),
            language,
            body: RoutineBody::Opaque(block),
            ..Self::default()
        }
    }

    /// The rungs, when the body is rungs; otherwise empty.
    pub fn rungs(&self) -> &[Rung] {
        match &self.body {
            RoutineBody::Rungs(rungs) => rungs,
            _ => &[],
        }
    }

    /// The text lines, when the body is text; otherwise empty.
    pub fn lines(&self) -> &[String] {
        match &self.body {
            RoutineBody::Text(lines) => lines,
            _ => &[],
        }
    }

    /// True when the body is an opaque block marked protected.
    pub fn is_protected(&self) -> bool {
        matches!(&self.body, RoutineBody::Opaque(block) if block.reason == OpaqueReason::Protected)
    }

    /// The routine's logic as canonical text; see [`canonical::routine_text`].
    pub fn canonical_text(&self) -> String {
        canonical::routine_text(self)
    }

    /// SHA-256 over the routine's canonical text: language, safety marking,
    /// declaration, settings and logic. The name and description are not part
    /// of it, so a renamed routine keeps its fingerprint.
    pub fn fingerprint(&self) -> Fingerprint {
        canonical::routine_fingerprint(self)
    }
}
