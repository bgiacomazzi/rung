//! Small shared types: what a body converter has to say, and why it stopped.

use rung_model::{OpaqueReason, Severity};

/// A diagnostic before it knows which file, POU and routine it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Note {
    pub severity: Severity,
    pub code: &'static str,
    /// Network number as the editor shows it, when the note is about one.
    pub rung: Option<u32>,
    pub message: String,
}

impl Note {
    pub(crate) fn warning(
        code: &'static str,
        rung: Option<u32>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity: Severity::Warning,
            code,
            rung,
            message: message.into(),
        }
    }

    pub(crate) fn error(code: &'static str, rung: Option<u32>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            rung,
            message: message.into(),
        }
    }
}

/// Why a network is kept as text instead of being turned into a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stop {
    /// The file uses something this reader does not know the meaning of.
    Unknown(String),
    /// The logic is understood but is not a series/parallel tree.
    NotSeriesParallel(String),
}

impl Stop {
    pub(crate) fn unknown(message: impl Into<String>) -> Self {
        Stop::Unknown(message.into())
    }

    pub(crate) fn reason(&self) -> OpaqueReason {
        match self {
            Stop::Unknown(_) => OpaqueReason::Unrecognised,
            Stop::NotSeriesParallel(_) => OpaqueReason::NotSeriesParallel,
        }
    }

    pub(crate) fn code(&self) -> &'static str {
        match self {
            Stop::Unknown(_) => "opaque-network",
            Stop::NotSeriesParallel(_) => "not-series-parallel",
        }
    }

    pub(crate) fn message(&self) -> &str {
        match self {
            Stop::Unknown(message) | Stop::NotSeriesParallel(message) => message,
        }
    }
}

/// The body of one routine as a converter returns it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Converted {
    pub body: rung_model::RoutineBody,
    pub description: Option<String>,
    pub notes: Vec<Note>,
}

/// `Some(text)` unless the text is empty.
pub(crate) fn non_empty(text: &str) -> Option<String> {
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}
