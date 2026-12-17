//! The weights file: reading it, and writing one for tests.
//!
//! The layout is the one the `safetensors` format uses, so ordinary tools
//! can look inside:
//!
//! ```text
//! 8 bytes   length N of the header, little-endian
//! N bytes   JSON: { "__metadata__": { text: text }, "<tensor>": { "dtype", "shape", "data_offsets": [from, to] }, ... }
//! the rest  the numbers, little-endian; offsets count from here
//! ```
//!
//! `__metadata__` carries what the model needs besides numbers: `format`
//! (`rung-roles 1`), `name`, `card_version`, `heads`, and the role names and
//! the tokenizer's vocabulary as JSON lists in text.
//!
//! A weights file is untrusted like any other file. When it is opened, what
//! its header says of every tensor is checked, whether the model asks for
//! the tensor or not: the number type, the shape, that the bytes are as
//! many as the shape needs and lie inside the file, that no two tensors
//! share a byte, and that all of them together hold no more numbers than a
//! weights file may. So what is read out of a file is never more than the
//! file holds. Every number must be finite. Nothing here panics on a
//! damaged file.

use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fmt;
use std::io::Read;

/// The `format` a file must name.
pub(crate) const FORMAT: &str = "rung-roles 1";

/// The largest weights file read from disk.
pub const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// The largest header. The vocabulary lives in it.
const MAX_HEADER_BYTES: u64 = 8 * 1024 * 1024;
/// The most numbers one file may hold.
const MAX_NUMBERS: usize = 96 * 1024 * 1024;
/// The most axes a tensor may have.
const MAX_AXES: usize = 4;

/// Why a weights file was not accepted.
#[derive(Debug)]
pub enum WeightsError {
    /// The file could not be read.
    Io(std::io::Error),
    /// The file is larger than [`MAX_FILE_BYTES`].
    TooLarge,
    /// The file is not laid out as a weights file.
    Malformed(String),
    /// The file is a weights file, but not one this code runs.
    Unsupported(String),
}

impl fmt::Display for WeightsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WeightsError::Io(error) => write!(f, "the weights file could not be read: {error}"),
            WeightsError::TooLarge => write!(
                f,
                "the weights file is larger than {} MB",
                MAX_FILE_BYTES / (1024 * 1024)
            ),
            WeightsError::Malformed(why) => write!(f, "the weights file is damaged: {why}"),
            WeightsError::Unsupported(why) => {
                write!(f, "the weights file is not one this version runs: {why}")
            }
        }
    }
}

impl std::error::Error for WeightsError {}

fn malformed(why: impl Into<String>) -> WeightsError {
    WeightsError::Malformed(why.into())
}

fn unsupported(why: impl Into<String>) -> WeightsError {
    WeightsError::Unsupported(why.into())
}

/// The whole of a weights file of `length` bytes, as the file system gives
/// its length. A file over [`MAX_FILE_BYTES`] is refused by that length,
/// before any of it is read; a file that turns out longer than it said is
/// refused when the limit is passed.
pub(crate) fn read_whole(file: impl Read, length: u64) -> Result<Vec<u8>, WeightsError> {
    if length > MAX_FILE_BYTES {
        return Err(WeightsError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(WeightsError::Io)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(WeightsError::TooLarge);
    }
    Ok(bytes)
}

/// How the numbers of a tensor are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stored {
    F32,
    F16,
}

impl Stored {
    /// Bytes a number.
    fn width(self) -> usize {
        match self {
            Stored::F32 => 4,
            Stored::F16 => 2,
        }
    }
}

/// What the header says of one tensor, checked against the file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    stored: Stored,
    shape: Vec<usize>,
    /// Where its bytes are, counted from the end of the header: as many as
    /// the shape needs, inside the file.
    from: usize,
    to: usize,
}

impl Entry {
    /// Reads one entry of the header. `data_length` is how many bytes
    /// follow the header.
    fn read(name: &str, entry: &Value, data_length: usize) -> Result<Self, WeightsError> {
        let stored = match entry.get("dtype").and_then(Value::as_str) {
            Some("F32") => Stored::F32,
            Some("F16") => Stored::F16,
            _ => {
                return Err(unsupported(format!(
                    "`{}` is not stored as F32 or F16",
                    short(name)
                )))
            }
        };
        let axes = entry
            .get("shape")
            .and_then(Value::as_array)
            .filter(|axes| axes.len() <= MAX_AXES);
        let shape: Option<Vec<usize>> = axes.and_then(|axes| {
            axes.iter()
                .map(|axis| axis.as_u64().and_then(|axis| usize::try_from(axis).ok()))
                .collect()
        });
        let shape =
            shape.ok_or_else(|| malformed(format!("`{}` has no usable shape", short(name))))?;
        let count = shape
            .iter()
            .try_fold(1usize, |count, axis| count.checked_mul(*axis))
            .filter(|count| *count <= MAX_NUMBERS);
        let count = count.ok_or_else(|| {
            malformed(format!(
                "`{}` holds more numbers than a weights file may",
                short(name)
            ))
        })?;
        let offset = |at: usize| {
            entry
                .get("data_offsets")?
                .as_array()
                .filter(|pair| pair.len() == 2)?
                .get(at)?
                .as_u64()
                .and_then(|offset| usize::try_from(offset).ok())
        };
        let inside = offset(0)
            .zip(offset(1))
            .filter(|(from, to)| from <= to && *to <= data_length);
        // `count` is at most MAX_NUMBERS, so the product cannot overflow.
        let (from, to) = inside
            .filter(|(from, to)| to - from == count * stored.width())
            .ok_or_else(|| malformed(format!("`{}` does not lie inside the file", short(name))))?;
        Ok(Self {
            stored,
            shape,
            from,
            to,
        })
    }

    fn count(&self) -> usize {
        (self.to - self.from) / self.stored.width()
    }
}

/// Reads every tensor entry of a header and checks them against each
/// other: no two share a byte, and together they hold no more numbers than
/// [`MAX_NUMBERS`].
fn entries(
    header: &Map<String, Value>,
    data_length: usize,
) -> Result<HashMap<String, Entry>, WeightsError> {
    let mut entries = HashMap::with_capacity(header.len());
    for (name, entry) in header {
        entries.insert(name.clone(), Entry::read(name, entry, data_length)?);
    }
    let mut total = 0usize;
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(entries.len());
    for entry in entries.values() {
        total = total.saturating_add(entry.count());
        if entry.from < entry.to {
            spans.push((entry.from, entry.to));
        }
    }
    if total > MAX_NUMBERS {
        return Err(malformed("it holds more numbers than a weights file may"));
    }
    spans.sort_unstable();
    if spans.windows(2).any(|pair| pair[1].0 < pair[0].1) {
        return Err(malformed("two of its tensors share the same bytes"));
    }
    Ok(entries)
}

/// A weights file, opened: its header parsed and checked, its numbers not
/// yet decoded.
pub struct Weights<'a> {
    metadata: Map<String, Value>,
    tensors: HashMap<String, Entry>,
    data: &'a [u8],
    /// Numbers decoded so far, against [`MAX_NUMBERS`]: a tensor asked for
    /// again counts again.
    decoded: usize,
}

impl<'a> Weights<'a> {
    /// Parses the header of a file held in memory.
    pub fn open(bytes: &'a [u8]) -> Result<Self, WeightsError> {
        let (length, rest) = bytes
            .split_first_chunk::<8>()
            .ok_or_else(|| malformed("it is shorter than 8 bytes"))?;
        let length = u64::from_le_bytes(*length);
        if length > MAX_HEADER_BYTES {
            return Err(malformed("its header is longer than a weights file's"));
        }
        let length =
            usize::try_from(length).map_err(|_| malformed("its header does not fit in memory"))?;
        if length > rest.len() {
            return Err(malformed("it ends inside its header"));
        }
        let (header, data) = rest.split_at(length);
        let header: Value = serde_json::from_slice(header)
            .map_err(|error| malformed(format!("its header is not JSON ({error})")))?;
        let Value::Object(mut tensors) = header else {
            return Err(malformed("its header is not a JSON object"));
        };
        let metadata = match tensors.remove("__metadata__") {
            Some(Value::Object(metadata)) => metadata,
            _ => return Err(malformed("its header has no `__metadata__`")),
        };
        // The format is asked first: a file of another format is told so,
        // not that its tensors are laid out wrong.
        let format = metadata
            .get("format")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed("its metadata has no `format`"))?;
        if format != FORMAT {
            return Err(unsupported(format!(
                "its format is `{}`, not `{FORMAT}`",
                short(format)
            )));
        }
        let tensors = entries(&tensors, data.len())?;
        Ok(Self {
            metadata,
            tensors,
            data,
            decoded: 0,
        })
    }

    /// One text entry of the metadata.
    pub fn text(&self, key: &str) -> Result<&str, WeightsError> {
        self.metadata
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| malformed(format!("its metadata has no `{key}`")))
    }

    /// A metadata entry that is a whole number, at most `most`.
    pub fn number(&self, key: &str, most: usize) -> Result<usize, WeightsError> {
        let text = self.text(key)?;
        match text.parse::<usize>() {
            Ok(value) if value <= most => Ok(value),
            _ => Err(malformed(format!(
                "its `{key}` is `{}`, not a number up to {most}",
                short(text)
            ))),
        }
    }

    /// A metadata entry that is a JSON list of text, at most `most` long.
    pub fn list(&self, key: &str, most: usize) -> Result<Vec<String>, WeightsError> {
        let not_a_list = || malformed(format!("its `{key}` is not a list of text"));
        let items: Vec<Value> = serde_json::from_str(self.text(key)?).map_err(|_| not_a_list())?;
        if items.len() > most {
            return Err(malformed(format!(
                "its `{key}` has more than {most} entries"
            )));
        }
        items
            .into_iter()
            .map(|item| {
                if let Value::String(text) = item {
                    Ok(text)
                } else {
                    Err(not_a_list())
                }
            })
            .collect()
    }

    /// True when the file holds a tensor of this name.
    pub fn has(&self, name: &str) -> bool {
        self.tensors.contains_key(name)
    }

    fn entry(&self, name: &str) -> Result<&Entry, WeightsError> {
        self.tensors
            .get(name)
            .ok_or_else(|| malformed(format!("it has no `{name}`")))
    }

    /// The shape of a tensor.
    pub fn shape(&self, name: &str) -> Result<Vec<usize>, WeightsError> {
        Ok(self.entry(name)?.shape.clone())
    }

    /// The numbers of a tensor, which must have exactly this shape.
    pub fn tensor(&mut self, name: &str, shape: &[usize]) -> Result<Vec<f32>, WeightsError> {
        let entry = self.entry(name)?;
        if entry.shape != shape {
            return Err(malformed(format!(
                "`{name}` has shape {:?}, not {shape:?}",
                entry.shape
            )));
        }
        let count = entry.count();
        if count > MAX_NUMBERS.saturating_sub(self.decoded) {
            return Err(malformed(format!(
                "`{name}` holds more numbers than a weights file may"
            )));
        }
        // The entry was checked against the file when it was opened.
        let bytes = self
            .data
            .get(entry.from..entry.to)
            .ok_or_else(|| malformed(format!("`{name}` does not lie inside the file")))?;
        let numbers: Vec<f32> = match entry.stored {
            Stored::F32 => bytes
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect(),
            Stored::F16 => bytes
                .chunks_exact(2)
                .map(|c| half_to_f32(u16::from_le_bytes([c[0], c[1]])))
                .collect(),
        };
        if numbers.iter().any(|number| !number.is_finite()) {
            return Err(malformed(format!(
                "`{name}` holds a value that is not a number"
            )));
        }
        self.decoded += count;
        Ok(numbers)
    }
}

/// The start of a text from a file, for an error message.
fn short(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(40).collect()
}

/// An IEEE 754 half-precision number as `f32`.
fn half_to_f32(half: u16) -> f32 {
    let sign = if half & 0x8000 != 0 { -1.0f32 } else { 1.0 };
    let exponent = i32::from((half >> 10) & 0x1f);
    let fraction = f32::from(half & 0x03ff) / 1024.0;
    let magnitude = match exponent {
        0 => fraction * 2f32.powi(-14),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + fraction) * 2f32.powi(exponent - 15),
    };
    sign * magnitude
}

/// Writes a weights file with every tensor stored as F32. The app never
/// writes one; this serves the tests and the made-up sample model.
#[cfg(any(test, feature = "sample"))]
pub(crate) fn encode(
    metadata: &[(&str, String)],
    tensors: &[(String, Vec<usize>, Vec<f32>)],
) -> Vec<u8> {
    let mut header = std::collections::BTreeMap::<String, Value>::new();
    let metadata: Map<String, Value> = metadata
        .iter()
        .map(|(key, text)| (key.to_string(), Value::from(text.as_str())))
        .collect();
    header.insert("__metadata__".to_string(), Value::Object(metadata));
    let mut data = Vec::new();
    for (name, shape, numbers) in tensors {
        let from = data.len();
        data.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
        header.insert(name.clone(), serde_json::json!({ "dtype": "F32", "shape": shape, "data_offsets": [from, data.len()] }));
    }
    let header = serde_json::to_vec(&header).unwrap_or_default();
    let mut file = (header.len() as u64).to_le_bytes().to_vec();
    file.extend(header);
    file.extend(data);
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Vec<u8> {
        encode(
            &[
                ("format", FORMAT.to_string()),
                ("heads", "4".to_string()),
                ("roles", "[\"trip\",\"other\"]".to_string()),
            ],
            &[(
                "a".to_string(),
                vec![2, 3],
                vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            )],
        )
    }

    #[test]
    fn what_is_written_is_read_back() {
        let bytes = file();
        let mut weights = Weights::open(&bytes).unwrap();
        assert_eq!(weights.number("heads", 64).unwrap(), 4);
        assert_eq!(weights.list("roles", 10).unwrap(), ["trip", "other"]);
        assert_eq!(weights.shape("a").unwrap(), [2, 3]);
        assert_eq!(
            weights.tensor("a", &[2, 3]).unwrap(),
            [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
        );
        assert!(weights.has("a") && !weights.has("b"));
    }

    #[test]
    fn a_tensor_of_another_shape_or_past_the_end_is_refused() {
        let bytes = file();
        let mut weights = Weights::open(&bytes).unwrap();
        assert!(matches!(
            weights.tensor("a", &[3, 2]),
            Err(WeightsError::Malformed(_))
        ));
        assert!(matches!(
            weights.tensor("b", &[1]),
            Err(WeightsError::Malformed(_))
        ));
        assert!(matches!(
            weights.number("heads", 3),
            Err(WeightsError::Malformed(_))
        ));
        assert!(matches!(
            weights.list("roles", 1),
            Err(WeightsError::Malformed(_))
        ));
        // The same header over fewer bytes of numbers.
        let cut = &bytes[..bytes.len() - 4];
        assert!(matches!(
            Weights::open(cut),
            Err(WeightsError::Malformed(_))
        ));
    }

    #[test]
    fn a_tensor_asked_for_again_and_again_is_refused_at_the_limit() {
        let bytes = encode(
            &[("format", FORMAT.to_string())],
            &[("a".to_string(), vec![4], vec![0.0; 4])],
        );
        let mut weights = Weights::open(&bytes).unwrap();
        weights.decoded = MAX_NUMBERS - 4;
        assert!(weights.tensor("a", &[4]).is_ok());
        assert!(matches!(
            weights.tensor("a", &[4]),
            Err(WeightsError::Malformed(_))
        ));
    }

    /// A reader that counts what is asked of it.
    struct Counted<'a>(&'a [u8], &'a mut usize);

    impl Read for Counted<'_> {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            *self.1 += 1;
            self.0.read(into)
        }
    }

    #[test]
    fn a_file_longer_than_the_limit_is_refused_before_it_is_read() {
        let mut reads = 0;
        assert!(matches!(
            read_whole(Counted(b"12345678", &mut reads), MAX_FILE_BYTES + 1),
            Err(WeightsError::TooLarge)
        ));
        assert_eq!(reads, 0);
        assert_eq!(
            read_whole(Counted(b"12345678", &mut reads), 8).unwrap(),
            b"12345678"
        );
        assert!(reads > 0);
    }

    #[test]
    fn a_value_that_is_not_a_number_is_refused() {
        let bytes = encode(
            &[("format", FORMAT.to_string())],
            &[("a".to_string(), vec![2], vec![1.0, f32::NAN])],
        );
        assert!(matches!(
            Weights::open(&bytes).unwrap().tensor("a", &[2]),
            Err(WeightsError::Malformed(_))
        ));
    }

    #[test]
    fn another_format_is_named_as_unsupported() {
        let bytes = encode(&[("format", "rung-roles 9".to_string())], &[]);
        assert!(matches!(
            Weights::open(&bytes),
            Err(WeightsError::Unsupported(_))
        ));
    }

    #[test]
    fn half_precision_numbers_are_read() {
        for (half, value) in [
            (0x3c00u16, 1.0f32),
            (0xc000, -2.0),
            (0x3555, 0.333_251_95),
            (0x0001, 5.960_464_5e-8),
            (0x0000, 0.0),
        ] {
            assert_eq!(half_to_f32(half), value, "{half:#06x}");
        }
        assert!(half_to_f32(0x7c00).is_infinite() && half_to_f32(0x7e00).is_nan());
    }
}
