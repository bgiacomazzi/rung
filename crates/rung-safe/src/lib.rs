//! Safe handling of hostile input and of text taken from files.
//!
//! Rung opens files from contractors, from controllers and from the internet
//! on engineering workstations. Everything that touches such a file goes
//! through this crate:
//!
//! * [`xml`]: XML loading that refuses DOCTYPE and entity declarations and
//!   caps size, depth and element count.
//! * [`inflate`]: gzip, zlib and deflate decompression in memory with a cap on
//!   the expanded size, and a budget for archives with many members.
//! * [`zip`]: zip archives read into memory with caps on entry count, size
//!   and compression ratio, and a list of refusals (encrypted, split, links,
//!   names that are not plain relative paths).
//! * [`bytes`]: little-endian numbers read from a slice with every offset
//!   checked.
//! * [`slug`]: turning a name from a file into a safe file name, and checking
//!   that a path stays inside a folder.
//! * [`fs`]: reading a file with a size cap and walking a folder with limits,
//!   without following symbolic links.
//! * [`escape`]: stripping control characters before printing to a terminal,
//!   and escaping text for HTML and SVG.
//!
//! Nothing here writes to disk or opens the network.

pub mod bytes;
mod error;
pub mod escape;
pub mod fs;
pub mod inflate;
pub mod slug;
pub mod xml;
pub mod zip;

pub use error::SafeError;
