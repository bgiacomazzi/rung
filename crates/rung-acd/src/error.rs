//! The reader's own error, turned into a `ReadError` at the crate boundary.

use rung_model::reader::ReadError;
use std::fmt;

/// The name used in every `ReadError` this crate returns.
pub(crate) const FORMAT: &str = "Rockwell ACD";

/// Why a file could not be read at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AcdError {
    /// The bytes are not a readable ACD.
    Malformed(String),
    /// A safety limit said no.
    Refused(String),
}

impl AcdError {
    pub(crate) fn malformed(message: impl Into<String>) -> Self {
        AcdError::Malformed(message.into())
    }

    pub(crate) fn refused(message: impl Into<String>) -> Self {
        AcdError::Refused(message.into())
    }
}

impl fmt::Display for AcdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AcdError::Malformed(m) | AcdError::Refused(m) => f.write_str(m),
        }
    }
}

impl From<AcdError> for ReadError {
    fn from(error: AcdError) -> Self {
        match error {
            AcdError::Malformed(message) => ReadError::malformed(FORMAT, message),
            AcdError::Refused(message) => ReadError::refused(FORMAT, message),
        }
    }
}
