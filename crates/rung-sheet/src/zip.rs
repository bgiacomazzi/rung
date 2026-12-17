//! A zip file written from memory: what a workbook is packed in.
//!
//! Members are deflated, named in ASCII, and all stamped with one time.
//! Nothing here is read back: reading zip files is `rung_safe::zip`.

use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use std::io::Write;

/// A moment as a calendar date and a clock time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Stamp {
    /// The date and time `seconds` after the start of 1970, in UTC.
    pub(crate) fn at(seconds: i64) -> Self {
        let (days, of_day) = (
            seconds.div_euclid(86_400),
            seconds.rem_euclid(86_400) as u32,
        );
        // Days to a date, counting in 400-year eras from 0000-03-01.
        let shifted = days + 719_468;
        let (era, day_of_era) = (shifted.div_euclid(146_097), shifted.rem_euclid(146_097));
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_from_march = (5 * day_of_year + 2) / 153;
        let day = (day_of_year - (153 * month_from_march + 2) / 5 + 1) as u32;
        let month = (if month_from_march < 10 {
            month_from_march + 3
        } else {
            month_from_march - 9
        }) as u32;
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        Self {
            year,
            month,
            day,
            hour: of_day / 3_600,
            minute: of_day % 3_600 / 60,
            second: of_day % 60,
        }
    }

    /// The date and the time as a zip member carries them. A zip file has
    /// no date before 1980 or after 2107.
    fn dos(self) -> (u16, u16) {
        if !(1980..=2107).contains(&self.year) {
            return (0x21, 0);
        }
        let date = ((self.year - 1980) as u16) << 9 | (self.month as u16) << 5 | self.day as u16;
        let time = (self.hour as u16) << 11 | (self.minute as u16) << 5 | (self.second / 2) as u16;
        (date, time)
    }
}

/// What the directory at the end of the file says of one member.
struct Member {
    name: String,
    crc: u32,
    packed: u32,
    size: u32,
    offset: u32,
}

/// A zip file being written.
pub(crate) struct Writer {
    out: Vec<u8>,
    members: Vec<Member>,
    date: u16,
    time: u16,
}

/// The version of the format a reader needs: deflate.
const VERSION: u16 = 20;
const DEFLATED: u16 = 8;
const TOO_LARGE: &str = "it is larger than a zip file holds";

fn sized(length: usize) -> Result<u32, String> {
    u32::try_from(length).map_err(|_| TOO_LARGE.to_string())
}

impl Writer {
    /// An empty file whose members will all carry `stamp`.
    pub(crate) fn new(stamp: Stamp) -> Self {
        let (date, time) = stamp.dos();
        Self {
            out: Vec::new(),
            members: Vec::new(),
            date,
            time,
        }
    }

    fn put16(&mut self, value: u16) {
        self.out.extend_from_slice(&value.to_le_bytes());
    }

    fn put32(&mut self, value: u32) {
        self.out.extend_from_slice(&value.to_le_bytes());
    }

    /// The fields a member's own header and its directory entry share.
    fn common(&mut self, member: &Member) {
        self.put16(VERSION);
        self.put16(0);
        self.put16(DEFLATED);
        self.put16(self.time);
        self.put16(self.date);
        self.put32(member.crc);
        self.put32(member.packed);
        self.put32(member.size);
        self.put16(member.name.len() as u16);
        self.put16(0);
    }

    /// Adds a member. `name` is ASCII, with `/` between folders.
    pub(crate) fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        debug_assert!(name.is_ascii() && name.len() < 1_000);
        let mut crc = Crc::new();
        crc.update(data);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(data)
            .and_then(|()| encoder.flush())
            .map_err(|error| error.to_string())?;
        let packed = encoder.finish().map_err(|error| error.to_string())?;
        let member = Member {
            name: name.to_string(),
            crc: crc.sum(),
            packed: sized(packed.len())?,
            size: sized(data.len())?,
            offset: sized(self.out.len())?,
        };
        self.put32(0x0403_4b50);
        self.common(&member);
        self.out.extend_from_slice(name.as_bytes());
        self.out.extend_from_slice(&packed);
        self.members.push(member);
        Ok(())
    }

    /// Writes the directory and gives the finished file.
    pub(crate) fn finish(mut self) -> Result<Vec<u8>, String> {
        let start = sized(self.out.len())?;
        let members = std::mem::take(&mut self.members);
        let count = u16::try_from(members.len()).map_err(|_| TOO_LARGE.to_string())?;
        for member in &members {
            self.put32(0x0201_4b50);
            self.put16(VERSION);
            self.common(member);
            // No comment, first disk, no attributes inside or outside.
            self.put16(0);
            self.put16(0);
            self.put16(0);
            self.put32(0);
            self.put32(member.offset);
            self.out.extend_from_slice(member.name.as_bytes());
        }
        let size = sized(self.out.len())? - start;
        self.put32(0x0605_4b50);
        self.put16(0);
        self.put16(0);
        self.put16(count);
        self.put16(count);
        self.put32(size);
        self.put32(start);
        self.put16(0);
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_safe::zip::{Archive, ZipLimits};

    #[test]
    fn what_is_written_reads_back() {
        let mut writer = Writer::new(Stamp::at(1_700_000_000));
        let long = "line of text\n".repeat(5_000);
        writer.add("a.xml", b"<a/>").unwrap();
        writer.add("folder/b.xml", long.as_bytes()).unwrap();
        writer.add("empty", b"").unwrap();
        let bytes = writer.finish().unwrap();
        assert!(bytes.len() < long.len() / 10, "the members are deflated");
        let mut archive = Archive::open(&bytes, &ZipLimits::default()).unwrap();
        assert_eq!(archive.len(), 3);
        assert_eq!(archive.name(1), Some("folder/b.xml"));
        assert_eq!(archive.read(0).unwrap(), b"<a/>");
        assert_eq!(archive.read(1).unwrap(), long.as_bytes());
        assert_eq!(archive.read(2).unwrap(), b"");
    }

    #[test]
    fn a_moment_is_its_date_and_time() {
        let stamp = Stamp::at(1_700_000_000);
        assert_eq!(
            (
                stamp.year,
                stamp.month,
                stamp.day,
                stamp.hour,
                stamp.minute,
                stamp.second
            ),
            (2023, 11, 14, 22, 13, 20)
        );
        assert_eq!(
            Stamp::at(0),
            Stamp {
                year: 1970,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0
            }
        );
        assert_eq!(
            Stamp::at(951_782_399),
            Stamp {
                year: 2000,
                month: 2,
                day: 28,
                hour: 23,
                minute: 59,
                second: 59
            }
        );
        assert_eq!(Stamp::at(951_782_400).day, 29);
        assert_eq!(
            Stamp::at(-1),
            Stamp {
                year: 1969,
                month: 12,
                day: 31,
                hour: 23,
                minute: 59,
                second: 59
            }
        );
        // Before a zip file's first year: its first day.
        assert_eq!(Stamp::at(0).dos(), (0x21, 0));
        assert_eq!(
            stamp.dos(),
            ((43 << 9) | (11 << 5) | 14, (22 << 11) | (13 << 5) | 10)
        );
    }
}
