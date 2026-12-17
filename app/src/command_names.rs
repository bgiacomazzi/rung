//! The commands the page can call, by name. `build.rs` reads this file to
//! write one permission per command, and a test checks that the handler in
//! `lib.rs`, this list and `capabilities/main.json` name the same commands.

/// The name of every command the page can call.
pub const COMMANDS: &[&str] = &[
    "start",
    "recent",
    "clear_recent",
    "open_file",
    "open_folder",
    "compare_files",
    "open_recent",
    "open_listed",
    "routine",
    "rungs",
    "lines",
    "tags",
    "hover",
    "xref",
    "search",
    "change",
    "roles",
    "routine_roles",
    "compare_roles",
    "compare_anyway",
    "swap_sides",
    "facts",
    "compare_facts",
    "save",
    "close",
    "keep_preference",
    "print_page",
    "page_ready",
];
