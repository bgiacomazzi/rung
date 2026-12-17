//! What the person chose, found again the next time the app starts: the
//! page's few choices (theme, AI labels on or off, the side bar's width, the
//! layout of a change, the view last turned to) and where the window was.
//! They are kept in one small JSON file in the app's own settings folder,
//! beside the list of recent files.
//!
//! A web view has storage of its own, and the page does not use it here.
//! That storage belongs to the name the system knows the program by and to
//! the address the web view gives the page: the installed app and the same
//! program started from a terminal each have their own, and a new address
//! in a later version of the web view's wrapper would start everyone
//! afresh. It also cannot say where the window goes, which has to be known
//! before there is a page. The settings folder has neither problem.
//!
//! The page's choices are short words under a fixed list of names. What a
//! word means is the page's business (`ui/prefs.js`): here it is only
//! checked to be short and plain, so the file never holds anything else.

use crate::settings;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The names the page may keep a word under.
pub const NAMES: &[&str] = &["theme", "roles", "side", "layout", "view"];
/// The longest word kept.
const MAX_WORD: usize = 16;

/// The least of a window's title bar, in pixels each way, that has to be on
/// a screen for the window to be put back where it was.
const LEAST_ON_SCREEN: i64 = 80;

/// Where the window was: its size inside the frame in the units the
/// configuration uses, which do not change with the screen's scale, and the
/// position of its top left corner in the screen's own pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlace {
    /// Width inside the frame.
    pub width: u32,
    /// Height inside the frame.
    pub height: u32,
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
}

/// One screen: where it is among the screens, its size in its own pixels
/// and how many of them one of the configuration's units is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Pixels to one unit.
    pub scale: f64,
}

impl WindowPlace {
    /// True when enough of the window's top edge is on one of `screens` to
    /// take hold of it: a window last seen on a screen that is no longer
    /// connected is not put back out of reach.
    pub fn is_on(&self, screens: &[Screen]) -> bool {
        screens.iter().any(|screen| {
            let (left, top) = (i64::from(self.x), i64::from(self.y));
            let right = left + (f64::from(self.width) * screen.scale) as i64;
            let (screen_left, screen_top) = (i64::from(screen.x), i64::from(screen.y));
            let (screen_right, screen_bottom) = (
                screen_left + i64::from(screen.width),
                screen_top + i64::from(screen.height),
            );
            let across = right.min(screen_right) - left.max(screen_left);
            across >= LEAST_ON_SCREEN && top >= screen_top && top <= screen_bottom - LEAST_ON_SCREEN
        })
    }

    /// The place with a size no screen in `screens` is too small for: a
    /// size written by anything but this app (a file edited by hand, or a
    /// damaged one) is not asked of the system as it stands.
    pub fn within(self, screens: &[Screen]) -> Self {
        let units = |pixels: u32, scale: f64| {
            if scale > 0.0 {
                (f64::from(pixels) / scale) as u32
            } else {
                pixels
            }
        };
        let widest = screens
            .iter()
            .map(|screen| units(screen.width, screen.scale))
            .max();
        let tallest = screens
            .iter()
            .map(|screen| units(screen.height, screen.scale))
            .max();
        Self {
            width: widest.map_or(self.width, |most| self.width.min(most)),
            height: tallest.map_or(self.height, |most| self.height.min(most)),
            ..self
        }
    }
}

/// What is written in the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The page's choices: a word under each name it has kept one for.
    page: BTreeMap<String, String>,
    /// Where the window was when it was not filling the screen.
    window: Option<WindowPlace>,
    /// Whether the window filled the screen.
    maximized: bool,
}

/// The person's choices, and the file they are kept in.
#[derive(Debug, Default)]
pub struct Preferences {
    file: Option<PathBuf>,
    kept: Kept,
    /// What the file holds, as far as this run knows.
    written: Kept,
}

/// What a file holds; `None` when it is missing or damaged.
fn in_file(file: &std::path::Path) -> Option<Kept> {
    let mut kept: Kept = serde_json::from_slice(&settings::read(file)?).ok()?;
    kept.page
        .retain(|name, word| NAMES.contains(&name.as_str()) && plain(word));
    Some(kept)
}

fn plain(word: &str) -> bool {
    !word.is_empty() && word.len() <= MAX_WORD && word.chars().all(|c| c.is_ascii_alphanumeric())
}

impl Preferences {
    /// Reads the choices. A missing or damaged file gives none, and a word
    /// in it that could not have been kept by the page is left out. With no
    /// file the choices last as long as the app runs.
    pub fn load(file: Option<PathBuf>) -> Self {
        let kept = file.as_deref().and_then(in_file).unwrap_or_default();
        Self {
            file,
            written: kept.clone(),
            kept,
        }
    }

    /// Keeps one of the page's choices, and saves.
    pub fn keep(&mut self, name: &str, word: &str) -> Result<(), String> {
        if !NAMES.contains(&name) || !plain(word) {
            return Err("That is not a choice Rung keeps.".to_string());
        }
        self.kept.page.insert(name.to_string(), word.to_string());
        self.save();
        Ok(())
    }

    /// The script that gives the page its choices before any of its own
    /// scripts run: an object the page reads the words from. Every name and
    /// word in it is plain letters and digits.
    pub fn script(&self) -> String {
        let words = serde_json::to_string(&self.kept.page).unwrap_or_else(|_| "{}".to_string());
        format!(
            "Object.defineProperty(window, '__RUNG_KEPT__', {{ value: Object.freeze({words}) }});"
        )
    }

    /// Where the window was when it was not filling the screen.
    pub fn window(&self) -> Option<WindowPlace> {
        self.kept.window
    }

    /// Whether the window filled the screen.
    pub fn maximized(&self) -> bool {
        self.kept.maximized
    }

    /// Notes where the window is: `place` when it is not filling the
    /// screen; the place to come back to stays as it was when it is.
    pub fn place_window(&mut self, place: Option<WindowPlace>, maximized: bool) {
        self.kept.maximized = maximized;
        if let Some(place) = place {
            self.kept.window = Some(place);
        }
    }

    /// Writes the file when what it holds has changed. Only what changed
    /// in this run is put over what the file holds by now: a second copy
    /// of the app that is running keeps the choices made in it.
    pub fn save(&mut self) {
        let Some(file) = &self.file else { return };
        if self.kept == self.written {
            return;
        }
        let mut next = in_file(file).unwrap_or_else(|| self.written.clone());
        for (name, word) in &self.kept.page {
            if self.written.page.get(name) != Some(word) {
                next.page.insert(name.clone(), word.clone());
            }
        }
        if self.kept.window != self.written.window {
            next.window = self.kept.window;
        }
        if self.kept.maximized != self.written.maximized {
            next.maximized = self.kept.maximized;
        }
        if let Ok(json) = serde_json::to_vec_pretty(&next) {
            if settings::replace(file, &json).is_ok() {
                self.kept = next.clone();
                self.written = next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(tag: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("rung-preferences-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder.join(settings::PREFERENCES_FILE)
    }

    #[test]
    fn choices_and_the_window_are_there_the_next_time() {
        let file = file("kept");
        let mut first = Preferences::load(Some(file.clone()));
        assert_eq!(
            first.script(),
            "Object.defineProperty(window, '__RUNG_KEPT__', { value: Object.freeze({}) });"
        );
        first.keep("theme", "dark").unwrap();
        first.keep("side", "318").unwrap();
        first.keep("theme", "hc").unwrap();
        let place = WindowPlace {
            width: 1000,
            height: 700,
            x: -1200,
            y: 40,
        };
        first.place_window(Some(place), false);
        first.place_window(None, true);
        first.save();

        let again = Preferences::load(Some(file.clone()));
        assert_eq!(
            again.script(),
            r#"Object.defineProperty(window, '__RUNG_KEPT__', { value: Object.freeze({"side":"318","theme":"hc"}) });"#
        );
        assert_eq!(
            again.window(),
            Some(place),
            "the place to come back to from filling the screen"
        );
        assert!(again.maximized());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_a_short_plain_word_under_a_known_name_is_kept() {
        let file = file("plain");
        let mut preferences = Preferences::load(Some(file.clone()));
        for (name, word) in [
            ("colour", "red"),
            ("theme", ""),
            ("theme", "a b"),
            ("theme", "</script>"),
            ("theme", "x".repeat(17).as_str()),
        ] {
            assert!(preferences.keep(name, word).is_err(), "{name}={word}");
        }
        assert!(!file.exists(), "nothing was written");

        // A file someone else wrote: what the page could not have kept is left out.
        settings::replace(&file, br#"{"page":{"theme":"dark","view":"<b>","other":"x"},"window":{"width":900,"height":600,"x":10,"y":20}}"#).unwrap();
        let read = Preferences::load(Some(file.clone()));
        assert!(
            read.script().contains(r#"Object.freeze({"theme":"dark"})"#),
            "{}",
            read.script()
        );
        assert_eq!(
            read.window(),
            Some(WindowPlace {
                width: 900,
                height: 600,
                x: 10,
                y: 20
            })
        );
        settings::replace(&file, b"not json").unwrap();
        assert_eq!(Preferences::load(Some(file.clone())).window(), None);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn two_copies_of_the_app_keep_what_each_one_chose() {
        let file = file("two");
        let mut first = Preferences::load(Some(file.clone()));
        let mut second = Preferences::load(Some(file.clone()));
        first.keep("theme", "dark").unwrap();
        second.keep("side", "400").unwrap();
        let place = WindowPlace {
            width: 900,
            height: 600,
            x: 10,
            y: 20,
        };
        second.place_window(Some(place), false);
        second.save();
        first.keep("layout", "inPlace").unwrap();
        // The same choice made in both: the later one stands.
        second.keep("theme", "hc").unwrap();

        let read = Preferences::load(Some(file.clone()));
        assert!(
            read.script()
                .contains(r#"Object.freeze({"layout":"inPlace","side":"400","theme":"hc"})"#),
            "{}",
            read.script()
        );
        assert_eq!(read.window(), Some(place));
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_file_that_is_not_what_the_app_writes_is_read_as_far_as_it_can_be() {
        let file = file("hostile");
        let read = |bytes: &[u8]| {
            settings::replace(&file, bytes).unwrap();
            Preferences::load(Some(file.clone()))
        };
        // Nothing of these is taken, and nothing stops the app.
        let deep = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
        let huge = format!(r#"{{"page":{{"theme":"{}"}}}}"#, "x".repeat(300 * 1024));
        for damaged in [
            &b""[..],
            b"\xff\xfe\x00",
            b"null",
            b"[]",
            br#"{"page":[]}"#,
            br#"{"page":{"theme":7}}"#,
            br#"{"window":{"width":-1,"height":600,"x":0,"y":0}}"#,
            br#"{"window":{"width":1e400,"height":600,"x":0,"y":0}}"#,
            br#"{"window":{"width":900.5,"height":600,"x":0,"y":0}}"#,
            br#"{"window":{"width":900,"height":600,"x":99999999999,"y":0}}"#,
            br#"{"maximized":"yes"}"#,
            deep.as_bytes(),
            huge.as_bytes(),
        ] {
            let read = read(damaged);
            assert_eq!(
                read.script(),
                "Object.defineProperty(window, '__RUNG_KEPT__', { value: Object.freeze({}) });"
            );
            assert_eq!((read.window(), read.maximized()), (None, false));
        }
        // Names the app does not know are passed over; the rest is read.
        let read = read(br#"{"later":{"a":[1,2]},"page":{"theme":"dark","__proto__":"x","side":"1e9"},"window":{"width":4000000000,"height":0,"x":-2147483648,"y":2147483647,"depth":3}}"#);
        assert!(
            read.script()
                .contains(r#"Object.freeze({"side":"1e9","theme":"dark"})"#),
            "{}",
            read.script()
        );
        let place = read.window().unwrap();
        let laptop = Screen {
            x: 0,
            y: 0,
            width: 3024,
            height: 1964,
            scale: 2.0,
        };
        assert!(!place.is_on(&[laptop]), "a corner that is on no screen");
        // A size no screen has is cut to the screen's.
        let wide = WindowPlace {
            width: 4_000_000_000,
            height: 4_000_000_000,
            x: 100,
            y: 100,
        };
        assert!(wide.is_on(&[laptop]));
        assert_eq!(
            wide.within(&[laptop]),
            WindowPlace {
                width: 1512,
                height: 982,
                x: 100,
                y: 100
            }
        );
        assert_eq!(wide.within(&[]), wide);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_written_keeps_the_choices_for_the_run() {
        use std::os::unix::fs::PermissionsExt;
        let file = file("readonly");
        settings::replace(&file, br#"{"page":{"theme":"dark"}}"#).unwrap();
        let folder = file.parent().unwrap();
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        let mut preferences = Preferences::load(Some(file.clone()));
        preferences.keep("theme", "hc").unwrap();
        preferences.keep("side", "300").unwrap();
        assert!(preferences
            .script()
            .contains(r#"{"side":"300","theme":"hc"}"#));
        // Someone who may write anywhere is not stopped by the folder's mode.
        let stopped = std::fs::write(folder.join("probe"), b"").is_err();
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        if stopped {
            assert_eq!(
                std::fs::read(&file).unwrap(),
                br#"{"page":{"theme":"dark"}}"#
            );
            assert_eq!(
                std::fs::read_dir(folder).unwrap().count(),
                1,
                "nothing is left beside the file"
            );
            // Once the folder can be written, the next choice takes the others with it.
            preferences.keep("layout", "side").unwrap();
            let read = Preferences::load(Some(file.clone()));
            assert!(
                read.script()
                    .contains(r#"{"layout":"side","side":"300","theme":"hc"}"#),
                "{}",
                read.script()
            );
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn without_a_file_the_choices_last_for_the_run_and_nothing_is_written() {
        let mut preferences = Preferences::load(None);
        preferences.keep("roles", "off").unwrap();
        preferences.save();
        assert!(preferences.script().contains(r#"{"roles":"off"}"#));
    }

    #[test]
    fn a_window_is_put_back_only_where_its_top_edge_can_be_reached() {
        let laptop = Screen {
            x: 0,
            y: 0,
            width: 3024,
            height: 1964,
            scale: 2.0,
        };
        let beside = Screen {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        };
        let at = |x, y| WindowPlace {
            width: 600,
            height: 400,
            x,
            y,
        };
        assert!(at(200, 100).is_on(&[laptop]));
        assert!(at(-1500, 60).is_on(&[laptop, beside]));
        assert!(
            !at(-1500, 60).is_on(&[laptop]),
            "the screen it was on is gone"
        );
        assert!(
            at(-1100, 60).is_on(&[laptop]),
            "a window hanging off the left edge with enough left to hold"
        );
        assert!(
            !at(3000, 100).is_on(&[laptop]),
            "a sliver at the right edge"
        );
        assert!(!at(200, 1950).is_on(&[laptop]), "below the screen");
        assert!(
            !at(200, -40).is_on(&[laptop]),
            "the top edge above the screen"
        );
        assert!(!at(200, 100).is_on(&[]));
    }
}
