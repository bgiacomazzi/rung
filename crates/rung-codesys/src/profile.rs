//! Which product wrote the project: the `profile.auxiliary` member.
//!
//! The member is written in the older serialisation: a 40-byte header, a
//! string table in UTF-16 and a payload. Only two things are taken from it:
//! the profile name, which is the product and version as its vendor names
//! it (`CODESYS V3.5 SP19 Patch 1`, and the names of the editions other
//! vendors ship), and the version of the core component, which gives the
//! CODESYS version an edition is built on.

use crate::member::LEGACY_MAGIC;
use crate::wire::{Cursor, Res};
use std::collections::HashMap;

/// What the profile member says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Profile {
    /// The profile name as written.
    pub name: Option<String>,
    /// The version of the core component, four numbers.
    pub core_version: Option<String>,
}

const CORE_MARK: &[u8] = b"Core, Version=";

pub(crate) fn read(bytes: &[u8]) -> Profile {
    parse(bytes).unwrap_or_default()
}

fn parse(bytes: &[u8]) -> Res<Profile> {
    let mut cursor = Cursor::new(bytes);
    if cursor.take(8)? != LEGACY_MAGIC {
        return Ok(Profile::default());
    }
    let strings_length = cursor.u32()? as usize;
    cursor.take(8)?;
    let payload_length = cursor.u32()? as usize;
    cursor.take(16)?;
    let strings = legacy_strings(cursor.take(strings_length)?)?;
    let payload = cursor.take(payload_length)?;

    // The payload ends with the field "Name": d0, name, type, 2d, value.
    let name = match payload {
        [.., 0xd0, field, _, 0x2d, value]
            if strings.get(&u32::from(*field)).map(String::as_str) == Some("Name") =>
        {
            strings
                .get(&u32::from(*value))
                .map(|name| plain(name, 120))
                .filter(|name| !name.is_empty())
        }
        _ => None,
    };
    let core_version = payload
        .windows(CORE_MARK.len())
        .position(|window| window == CORE_MARK)
        .and_then(|at| payload.get(at + CORE_MARK.len()..))
        .map(|rest| {
            let end = rest
                .iter()
                .position(|b| !(b.is_ascii_digit() || *b == b'.'))
                .unwrap_or(rest.len());
            String::from_utf8_lossy(&rest[..end.min(24)]).into_owned()
        })
        .filter(|version| {
            version.split('.').count() == 4 && version.split('.').all(|part| !part.is_empty())
        });
    Ok(Profile { name, core_version })
}

/// Index, length in bytes, UTF-16 text, to the end of the table.
fn legacy_strings(bytes: &[u8]) -> Res<HashMap<u32, String>> {
    let mut cursor = Cursor::new(bytes);
    let mut out = HashMap::new();
    while !cursor.is_done() {
        let index = cursor.varint()?;
        let length = cursor.varint()? as usize;
        let units = cursor
            .take(length)?
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
        let text: String = char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        out.insert(index, text);
    }
    Ok(out)
}

/// Text from the file made safe to show: no control characters, bounded.
pub(crate) fn plain(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// `3.5.19.10` as `V3.5 SP19 Patch 1`: the third number is the service
/// pack and the tens of the fourth the patch. The rule is CODESYS's own
/// numbering.
pub(crate) fn codesys_release(core_version: &str) -> Option<String> {
    let parts: Vec<u32> = core_version
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let [major, minor, pack, build] = parts[..] else {
        return None;
    };
    let mut text = format!("V{major}.{minor}");
    if pack > 0 {
        text.push_str(&format!(" SP{pack}"));
    }
    if build >= 10 {
        text.push_str(&format!(" Patch {}", build / 10));
    }
    Some(text)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A profile member as the files hold it, built here.
    pub(crate) fn sample(name: &str, core: &str) -> Vec<u8> {
        let mut strings = Vec::new();
        for (index, text) in [
            (1u8, "System.String"),
            (3, "Profile"),
            (5, "Name"),
            (6, name),
        ] {
            let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            strings.push(index);
            strings.push(u8::try_from(units.len()).unwrap());
            strings.extend(units);
        }
        let mut payload = vec![0xd0, 0x00, 0x02, 0x1a, 0x02, 0x45, 0x03, 0x04];
        let blob = format!("\0\u{1}Core, Version={core}, Culture=neutral");
        payload.push(u8::try_from(blob.len()).unwrap());
        payload.extend(blob.as_bytes());
        payload.extend([0xd0, 0x05, 0x01, 0x2d, 0x06]);
        let mut out = LEGACY_MAGIC.to_vec();
        out.extend(u32::try_from(strings.len()).unwrap().to_le_bytes());
        out.extend([0u8; 8]);
        out.extend(u32::try_from(payload.len()).unwrap().to_le_bytes());
        out.extend([0u8; 16]);
        out.extend(strings);
        out.extend(payload);
        out
    }

    #[test]
    fn name_and_core_version_are_read() {
        let profile = read(&sample("CODESYS V3.5 SP19 Patch 1", "3.5.19.10"));
        assert_eq!(profile.name.as_deref(), Some("CODESYS V3.5 SP19 Patch 1"));
        assert_eq!(profile.core_version.as_deref(), Some("3.5.19.10"));
        assert_eq!(
            codesys_release("3.5.19.10").as_deref(),
            Some("V3.5 SP19 Patch 1")
        );
        assert_eq!(codesys_release("3.5.16.0").as_deref(), Some("V3.5 SP16"));
        assert_eq!(codesys_release("3.5.x.0"), None);
    }

    #[test]
    fn damage_gives_nothing_rather_than_a_guess() {
        let good = sample("Edition 1", "3.5.16.30");
        for cut in 0..good.len() {
            let _ = read(&good[..cut]);
        }
        assert_eq!(read(b"not a profile"), Profile::default());
        let mut lying = good;
        lying[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read(&lying), Profile::default());
    }
}
