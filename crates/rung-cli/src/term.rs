//! The terminal: what it can show, and one place that prints to it.

use crate::args::Global;
use rung_render::Charset;
use std::io::{IsTerminal, Write};

/// Facts about where output is going. Read once from the real environment by
/// [`Env::detect`]; tests build their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Env {
    /// Standard output is a terminal, not a pipe or a file.
    pub stdout_is_terminal: bool,
    /// `NO_COLOR` is set and not empty (<https://no-color.org>).
    pub no_color: bool,
    /// `TERM` is `dumb`.
    pub dumb: bool,
    /// The locale can show box-drawing characters.
    pub utf8: bool,
    /// Width of the terminal in columns, when stdout is a terminal and the
    /// `COLUMNS` variable gives it.
    pub columns: Option<usize>,
    /// The installed desktop app, which `rung open` hands files to.
    pub app: Option<std::path::PathBuf>,
    /// The weights of the tag-role model, which `rung roles` runs.
    pub roles: Option<std::path::PathBuf>,
}

impl Env {
    /// Reads the environment of this process.
    pub fn detect() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let stdout_is_terminal = std::io::stdout().is_terminal();
        let columns = var("COLUMNS")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|columns| stdout_is_terminal && (40..=2000).contains(columns));
        let around = crate::app::Surroundings::detect();
        Self {
            columns,
            roles: crate::roles::find(&around),
            app: crate::app::find(&around),
            stdout_is_terminal,
            no_color: var("NO_COLOR").is_some(),
            dumb: var("TERM").is_some_and(|t| t == "dumb"),
            utf8: locale_is_utf8(
                var("LC_ALL")
                    .or_else(|| var("LC_CTYPE"))
                    .or_else(|| var("LANG")),
            ),
        }
    }

    /// A pipe with nothing special set: what tests and scripts see.
    pub fn plain() -> Self {
        Self {
            stdout_is_terminal: false,
            no_color: false,
            dumb: false,
            utf8: true,
            columns: None,
            app: None,
            roles: None,
        }
    }
}

/// On Windows the standard library writes Unicode to a console directly and
/// UTF-8 to a pipe, whatever the code page, so the answer is always yes. On
/// other systems an explicit non-UTF-8 locale means no; no locale at all is
/// taken as UTF-8.
fn locale_is_utf8(locale: Option<String>) -> bool {
    if cfg!(windows) {
        return true;
    }
    match locale {
        None => true,
        Some(value) => {
            let lower = value.to_ascii_lowercase();
            lower.contains("utf-8") || lower.contains("utf8")
        }
    }
}

/// How to write: colour or not, which drawing characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    /// Write ANSI colour.
    pub color: bool,
    /// Drawing characters.
    pub charset: Charset,
    /// Output is JSON; nothing else may be written to stdout.
    pub json: bool,
    /// Columns to wrap drawings at; `None` leaves them as wide as they are.
    pub width: Option<usize>,
}

impl Style {
    /// Decides from the options and the environment.
    ///
    /// Colour only when stdout is a terminal, `NO_COLOR` is not set, `TERM`
    /// is not `dumb`, and neither `--no-color` nor `--json` was given. ASCII
    /// when `--ascii` was given, the terminal is dumb, or the locale is not UTF-8.
    pub fn choose(global: &Global, env: &Env) -> Self {
        let color = env.stdout_is_terminal
            && !env.no_color
            && !env.dumb
            && !global.no_color
            && !global.json;
        let charset = if global.ascii || env.dumb || !env.utf8 {
            Charset::Ascii
        } else {
            Charset::Unicode
        };
        Self {
            color,
            charset,
            json: global.json,
            width: global.width.or(env.columns),
        }
    }

    /// The separator between facts on one line.
    pub fn dot(&self) -> &'static str {
        match self.charset {
            Charset::Unicode => "·",
            Charset::Ascii => "|",
        }
    }
}

/// The one place the command line writes to standard output.
///
/// [`line`](Self::line) and the styled variants strip control characters from
/// what they are given, so text from a file can be passed straight in.
/// [`trusted`](Self::trusted) writes as is and is only for output of
/// `rung-render`, which has already sanitised file text and may contain
/// colour codes of its own.
///
/// A write that fails is not lost: the first failure is kept, nothing more
/// is written, and [`finish`](Self::finish) gives it back.
pub struct Printer<'a> {
    out: &'a mut dyn Write,
    /// The style in force.
    pub style: Style,
    /// Why standard output stopped taking what was written, once it has.
    failed: Option<std::io::Error>,
}

impl<'a> Printer<'a> {
    /// A printer on `out`.
    pub fn new(out: &'a mut dyn Write, style: Style) -> Self {
        Self {
            out,
            style,
            failed: None,
        }
    }

    fn put(&mut self, text: std::fmt::Arguments<'_>) {
        if self.failed.is_none() {
            self.failed = self.out.write_fmt(text).err();
        }
    }

    /// Ends the output: the failure that stopped it, if one did.
    pub fn finish(mut self) -> Result<(), std::io::Error> {
        if self.failed.is_none() {
            self.failed = self.out.flush().err();
        }
        self.failed.map_or(Ok(()), Err)
    }

    /// One sanitised line.
    pub fn line(&mut self, text: &str) {
        self.put(format_args!("{}\n", rung_safe::escape::terminal(text)));
    }

    /// An empty line.
    pub fn blank(&mut self) {
        self.put(format_args!("\n"));
    }

    fn styled(&mut self, code: &str, text: &str) {
        let clean = rung_safe::escape::terminal(text);
        if self.style.color {
            self.put(format_args!("\u{1b}[{code}m{clean}\u{1b}[0m\n"));
        } else {
            self.put(format_args!("{clean}\n"));
        }
    }

    /// A sanitised line in bold.
    pub fn heading(&mut self, text: &str) {
        self.styled("1", text);
    }

    /// A sanitised line in the dim colour.
    pub fn dim(&mut self, text: &str) {
        self.styled("2", text);
    }

    /// Output of `rung-render`, written as is.
    pub fn trusted(&mut self, text: &str) {
        self.put(format_args!("{text}"));
    }

    /// A JSON value on one line. Control characters a JSON writer leaves
    /// raw are written as `\u` escapes, so the line is safe on a terminal.
    pub fn json(&mut self, value: &serde_json::Value) {
        self.put(format_args!(
            "{}\n",
            rung_safe::escape::json_line(&value.to_string())
        ));
    }
}

/// Prepares the Windows console for ANSI colour. Does nothing elsewhere.
///
/// Old console hosts need "virtual terminal processing" switched on before
/// they understand colour codes. If that fails the codes would print as
/// garbage, but colour is only used when stdout is a terminal, and Windows
/// Terminal (the default since Windows 11 22H2) understands them anyway.
/// Text encoding needs no preparation: the standard library writes UTF-16 to
/// a console and UTF-8 to a pipe.
pub fn prepare_console() {
    #[cfg(windows)]
    windows::enable_virtual_terminal();
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(std_handle: u32) -> *mut c_void;
        fn GetConsoleMode(console: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(console: *mut c_void, mode: u32) -> i32;
    }

    #[allow(unsafe_code)]
    pub(crate) fn enable_virtual_terminal() {
        // SAFETY: the three calls are plain Win32 console functions. The
        // handle comes from GetStdHandle and is only passed back to the
        // console API; `mode` is a valid pointer to a local for the call.
        unsafe {
            let handle = GetStdHandle(STD_OUTPUT_HANDLE);
            if handle.is_null() {
                return;
            }
            let mut mode: u32 = 0;
            if GetConsoleMode(handle, &mut mode) != 0 {
                SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal() -> Env {
        Env {
            stdout_is_terminal: true,
            ..Env::plain()
        }
    }

    #[test]
    fn colour_needs_a_terminal_and_no_objection() {
        let global = Global::default();
        assert!(Style::choose(&global, &terminal()).color);
        assert!(!Style::choose(&global, &Env::plain()).color);
        assert!(
            !Style::choose(
                &global,
                &Env {
                    no_color: true,
                    ..terminal()
                }
            )
            .color
        );
        assert!(
            !Style::choose(
                &global,
                &Env {
                    dumb: true,
                    ..terminal()
                }
            )
            .color
        );
        assert!(
            !Style::choose(
                &Global {
                    no_color: true,
                    ..global
                },
                &terminal()
            )
            .color
        );
        assert!(
            !Style::choose(
                &Global {
                    json: true,
                    ..global
                },
                &terminal()
            )
            .color
        );
    }

    #[test]
    fn ascii_when_asked_or_when_unicode_is_unsafe() {
        let global = Global::default();
        assert_eq!(
            Style::choose(&global, &terminal()).charset,
            Charset::Unicode
        );
        assert_eq!(
            Style::choose(
                &Global {
                    ascii: true,
                    ..global
                },
                &terminal()
            )
            .charset,
            Charset::Ascii
        );
        assert_eq!(
            Style::choose(
                &global,
                &Env {
                    utf8: false,
                    ..terminal()
                }
            )
            .charset,
            Charset::Ascii
        );
        assert_eq!(
            Style::choose(
                &global,
                &Env {
                    dumb: true,
                    ..terminal()
                }
            )
            .charset,
            Charset::Ascii
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn locale_detection() {
        assert!(locale_is_utf8(None));
        assert!(locale_is_utf8(Some("en_US.UTF-8".into())));
        assert!(locale_is_utf8(Some("C.utf8".into())));
        assert!(!locale_is_utf8(Some("C".into())));
        assert!(!locale_is_utf8(Some("en_US.ISO8859-1".into())));
    }

    #[test]
    fn printer_strips_escapes_and_colours_only_when_allowed() {
        let mut plain = Vec::new();
        let style = Style::choose(&Global::default(), &Env::plain());
        Printer::new(&mut plain, style).heading("Name\u{1b}]52;c;AAAA\u{7}");
        assert_eq!(String::from_utf8(plain).unwrap(), "Name]52;c;AAAA\n");

        let mut coloured = Vec::new();
        let style = Style::choose(&Global::default(), &terminal());
        Printer::new(&mut coloured, style).heading("Name");
        assert_eq!(
            String::from_utf8(coloured).unwrap(),
            "\u{1b}[1mName\u{1b}[0m\n"
        );
    }
}
