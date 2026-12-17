//! Reader for PLCopen TC6 XML, the exchange format of IEC 61131-3 tools
//! (CODESYS "Export PLCopenXML", Beremiz project files and others).
//!
//! What is read:
//!
//! * Both namespaces, `tc6_0200` and `tc6_0201`, as the same format.
//! * POUs with their interface variables, actions and transitions; data
//!   types; global variable lists; tasks and the programs they run.
//! * Structured text and instruction list as text.
//! * Ladder as rungs. The file stores ladder as a wiring graph; each network
//!   is converted to a tree of series and parallel branches (see [`ld`]). A
//!   network that is not a series/parallel circuit is kept as an opaque
//!   block with a diagnostic and is never guessed at.
//! * The CODESYS dialect: network markers with titles, comments and labels,
//!   the declaration as plain text.
//! * Function block diagrams and sequential function charts as opaque
//!   blocks with a normalised text form.
//!
//! Coordinates, local ids, global ids and timestamps are not part of any
//! logic text.

mod body;
mod document;
mod dom;
mod ld;
mod outline;
mod types;

use rung_model::reader::{ReadError, ReadOptions, Reader, Sniff, Source};
use rung_model::{Diagnostic, Location, Project};
use rung_safe::xml::{self, XmlLimits};
use rung_safe::SafeError;

/// The reader's name in messages.
const NAME: &str = "PLCopen XML";

/// Every PLCopen TC6 namespace starts with this.
const NAMESPACE_PREFIX: &str = "http://www.plcopen.org/xml/tc6_";

/// The namespaces this reader was written for.
const KNOWN_NAMESPACES: [&str; 2] = [
    "http://www.plcopen.org/xml/tc6_0200",
    "http://www.plcopen.org/xml/tc6_0201",
];

/// Every reader this crate provides, for the registry in `rung-formats`.
pub fn readers() -> Vec<Box<dyn Reader>> {
    vec![Box::new(PlcopenReader)]
}

/// Reader for PLCopen TC6 XML (both namespaces, CODESYS dialect).
#[derive(Debug, Clone, Copy, Default)]
pub struct PlcopenReader;

impl Reader for PlcopenReader {
    fn id(&self) -> &'static str {
        document::READER_ID
    }

    fn name(&self) -> &'static str {
        NAME
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["xml"]
    }

    fn sniff(&self, source: &Source<'_>) -> Sniff {
        if source.folder().is_some() {
            return Sniff::No;
        }
        let head = head_text(source.head(4096));
        match root_name(&head) {
            Root::Named(name) => {
                let local = name.rsplit(':').next().unwrap_or(name);
                if local != "project" {
                    Sniff::No
                } else if head.contains(NAMESPACE_PREFIX) {
                    Sniff::Yes
                } else {
                    Sniff::Maybe
                }
            }
            Root::NotXml => Sniff::No,
            Root::NotReached => {
                if source.extension() == "xml" {
                    Sniff::Maybe
                } else {
                    Sniff::No
                }
            }
        }
    }

    fn read(&self, source: &Source<'_>, options: &ReadOptions) -> Result<Project, ReadError> {
        let Some(bytes) = source.bytes() else {
            return Err(ReadError::Unrecognised {
                name: source.name().to_string(),
            });
        };
        let limits = XmlLimits::for_file(options.max_file_bytes);
        let text = xml::decode(bytes, &limits).map_err(safe_error)?;
        let document = xml::parse(&text, &limits).map_err(safe_error)?;
        let root = document.root_element();
        if root.tag_name().name() != "project" {
            return Err(ReadError::unsupported(
                NAME,
                "the root element is not a PLCopen <project>",
            ));
        }
        let namespace = root.tag_name().namespace().unwrap_or("");
        if !namespace.starts_with(NAMESPACE_PREFIX) {
            return Err(ReadError::unsupported(
                NAME,
                "the <project> element is not in a PLCopen TC6 namespace (http://www.plcopen.org/xml/tc6_...)",
            ));
        }
        let mut project = document::read(dom::Ns(namespace), root);
        if !KNOWN_NAMESPACES.contains(&namespace) {
            let version = project.source.schema_version.clone().unwrap_or_default();
            project.diagnostics.insert(
                0,
                Diagnostic::warning(
                    "untested-version",
                    Location::project(),
                    format!(
                        "This file uses PLCopen schema version \"{version}\". Rung was written for tc6_0200 and tc6_0201 and reads this one the same way, which may miss what is new in it."
                    ),
                ),
            );
        }
        Ok(project)
    }
}

fn safe_error(error: SafeError) -> ReadError {
    match error {
        SafeError::Xml { .. } | SafeError::Encoding { .. } => {
            ReadError::malformed(NAME, error.to_string())
        }
        other => ReadError::refused(NAME, other.to_string()),
    }
}

/// The first bytes of a file as text, for sniffing only: a byte order mark
/// is dropped, UTF-16 is decoded when marked, and bytes that are not valid
/// text are replaced rather than refused (the cut may fall inside a
/// character).
fn head_text(head: &[u8]) -> String {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| -> String {
        let units = rest.chunks_exact(2).map(|pair| match pair {
            [a, b] => unit([*a, *b]),
            _ => 0,
        });
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    if let Some(rest) = head.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        String::from_utf8_lossy(rest).into_owned()
    } else if let Some(rest) = head.strip_prefix(&[0xff, 0xfe]) {
        utf16(rest, u16::from_le_bytes)
    } else if let Some(rest) = head.strip_prefix(&[0xfe, 0xff]) {
        utf16(rest, u16::from_be_bytes)
    } else {
        String::from_utf8_lossy(head).into_owned()
    }
}

/// What the start of a file says about its root element.
#[derive(Debug, PartialEq, Eq)]
enum Root<'a> {
    /// The root element's name as written, prefix included.
    Named(&'a str),
    /// The text does not start like an XML document, or starts with a DOCTYPE.
    NotXml,
    /// XML so far, but the root element starts after the part looked at.
    NotReached,
}

/// Finds the root element's name without parsing: skips the XML declaration,
/// processing instructions and comments.
fn root_name(text: &str) -> Root<'_> {
    let mut rest = text.trim_start();
    loop {
        if rest.is_empty() {
            return if text.trim_start().is_empty() {
                Root::NotXml
            } else {
                Root::NotReached
            };
        }
        let skip_to = if rest.starts_with("<?") {
            "?>"
        } else if rest.starts_with("<!--") {
            "-->"
        } else {
            break;
        };
        match rest.find(skip_to) {
            Some(end) => rest = rest.get(end + skip_to.len()..).unwrap_or("").trim_start(),
            None => return Root::NotReached,
        }
    }
    let Some(after) = rest.strip_prefix('<') else {
        return Root::NotXml;
    };
    if after.starts_with('!') {
        return Root::NotXml;
    }
    let end = after
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(after.len());
    match after.get(..end) {
        Some(name) if !name.is_empty() => Root::Named(name),
        _ => Root::NotXml,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sniff(name: &str, bytes: &[u8]) -> Sniff {
        PlcopenReader.sniff(&Source::File { name, bytes })
    }

    #[test]
    fn sniffing_goes_by_root_element_and_namespace() {
        let v201 = b"<?xml version=\"1.0\"?>\n<!-- note -->\n<project xmlns=\"http://www.plcopen.org/xml/tc6_0201\">";
        let v200 = b"\xEF\xBB\xBF<project xmlns=\"http://www.plcopen.org/xml/tc6_0200\"/>";
        let prefixed = b"<p:project xmlns:p=\"http://www.plcopen.org/xml/tc6_0201\">";
        assert_eq!(sniff("a.xml", v201), Sniff::Yes);
        assert_eq!(sniff("a.xml", v200), Sniff::Yes);
        assert_eq!(sniff("export.txt", prefixed), Sniff::Yes);
        // Another vendor's XML is not ours, whatever the extension.
        assert_eq!(
            sniff("a.xml", b"<RSLogix5000Content SchemaRevision=\"1.0\">"),
            Sniff::No
        );
        assert_eq!(
            sniff("a.xml", b"<Document><SW.Blocks.FC/></Document>"),
            Sniff::No
        );
        assert_eq!(sniff("a.xml", b"<!DOCTYPE project><project/>"), Sniff::No);
        // A project element with no namespace in sight could still be ours.
        assert_eq!(sniff("a.xml", b"<project>"), Sniff::Maybe);
        // Only the extension fits: the root is beyond what was looked at.
        assert_eq!(
            sniff("a.xml", b"<?xml version=\"1.0\"?><!-- a very long comment"),
            Sniff::Maybe
        );
        assert_eq!(
            sniff("a.L5X", b"<?xml version=\"1.0\"?><!-- a very long comment"),
            Sniff::No
        );
        assert_eq!(sniff("a.xml", b""), Sniff::No);
        assert_eq!(sniff("a.xml", b"\x00\x01\x02 not xml"), Sniff::No);
    }

    #[test]
    fn sniffing_reads_marked_utf16() {
        let text = "<project xmlns=\"http://www.plcopen.org/xml/tc6_0200\">";
        let mut bytes = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(sniff("a.xml", &bytes), Sniff::Yes);
    }

    #[test]
    fn a_folder_is_not_a_plcopen_file() {
        let folder = Source::Folder {
            path: std::path::Path::new("/nowhere"),
        };
        assert_eq!(PlcopenReader.sniff(&folder), Sniff::No);
        assert!(matches!(
            PlcopenReader.read(&folder, &ReadOptions::default()),
            Err(ReadError::Unrecognised { .. })
        ));
    }

    #[test]
    fn the_reader_is_registered_as_implemented() {
        let all = readers();
        assert_eq!(all.len(), 1);
        assert!(all[0].implemented());
        assert_eq!(all[0].id(), "plcopen-xml");
    }
}
