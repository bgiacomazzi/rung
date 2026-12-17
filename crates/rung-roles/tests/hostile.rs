//! A weights file is untrusted input. Whatever is done to one, loading it
//! gives a model or an error and never a panic, and a model that loads
//! answers without one.

use rung_label::TagRef;
use rung_roles::{sample, RoleModel, WeightsError};
use std::panic::catch_unwind;

/// Loads the bytes and, when they load, asks the model a question.
fn try_load(bytes: &[u8]) -> Result<(), WeightsError> {
    let model = RoleModel::from_bytes(bytes, &sample::settings())?;
    let _ = model.answer("tag: Low_Level_Trip\nscope: controller\ntype: BOOL");
    Ok(())
}

fn survives(what: &str, bytes: &[u8]) -> Result<(), WeightsError> {
    catch_unwind(|| try_load(bytes)).unwrap_or_else(|_| panic!("loading panicked on: {what}"))
}

/// The header of a weights file as JSON, and the numbers after it.
fn parts(file: &[u8]) -> (serde_json::Value, Vec<u8>) {
    let length = u64::from_le_bytes(file[..8].try_into().unwrap()) as usize;
    (
        serde_json::from_slice(&file[8..8 + length]).unwrap(),
        file[8 + length..].to_vec(),
    )
}

fn join(header: &serde_json::Value, data: &[u8]) -> Vec<u8> {
    let header = serde_json::to_vec(header).unwrap();
    let mut file = (header.len() as u64).to_le_bytes().to_vec();
    file.extend(header);
    file.extend(data);
    file
}

#[test]
fn the_sample_file_loads() {
    assert!(survives("the file as written", &sample::weights()).is_ok());
}

#[test]
fn a_file_cut_short_anywhere_is_an_error() {
    let file = sample::weights();
    let step = (file.len() / 400).max(1);
    for length in (0..file.len())
        .step_by(step)
        .chain([1, 7, 8, 9, file.len() - 1])
    {
        assert!(
            survives(&format!("cut at {length} bytes"), &file[..length]).is_err(),
            "cut at {length}"
        );
    }
}

#[test]
fn a_flipped_byte_anywhere_in_the_header_never_panics() {
    let file = sample::weights();
    let header_end = 8 + u64::from_le_bytes(file[..8].try_into().unwrap()) as usize;
    for at in 0..header_end {
        for flip in [0x01u8, 0x80, 0xff] {
            let mut damaged = file.clone();
            damaged[at] ^= flip;
            let _ = survives(&format!("byte {at} xor {flip:#x}"), &damaged);
        }
    }
}

#[test]
fn numbers_that_are_not_numbers_are_an_error() {
    let file = sample::weights();
    let (header, mut data) = parts(&file);
    data[..4].copy_from_slice(&f32::INFINITY.to_le_bytes());
    assert!(matches!(
        survives("an infinite weight", &join(&header, &data)),
        Err(WeightsError::Malformed(_))
    ));
}

#[test]
fn headers_that_lie_are_errors() {
    let file = sample::weights();
    let (header, data) = parts(&file);
    let with = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut changed = header.clone();
        change(&mut changed);
        join(&changed, &data)
    };
    let huge = u64::MAX / 2;
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "offsets past the end",
            with(&|h| h["emb.weight"]["data_offsets"] = serde_json::json!([0, huge])),
        ),
        (
            "offsets the wrong way round",
            with(&|h| h["emb.weight"]["data_offsets"] = serde_json::json!([64, 0])),
        ),
        (
            "negative offsets",
            with(&|h| h["emb.weight"]["data_offsets"] = serde_json::json!([-8, 8])),
        ),
        (
            "a shape that multiplies past memory",
            with(&|h| h["emb.weight"]["shape"] = serde_json::json!([huge, huge])),
        ),
        (
            "a shape with a zero",
            with(&|h| h["emb.weight"]["shape"] = serde_json::json!([0, 8])),
        ),
        (
            "a table with one axis",
            with(&|h| h["pos.weight"]["shape"] = serde_json::json!([768])),
        ),
        (
            "a table with nine axes",
            with(&|h| h["pos.weight"]["shape"] = serde_json::json!([1, 1, 1, 1, 1, 1, 1, 1, 1])),
        ),
        (
            "a wider embedding than the rest",
            with(&|h| h["emb.weight"]["shape"] = serde_json::json!([6, 16])),
        ),
        (
            "a missing layer part",
            with(&|h| {
                h.as_object_mut().unwrap().remove("blocks.0.o.bias");
            }),
        ),
        (
            "no layers",
            with(&|h| {
                h.as_object_mut().unwrap().remove("blocks.0.qkv.weight");
            }),
        ),
        (
            "an unknown number type",
            with(&|h| h["norm.weight"]["dtype"] = serde_json::json!("I64")),
        ),
        (
            "halves where the offsets hold floats",
            with(&|h| h["norm.weight"]["dtype"] = serde_json::json!("F16")),
        ),
        (
            "more heads than width",
            with(&|h| h["__metadata__"]["heads"] = serde_json::json!("3")),
        ),
        (
            "no heads",
            with(&|h| h["__metadata__"]["heads"] = serde_json::json!("0")),
        ),
        (
            "heads that are not a number",
            with(&|h| h["__metadata__"]["heads"] = serde_json::json!("many")),
        ),
        (
            "fewer tokens than embeddings",
            with(&|h| h["__metadata__"]["tokens"] = serde_json::json!("[\"[PAD]\"]")),
        ),
        (
            "tokens that are not text",
            with(&|h| h["__metadata__"]["tokens"] = serde_json::json!("[1,2,3]")),
        ),
        (
            "other classes than the five",
            with(&|h| h["__metadata__"]["roles"] = serde_json::json!("[\"a\",\"b\"]")),
        ),
        (
            "the five classes in another order",
            with(&|h| {
                h["__metadata__"]["roles"] = serde_json::json!(
                    "[\"other\",\"interlock\",\"trip\",\"bypass\",\"permissive\"]"
                )
            }),
        ),
        (
            "no classes",
            with(&|h| h["__metadata__"]["roles"] = serde_json::json!("[]")),
        ),
        (
            "no metadata",
            with(&|h| {
                h.as_object_mut().unwrap().remove("__metadata__");
            }),
        ),
        (
            "a header that is a list",
            join(&serde_json::json!([1, 2, 3]), &data),
        ),
        (
            "a header length past the file",
            [&u64::MAX.to_le_bytes()[..], &file[8..]].concat(),
        ),
        ("nothing", Vec::new()),
    ];
    for (what, bytes) in cases {
        assert!(survives(what, &bytes).is_err(), "accepted: {what}");
    }
}

/// Every tensor has its own bytes. A file whose tensors share bytes could
/// be a few kilobytes long and still be read out as hundreds of megabytes.
#[test]
fn tensors_that_share_bytes_are_an_error() {
    let (header, data) = parts(&sample::weights());
    let offsets = |name: &str| {
        let pair = header[name]["data_offsets"].as_array().unwrap();
        (pair[0].as_u64().unwrap(), pair[1].as_u64().unwrap())
    };
    let with = |name: &str, from: u64, to: u64| {
        let mut changed = header.clone();
        changed[name]["data_offsets"] = serde_json::json!([from, to]);
        join(&changed, &data)
    };
    let (from, to) = offsets("blocks.0.ln1.weight");
    let length = to - from;
    let cases = [
        (
            "one tensor on the bytes of another",
            with("blocks.0.ln2.weight", from, to),
        ),
        (
            "one tensor half on the bytes of another",
            with("blocks.0.ln2.weight", from + length / 2, to + length / 2),
        ),
        (
            "one tensor on the bytes of two others",
            with("norm.weight", from - length / 2, to - length / 2),
        ),
    ];
    for (what, bytes) in cases {
        assert!(
            matches!(survives(what, &bytes), Err(WeightsError::Malformed(_))),
            "accepted: {what}"
        );
    }
}

/// What the header says of a tensor the model never asks for is checked
/// like the rest: the file is one thing, and is laid out right or is not.
#[test]
fn a_tensor_nobody_reads_is_checked_too() {
    let (header, data) = parts(&sample::weights());
    let with = |entry: serde_json::Value| {
        let mut changed = header.clone();
        changed["spare"] = entry;
        join(&changed, &data)
    };
    let cases = [
        (
            "on the bytes of the others",
            serde_json::json!({ "dtype": "F32", "shape": [2], "data_offsets": [0, 8] }),
        ),
        (
            "past the end",
            serde_json::json!({ "dtype": "F32", "shape": [2], "data_offsets": [data.len(), data.len() + 8] }),
        ),
        (
            "of another number type",
            serde_json::json!({ "dtype": "I64", "shape": [0], "data_offsets": [0, 0] }),
        ),
        (
            "with a shape that is not its length",
            serde_json::json!({ "dtype": "F32", "shape": [3], "data_offsets": [data.len(), data.len()] }),
        ),
        (
            "with a shape that multiplies past memory",
            serde_json::json!({ "dtype": "F32", "shape": [u64::MAX / 2, 8], "data_offsets": [0, 0] }),
        ),
        ("that is not an entry", serde_json::json!(7)),
    ];
    for (what, entry) in cases {
        assert!(
            survives(what, &with(entry)).is_err(),
            "accepted: a spare tensor {what}"
        );
    }
    let empty = serde_json::json!({ "dtype": "F32", "shape": [0], "data_offsets": [data.len(), data.len()] });
    assert!(survives("an empty spare tensor", &with(empty)).is_ok());
}

/// A file over the limit is refused. (That none of it is read first is
/// checked beside the code that reads it.)
#[test]
fn a_file_over_the_limit_is_refused_by_its_size() {
    let dir = std::env::temp_dir().join(format!("rung-roles-large-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tag-roles.safetensors");
    std::fs::write(rung_roles::settings::beside(&path), sample::settings()).unwrap();
    // A length and no bytes: a terabyte that takes no room on the disk.
    std::fs::File::create(&path)
        .unwrap()
        .set_len(1 << 40)
        .unwrap();
    let result = RoleModel::read(&path);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        matches!(result, Err(WeightsError::TooLarge)),
        "a terabyte was not refused as too large"
    );
}

#[test]
fn a_vocabulary_without_the_special_tokens_is_an_error() {
    let (mut header, data) = parts(&sample::weights());
    let tokens: Vec<String> = (0..12).map(|n| format!("t{n}")).collect();
    header["__metadata__"]["tokens"] = serde_json::json!(serde_json::to_string(&tokens).unwrap());
    assert!(matches!(
        survives("made-up tokens", &join(&header, &data)),
        Err(WeightsError::Malformed(_))
    ));
}

#[test]
fn odd_inputs_to_a_loaded_model_never_panic() {
    let model = RoleModel::from_bytes(&sample::weights(), &sample::settings()).unwrap();
    let long = "Trip_".repeat(5_000);
    for text in [
        "",
        "\n\n\n",
        "\u{0}\u{1}",
        long.as_str(),
        "tag: \u{202e}\u{1f600}",
    ] {
        assert!(model.answer(text).is_some(), "{text:?}");
    }
}

#[test]
fn weights_without_usable_settings_are_an_error() {
    let weights = sample::weights();
    let of_other_weights = sample::settings().replace("\"sample\"", "\"another\"");
    for settings in [
        "",
        "{}",
        "[1]",
        "{\"display_cut\": 0.9}",
        of_other_weights.as_str(),
    ] {
        assert!(
            RoleModel::from_bytes(&weights, settings).is_err(),
            "{settings:?}"
        );
    }
    let dir = std::env::temp_dir().join(format!("rung-roles-hostile-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("tag-roles.safetensors");
    std::fs::write(&file, &weights).unwrap();
    assert!(
        RoleModel::read(&file).is_err(),
        "no settings file beside the weights"
    );
    std::fs::write(rung_roles::settings::beside(&file), sample::settings()).unwrap();
    assert!(RoleModel::read(&file).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The sample file with every number of one tensor set to `value`.
fn with_tensor_filled(name: &str, value: f32) -> Vec<u8> {
    let (header, mut data) = parts(&sample::weights());
    let offsets = header[name]["data_offsets"].as_array().unwrap();
    let (from, to) = (
        offsets[0].as_u64().unwrap() as usize,
        offsets[1].as_u64().unwrap() as usize,
    );
    for number in data[from..to].chunks_exact_mut(4) {
        number.copy_from_slice(&value.to_le_bytes());
    }
    join(&header, &data)
}

/// Weights that are numbers, and so large that the arithmetic leaves the
/// numbers on the way: the model has no answer for the tag, and the tag is
/// never pointed out on the strength of it.
#[test]
fn arithmetic_that_overflows_gives_no_answer() {
    let tag = TagRef::controller("Pump_Speed");
    let state = "tag: Pump_Speed\nscope: controller\ntype: BOOL";
    let (header, _) = parts(&sample::weights());
    let tensors: Vec<&String> = header
        .as_object()
        .unwrap()
        .keys()
        .filter(|name| *name != "__metadata__")
        .collect();
    for name in tensors {
        for value in [f32::MAX, -f32::MAX] {
            let model =
                RoleModel::from_bytes(&with_tensor_filled(name, value), &sample::settings())
                    .unwrap();
            // Whatever a tensor does to the numbers, an answer is made of numbers.
            if let Some(answer) = model.answer(state) {
                assert!(
                    answer.role.iter().all(|logit| logit.is_finite()),
                    "{name} at {value}: {:?}",
                    answer.role
                );
                let total: f32 = answer.probabilities().iter().sum();
                assert!(
                    (total - 1.0).abs() < 1e-3,
                    "{name} at {value}: probabilities add up to {total}"
                );
            }
            if let Some(role) = model.role(&tag, state) {
                assert!(
                    (0.0..=1.0).contains(&role.protective),
                    "{name} at {value}: {}",
                    role.protective
                );
            }
        }
    }
    // Embeddings, attention weights and the class head at the largest
    // number there is overflow for certain.
    for name in [
        "emb.weight",
        "pos.weight",
        "blocks.0.qkv.weight",
        "role.weight",
    ] {
        let model = RoleModel::from_bytes(&with_tensor_filled(name, f32::MAX), &sample::settings())
            .unwrap();
        assert_eq!(model.role(&tag, state), None, "{name}");
    }
}
