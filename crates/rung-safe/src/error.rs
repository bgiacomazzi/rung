use std::fmt;

/// Why input was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafeError {
    /// The input is larger than the size limit.
    TooLarge {
        /// What was measured (`file`, `XML document`, `expanded data`).
        what: &'static str,
        /// The limit in bytes.
        limit: u64,
    },
    /// XML elements are nested deeper than the limit.
    TooDeep {
        /// The limit.
        limit: usize,
    },
    /// The XML has more elements, comments, CDATA sections and processing
    /// instructions than the limit.
    TooManyElements {
        /// The limit.
        limit: usize,
    },
    /// One XML element has more attributes than the limit.
    TooManyAttributes {
        /// The limit.
        limit: usize,
    },
    /// More XML namespace declarations are in force at one element than the limit.
    TooManyNamespaces {
        /// The limit.
        limit: usize,
    },
    /// The XML contains a DOCTYPE, an entity declaration or another markup declaration.
    Doctype,
    /// The bytes are not text in an encoding Rung reads (UTF-8 or UTF-16 with a byte order mark).
    Encoding {
        /// What is wrong.
        message: String,
    },
    /// The XML is not well formed.
    Xml {
        /// The parser's message with line and column.
        message: String,
    },
    /// Compressed data is damaged.
    Compressed {
        /// The decoder's message.
        message: String,
    },
    /// An archive or folder has more members than the limit.
    TooManyMembers {
        /// The limit.
        limit: usize,
    },
    /// A name cannot be used as a path component.
    BadName {
        /// The name, already sanitised for printing.
        name: String,
    },
    /// A path would land outside the folder it must stay in.
    OutsideRoot {
        /// The path, already sanitised for printing.
        path: String,
    },
    /// The file system refused.
    Io {
        /// Path.
        path: String,
        /// The operating system's message.
        message: String,
    },
}

impl fmt::Display for SafeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SafeError::TooLarge { what, limit } => {
                write!(f, "the {what} is larger than the limit of {limit} bytes")
            }
            SafeError::TooDeep { limit } => {
                write!(f, "XML elements are nested more than {limit} deep")
            }
            SafeError::TooManyElements { limit } => {
                write!(f, "the XML has more than {limit} elements, comments and processing instructions")
            }
            SafeError::TooManyAttributes { limit } => {
                write!(f, "an XML element has more than {limit} attributes")
            }
            SafeError::TooManyNamespaces { limit } => {
                write!(f, "more than {limit} XML namespace declarations are in force at one element")
            }
            SafeError::Doctype => f.write_str(
                "the XML contains a DOCTYPE or entity declaration; no supported format needs one and Rung does not read files that have one",
            ),
            SafeError::Encoding { message } => write!(f, "the text encoding is not supported: {message}"),
            SafeError::Xml { message } => write!(f, "the XML is not well formed: {message}"),
            SafeError::Compressed { message } => write!(f, "compressed data is damaged: {message}"),
            SafeError::TooManyMembers { limit } => write!(f, "more than {limit} members"),
            SafeError::BadName { name } => write!(f, "\"{name}\" cannot be used as a file name"),
            SafeError::OutsideRoot { path } => write!(f, "{path} is outside the folder it must stay in"),
            SafeError::Io { path, message } => write!(f, "cannot read {path}: {message}"),
        }
    }
}

impl std::error::Error for SafeError {}
