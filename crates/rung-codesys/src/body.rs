//! The implementation part of a POU, method, action or transition.

use crate::build::text_body;
use crate::dump;
use crate::kinds;
use crate::value::Object;
use crate::wire::Allowance;
use rung_model::{Language, OpaqueBlock, OpaqueReason, RoutineBody, Severity};

/// A diagnostic before it knows which routine it is in.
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
}

/// What was read from one implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Body {
    pub language: Language,
    /// The editor, in the vendor's short word (`ST`, `LD`, `FBD`, `CFC`).
    pub editor: String,
    pub body: RoutineBody,
    pub description: Option<String>,
    pub notes: Vec<Note>,
}

fn opaque(
    language: Language,
    editor: &str,
    reason: OpaqueReason,
    text: String,
    message: String,
) -> Body {
    Body {
        language,
        editor: editor.to_string(),
        body: RoutineBody::Opaque(OpaqueBlock::new(editor, reason, &text)),
        description: None,
        notes: vec![Note::warning("opaque-body", None, message)],
    }
}

/// Reads one implementation. Content kept as text is taken from `allowance`.
pub(crate) fn read(implementation: &Object, allowance: &Allowance) -> Body {
    if implementation.has("TextDocument") {
        return Body {
            language: Language::StructuredText,
            editor: "ST".to_string(),
            body: text_body(implementation, allowance).unwrap_or_default(),
            description: None,
            notes: Vec::new(),
        };
    }
    if implementation.has("NetworkList") {
        return crate::network::read(implementation, allowance);
    }
    if let Some(json) = implementation.text("ModelJson") {
        // The newer ladder editor; TwinCAT 3 build 4026 stores the same
        // document, and the same reader is used.
        let read = rung_twincat::iec::json_ladder(json);
        return Body {
            language: Language::Ladder,
            editor: "LD".to_string(),
            body: read.body,
            description: read.description,
            notes: read
                .notes
                .into_iter()
                .map(|note| Note {
                    severity: note.severity,
                    code: note.code,
                    rung: note.rung,
                    message: note.message,
                })
                .collect(),
        };
    }
    match kinds::editor(&implementation.type_id) {
        Some((editor, language)) => opaque(
            language,
            editor,
            OpaqueReason::Unsupported,
            dump::text(implementation, allowance),
            format!(
                "{editor} bodies are present but not drawn. The routine is kept and compared as a text form of what the file stores, \
                 with generated ids left out; that text may still differ between two saves of unchanged logic."
            ),
        ),
        None => opaque(
            Language::Other("unknown".to_string()),
            "unknown",
            OpaqueReason::Unrecognised,
            dump::text(implementation, allowance),
            "This body is written by an editor this reader does not know. It is kept as text and not drawn.".to_string(),
        ),
    }
}
