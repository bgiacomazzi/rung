//! File facts: what an open file says about its own age and origin, and
//! what the computer says about the file.
//!
//! The two are kept apart. A date from inside the file (when the project
//! was last changed, when it was exported) is what the vendor's software
//! wrote and travels with the file. The time the file was last written on
//! disk, or the time a browser reports for it, changes when the file is
//! copied or unpacked, and is said to be that. A view shows which is which.
//!
//! Only what is there is shown: a format that keeps no date gives no date.
//!
//! A time whose zone is known is shown on the reader's own clock, with the
//! offset written out. A time the file wrote without a zone is shown as
//! written, with none.

use crate::document::{name_and_folder, Document};
use rung_model::time::{civil_at, Civil};
use rung_model::{Convention, DateKind, FileDate, Project};
use serde::{Deserialize, Serialize};

/// The clock of whoever is looking: the host's time now and how far its
/// zone is ahead of UTC. The page gives both; nothing here reads a clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clock {
    /// Now, in milliseconds from 1970 in UTC.
    pub now_ms: u64,
    /// Minutes the reader's zone is ahead of UTC; negative behind it.
    pub offset_minutes: i32,
}

/// The furthest a zone is from UTC, in minutes.
const MAX_OFFSET: i32 = 14 * 60;

fn date_and_time(civil: Civil) -> String {
    let Civil {
        year,
        month,
        day,
        hour,
        minute,
        ..
    } = civil;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

impl Clock {
    fn offset(&self) -> i32 {
        self.offset_minutes.clamp(-MAX_OFFSET, MAX_OFFSET)
    }

    /// The zone in words: `UTC`, `UTC-05:00`, `UTC+01:00`.
    fn zone(&self) -> String {
        let offset = self.offset();
        if offset == 0 {
            return "UTC".to_string();
        }
        let sign = if offset < 0 { '-' } else { '+' };
        format!("UTC{sign}{:02}:{:02}", offset.abs() / 60, offset.abs() % 60)
    }

    /// A moment, in seconds from 1970 in UTC, on the reader's clock:
    /// `2026-11-17 14:03 UTC-05:00`.
    pub fn shown(&self, instant: i64) -> String {
        format!(
            "{} {}",
            date_and_time(civil_at(
                instant.saturating_add(i64::from(self.offset()) * 60)
            )),
            self.zone()
        )
    }

    /// Now, in seconds from 1970 in UTC.
    pub fn now(&self) -> i64 {
        i64::try_from(self.now_ms / 1000).unwrap_or(i64::MAX)
    }

    /// Now, on the reader's clock.
    pub fn now_shown(&self) -> String {
        self.shown(self.now())
    }
}

/// Who says when a file was last written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Teller {
    /// The file system the file was read from.
    Disk,
    /// The browser the file was chosen in (`File.lastModified`).
    Browser,
}

/// When a file was last written, going by the computer and not by the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Written {
    /// Milliseconds from 1970 in UTC.
    pub at_ms: u64,
    /// Who says so.
    pub teller: Teller,
}

/// One fact about a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    /// What it is.
    pub label: String,
    /// The fact.
    pub value: String,
    /// For a date, who says so: `in the file`, `on disk`, `from the browser`.
    pub origin: Option<&'static str>,
    /// Where exactly it comes from: the file's own name for the field, or
    /// the computer's.
    pub source: Option<String>,
}

impl Fact {
    fn stated(label: &str, value: impl Into<String>) -> Self {
        Self {
            label: label.to_string(),
            value: value.into(),
            origin: None,
            source: None,
        }
    }

    /// The label with who says so: `Last modified (in the file)`.
    pub fn labelled(&self) -> String {
        match self.origin {
            Some(origin) => format!("{} ({origin})", self.label),
            None => self.label.clone(),
        }
    }
}

/// The facts of one file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    /// The one date that says most about the file's age, for a line with
    /// little room, said to be from inside the file:
    /// `Last modified (in the file) 2026-11-17 14:03 UTC-05:00`.
    pub headline: Option<String>,
    /// Every fact, in reading order.
    pub rows: Vec<Fact>,
}

const IN_THE_FILE: &str = "in the file";

fn kind_label(kind: DateKind) -> &'static str {
    match kind {
        DateKind::Created => "Created",
        DateKind::Modified => "Last modified",
        DateKind::Exported => "Exported",
        DateKind::Saved => "Saved",
    }
}

/// The most characters shown of a date whose form is not understood. A
/// date is a few dozen characters; a file can put anything in its place.
const MOST_WRITTEN: usize = 48;

/// A date from a file on the reader's clock when its zone is known, as the
/// file's own clock time when it is not, and as written when its form is
/// not understood.
fn date_shown(date: &FileDate, clock: &Clock) -> String {
    match date.time {
        Some(time) => match time.instant() {
            Some(instant) => clock.shown(instant),
            None => date_and_time(time.civil()),
        },
        None => {
            let written = date.written.trim();
            match written.char_indices().nth(MOST_WRITTEN) {
                Some((cut, _)) => format!("{}\u{2026}", &written[..cut]),
                None => written.to_string(),
            }
        }
    }
}

/// The controller a program is for, as far as the file says.
struct Hardware<'a> {
    processor: Option<&'a str>,
    order_number: Option<&'a str>,
    revision: Option<&'a str>,
}

impl<'a> Hardware<'a> {
    /// From the controller itself where the reader fills it; else from what
    /// a TIA Portal project states of its one CPU; else from the first
    /// device of a CODESYS project.
    fn of(project: &'a Project) -> Self {
        let controller = &project.controller;
        let stated = |key: &str| project.source.properties.get(key).map(String::as_str);
        let device = controller
            .modules
            .first()
            .filter(|_| project.source.convention == Convention::Iec);
        Self {
            processor: controller
                .processor
                .as_deref()
                .or_else(|| stated("InvariantTypeName"))
                .or_else(|| device.and_then(|device| device.description.as_deref())),
            order_number: stated("OrderNumber"),
            revision: controller
                .revision
                .as_deref()
                .or_else(|| stated("FwVersion"))
                .or_else(|| device.and_then(|device| device.revision.as_deref())),
        }
    }
}

/// A date a file writes where it has none: the first moment of 1970.
fn is_placeholder(date: &FileDate) -> bool {
    date.time.is_some_and(|time| time.civil() == civil_at(0))
}

/// The date [`Facts::headline`] is made of: the last change when the file
/// has it, then the export, the save, the creation.
const HEADLINE_ORDER: [DateKind; 4] = [
    DateKind::Modified,
    DateKind::Exported,
    DateKind::Saved,
    DateKind::Created,
];

impl Document {
    /// What the file says about itself and what the computer says about
    /// the file, with times on the reader's clock.
    pub fn facts(&self, clock: &Clock) -> Facts {
        let source = &self.project.source;
        let controller = &self.project.controller;
        let (file_name, _) = name_and_folder(&self.path);
        let mut rows = vec![
            Fact::stated("File", file_name),
            Fact::stated("Format", source.format.to_string()),
        ];
        let (name_label, processor_label, revision_label) = match source.convention {
            Convention::Rockwell => ("Controller", "Processor", "Firmware"),
            Convention::Siemens => ("Project", "CPU", "Firmware"),
            Convention::Iec => ("Project", "Device", "Device version"),
        };
        if !controller.name.trim().is_empty() {
            rows.push(Fact::stated(name_label, controller.name.as_str()));
        }
        let hardware = Hardware::of(&self.project);
        rows.extend(
            hardware
                .processor
                .map(|value| Fact::stated(processor_label, value)),
        );
        rows.extend(
            hardware
                .order_number
                .map(|value| Fact::stated("Order number", value)),
        );
        rows.extend(
            hardware
                .revision
                .map(|value| Fact::stated(revision_label, value)),
        );
        rows.extend(
            rung_render::words::software(
                source.software.as_deref(),
                source.software_version.as_deref(),
            )
            .map(|value| Fact::stated("Software", value)),
        );
        let dated = |date: &FileDate| Fact {
            label: kind_label(date.kind).to_string(),
            value: date_shown(date, clock),
            origin: Some(IN_THE_FILE),
            source: Some(date.name.clone()),
        };
        let dates = || source.dates.iter().filter(|date| !is_placeholder(date));
        rows.extend(dates().map(dated));
        rows.extend(self.written.map(|written| {
            let (origin, source) = match written.teller {
                Teller::Disk => ("on disk", "The file system"),
                Teller::Browser => ("from the browser", "File.lastModified"),
            };
            Fact {
                label: "Last modified".to_string(),
                value: clock.shown(i64::try_from(written.at_ms / 1000).unwrap_or(i64::MAX)),
                origin: Some(origin),
                source: Some(source.to_string()),
            }
        }));
        let headline = HEADLINE_ORDER
            .iter()
            .find_map(|kind| dates().find(|date| date.kind == *kind))
            .map(|date| {
                format!(
                    "{} ({IN_THE_FILE}) {}",
                    kind_label(date.kind),
                    date_shown(date, clock)
                )
            });
        Facts { headline, rows }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_model::FileTime;
    use std::path::PathBuf;

    fn document(dates: Vec<FileDate>, written: Option<Written>) -> Document {
        let mut project = Project::default();
        project.controller.name = "Reclaim".into();
        project.controller.processor = Some("1756-L83E".into());
        project.controller.revision = Some("33.11".into());
        project.source.software = Some("Logix Designer".into());
        project.source.software_version = Some("33.00".into());
        project.source.convention = Convention::Rockwell;
        project.source.dates = dates;
        let mut document = Document::new(1, PathBuf::from("plant/Reclaim.L5X"), project);
        document.written = written;
        document
    }

    const EAST: Clock = Clock {
        now_ms: 1_796_655_300_000,
        offset_minutes: -300,
    };

    #[test]
    fn times_with_a_zone_go_on_the_readers_clock_and_others_stay_as_written() {
        let dates = vec![
            FileDate::new(
                DateKind::Modified,
                "Controller LastModifiedDate",
                "2026-11-17T19:03:22.123Z",
            ),
            FileDate::new(DateKind::Exported, "ExportDate", "Tue Nov 17 14:05:09 2026"),
            FileDate::new(DateKind::Saved, "odd", "the 17th"),
        ];
        let facts = document(
            dates,
            Some(Written {
                at_ms: 1_795_000_000_000,
                teller: Teller::Disk,
            }),
        )
        .facts(&EAST);
        let rows: Vec<(String, &str)> = facts
            .rows
            .iter()
            .map(|fact| (fact.labelled(), fact.value.as_str()))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("File".to_string(), "Reclaim.L5X"),
                ("Format".to_string(), "unknown format"),
                ("Controller".to_string(), "Reclaim"),
                ("Processor".to_string(), "1756-L83E"),
                ("Firmware".to_string(), "33.11"),
                ("Software".to_string(), "Logix Designer 33.00"),
                (
                    "Last modified (in the file)".to_string(),
                    "2026-11-17 14:03 UTC-05:00"
                ),
                ("Exported (in the file)".to_string(), "2026-11-17 14:05"),
                ("Saved (in the file)".to_string(), "the 17th"),
                (
                    "Last modified (on disk)".to_string(),
                    "2026-11-18 06:06 UTC-05:00"
                ),
            ]
        );
        assert_eq!(
            facts.headline.as_deref(),
            Some("Last modified (in the file) 2026-11-17 14:03 UTC-05:00")
        );
        assert_eq!(
            facts.rows[6].source.as_deref(),
            Some("Controller LastModifiedDate")
        );
    }

    #[test]
    fn a_date_that_is_not_one_is_shown_as_written_and_no_longer_than_a_date() {
        let long = FileDate::new(
            DateKind::Modified,
            "odd",
            format!("  {}  ", "\u{4e2d}".repeat(10_000)),
        );
        let facts = document(
            vec![long, FileDate::new(DateKind::Saved, "odd", " the 17th ")],
            None,
        )
        .facts(&EAST);
        let shown: Vec<&str> = facts
            .rows
            .iter()
            .filter(|fact| fact.origin.is_some())
            .map(|fact| fact.value.as_str())
            .collect();
        assert_eq!(
            shown,
            [
                format!("{}\u{2026}", "\u{4e2d}".repeat(MOST_WRITTEN)).as_str(),
                "the 17th"
            ]
        );
    }

    #[test]
    fn a_file_with_no_dates_shows_none() {
        let facts = document(Vec::new(), None).facts(&Clock::default());
        assert_eq!(facts.headline, None);
        assert!(facts.rows.iter().all(|fact| fact.origin.is_none()));
        let browser = document(
            Vec::new(),
            Some(Written {
                at_ms: 0,
                teller: Teller::Browser,
            }),
        )
        .facts(&Clock::default());
        assert_eq!(
            browser.rows.last().map(Fact::labelled).as_deref(),
            Some("Last modified (from the browser)")
        );
        assert_eq!(
            browser.rows.last().map(|fact| fact.value.as_str()),
            Some("1970-01-01 00:00 UTC")
        );
    }

    #[test]
    fn the_headline_is_the_export_when_nothing_says_when_it_was_changed() {
        let dates = vec![
            FileDate::at(DateKind::Created, "created", FileTime::from_unix(86_400)),
            FileDate::new(DateKind::Modified, "placeholder", "1970-01-01T00:00:00"),
            FileDate::new(DateKind::Exported, "ExportDate", "Tue Nov 17 14:05:09 2026"),
        ];
        assert_eq!(
            document(dates, None).facts(&EAST).headline.as_deref(),
            Some("Exported (in the file) 2026-11-17 14:05")
        );
    }

    #[test]
    fn the_clock_writes_its_zone_out() {
        assert_eq!(
            Clock {
                now_ms: 0,
                offset_minutes: 0
            }
            .now_shown(),
            "1970-01-01 00:00 UTC"
        );
        assert_eq!(
            Clock {
                now_ms: 0,
                offset_minutes: 330
            }
            .now_shown(),
            "1970-01-01 05:30 UTC+05:30"
        );
        assert_eq!(
            Clock {
                now_ms: 0,
                offset_minutes: 100_000
            }
            .now_shown(),
            "1970-01-01 14:00 UTC+14:00"
        );
    }
}
