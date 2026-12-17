//! The dates a file states about itself: when it was created, last changed,
//! exported or saved.
//!
//! They are shown and never compared: nothing here is fingerprinted, and
//! none of it is in a `config` map. A reader fills
//! [`crate::SourceInfo::dates`] with what the file really holds and leaves
//! out what it does not.
//!
//! Many files write a clock time and no zone. [`FileTime`] keeps that
//! apart from a time whose zone the file states, so that nobody is shown a
//! zone the file never gave.

use serde::{Deserialize, Serialize};

/// What a date in a file is the date of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateKind {
    /// The project or the file was first made.
    Created,
    /// The project was last changed in its editor.
    #[default]
    Modified,
    /// The file was exported from a project.
    Exported,
    /// The project file was last saved.
    Saved,
}

/// One date a file states about itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FileDate {
    /// What it is the date of.
    pub kind: DateKind,
    /// Where the file keeps it, in the file's own names (`ExportDate`,
    /// `Controller LastModifiedDate`, `contentHeader modificationDateTime`).
    pub name: String,
    /// The date exactly as written; for a binary field, its value in words
    /// a person can check against the bytes.
    pub written: String,
    /// The date read as a time, when the reader understands its form.
    pub time: Option<FileTime>,
}

impl FileDate {
    /// A date of `kind`, kept under the file's own `name`, read from
    /// `written` where that is one of the forms [`FileTime::parse`] knows.
    pub fn new(kind: DateKind, name: impl Into<String>, written: impl Into<String>) -> Self {
        let written = written.into();
        let time = FileTime::parse(&written);
        Self {
            kind,
            name: name.into(),
            written,
            time,
        }
    }

    /// A date of `kind` held as a number rather than as text.
    pub fn at(kind: DateKind, name: impl Into<String>, time: FileTime) -> Self {
        Self {
            kind,
            name: name.into(),
            written: time.to_string(),
            time: Some(time),
        }
    }
}

/// A clock time from a file, to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FileTime {
    /// Seconds from 1970-01-01 00:00:00 to the clock time as written, as if
    /// that clock stood at UTC.
    pub clock: i64,
    /// How far the written clock is ahead of UTC, in minutes, when the file
    /// states its zone (`Z` is 0). `None` when the file gives no zone.
    pub offset_minutes: Option<i32>,
}

const SECONDS_PER_DAY: i64 = 86_400;
/// Seconds between 1601-01-01, where Windows counts file times from, and 1970.
const WINDOWS_EPOCH_GAP: i64 = 11_644_473_600;
/// Seconds between 0001-01-01, where .NET counts its times from, and 1970.
const YEAR_ONE_GAP: i64 = 62_135_596_800;

/// Days from 1970-01-01 to a date of the Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The Gregorian date of a day counted from 1970-01-01: year, month, day.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    days_from_civil(year + month / 12, month % 12 + 1, 1) - days_from_civil(year, month, 1)
}

/// A date and time of day broken into its parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    /// Year.
    pub year: i64,
    /// Month, 1 to 12.
    pub month: i64,
    /// Day of the month, from 1.
    pub day: i64,
    /// Hour, 0 to 23.
    pub hour: i64,
    /// Minute.
    pub minute: i64,
    /// Second.
    pub second: i64,
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Reads a run of digits as a number.
fn number(text: &str) -> Option<i64> {
    (!text.is_empty() && text.len() <= 9 && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())?
}

/// Reads `hh:mm`, `hh:mm:ss` or `hh:mm:ss.fff`.
fn time_of_day(text: &str) -> Option<(i64, i64, i64)> {
    let mut parts = text.split(':');
    let hour = number(parts.next()?)?;
    let minute = number(parts.next()?)?;
    let second = match parts.next() {
        Some(second) => number(second.split(['.', ',']).next()?)?,
        None => 0,
    };
    parts.next().is_none().then_some((hour, minute, second))
}

/// Reads a zone written after a time: `Z`, `+01:00`, `-0500`, `+02`.
fn zone(text: &str) -> Option<i32> {
    if text.eq_ignore_ascii_case("z") {
        return Some(0);
    }
    let sign = match text.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let digits: String = text[1..].chars().filter(|c| *c != ':').collect();
    // Only digits are cut in two: any other text has no middle to cut at.
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (hours, minutes) = match digits.len() {
        2 => (number(&digits)?, 0),
        4 => (number(&digits[..2])?, number(&digits[2..])?),
        _ => return None,
    };
    (hours <= 14 && minutes < 60).then_some(sign * (hours * 60 + minutes) as i32)
}

impl FileTime {
    /// The time a clock showing these parts stands at. `None` when the
    /// parts are not a date and a time of day.
    pub fn from_civil(civil: Civil, offset_minutes: Option<i32>) -> Option<Self> {
        let Civil {
            year,
            month,
            day,
            hour,
            minute,
            second,
        } = civil;
        let valid = (1..=9_999).contains(&year)
            && (1..=12).contains(&month)
            && (1..=days_in_month(year, month)).contains(&day)
            && (0..24).contains(&hour)
            && (0..60).contains(&minute)
            && (0..=60).contains(&second);
        // A leap second is written as second 60. It is kept as the last
        // second of its minute: counted on, it would be the next minute, and
        // at midnight the next day.
        let second = second.min(59);
        valid.then(|| Self {
            clock: days_from_civil(year, month, day) * SECONDS_PER_DAY
                + hour * 3_600
                + minute * 60
                + second,
            offset_minutes,
        })
    }

    /// A time counted in seconds from 1970 in UTC, as Unix does.
    pub fn from_unix(seconds: i64) -> Self {
        Self {
            clock: seconds,
            offset_minutes: Some(0),
        }
    }

    /// A Windows file time: 100-nanosecond steps from 1601 in UTC. `None`
    /// for zero, which Windows writes for "not set", and for a value past
    /// the year 9999.
    pub fn from_windows(ticks: u64) -> Option<Self> {
        let seconds = i64::try_from(ticks / 10_000_000).ok()? - WINDOWS_EPOCH_GAP;
        (ticks != 0 && seconds < days_from_civil(10_000, 1, 1) * SECONDS_PER_DAY)
            .then(|| Self::from_unix(seconds))
    }

    /// A count of 100-nanosecond steps from 0001-01-01 00:00:00, which is
    /// how .NET keeps a time and so how project files written by .NET
    /// programs do. The count says nothing of a zone; `offset_minutes` is
    /// what the file says elsewhere of the clock it stood on, if anything.
    /// `None` for a count of zero or less, which is "not set", and for one
    /// past the year 9999.
    pub fn from_year_one(ticks: i64, offset_minutes: Option<i32>) -> Option<Self> {
        let clock = ticks / 10_000_000 - YEAR_ONE_GAP;
        (ticks > 0 && clock < days_from_civil(10_000, 1, 1) * SECONDS_PER_DAY).then_some(Self {
            clock,
            offset_minutes,
        })
    }

    /// Reads a date and time in one of the forms controller files use:
    ///
    /// * ISO 8601, with `T` or a space, with or without fractions of a
    ///   second and a zone: `2026-11-17T19:03:22.123Z`, `2026-11-17 14:03:22`,
    ///   `2026-11-17T14:03:22+01:00`.
    /// * The C library's form, which Logix Designer writes: `Mon Nov 17
    ///   14:03:22 2026`.
    ///
    /// A date with no time of day is not read: it would be shown with a
    /// midnight the file never wrote.
    pub fn parse(written: &str) -> Option<Self> {
        let written = written.trim();
        Self::parse_iso(written).or_else(|| Self::parse_c(written))
    }

    fn parse_iso(written: &str) -> Option<Self> {
        let (date, rest) = written.split_once(['T', 't', ' '])?;
        let mut parts = date.split('-');
        let (year, month, day) = (
            number(parts.next()?)?,
            number(parts.next()?)?,
            number(parts.next()?)?,
        );
        if parts.next().is_some() {
            return None;
        }
        let rest = rest.trim();
        let zone_at = rest.find(['Z', 'z', '+', '-']).unwrap_or(rest.len());
        let (hour, minute, second) = time_of_day(rest[..zone_at].trim())?;
        let offset = match rest[zone_at..].trim() {
            "" => None,
            text => Some(zone(text)?),
        };
        Self::from_civil(
            Civil {
                year,
                month,
                day,
                hour,
                minute,
                second,
            },
            offset,
        )
    }

    fn parse_c(written: &str) -> Option<Self> {
        let parts: Vec<&str> = written.split_whitespace().collect();
        let [_weekday, month, day, time, year] = parts[..] else {
            return None;
        };
        let month = MONTHS
            .iter()
            .position(|name| month.eq_ignore_ascii_case(name))? as i64
            + 1;
        let (hour, minute, second) = time_of_day(time)?;
        Self::from_civil(
            Civil {
                year: number(year)?,
                month,
                day: number(day)?,
                hour,
                minute,
                second,
            },
            None,
        )
    }

    /// The moment in seconds from 1970 in UTC, when the file states its zone.
    pub fn instant(&self) -> Option<i64> {
        self.offset_minutes
            .map(|offset| self.clock.saturating_sub(i64::from(offset) * 60))
    }

    /// True when the two are one moment: as moments when both state their
    /// zone (`19:00Z` and `20:00+01:00`), as the clock times written
    /// otherwise.
    pub fn same_moment(&self, other: &FileTime) -> bool {
        match (self.instant(), other.instant()) {
            (Some(a), Some(b)) => a == b,
            _ => self.clock == other.clock,
        }
    }

    /// True when this is not after `other`, compared as [`same_moment`](Self::same_moment)
    /// compares. Of two times exactly one is after the other, or they are
    /// one moment: turning the question round never turns the answer.
    pub fn not_after(&self, other: &FileTime) -> bool {
        match (self.instant(), other.instant()) {
            (Some(a), Some(b)) => a <= b,
            _ => self.clock <= other.clock,
        }
    }

    /// The parts of the clock time as written.
    pub fn civil(&self) -> Civil {
        civil_at(self.clock)
    }
}

/// The date and time of day `seconds` after 1970-01-01 00:00:00.
pub fn civil_at(seconds: i64) -> Civil {
    let (year, month, day) = civil_from_days(seconds.div_euclid(SECONDS_PER_DAY));
    let of_day = seconds.rem_euclid(SECONDS_PER_DAY);
    Civil {
        year,
        month,
        day,
        hour: of_day / 3_600,
        minute: of_day % 3_600 / 60,
        second: of_day % 60,
    }
}

/// ISO 8601 with the zone the file gave, or none.
impl std::fmt::Display for FileTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Civil {
            year,
            month,
            day,
            hour,
            minute,
            second,
        } = self.civil();
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}"
        )?;
        match self.offset_minutes {
            None => Ok(()),
            Some(0) => f.write_str("Z"),
            Some(offset) => {
                let sign = if offset < 0 { '-' } else { '+' };
                write!(f, "{sign}{:02}:{:02}", offset.abs() / 60, offset.abs() % 60)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn civil(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Civil {
        Civil {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }
    }

    #[test]
    fn iso_times_keep_the_zone_the_file_gave_and_no_other() {
        let utc = FileTime::parse("2026-11-17T19:03:22.123Z").unwrap();
        assert_eq!(utc.offset_minutes, Some(0));
        assert_eq!(utc.civil(), civil(2026, 11, 17, 19, 3, 22));
        assert_eq!(utc.to_string(), "2026-11-17T19:03:22Z");

        let ahead = FileTime::parse("2026-11-17T20:03:22+01:00").unwrap();
        assert_eq!(ahead.offset_minutes, Some(60));
        assert_eq!(ahead.instant(), utc.instant());
        assert_eq!(ahead.to_string(), "2026-11-17T20:03:22+01:00");

        let bare = FileTime::parse("2026-11-17 14:03:22").unwrap();
        assert_eq!(bare.offset_minutes, None);
        assert_eq!(bare.instant(), None);
        assert_eq!(bare.to_string(), "2026-11-17T14:03:22");
        assert_eq!(
            FileTime::parse("2019-03-05T08:15").unwrap().civil(),
            civil(2019, 3, 5, 8, 15, 0)
        );
        assert_eq!(
            FileTime::parse("2026-11-17T14:03:22-0500")
                .unwrap()
                .offset_minutes,
            Some(-300)
        );
    }

    #[test]
    fn a_leap_second_stays_in_its_own_minute() {
        let leap = FileTime::parse("2016-12-31T23:59:60Z").unwrap();
        assert_eq!(leap.civil(), civil(2016, 12, 31, 23, 59, 59));
        assert_eq!(leap, FileTime::parse("2016-12-31T23:59:59Z").unwrap());
        assert_eq!(FileTime::parse("2016-12-31T23:59:61Z"), None);
    }

    #[test]
    fn two_times_are_ordered_as_moments_when_both_state_their_zone() {
        let utc = FileTime::parse("2026-11-17T19:03:22Z").unwrap();
        let ahead = FileTime::parse("2026-11-17T20:03:22+01:00").unwrap();
        let bare = FileTime::parse("2026-11-17T19:30:00").unwrap();
        assert!(utc.same_moment(&ahead) && ahead.same_moment(&utc));
        assert!(utc.not_after(&ahead) && ahead.not_after(&utc));
        // With no zone on one side the clocks as written are all there is.
        assert!(utc.not_after(&bare) && !bare.not_after(&utc));
        assert!(bare.not_after(&ahead) && !ahead.not_after(&bare));
        assert!(!utc.same_moment(&bare));
    }

    #[test]
    fn the_c_library_form_has_no_zone() {
        let time = FileTime::parse("Mon Nov 17 14:03:22 2026").unwrap();
        assert_eq!(time.civil(), civil(2026, 11, 17, 14, 3, 22));
        assert_eq!(time.offset_minutes, None);
        assert_eq!(
            FileTime::parse("Sat Feb  1 09:00:05 2020").unwrap().civil(),
            civil(2020, 2, 1, 9, 0, 5)
        );
    }

    #[test]
    fn what_is_not_a_date_and_time_is_not_read() {
        for text in [
            "",
            "yesterday",
            "2026-11-17",
            "2026-13-01T00:00:00",
            "2026-02-30T00:00:00",
            "2026-11-17T25:00:00",
            "2026-11-17T14:03:22+25:00",
            "Mon Foo 17 14:03:22 2026",
            "17/11/2026 14:03",
            "99999999999-01-01T00:00:00",
            "2026-11-17T14:03:22+a\u{20ac}",
            "2026-11-17T14:03:22+\u{e9}\u{e9}",
            "2026-11-17T14:03:22-\u{20ac}0",
            "0000-01-01T00:00:00",
            "99999-01-01T00:00:00",
            "2026-00-10T00:00:00",
            "2026-01-00T00:00:00",
            "2026-11-17T\u{20ac}",
            "\u{20ac} \u{20ac}",
        ] {
            assert_eq!(FileTime::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn dates_go_to_days_and_back() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        for days in [-800_000, -1, 0, 59, 11_016, 11_017, 20_000, 2_932_896] {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(days_from_civil(year, month, day), days);
        }
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(days_in_month(2026, 12), 31);
    }

    #[test]
    fn unix_and_windows_counts_are_utc() {
        assert_eq!(
            FileTime::from_unix(1_700_000_000).to_string(),
            "2023-11-14T22:13:20Z"
        );
        // 2020-02-17 00:00:00 UTC as a Windows file time.
        let ticks = (days_from_civil(2020, 2, 17) * SECONDS_PER_DAY + WINDOWS_EPOCH_GAP) as u64
            * 10_000_000;
        assert_eq!(
            FileTime::from_windows(ticks).unwrap().to_string(),
            "2020-02-17T00:00:00Z"
        );
        assert_eq!(FileTime::from_windows(0), None);
        assert_eq!(FileTime::from_windows(u64::MAX), None);
    }

    #[test]
    fn counts_from_year_one_keep_the_zone_they_are_given() {
        // 2024-03-01 14:49:43, in steps from year 1.
        let ticks = 638_449_013_830_000_000;
        assert_eq!(
            FileTime::from_year_one(ticks, None).unwrap().to_string(),
            "2024-03-01T14:49:43"
        );
        assert_eq!(
            FileTime::from_year_one(ticks, Some(0)).unwrap().to_string(),
            "2024-03-01T14:49:43Z"
        );
        assert_eq!(
            FileTime::from_year_one(1, None).unwrap().to_string(),
            "0001-01-01T00:00:00"
        );
        for unset_or_impossible in [0, -5, i64::MIN, i64::MAX] {
            assert_eq!(FileTime::from_year_one(unset_or_impossible, None), None);
        }
        let last =
            (days_from_civil(10_000, 1, 1) * SECONDS_PER_DAY + YEAR_ONE_GAP) * 10_000_000 - 1;
        assert_eq!(
            FileTime::from_year_one(last, None).unwrap().to_string(),
            "9999-12-31T23:59:59"
        );
        assert_eq!(FileTime::from_year_one(last + 1, None), None);
    }

    #[test]
    fn a_date_reads_its_own_text() {
        let date = FileDate::new(DateKind::Exported, "ExportDate", "Mon Nov 17 14:03:22 2026");
        assert_eq!(date.time.unwrap().to_string(), "2026-11-17T14:03:22");
        assert_eq!(
            FileDate::new(DateKind::Saved, "x", "last Tuesday").time,
            None
        );
        let held = FileDate::at(DateKind::Saved, "header", FileTime::from_unix(0));
        assert_eq!(held.written, "1970-01-01T00:00:00Z");
    }
}
