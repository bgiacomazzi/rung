//! The envelope of one member of a project: `.meta`, `.object` and the
//! auxiliary members written in the same serialisation.

use crate::tables::{Schemas, Strings};
use crate::value::{Decoder, Object};
use crate::wire::{Allowance, Bad, Cursor, Res};

/// First bytes of a member in the serialisation this reader reads.
pub const MAGIC: [u8; 4] = [0x02, 0x20, 0x09, 0x28];

/// First bytes of a member in the older serialisation (CODESYS 3.0 to 3.2
/// projects, and some auxiliary members of every version).
pub const LEGACY_MAGIC: [u8; 8] = [0x21, 0x1d, 0x30, 0x85, 0x6a, 0xfc, 0x6f, 0x07];

const HEADER: usize = 20;

/// Decodes a member. One that brings no tables of its own uses the
/// project's shared ones. What the member expands to is taken from
/// `allowance`.
pub fn decode(
    bytes: &[u8],
    strings: &Strings,
    schemas: &Schemas,
    allowance: &Allowance,
) -> Res<Object> {
    if bytes.starts_with(&LEGACY_MAGIC) {
        return Err(Bad::new(
            "it is written in the older object form (CODESYS 3.0 to 3.2), which is not read",
        ));
    }
    let mut cursor = Cursor::new(bytes);
    if cursor.take(4)? != MAGIC {
        return Err(Bad::new("it does not start like an object"));
    }
    let _reserved = cursor.u32()?;
    let strings_length = cursor.u32()? as usize;
    let schemas_length = cursor.u32()? as usize;
    let data_length = cursor.u32()? as usize;
    debug_assert_eq!(bytes.len() - cursor.remaining(), HEADER);
    if strings_length == 0 && schemas_length == 0 {
        // Bytes after the stated length are allowed and not read.
        return Decoder::new(cursor.take(data_length)?, strings, schemas, allowance).root();
    }
    // The member's own tables live as long as its values do, and like them
    // must fit in what is left of the allowance without being taken from it.
    let own_strings = Strings::parse(cursor.take(strings_length)?, allowance)?;
    let own_schemas = Schemas::parse(cursor.take(schemas_length)?, &own_strings, allowance)?;
    Decoder::new(
        cursor.take(data_length)?,
        &own_strings,
        &own_schemas,
        allowance,
    )
    .root()
}
