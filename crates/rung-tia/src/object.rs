//! Objects of a project file: attributes and relations of the current
//! version of each object, decoded with the file's own type model.

use crate::bytes::Bytes;
use crate::container::{Block, Container, Layout};
use crate::meta::{FieldType, ObjectLayout, TypeModel};
use rung_safe::inflate;
use std::cell::Cell;
use std::collections::HashMap;

/// Largest type model document, expanded.
const MAX_MODEL_BYTES: u64 = 256 * 1024 * 1024;
/// Largest single value (a network, an interface document), expanded.
pub const MAX_BLOB_BYTES: usize = 256 * 1024 * 1024;
/// Most relation entries read from one object.
const MAX_RELATIONS: usize = 4_000_000;
/// Most languages read of one text.
const MAX_LANGUAGES: usize = 1024;

const TYPE_MODEL: u32 = 0x70000;

/// A reference to an object: type id and object id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ref {
    /// Type id.
    pub type_id: u32,
    /// Object id.
    pub object_id: u64,
}

impl Ref {
    /// True for an empty place in a list.
    pub fn is_empty(&self) -> bool {
        self.type_id == 0 && self.object_id == 0
    }
}

/// A text in several languages: (Windows language id, text). The id
/// `0xFFFF` is the text without a language.
pub type Texts = Vec<(u16, String)>;

/// The objects of one file.
#[derive(Debug)]
pub struct Store<'a> {
    /// The file.
    pub container: Container<'a>,
    /// Its type model.
    pub model: TypeModel,
    layouts: HashMap<u32, ObjectLayout>,
    /// Bytes that expanded values may still take, all together. A value of
    /// a few bytes can stand for pages of zeros, so the cap on one value is
    /// not enough: many small objects could ask for any amount.
    allowance: Cell<u64>,
    /// Set when a value was left out because the allowance ran out.
    over_allowance: Cell<bool>,
    /// How many lists were read short because they are longer than the
    /// most this reader follows.
    cut_short: Cell<usize>,
}

/// One object: the current block of it and how its type is stored.
#[derive(Debug, Clone, Copy)]
pub struct Obj<'s, 'a> {
    store: &'s Store<'a>,
    block: Block,
    /// How the type is stored.
    pub layout: &'s ObjectLayout,
}

impl<'a> Store<'a> {
    /// Reads the type model of a file and works out the layout of every
    /// object type the file uses.
    pub fn open(container: Container<'a>) -> Result<Self, String> {
        Self::open_within(
            container,
            rung_model::reader::ReadOptions::default().max_expanded_bytes,
        )
    }

    /// The same, with `max_expanded_bytes` as the most that the type model
    /// and every expanded value may take together.
    pub fn open_within(container: Container<'a>, max_expanded_bytes: u64) -> Result<Self, String> {
        let mut allowance = max_expanded_bytes;
        let mut model = TypeModel::default();
        let is_model = |block: &Block| match container.layout {
            Layout::Newer => block.type_id == TYPE_MODEL,
            Layout::Older => block.type_id == 0 && block.object_id == 1,
        };
        for block in container.current().filter(|b| is_model(b)) {
            let packed = container
                .system_payload(block)
                .ok_or("the type model's length does not fit its block")?;
            let bytes = inflate::inflate_zlib(packed, MAX_MODEL_BYTES.min(allowance))
                .map_err(|error| error.to_string())?;
            allowance -= bytes.len() as u64;
            let text = String::from_utf8_lossy(&bytes);
            model.add_document(text.trim_start_matches('\u{feff}'))?;
        }
        if model.is_empty() {
            return Err("the file holds no type model".to_string());
        }

        let mut layouts = HashMap::new();
        for block in container.current() {
            if let std::collections::hash_map::Entry::Vacant(place) = layouts.entry(block.type_id) {
                if let Some(layout) = model.layout(block.type_id) {
                    place.insert(layout);
                }
            }
        }
        Ok(Self {
            container,
            model,
            layouts,
            allowance: Cell::new(allowance),
            over_allowance: Cell::new(false),
            cut_short: Cell::new(0),
        })
    }

    /// True when a value was left out because the expanded values of the
    /// file passed the allowance. What was read is then incomplete.
    pub fn over_allowance(&self) -> bool {
        self.over_allowance.get()
    }

    /// How many lists were read short because they are longer than the most
    /// this reader follows. What was read is then incomplete, and the
    /// project says so.
    pub fn cut_short(&self) -> usize {
        self.cut_short.get()
    }

    /// Records that a list was read short.
    pub fn note_cut_short(&self) {
        self.cut_short.set(self.cut_short.get().saturating_add(1));
    }

    /// The first `most` of `list`. A longer list is recorded as read short.
    pub fn capped<T>(&self, mut list: Vec<T>, most: usize) -> Vec<T> {
        if list.len() > most {
            list.truncate(most);
            self.note_cut_short();
        }
        list
    }

    /// Counts `bytes` written from the file's objects against the same
    /// allowance. False when they do not fit; the reading is then incomplete.
    pub fn charge(&self, bytes: usize) -> bool {
        match self.allowance.get().checked_sub(bytes as u64) {
            Some(left) => {
                self.allowance.set(left);
                true
            }
            None => {
                self.over_allowance.set(true);
                false
            }
        }
    }

    /// Bytes the expanded values and written documents may still take.
    pub fn room(&self) -> usize {
        usize::try_from(self.allowance.get()).unwrap_or(usize::MAX)
    }

    /// Records that something was left out because it would not fit the
    /// allowance, without counting it.
    pub fn note_over_allowance(&self) {
        self.over_allowance.set(true);
    }

    /// Every current object of a type the model declares, in file order.
    pub fn objects(&self) -> impl Iterator<Item = Obj<'_, 'a>> + '_ {
        self.container.current().filter_map(|block| {
            self.layouts.get(&block.type_id).map(|layout| Obj {
                store: self,
                block: *block,
                layout,
            })
        })
    }

    /// The object a reference names, when it exists and is not deleted.
    pub fn get(&self, reference: Ref) -> Option<Obj<'_, 'a>> {
        let block = self.container.get(reference.type_id, reference.object_id)?;
        self.layouts.get(&block.type_id).map(|layout| Obj {
            store: self,
            block: *block,
            layout,
        })
    }
}

/// A value stored behind an offset: a varint length that counts itself,
/// then the bytes.
fn counted(segment: Bytes<'_>, offset: usize) -> Option<&[u8]> {
    if offset == 0 {
        return None;
    }
    let (length, start) = segment.varint(offset)?;
    let end = offset.checked_add(length)?;
    segment.0.get(start..end)
}

/// Expands a blob too large to be stored with its object. What the object
/// keeps is `u8 kind (4), u64 total, u32, u16 page size, u32 page places,
/// a counted bitmap`, then per piece `u32 type, u64 id` of an object that
/// holds that piece as a blob of pages. The pieces follow one another.
/// `piece` gives the stored blob of such an object, as it is now. A blob
/// longer than `limit` is not expanded.
pub fn expand_spread_blob<'a>(
    data: &[u8],
    limit: usize,
    piece: impl Fn(u32, u64) -> Option<&'a [u8]>,
) -> Option<Vec<u8>> {
    let bytes = Bytes(data);
    if bytes.u8(0)? != 4 {
        return None;
    }
    let total = usize::try_from(bytes.u64(1)?)
        .ok()
        .filter(|total| *total <= limit.min(MAX_BLOB_BYTES))?;
    if bytes.u32(9)? != 0 || bytes.u16(13)? == 0 {
        return None;
    }
    let (words, bitmap) = bytes.varint(19)?;
    let mut at = bitmap.checked_add(words.checked_mul(4)?)?;
    // The rest is whole references, at least one.
    let rest = data
        .len()
        .checked_sub(at)
        .filter(|rest| *rest >= 12 && rest % 12 == 0)?;
    let mut out = Vec::with_capacity(total.min(rest.saturating_mul(1 << 16)));
    for _ in 0..rest / 12 {
        // A piece is pages, never a blob spread further.
        let stored = piece(bytes.u32(at)?, bytes.u64(at + 4)?)
            .filter(|stored| matches!(stored.first(), Some(0 | 1)))?;
        let part = expand_blob(stored, total - out.len())?;
        if part.len() > total - out.len() {
            return None;
        }
        out.extend_from_slice(&part);
        at += 12;
    }
    (out.len() == total).then_some(out)
}

/// Expands a stored blob. Kind 4 is plain; kinds 0 and 1 are pages, of
/// which only those with their bit set are stored (kind 1: each page
/// compressed). A blob longer than `limit` is not expanded.
pub fn expand_blob(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let bytes = Bytes(data);
    match bytes.u8(0)? {
        4 => {
            let (length, start) = bytes.varint(1)?;
            bytes
                .slice(start, length)
                .filter(|plain| plain.len() <= limit)
                .map(<[u8]>::to_vec)
        }
        kind @ (0 | 1) => {
            let total = usize::try_from(bytes.u64(1)?)
                .ok()
                .filter(|total| *total <= limit.min(MAX_BLOB_BYTES))?;
            let page = usize::from(bytes.u16(13)?);
            let pages = bytes.size(15)?;
            let (words, bitmap) = bytes.varint(19)?;
            let mut offset = bitmap.checked_add(words.checked_mul(4)?)?;
            if page == 0 || pages > total / page + 1 {
                return None;
            }
            let mut out = Vec::with_capacity(total.min(data.len().saturating_mul(64)));
            for index in 0..pages {
                let want = page.min(total - out.len());
                let present = index / 32 < words
                    && bytes.u32(bitmap + 4 * (index / 32))? >> (index % 32) & 1 == 1;
                if !present {
                    out.resize(out.len() + want, 0);
                } else if kind == 0 {
                    out.extend_from_slice(bytes.slice(offset, want)?);
                    offset += want;
                } else {
                    let (length, start) = bytes.varint(offset)?;
                    let expanded =
                        inflate::inflate_zlib(bytes.slice(start, length)?, page as u64).ok()?;
                    out.extend_from_slice(expanded.get(..want.min(expanded.len()))?);
                    offset = start + length;
                }
                if out.len() >= total {
                    break;
                }
            }
            out.truncate(total);
            Some(out)
        }
        _ => None,
    }
}

/// The expanded length a stored blob declares, in any of its forms.
fn expand_blob_len(data: &[u8]) -> Option<u64> {
    let bytes = Bytes(data);
    match bytes.u8(0)? {
        0 | 1 => bytes.u64(1),
        // Plain, or spread (which also starts with 4 and a length).
        4 => bytes
            .u64(1)
            .filter(|_| bytes.u32(9) == Some(0))
            .or_else(|| bytes.varint(1).map(|(length, _)| length as u64)),
        _ => None,
    }
}

/// A text in several languages:
/// `u32 total, u32 used, u32 FFFFFFFF, u32 count, count x u16 language,
/// count x u32 offset`, and at each offset `u32 length` and UTF-8 bytes.
pub fn read_texts(data: &[u8]) -> Texts {
    texts_and_whether_cut(data).0
}

/// The text, and true when it states more languages than
/// [`MAX_LANGUAGES`]: nothing of such a text is read.
fn texts_and_whether_cut(data: &[u8]) -> (Texts, bool) {
    let bytes = Bytes(data);
    let Some(count) = bytes.size(12) else {
        return (Vec::new(), false);
    };
    if count > MAX_LANGUAGES {
        return (Vec::new(), true);
    }
    let mut texts = Vec::new();
    for index in 0..count {
        let (Some(language), Some(offset)) = (
            bytes.u16(16 + 2 * index),
            bytes.size(16 + 2 * count + 4 * index),
        ) else {
            break;
        };
        // The length is read at the offset first: an offset near the largest
        // number finds nothing there and is not added to.
        let Some(text) = bytes
            .size(offset)
            .and_then(|length| bytes.slice(offset + 4, length))
        else {
            continue;
        };
        texts.push((language, String::from_utf8_lossy(text).into_owned()));
    }
    (texts, false)
}

impl<'s, 'a> Obj<'s, 'a> {
    /// Type id and object id.
    pub fn reference(&self) -> Ref {
        Ref {
            type_id: self.block.type_id,
            object_id: self.block.object_id,
        }
    }

    /// Type name without namespace.
    pub fn type_name(&self) -> &'s str {
        &self.layout.name
    }

    /// True when the type is, or derives from, the named type.
    pub fn is_a(&self, name: &str) -> bool {
        self.layout.is_a(name)
    }

    fn block_bytes(&self) -> Bytes<'a> {
        self.store.container.block_bytes(&self.block)
    }

    /// The offset a slot holds, counted from the start of the block; `None`
    /// for an absent slot.
    fn slot(&self, index: usize) -> Option<usize> {
        if index >= usize::from(self.block.slot_count) {
            return None;
        }
        let table = self.store.container.layout.block_header_len();
        self.block_bytes()
            .size(table + 4 * index)
            .filter(|offset| *offset != 0)
    }

    /// The block from the offset a slot holds to its end, for a list stored
    /// there. What is read from it is read at fixed places counted from its
    /// start, so the offset itself, which can be any 32-bit number, is
    /// never added to.
    fn rest_at_slot(&self, index: usize) -> Option<Bytes<'a>> {
        self.block_bytes().from(self.slot(index)?).map(Bytes)
    }

    /// The segment of an attribute set: a length that counts itself, then
    /// the fixed part and what it points to.
    fn segment(&self, set: usize) -> Option<Bytes<'a>> {
        let offset = self.slot(set)?;
        let block = self.block_bytes();
        block.slice(offset, block.size(offset)?).map(Bytes)
    }

    fn field(&self, set: &str, attribute: &str) -> Option<(Bytes<'a>, &'s crate::meta::Field)> {
        let index = self.layout.set(set)?;
        let field = self.layout.sets[index]
            .fields
            .iter()
            .find(|field| field.name == attribute)?;
        let segment = self.segment(index)?;
        // The fixed part must hold the field.
        segment.slice(field.offset, field.size)?;
        Some((segment, field))
    }

    /// A whole number, a boolean (0 or 1) or the value of an enumeration.
    pub fn number(&self, set: &str, attribute: &str) -> Option<i64> {
        let (segment, field) = self.field(set, attribute)?;
        let raw = segment.slice(field.offset, field.size)?;
        let mut wide = [0u8; 8];
        wide[..raw.len().min(8)].copy_from_slice(&raw[..raw.len().min(8)]);
        let unsigned = u64::from_le_bytes(wide);
        // Sizes come from the file's type model: only 1 to 8 bytes make a number.
        let signed = |bytes: usize| {
            let shift = 64
                - 8 * u32::try_from(bytes)
                    .ok()
                    .filter(|bytes| (1..=8).contains(bytes))?;
            Some(((unsigned << shift) as i64) >> shift)
        };
        match field.ty {
            FieldType::Bool | FieldType::Unsigned(_) | FieldType::DateTime => {
                i64::try_from(unsigned).ok()
            }
            FieldType::Signed(_) | FieldType::Enumeration(_) => signed(field.size),
            _ => None,
        }
    }

    /// A boolean attribute; false when absent.
    pub fn flag(&self, set: &str, attribute: &str) -> bool {
        self.number(set, attribute) == Some(1)
    }

    /// The constant name of an enumeration attribute.
    pub fn enumeration(&self, set: &str, attribute: &str) -> Option<&'s str> {
        let (_, field) = self.field(set, attribute)?;
        let FieldType::Enumeration(index) = field.ty else {
            return None;
        };
        self.store
            .model
            .enum_name(index, self.number(set, attribute)?)
    }

    fn pointed(
        &self,
        set: &str,
        attribute: &str,
        wanted: fn(FieldType) -> bool,
    ) -> Option<&'a [u8]> {
        let (segment, field) = self.field(set, attribute)?;
        if !wanted(field.ty) {
            return None;
        }
        counted(segment, segment.size(field.offset)?)
    }

    /// A string attribute.
    pub fn string(&self, set: &str, attribute: &str) -> Option<String> {
        let bytes = self.pointed(set, attribute, |ty| ty == FieldType::String)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    /// A blob attribute, expanded.
    pub fn blob(&self, set: &str, attribute: &str) -> Option<Vec<u8>> {
        let data = self.pointed(set, attribute, |ty| ty == FieldType::Blob)?;
        // The spread form first: its first bytes can pass for a short plain
        // blob, while a plain blob does not pass for a list of pieces that
        // exist and add up.
        let container = &self.store.container;
        let left = self.store.allowance.get();
        let limit = usize::try_from(left)
            .unwrap_or(usize::MAX)
            .min(MAX_BLOB_BYTES);
        let expanded = expand_spread_blob(data, limit, |type_id, object_id| {
            container.system_payload(container.get(type_id, object_id)?)
        })
        .or_else(|| expand_blob(data, limit));
        match &expanded {
            Some(bytes) => self.store.allowance.set(left - bytes.len() as u64),
            // Not a blob, or refused for its size. The second is recorded
            // when the allowance is what stood in the way.
            None if expand_blob_len(data)
                .is_some_and(|total| total > left && total <= MAX_BLOB_BYTES as u64) =>
            {
                self.store.over_allowance.set(true);
            }
            None => {}
        }
        expanded
    }

    /// A blob attribute that holds a document, as text without a byte order mark.
    pub fn document(&self, set: &str, attribute: &str) -> Option<String> {
        let bytes = self.blob(set, attribute)?;
        let text = String::from_utf8_lossy(&bytes);
        Some(text.trim_start_matches('\u{feff}').to_string())
    }

    /// A text in several languages.
    pub fn texts(&self, set: &str, attribute: &str) -> Texts {
        self.pointed(set, attribute, |ty| ty == FieldType::Text)
            .map(|data| self.read_texts(data))
            .unwrap_or_default()
    }

    /// [`read_texts`], with a text of too many languages recorded as read short.
    fn read_texts(&self, data: &[u8]) -> Texts {
        let (texts, cut) = texts_and_whether_cut(data);
        if cut {
            self.store.note_cut_short();
        }
        texts
    }

    /// The `Name` attribute of the named set; empty when absent.
    pub fn name_of(&self, set: &str) -> String {
        self.string(set, "Name").unwrap_or_default()
    }

    /// The object's name (`ICoreAttributes.Name`).
    pub fn name(&self) -> String {
        self.string("ICoreAttributes", "Name").unwrap_or_default()
    }

    /// The keyed relation list in relation slot 0 (single-valued) or 1
    /// (multi-valued): `u16 size, u16 count`, then per entry
    /// `u32 relation id, u32 target type, u64 target id`.
    fn keyed(&self, which: usize) -> Vec<(u32, Ref)> {
        let Some(list) = self.rest_at_slot(self.layout.sets.len() + which) else {
            return Vec::new();
        };
        let count = usize::from(list.u16(2).unwrap_or(0));
        let mut out = Vec::with_capacity(count.min(4096));
        for index in 0..count {
            // The count is 16 bits: this stays small.
            let at = 4 + 16 * index;
            let (Some(id), Some(type_id), Some(object_id)) =
                (list.u32(at), list.u32(at + 4), list.u64(at + 8))
            else {
                break;
            };
            out.push((id, Ref { type_id, object_id }));
        }
        out
    }

    /// The target of a single-valued relation, by the relation's name.
    pub fn one(&self, relation: &str) -> Option<Ref> {
        self.keyed(0)
            .into_iter()
            .find(|(id, target)| {
                !target.is_empty() && self.store.model.relation(*id) == Some(relation)
            })
            .map(|(_, target)| target)
    }

    /// The targets of a multi-valued relation stored in the keyed list, in
    /// stored order, empty places included.
    pub fn keyed_many(&self, relation: &str) -> Vec<Ref> {
        self.keyed(1)
            .into_iter()
            .filter(|(id, _)| self.store.model.relation(*id) == Some(relation))
            .map(|(_, target)| target)
            .collect()
    }

    /// The first bytes at every relation slot, with the slot's number counted
    /// from the first relation slot. For inspecting a file.
    pub fn raw_relation_slots(&self, bytes: usize) -> Vec<(usize, Vec<u8>)> {
        let first = self.layout.sets.len();
        (first..usize::from(self.block.slot_count))
            .filter_map(|slot| {
                let rest = self.rest_at_slot(slot)?;
                Some((slot - first, rest.slice(0, bytes.min(rest.len()))?.to_vec()))
            })
            .collect()
    }

    /// The bytes of the segment of an attribute set. For inspecting a file.
    pub fn raw_segment(&self, set: &str) -> Option<&'a [u8]> {
        self.segment(self.layout.set(set)?).map(|bytes| bytes.0)
    }

    /// Names of the relations in the keyed multi-valued list with the number
    /// of places each has, in stored order. For inspecting a file.
    pub fn keyed_summary(&self) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        for (id, _) in self.keyed(1) {
            let name = self
                .store
                .model
                .relation(id)
                .map(str::to_string)
                .unwrap_or_else(|| format!("{id:#x}"));
            match out.last_mut() {
                Some((last, count)) if *last == name => *count += 1,
                _ => out.push((name, 1)),
            }
        }
        out
    }

    /// The relation lists stored without relation ids, each in stored order
    /// with its empty places: `u32 size, u32 (a place number, or 7FFFFFFF),
    /// u32 count`, then per entry `u32 target type, u64 target id`. The size
    /// can cover more places than are counted. An object with many targets
    /// keeps a relation this way; which relation a list belongs to is not
    /// stored with it.
    pub fn unkeyed(&self) -> Vec<Vec<Ref>> {
        self.unkeyed_within(MAX_RELATIONS)
    }

    /// [`unkeyed`](Self::unkeyed) with at most `budget` entries in all. A
    /// list that does not fit whole is recorded as read short.
    fn unkeyed_within(&self, mut budget: usize) -> Vec<Vec<Ref>> {
        let first = self.layout.sets.len() + 2;
        let mut lists = Vec::new();
        for slot in first..usize::from(self.block.slot_count) {
            let Some(stored) = self.rest_at_slot(slot) else {
                continue;
            };
            let (Some(size), Some(count)) = (stored.size(0), stored.size(8)) else {
                continue;
            };
            // The counted places must lie inside the list and the block.
            let needed = count
                .checked_mul(12)
                .and_then(|bytes| bytes.checked_add(12));
            if needed.is_none_or(|needed| needed > size) || stored.slice(0, size).is_none() {
                continue;
            }
            if count > budget {
                self.store.note_cut_short();
            }
            let count = count.min(budget);
            let mut list = Vec::with_capacity(count.min(4096));
            for index in 0..count {
                // Inside the list, as checked above: this cannot pass its length.
                let at = 12 + 12 * index;
                let (Some(type_id), Some(object_id)) = (stored.u32(at), stored.u64(at + 4)) else {
                    break;
                };
                list.push(Ref { type_id, object_id });
            }
            budget -= list.len();
            lists.push(list);
        }
        lists
    }

    /// The targets of a multi-valued relation wherever it is stored: the
    /// keyed list when it is there, else the one unkeyed list whose targets
    /// all satisfy `holds`. Empty places are kept, because some relations
    /// are indexed by position.
    pub fn many(&self, relation: &str, holds: impl Fn(&Obj<'s, 'a>) -> bool) -> Vec<Ref> {
        let keyed = self.keyed_many(relation);
        if !keyed.is_empty() {
            return keyed;
        }
        let store = self.store;
        let mut fitting = self.unkeyed().into_iter().filter(|list| {
            let mut targets = list.iter().filter(|target| !target.is_empty()).peekable();
            targets.peek().is_some()
                && targets.all(|target| store.get(*target).is_some_and(|object| holds(&object)))
        });
        match (fitting.next(), fitting.next()) {
            (Some(list), None) => list,
            _ => Vec::new(),
        }
    }

    /// Every text attribute of a set whose attributes carry their own names
    /// (the comments of an interface, named by member id). Layout of such a
    /// segment: `u32 used, u32 capacity, u24 count, u8 flags, u8 kind (1),
    /// u8, u32 offset of the slots`, then `count` value types, `count`
    /// offsets of the names (UTF-16, zero-terminated), the names, `count`
    /// slots and the data. A text slot is an offset into the data, where a
    /// counted multi-language text lies.
    pub fn named_texts(&self, set: &str) -> Vec<(String, Texts)> {
        let mut out = Vec::new();
        let Some(segment) = self.layout.set(set).and_then(|index| self.segment(index)) else {
            return out;
        };
        let (Some(count), Some(1), Some(slots_at)) = (
            segment.u32(8).map(|word| (word & 0x00ff_ffff) as usize),
            segment.u8(12),
            segment.size(14),
        ) else {
            return out;
        };
        if count > MAX_RELATIONS {
            self.store.note_cut_short();
        }
        // Each attribute takes eight bytes of the segment at least.
        let count = count.min(MAX_RELATIONS).min(segment.len() / 8);
        let Some(data_at) = slots_at.checked_add(4 * count) else {
            return out;
        };
        for index in 0..count {
            let (Some(value_type), Some(name_at), Some(slot)) = (
                segment.u32(18 + 4 * index),
                segment.size(18 + 4 * count + 4 * index),
                segment.size(slots_at + 4 * index),
            ) else {
                break;
            };
            if value_type != 0x8000_001f {
                continue;
            }
            let mut units = Vec::new();
            let mut at = name_at;
            while let Some(unit) = segment.u16(at).filter(|unit| *unit != 0) {
                units.push(unit);
                at += 2;
                if units.len() > 512 {
                    break;
                }
            }
            let Some(value) = data_at
                .checked_add(slot)
                .and_then(|offset| counted(segment, offset))
            else {
                continue;
            };
            out.push((String::from_utf16_lossy(&units), self.read_texts(value)));
        }
        out
    }
}

#[doc(hidden)]
pub mod testobjects {
    //! A whole data file built in test code: the hand-written type model of
    //! `meta::testmodel` and two objects. Nothing here comes from a real
    //! project.
    use crate::container::testfile::{block, header};
    use crate::container::Layout;
    use crate::meta::testmodel::MODEL;

    /// A zlib stream that stores `data` without compressing it.
    pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        let mut chunks = data.chunks(0xffff).peekable();
        while let Some(chunk) = chunks.next() {
            out.push(u8::from(chunks.peek().is_none()));
            out.extend((chunk.len() as u16).to_le_bytes());
            out.extend((!(chunk.len() as u16)).to_le_bytes());
            out.extend(chunk);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for byte in data {
            a = (a + u32::from(*byte)) % 65521;
            b = (b + a) % 65521;
        }
        out.extend(((b << 16) | a).to_be_bytes());
        out
    }

    fn counted(bytes: &[u8]) -> Vec<u8> {
        assert!(bytes.len() < 126);
        let mut out = vec![bytes.len() as u8 + 1];
        out.extend(bytes);
        out
    }

    /// The object data of a `Thing` named `name`: both attribute sets, a
    /// parent, one keyed item and an unkeyed list of `listed` targets.
    pub fn thing(name: &str, parent: u64, listed: &[u64]) -> Vec<u8> {
        const HEADER: usize = 44;
        let slots = 5;
        let mut core = vec![0u8; 16];
        core[4..8].copy_from_slice(&7i32.to_le_bytes());
        core[8..12].copy_from_slice(&16u32.to_le_bytes());
        core[12..16].copy_from_slice(&3i32.to_le_bytes());
        core.extend(counted(name.as_bytes()));
        let length = core.len() as u32;
        core[0..4].copy_from_slice(&length.to_le_bytes());

        let mut zebra = vec![0u8; 26];
        zebra[4..6].copy_from_slice(&2i16.to_le_bytes());
        zebra[6..10].copy_from_slice(&26u32.to_le_bytes());
        // A plain blob: kind 4, a length, the bytes.
        let mut blob = vec![4u8, 5];
        blob.extend(b"<a/>\n");
        zebra.extend(counted(&blob));
        let title_at = zebra.len() as u32;
        zebra[10..14].copy_from_slice(&title_at.to_le_bytes());
        // One text in language 1033.
        let mut texts = Vec::new();
        texts.extend(0u32.to_le_bytes());
        texts.extend(0u32.to_le_bytes());
        texts.extend(0xffff_ffffu32.to_le_bytes());
        texts.extend(1u32.to_le_bytes());
        texts.extend(1033u16.to_le_bytes());
        texts.extend(22u32.to_le_bytes());
        texts.extend(5u32.to_le_bytes());
        texts.extend(b"Title");
        zebra.extend(counted(&texts));
        let length = zebra.len() as u32;
        zebra[0..4].copy_from_slice(&length.to_le_bytes());

        let mut single = Vec::new();
        single.extend(20u16.to_le_bytes());
        single.extend(1u16.to_le_bytes());
        single.extend(0x2001u32.to_le_bytes());
        single.extend(if parent == 0 { 0u32 } else { 0x1001u32 }.to_le_bytes());
        single.extend(parent.to_le_bytes());
        let mut multi = Vec::new();
        multi.extend(20u16.to_le_bytes());
        multi.extend(1u16.to_le_bytes());
        multi.extend(0x2002u32.to_le_bytes());
        multi.extend(0x1001u32.to_le_bytes());
        multi.extend(parent.to_le_bytes());
        let mut list = Vec::new();
        list.extend((12 + 12 * (listed.len() as u32 + 2)).to_le_bytes());
        list.extend(1u32.to_le_bytes());
        list.extend((listed.len() as u32).to_le_bytes());
        for target in listed {
            // An empty place is all zero.
            list.extend(if *target == 0 { 0u32 } else { 0x1001u32 }.to_le_bytes());
            list.extend(target.to_le_bytes());
        }
        list.extend([0u8; 24]);

        let mut data = vec![0u8; 4 * slots];
        for (index, part) in [core, zebra, single, multi, list].into_iter().enumerate() {
            let offset = (HEADER + data.len()) as u32;
            data[4 * index..4 * index + 4].copy_from_slice(&offset.to_le_bytes());
            data.extend(part);
        }
        data
    }

    /// A file with the model and two things; the second lists the first.
    pub fn file() -> Vec<u8> {
        let mut out = header(Layout::Newer, [1700, 0, 1, 1]);
        let packed = zlib_stored(MODEL.as_bytes());
        let mut model = (packed.len() as u32).to_le_bytes().to_vec();
        model.extend(&packed);
        model.push(0xff);
        out.extend(block(Layout::Newer, 0x70000, 1, 0, 0, &model));
        out.extend(block(
            Layout::Newer,
            0x1001,
            10,
            0,
            5,
            &thing("Old name", 0, &[]),
        ));
        out.extend(block(
            Layout::Newer,
            0x1001,
            10,
            0,
            5,
            &thing("Pump", 0, &[]),
        ));
        out.extend(block(
            Layout::Newer,
            0x1001,
            11,
            0,
            5,
            &thing("Valve", 10, &[10, 0, 10]),
        ));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testobjects::*;
    use super::*;

    #[test]
    fn attributes_and_relations_of_a_built_file() {
        let data = file();
        let store = Store::open(Container::open(&data).unwrap()).unwrap();
        let things: Vec<_> = store.objects().collect();
        assert_eq!(things.len(), 2);
        let pump = store
            .get(Ref {
                type_id: 0x1001,
                object_id: 10,
            })
            .unwrap();
        // The last saved state of the object, not the earlier one.
        assert_eq!(pump.name_of("ICore"), "Pump");
        assert_eq!(pump.number("ICore", "Count"), Some(3));
        assert_eq!(pump.enumeration("IZebra", "Colour"), Some("Green"));
        assert_eq!(pump.document("IZebra", "Data").as_deref(), Some("<a/>\n"));
        assert_eq!(
            pump.texts("IZebra", "Title"),
            vec![(1033, "Title".to_string())]
        );
        assert_eq!(pump.string("ICore", "Missing"), None);
        assert_eq!(pump.string("IZebra", "Colour"), None);
        let valve = store
            .get(Ref {
                type_id: 0x1001,
                object_id: 11,
            })
            .unwrap();
        assert_eq!(valve.one("Parent"), Some(pump.reference()));
        assert_eq!(valve.keyed_many("Items"), vec![pump.reference()]);
        assert_eq!(valve.unkeyed().len(), 1);
        // The unkeyed list keeps its empty place.
        assert_eq!(valve.many("Other", |object| object.is_a("Thing")).len(), 3);
        assert!(valve
            .many("Other", |object| object.is_a("Folder"))
            .is_empty());
        assert_eq!(pump.one("Parent"), None);
    }

    #[test]
    fn damage_never_panics() {
        let good = file();
        // Cut anywhere: an error or fewer objects, never a panic.
        for length in (0..good.len()).step_by(7) {
            if let Ok(container) = Container::open(&good[..length]) {
                if let Ok(store) = Store::open(container) {
                    for object in store.objects() {
                        let _ = (object.name(), object.unkeyed(), object.keyed_summary());
                    }
                }
            }
        }
        // Change one byte anywhere. The hashes catch it; with the hash of
        // the block rewritten the object code must still hold.
        for position in (98..good.len()).step_by(3) {
            for value in [0x00u8, 0x7f, 0xff] {
                let mut bad = good.clone();
                bad[position] = value;
                let _ = crate::read_data(&bad);
            }
        }
    }

    #[test]
    fn lying_offsets_and_counts_do_not_panic() {
        // A thing whose slots and lengths point far outside the block,
        // sealed with a correct hash so the object code sees it.
        use crate::container::testfile::{block, header};
        let mut out = header(Layout::Newer, [1700, 0, 1, 1]);
        let packed = zlib_stored(crate::meta::testmodel::MODEL.as_bytes());
        let mut model = (packed.len() as u32).to_le_bytes().to_vec();
        model.extend(&packed);
        model.push(0xff);
        out.extend(block(Layout::Newer, 0x70000, 1, 0, 0, &model));
        let honest = thing("Pump", 10, &[10, 10]);
        for position in (0..honest.len()).step_by(2) {
            for value in [0xffu8, 0x80, 0x01] {
                let mut lying = honest.clone();
                lying[position] = value;
                if position + 1 < lying.len() {
                    lying[position + 1] = value;
                }
                let mut file = out.clone();
                file.extend(block(Layout::Newer, 0x1001, 10, 0, 5, &lying));
                let store = Store::open(Container::open(&file).unwrap()).unwrap();
                for object in store.objects() {
                    let _ = (
                        object.name_of("ICore"),
                        object.number("ICore", "Count"),
                        object.document("IZebra", "Data"),
                        object.texts("IZebra", "Title"),
                        object.one("Parent"),
                        object.keyed_many("Items"),
                        object.unkeyed(),
                        object.many("Other", |other| other.is_a("Thing")),
                    );
                }
                let _ = crate::read_data(&file);
            }
        }
    }

    #[test]
    fn offsets_near_the_largest_number_are_not_added_to() {
        // Where usize is 32 bits (the web build), an offset from the file
        // can be within a few bytes of the largest number there is. Every
        // 32-bit place of an object is set to such a number in turn; what
        // reads it must find nothing there, not add to it.
        use crate::container::testfile::{block, header};
        let mut out = header(Layout::Newer, [1700, 0, 1, 1]);
        let packed = zlib_stored(crate::meta::testmodel::MODEL.as_bytes());
        let mut model = (packed.len() as u32).to_le_bytes().to_vec();
        model.extend(&packed);
        model.push(0xff);
        out.extend(block(Layout::Newer, 0x70000, 1, 0, 0, &model));
        let honest = thing("Pump", 10, &[10, 10]);
        for position in 0..honest.len().saturating_sub(3) {
            for value in [
                u32::MAX,
                u32::MAX - 1,
                u32::MAX - 3,
                u32::MAX - 7,
                u32::MAX - 11,
                u32::MAX - 15,
                0x8000_0000,
                0x7fff_ffff,
            ] {
                let mut lying = honest.clone();
                lying[position..position + 4].copy_from_slice(&value.to_le_bytes());
                let mut file = out.clone();
                file.extend(block(Layout::Newer, 0x1001, 10, 0, 5, &lying));
                let store = Store::open(Container::open(&file).unwrap()).unwrap();
                for object in store.objects() {
                    let _ = (
                        object.name_of("ICore"),
                        object.number("ICore", "Count"),
                        object.document("IZebra", "Data"),
                        object.texts("IZebra", "Title"),
                        object.one("Parent"),
                        object.keyed_many("Items"),
                        object.keyed_summary(),
                        object.unkeyed(),
                        object.many("Other", |other| other.is_a("Thing")),
                        object.named_texts("IZebra"),
                        object.raw_relation_slots(64),
                    );
                }
                let _ = crate::read_data(&file);
            }
        }
    }

    #[test]
    fn a_relation_slot_at_the_very_end_of_the_block_reads_as_empty() {
        // The slots of the two keyed lists and of the unkeyed list point at
        // the last bytes of the block and past them.
        use crate::container::testfile::{block, header};
        let mut out = header(Layout::Newer, [1700, 0, 1, 1]);
        let packed = zlib_stored(crate::meta::testmodel::MODEL.as_bytes());
        let mut model = (packed.len() as u32).to_le_bytes().to_vec();
        model.extend(&packed);
        model.push(0xff);
        out.extend(block(Layout::Newer, 0x70000, 1, 0, 0, &model));
        let honest = thing("Pump", 10, &[10, 10]);
        let end = (44 + honest.len()) as u32;
        for slot in 2..5 {
            for offset in [end - 1, end, end + 1, u32::MAX] {
                let mut lying = honest.clone();
                lying[4 * slot..4 * slot + 4].copy_from_slice(&offset.to_le_bytes());
                let mut file = out.clone();
                file.extend(block(Layout::Newer, 0x1001, 10, 0, 5, &lying));
                let store = Store::open(Container::open(&file).unwrap()).unwrap();
                let object = store.objects().next().unwrap();
                match slot {
                    2 => assert_eq!(object.one("Parent"), None),
                    3 => assert!(object.keyed_many("Items").is_empty()),
                    _ => assert!(object.unkeyed().is_empty()),
                }
                assert!(object
                    .raw_relation_slots(64)
                    .iter()
                    .all(|(_, bytes)| bytes.len() <= 64));
            }
        }
    }

    #[test]
    fn a_list_read_short_is_recorded() {
        let data = file();
        let store = Store::open(Container::open(&data).unwrap()).unwrap();
        let valve = store
            .get(Ref {
                type_id: 0x1001,
                object_id: 11,
            })
            .unwrap();
        // The whole list fits: nothing is recorded.
        assert_eq!(valve.unkeyed_within(3).concat().len(), 3);
        assert_eq!(store.cut_short(), 0);
        // One entry too few.
        assert_eq!(valve.unkeyed_within(2).concat().len(), 2);
        assert_eq!(store.cut_short(), 1);
        // The cap for a list a caller follows.
        assert_eq!(store.capped(vec![1, 2, 3], 3), vec![1, 2, 3]);
        assert_eq!(store.cut_short(), 1);
        assert_eq!(store.capped(vec![1, 2, 3], 2), vec![1, 2]);
        assert_eq!(store.cut_short(), 2);
        // A text that states more languages than are read.
        let mut text = vec![0u8; 16];
        text[12..16].copy_from_slice(&(MAX_LANGUAGES as u32 + 1).to_le_bytes());
        assert_eq!(texts_and_whether_cut(&text), (Vec::new(), true));
        text[12..16].copy_from_slice(&(MAX_LANGUAGES as u32).to_le_bytes());
        assert_eq!(texts_and_whether_cut(&text), (Vec::new(), false));
    }

    /// A blob of plain pages, built here.
    fn paged(content: &[u8], page: u16) -> Vec<u8> {
        let pages = content.len().div_ceil(usize::from(page));
        let mut blob = vec![0u8];
        blob.extend((content.len() as u64).to_le_bytes());
        blob.extend([0u8; 4]);
        blob.extend(page.to_le_bytes());
        blob.extend((pages as u32).to_le_bytes());
        blob.push(1);
        blob.extend(((1u64 << pages) as u32 - 1).to_le_bytes());
        blob.extend(content);
        blob
    }

    #[test]
    fn a_blob_spread_over_other_objects_is_put_together() {
        let (first, second) = (paged(b"abcdefgh", 4), paged(b"ijk", 4));
        let mut spread = vec![4u8];
        spread.extend(11u64.to_le_bytes());
        spread.extend([0u8; 4]);
        spread.extend(4u16.to_le_bytes());
        spread.extend(64u32.to_le_bytes());
        spread.push(1);
        spread.extend(7u32.to_le_bytes());
        for id in [20u64, 21] {
            spread.extend(0x70013u32.to_le_bytes());
            spread.extend(id.to_le_bytes());
        }
        let piece = |_: u32, id: u64| match id {
            20 => Some(first.as_slice()),
            21 => Some(second.as_slice()),
            _ => None,
        };
        assert_eq!(
            expand_spread_blob(&spread, MAX_BLOB_BYTES, piece).as_deref(),
            Some(&b"abcdefghijk"[..])
        );
        // A piece that is missing, a piece that is itself spread, a total
        // the pieces do not add up to, and a cut reference give nothing.
        assert_eq!(
            expand_spread_blob(&spread, MAX_BLOB_BYTES, |_, id| piece(0, id)
                .filter(|_| id == 20)),
            None
        );
        assert_eq!(
            expand_spread_blob(&spread, MAX_BLOB_BYTES, |_, _| Some(spread.as_slice())),
            None
        );
        let mut longer = spread.clone();
        longer[1] = 12;
        assert_eq!(expand_spread_blob(&longer, MAX_BLOB_BYTES, piece), None);
        assert_eq!(
            expand_spread_blob(&spread[..spread.len() - 3], MAX_BLOB_BYTES, piece),
            None
        );
        assert_eq!(
            expand_spread_blob(&[4, 3, b'a', b'b', b'c'], MAX_BLOB_BYTES, piece),
            None
        );
    }

    #[test]
    fn a_blob_cannot_ask_for_more_than_the_cap() {
        // Paged blob that claims an enormous size.
        let mut blob = vec![0u8];
        blob.extend(u64::MAX.to_le_bytes());
        blob.extend([0u8; 4]);
        blob.extend(4096u16.to_le_bytes());
        blob.extend(u32::MAX.to_le_bytes());
        blob.push(1);
        blob.extend([0u8; 8]);
        assert_eq!(expand_blob(&blob, MAX_BLOB_BYTES), None);
        assert_eq!(expand_blob(&[4, 200, 1], MAX_BLOB_BYTES), None);
        assert_eq!(expand_blob(&[9], MAX_BLOB_BYTES), None);
        assert_eq!(expand_blob(&[], MAX_BLOB_BYTES), None);
        // Pages that are not stored cost nothing in the file and count in full.
        let mut zeros = vec![0u8];
        zeros.extend(8192u64.to_le_bytes());
        zeros.extend([0u8; 4]);
        zeros.extend(4096u16.to_le_bytes());
        zeros.extend(2u32.to_le_bytes());
        zeros.push(0);
        assert_eq!(expand_blob(&zeros, 8192).map(|out| out.len()), Some(8192));
        assert_eq!(expand_blob(&zeros, 8191), None);
        assert_eq!(expand_blob(&[4, 3, b'a', b'b', b'c'], 2), None);
        assert!(read_texts(&[0xff; 40]).is_empty());
    }
}
