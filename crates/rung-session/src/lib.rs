//! What a Rung window has open and what its page asks about it, with no
//! window in it: the desktop app and the web build are two hosts of this
//! one crate, and show the same thing.
//!
//! * [`session`]: what is open.
//! * [`document`], [`tree`], [`compare`]: one file, its project tree, one
//!   comparison, and the questions the page asks about each.
//! * [`roles`]: what the tag-role model says of a file's tags, as a view
//!   may show it. The host runs the model.
//! * [`commands`]: every question as a function, and by name.
//! * [`facts`]: what a file says about its own age and origin, and what the
//!   computer says about the file.
//! * [`save`]: everything that leaves the app as a file, made from
//!   [`report`] (a comparison as a change report), [`print`] (routines to
//!   print) and [`tables`] (tag tables as sheets), which share [`paper`].
//! * [`held`]: opening files a host holds in memory.
//! * [`view`]: the answers, as the page receives them.
//! * [`clean`], [`svg`]: the last step before text and drawings reach the
//!   page.
//!
//! Nothing here opens a window, the network or a file. A host that reads
//! from disk does so itself and hands over the project.

pub mod clean;
pub mod commands;
pub mod compare;
pub mod document;
pub mod facts;
pub mod held;
pub mod paper;
pub mod print;
pub mod report;
pub mod roles;
pub mod save;
pub mod session;
pub mod svg;
mod tables;
pub mod tree;
pub mod view;

/// A count as the page receives it: one too large for the page's number is
/// the largest the page can hold.
pub(crate) fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
