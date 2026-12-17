//! The two tables every object of a project shares: strings and schemas.
//!
//! Objects hold numbers, not text. A string is its index in the string
//! table; an object names a schema, and the schema says which fields follow
//! and how each is stored. Field names and type identifiers are strings too.

use crate::wire::{Allowance, Bad, Cursor, Res, Room};
use std::collections::HashMap;
use std::sync::Arc;

/// What a shared text takes beside its bytes: the two counters in front of it.
const SHARED_HEAD: usize = 2 * size_of::<usize>();

/// Index to text.
#[derive(Debug, Clone, Default)]
pub struct Strings {
    map: HashMap<u32, Arc<str>>,
    /// The bytes the table was counted as taking in memory.
    counted: u64,
}

impl Strings {
    /// Reads a string table: a count, then for each entry its index, its
    /// length in bytes and that many bytes of UTF-8.
    ///
    /// An entry of two bytes in the file takes some forty in the table, so
    /// the table must fit in what is left of `allowance`, and the room for
    /// its entries is made before the table is set up for their count.
    /// Nothing is taken from the allowance here: whoever keeps the table
    /// takes its [`counted_bytes`](Self::counted_bytes).
    pub fn parse(bytes: &[u8], allowance: &Allowance) -> Res<Self> {
        let mut room = Room::within(allowance);
        let mut cursor = Cursor::new(bytes);
        let count = cursor.count(2)?;
        room.reserve(count, size_of::<(u32, Arc<str>)>() + SHARED_HEAD)?;
        let mut map = HashMap::with_capacity(count);
        for _ in 0..count {
            let index = cursor.varint()?;
            let length = cursor.varint()? as usize;
            let text = std::str::from_utf8(cursor.take(length)?)
                .map_err(|_| Bad::new("a string in the string table is not UTF-8"))?;
            room.reserve(1, text.len())?;
            map.insert(index, Arc::from(text));
        }
        // Some files keep bytes after the counted entries; they are not read.
        Ok(Self {
            map,
            counted: allowance.left() - room.left(),
        })
    }

    /// The bytes the table was counted as taking in memory.
    pub fn counted_bytes(&self) -> u64 {
        self.counted
    }

    pub fn get(&self, index: u32) -> Res<Arc<str>> {
        self.map
            .get(&index)
            .cloned()
            .ok_or_else(|| Bad::new(format!("string {index} is not in the string table")))
    }
}

/// How one field of an object is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: Arc<str>,
    pub shape: Shape,
}

/// The storage form of a value: a code byte, and for the codes with the
/// high bit set the name of a type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub code: u8,
    pub of: Option<Arc<str>>,
}

/// The fields of one version of one type, in the order they are stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    pub type_id: Arc<str>,
    pub fields: Vec<Field>,
}

/// Schema number to schema.
#[derive(Debug, Clone, Default)]
pub struct Schemas {
    map: HashMap<u32, Arc<Schema>>,
    /// The bytes the table was counted as taking in memory.
    counted: u64,
}

impl Schemas {
    /// Reads a schema table: a count, then for each schema its number, its
    /// type, a field count and the fields (name, code, and a type name
    /// after a code with the high bit set).
    ///
    /// A field of two bytes in the file takes some forty in the table, so
    /// the table must fit in what is left of `allowance`, and the room for
    /// schemas and fields is made before anything is set up for their
    /// count. Nothing is taken from the allowance here: whoever keeps the
    /// table takes its [`counted_bytes`](Self::counted_bytes).
    pub fn parse(bytes: &[u8], strings: &Strings, allowance: &Allowance) -> Res<Self> {
        let mut room = Room::within(allowance);
        let mut cursor = Cursor::new(bytes);
        let count = cursor.count(3)?;
        room.reserve(
            count,
            size_of::<(u32, Arc<Schema>)>() + SHARED_HEAD + size_of::<Schema>(),
        )?;
        let mut map = HashMap::with_capacity(count);
        for _ in 0..count {
            let number = cursor.varint()?;
            let type_id = strings.get(cursor.varint()?)?;
            let field_count = cursor.count(2)?;
            room.reserve(field_count, size_of::<Field>())?;
            let mut fields = Vec::with_capacity(field_count);
            for _ in 0..field_count {
                let name = strings.get(cursor.varint()?)?;
                let shape = read_shape(&mut cursor, strings)?;
                fields.push(Field { name, shape });
            }
            map.insert(number, Arc::new(Schema { type_id, fields }));
        }
        if !cursor.is_done() {
            return Err(Bad::new("the schema table has bytes after its last schema"));
        }
        Ok(Self {
            map,
            counted: allowance.left() - room.left(),
        })
    }

    /// The bytes the table was counted as taking in memory.
    pub fn counted_bytes(&self) -> u64 {
        self.counted
    }

    pub fn get(&self, number: u32) -> Res<Arc<Schema>> {
        self.map
            .get(&number)
            .cloned()
            .ok_or_else(|| Bad::new(format!("schema {number} is not in the schema table")))
    }
}

/// A code byte and, after a code with the high bit set, a type name.
pub(crate) fn read_shape(cursor: &mut Cursor<'_>, strings: &Strings) -> Res<Shape> {
    let code = cursor.byte()?;
    let of = if code & 0x80 != 0 {
        Some(strings.get(cursor.varint()?)?)
    } else {
        None
    };
    Ok(Shape { code, of })
}
