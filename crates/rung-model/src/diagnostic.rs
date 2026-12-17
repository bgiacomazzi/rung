//! Diagnostics: what a reader could not read, said plainly.

use serde::{Deserialize, Serialize};
use std::fmt;

/// How much a diagnostic matters to someone looking at the file.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Worth knowing, nothing is missing (for example "exported from v36").
    #[default]
    Info,
    /// Something is shown best-effort or as an opaque block.
    Warning,
    /// Something in the file could not be read at all and is missing from the model.
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        })
    }
}

/// Where in a project something is. Every part is optional; fill in what is known.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Location {
    /// File name (not a full path) for folder-based formats.
    pub file: Option<String>,
    /// Program, POU, block or Add-On Instruction name.
    pub program: Option<String>,
    /// Routine name.
    pub routine: Option<String>,
    /// Rung or network number as the vendor editor shows it.
    pub rung: Option<u32>,
    /// Line number in a text routine, as the vendor editor shows it.
    pub line: Option<u32>,
    /// Anything narrower: a tag name, an element name, a byte offset.
    pub detail: Option<String>,
}

impl Location {
    /// A location that says nothing: the whole project.
    pub fn project() -> Self {
        Self::default()
    }

    /// A file inside a folder-based project.
    pub fn file(name: impl Into<String>) -> Self {
        Self {
            file: Some(name.into()),
            ..Self::default()
        }
    }

    /// A program, POU or block.
    pub fn program(name: impl Into<String>) -> Self {
        Self {
            program: Some(name.into()),
            ..Self::default()
        }
    }

    /// A routine inside a program.
    pub fn routine(program: impl Into<String>, routine: impl Into<String>) -> Self {
        Self {
            program: Some(program.into()),
            routine: Some(routine.into()),
            ..Self::default()
        }
    }

    /// Narrows the location to a rung.
    pub fn with_rung(mut self, number: u32) -> Self {
        self.rung = Some(number);
        self
    }

    /// Narrows the location to a text line.
    pub fn with_line(mut self, number: u32) -> Self {
        self.line = Some(number);
        self
    }

    /// Sets the file name.
    pub fn with_file(mut self, name: impl Into<String>) -> Self {
        self.file = Some(name.into());
        self
    }

    /// Adds a free-form detail.
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = Vec::new();
        if let Some(v) = &self.file {
            parts.push(v.clone());
        }
        if let Some(v) = &self.program {
            parts.push(v.clone());
        }
        if let Some(v) = &self.routine {
            parts.push(v.clone());
        }
        if let Some(v) = self.rung {
            parts.push(format!("rung {v}"));
        }
        if let Some(v) = self.line {
            parts.push(format!("line {v}"));
        }
        if let Some(v) = &self.detail {
            parts.push(v.clone());
        }
        if parts.is_empty() {
            f.write_str("project")
        } else {
            f.write_str(&parts.join(" / "))
        }
    }
}

/// One thing a reader wants the person to know about how the file was read.
///
/// Readers never fail quietly. Whatever could not be read, was read
/// best-effort, or was kept as an opaque block gets a diagnostic on
/// [`Project::diagnostics`](crate::Project). The command line and the app show
/// them all.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Diagnostic {
    /// How much it matters.
    pub severity: Severity,
    /// Short stable identifier in kebab-case, such as `opaque-fbd` or
    /// `protected-routine`. Used to count and filter; never shown alone.
    pub code: String,
    /// Where in the project.
    pub location: Location,
    /// One plain sentence for a person. Text taken from the file may appear in
    /// it; printers sanitise it like any other file text.
    pub message: String,
}

impl Diagnostic {
    /// A new diagnostic.
    pub fn new(
        severity: Severity,
        code: impl Into<String>,
        location: Location,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code: code.into(),
            location,
            message: message.into(),
        }
    }

    /// Shorthand for [`Severity::Info`].
    pub fn info(code: impl Into<String>, location: Location, message: impl Into<String>) -> Self {
        Self::new(Severity::Info, code, location, message)
    }

    /// Shorthand for [`Severity::Warning`].
    pub fn warning(
        code: impl Into<String>,
        location: Location,
        message: impl Into<String>,
    ) -> Self {
        Self::new(Severity::Warning, code, location, message)
    }

    /// Shorthand for [`Severity::Error`].
    pub fn error(code: impl Into<String>, location: Location, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, location, message)
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.severity, self.location, self.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_reads_like_a_path() {
        let loc = Location::routine("MainProgram", "Motor_Control").with_rung(3);
        assert_eq!(loc.to_string(), "MainProgram / Motor_Control / rung 3");
        assert_eq!(Location::project().to_string(), "project");
    }

    #[test]
    fn diagnostic_display() {
        let d = Diagnostic::warning(
            "opaque-fbd",
            Location::routine("P", "R"),
            "Function block diagram is shown as text.",
        );
        assert_eq!(
            d.to_string(),
            "warning: P / R: Function block diagram is shown as text."
        );
        assert!(Severity::Error > Severity::Warning && Severity::Warning > Severity::Info);
    }
}
