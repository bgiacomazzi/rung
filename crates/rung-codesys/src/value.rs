//! Values as a project stores them, decoded with the file's own schemas.
//!
//! Every count is checked against the bytes that are left before anything
//! is allocated, and nesting is capped. Decoded values are larger than the
//! bytes they were read from (a list of one-byte flags takes a few dozen
//! bytes each), and a string is referred to by number, so the room one
//! member's values take and the length of every longer string referred to
//! are counted against the project's [`Allowance`].

use crate::tables::{read_shape, Schemas, Shape, Strings};
use crate::wire::{Allowance, Bad, Cursor, Res, Room};
use std::sync::Arc;

/// Deepest nesting of values inside one member. Real networks of boxes nest
/// a few dozen levels at most.
pub(crate) const MAX_DEPTH: usize = 160;

/// The name the files give the type of a GUID value.
const GUID_TYPE: &str = "System.Guid";

/// One stored value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Text(Arc<str>),
    /// A value of a named type that is stored as text: a GUID, a date, or
    /// the name of an enumeration member.
    Named {
        of: Arc<str>,
        text: Arc<str>,
    },
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Object(Box<Object>),
}

/// An object: the identifier of its type and its fields in stored order.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub type_id: Arc<str>,
    pub fields: Vec<(Arc<str>, Value)>,
}

impl Object {
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.fields
            .iter()
            .find(|(field, _)| &**field == name)
            .map(|(_, value)| value)
    }

    /// The text of a field, when it holds text. Some schemas store text as
    /// a named value of type `System.String`; that is text too.
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Value::Text(text) => Some(text),
            Value::Named { of, text } if &**of == "System.String" => Some(text),
            _ => None,
        }
    }

    pub fn object(&self, name: &str) -> Option<&Object> {
        self.get(name).and_then(Value::as_object)
    }

    pub fn list(&self, name: &str) -> &[Value] {
        self.get(name).and_then(Value::as_list).unwrap_or(&[])
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        match self.get(name) {
            Some(Value::Bool(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

impl Value {
    /// Text, or the text of a named value (an enumeration member).
    pub fn as_name(&self) -> Option<&str> {
        match self {
            Value::Text(text) | Value::Named { text, .. } => Some(text),
            _ => None,
        }
    }

    pub fn as_guid(&self) -> Option<&str> {
        match self {
            Value::Named { of, text } if &**of == GUID_TYPE => Some(text),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Value::Object(object) => Some(object),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(value) => Some(*value),
            Value::UInt(value) => i64::try_from(*value).ok(),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
}

/// Decodes the data of one member.
pub(crate) struct Decoder<'a> {
    cursor: Cursor<'a>,
    strings: &'a Strings,
    schemas: &'a Schemas,
    allowance: &'a Allowance,
    /// Bytes the values of this member may still take while they are held.
    /// They are dropped when the member has been read, so this is counted
    /// per member and not taken from the allowance.
    room: Room<'a>,
}

/// A reference to a string no longer than this is not counted: it cannot
/// stand for much more than the bytes around it.
const SHORT_TEXT: usize = 64;

/// The code of an object in a shape.
const OBJECT: u8 = 0x0f;
/// The code of "any": the value says its own shape.
const ANY: u8 = 0x00;

impl<'a> Decoder<'a> {
    pub(crate) fn new(
        data: &'a [u8],
        strings: &'a Strings,
        schemas: &'a Schemas,
        allowance: &'a Allowance,
    ) -> Self {
        Self {
            cursor: Cursor::new(data),
            strings,
            schemas,
            allowance,
            room: Room::within(allowance),
        }
    }

    /// Makes room for `count` things of `each` bytes before they are allocated.
    fn reserve(&mut self, count: usize, each: usize) -> Res<()> {
        self.room.reserve(count, each)
    }

    /// The one object a member holds. Fails when bytes are left over.
    pub(crate) fn root(mut self) -> Res<Object> {
        if self.cursor.byte()? != OBJECT {
            return Err(Bad::new("the data does not start with an object"));
        }
        let object = match self.object(0)? {
            Value::Object(object) => *object,
            _ => return Err(Bad::new("the data holds no object")),
        };
        if !self.cursor.is_done() {
            return Err(Bad::new("bytes are left after the object"));
        }
        Ok(object)
    }

    fn shape(&mut self) -> Res<Shape> {
        read_shape(&mut self.cursor, self.strings)
    }

    fn text(&mut self) -> Res<Arc<str>> {
        let text = self.strings.get(self.cursor.varint()?)?;
        if text.len() > SHORT_TEXT && !self.allowance.take(text.len()) {
            return Err(Bad::new(
                "the project expands to more than the size allowed",
            ));
        }
        Ok(text)
    }

    fn object(&mut self, depth: usize) -> Res<Value> {
        let number = self.cursor.varint()?;
        if number == 0 {
            return Ok(Value::Null);
        }
        let schema = self.schemas.get(number)?;
        // The field count comes from the schema, not from the bytes left.
        self.reserve(schema.fields.len(), size_of::<(Arc<str>, Value)>())?;
        let mut fields = Vec::with_capacity(schema.fields.len());
        for field in &schema.fields {
            let value = self.value(&field.shape, depth + 1).map_err(|error| {
                if error.0.contains(" (in ") {
                    error
                } else {
                    Bad(format!("{} (in field {})", error.0, shown(&field.name)))
                }
            })?;
            fields.push((field.name.clone(), value));
        }
        // The object itself takes room too, with or without fields.
        self.reserve(1, size_of::<Object>())?;
        Ok(Value::Object(Box::new(Object {
            type_id: schema.type_id.clone(),
            fields,
        })))
    }

    fn value(&mut self, shape: &Shape, depth: usize) -> Res<Value> {
        if depth > MAX_DEPTH {
            return Err(Bad::new(format!(
                "values are nested more than {MAX_DEPTH} levels deep"
            )));
        }
        let cursor = &mut self.cursor;
        Ok(match shape.code {
            ANY => {
                let inner = self.shape()?;
                if inner.code == ANY {
                    Value::Null
                } else {
                    self.value(&inner, depth + 1)?
                }
            }
            0x01 => Value::Bool(cursor.byte()? != 0),
            0x02 => Value::UInt(u64::from(cursor.byte()?)),
            0x06 => Value::Float(f64::from_le_bytes(cursor.array()?)),
            0x07 => Value::Float(f64::from(f32::from_le_bytes(cursor.array()?))),
            0x08 => Value::Int(i64::from(i32::from_le_bytes(cursor.array()?))),
            0x09 => Value::UInt(u64::from(u32::from_le_bytes(cursor.array()?))),
            0x0a => Value::Int(i64::from_le_bytes(cursor.array()?)),
            0x0b => Value::UInt(u64::from_le_bytes(cursor.array()?)),
            0x0c => Value::Int(i64::from(i16::from_le_bytes(cursor.array()?))),
            0x0d => Value::UInt(u64::from(u16::from_le_bytes(cursor.array()?))),
            0x0e => Value::Text(self.text()?),
            OBJECT => self.object(depth)?,
            0x80 => {
                let text = self.text()?;
                Value::Named {
                    of: shape.of.clone().unwrap_or_else(|| Arc::from("")),
                    text,
                }
            }
            // One shape for all elements.
            0x10 | 0x40 | 0x81 | 0x83 => {
                let count = cursor.count(1)?;
                let each = self.shape()?;
                if each.code == 0x02 {
                    return Ok(Value::Bytes(self.cursor.take(count)?.to_vec()));
                }
                self.reserve(count, size_of::<Value>())?;
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.value(&each, depth + 1)?);
                }
                Value::List(items)
            }
            // Every element says its own shape.
            0x41 | 0x82 | 0x84 => {
                let count = cursor.count(1)?;
                self.reserve(count, size_of::<Value>())?;
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    let each = self.shape()?;
                    items.push(self.value(&each, depth + 1)?);
                }
                Value::List(items)
            }
            0x42 | 0x85 => {
                let count = cursor.count(2)?;
                let key_shape = self.shape()?;
                let value_shape = self.shape()?;
                self.reserve(count, size_of::<(Value, Value)>())?;
                let mut entries = Vec::with_capacity(count);
                for _ in 0..count {
                    let key = self.value(&key_shape, depth + 1)?;
                    entries.push((key, self.value(&value_shape, depth + 1)?));
                }
                Value::Map(entries)
            }
            // One shape for the keys; every value says its own.
            0x43 | 0x86 => {
                let count = cursor.count(2)?;
                let key_shape = self.shape()?;
                self.reserve(count, size_of::<(Value, Value)>())?;
                let mut entries = Vec::with_capacity(count);
                for _ in 0..count {
                    let key = self.value(&key_shape, depth + 1)?;
                    let value_shape = self.shape()?;
                    entries.push((key, self.value(&value_shape, depth + 1)?));
                }
                Value::Map(entries)
            }
            other => return Err(Bad::new(format!("storage code {other:#04x} is not known"))),
        })
    }
}

/// A name from the file, shortened and without control characters, for a message.
pub(crate) fn shown(name: &str) -> String {
    let short: String = name.chars().filter(|c| !c.is_control()).take(48).collect();
    format!("\"{short}\"")
}
