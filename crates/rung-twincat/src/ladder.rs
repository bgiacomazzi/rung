//! The ladder editor of TwinCAT 3.1 build 4026: `<LADDER>` holding a JSON
//! document (`ModelJson`) that is already a series/parallel tree.
//!
//! Any `$type` or field this module does not accept stops the conversion of
//! that network, which is then kept as normalised text with a diagnostic.

use crate::archive::{self, scalar};
use crate::note::{non_empty, Converted, Note, Stop};
use rung_model::{
    Direction, Edge, Instruction, Latch, Node, OpaqueBlock, OpaqueReason, Operand, OperandValue,
    Role, RoutineBody, Rung, RungContent, MAX_NODE_DEPTH,
};
use rung_safe::xml::roxmltree;
use serde_json::{Map, Value};

type Object = Map<String, Value>;
type Res<T> = Result<T, Stop>;

/// Converts a `<LADDER>` element.
pub(crate) fn convert(ladder: roxmltree::Node<'_, '_>) -> Converted {
    let Some(json) = model_json(ladder) else {
        return whole_opaque(
            &archive::stable_dump(ladder),
            "The ladder body has no ModelJson value where one is expected. It is kept as text.",
        );
    };
    convert_json(scalar(&json))
}

/// Converts the JSON document of the ladder editor, as the text the file
/// holds. CODESYS project files store the same document.
pub(crate) fn convert_json(text: &str) -> Converted {
    let model: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(error) => {
            return whole_opaque(
                text,
                format!(
                "The ladder body is not valid JSON ({error}). It is kept as text and not drawn."
            ),
            )
        }
    };
    let networks = match root_networks(&model) {
        Ok(networks) => networks,
        Err(stop) => {
            return whole_opaque(
                &stable_json(&model, false),
                format!("The ladder body is kept as text: {}.", stop.message()),
            )
        }
    };
    let mut converted = Converted::default();
    let mut rungs = Vec::with_capacity(networks.len().min(4096));
    let mut storage_seen = false;
    for (index, network) in networks.iter().enumerate() {
        let number = u32::try_from(index).unwrap_or(u32::MAX).saturating_add(1);
        rungs.push(convert_network(
            network,
            number,
            &mut converted.notes,
            &mut storage_seen,
        ));
    }
    if storage_seen {
        converted.notes.push(Note::warning(
            "storage-not-labelled",
            None,
            "Coils with a storage modifier carry the number the file gives (storage=1 or storage=2). \
             This reader does not know which number means set and which means reset.",
        ));
    }
    converted.body = RoutineBody::Rungs(rungs);
    converted
}

fn model_json(ladder: roxmltree::Node<'_, '_>) -> Option<String> {
    let data = archive::child(archive::child(ladder, "XmlArchive")?, "Data")?;
    let object =
        archive::elements(data).find(|o| o.attribute("t") == Some("LadderImplementationObject"))?;
    Some(archive::text_of(archive::field(object, "ModelJson")?))
}

fn whole_opaque(text: &str, message: impl Into<String>) -> Converted {
    Converted {
        body: RoutineBody::Opaque(OpaqueBlock::new("LADDER", OpaqueReason::Unrecognised, text)),
        description: None,
        notes: vec![Note::error("unreadable-ladder", None, message)],
    }
}

fn root_networks(model: &Value) -> Res<&[Value]> {
    let root = object(model, "LadderDataModel", &["Networks"])?;
    match root.get("Networks") {
        None => Ok(&[]),
        Some(Value::Array(networks)) => Ok(networks),
        Some(_) => Err(Stop::unknown("Networks is not a list")),
    }
}

fn convert_network(
    network: &Value,
    number: u32,
    notes: &mut Vec<Note>,
    storage_seen: &mut bool,
) -> Rung {
    // Comment, title and id are read first so that a network kept as text
    // still shows them.
    let text_field = |key: &str| network.get(key).and_then(Value::as_str).and_then(non_empty);
    let mut rung = Rung {
        number,
        title: text_field("Title"),
        comment: text_field("Comment"),
        source_id: text_field("Id"),
        ..Rung::default()
    };
    let mut used_storage = false;
    let result = network_tree(network, &mut used_storage).and_then(|tree| {
        if tree.depth() > MAX_NODE_DEPTH {
            Err(Stop::unknown(format!(
                "branches are nested more than {MAX_NODE_DEPTH} levels deep"
            )))
        } else {
            Ok(tree)
        }
    });
    match result {
        Ok(tree) => {
            *storage_seen |= used_storage;
            rung.content = RungContent::Ladder(tree);
        }
        Err(stop) => {
            rung.content = RungContent::Opaque(OpaqueBlock::new(
                "LADDER",
                stop.reason(),
                &stable_json(network, true),
            ));
            notes.push(Note::warning(
                stop.code(),
                Some(number),
                format!(
                    "This network is kept as text and not drawn: {}.",
                    stop.message()
                ),
            ));
        }
    }
    rung
}

fn network_tree(network: &Value, storage: &mut bool) -> Res<Node> {
    let fields = object(
        network,
        "Network",
        &["Id", "Comment", "Title", "Sequence", "OutCommented"],
    )?;
    for key in ["Id", "Comment", "Title"] {
        if fields.get(key).is_some_and(|v| !v.is_string()) {
            return Err(Stop::unknown(format!("{key} is not text")));
        }
    }
    // CODESYS writes this field; the classic editor has one of the same
    // name. A network that is commented out does not run, and is kept as
    // text like there.
    match fields.get("OutCommented") {
        None | Some(Value::Bool(false)) => {}
        Some(Value::Bool(true)) => return Err(Stop::unknown("the network is commented out")),
        Some(_) => return Err(Stop::unknown("OutCommented is not true or false")),
    }
    let sequence = fields
        .get("Sequence")
        .ok_or_else(|| Stop::unknown("the network has no Sequence"))?;
    Ok(Node::Series(series(sequence, storage)?))
}

/// The JSON value as an object of the expected `$type` with no field
/// outside `allowed`.
fn object<'a>(value: &'a Value, expected: &str, allowed: &[&str]) -> Res<&'a Object> {
    let fields = value
        .as_object()
        .ok_or_else(|| Stop::unknown(format!("{expected} is not an object")))?;
    let found = type_of(value);
    if found != expected {
        return Err(Stop::unknown(format!(
            "found {} where {expected} is expected",
            shown(found)
        )));
    }
    for key in fields.keys() {
        if key != "$type" && !allowed.contains(&key.as_str()) {
            return Err(Stop::unknown(format!(
                "{expected} has a field {} this reader does not know",
                shown(key)
            )));
        }
    }
    Ok(fields)
}

fn type_of(value: &Value) -> &str {
    value.get("$type").and_then(Value::as_str).unwrap_or("")
}

/// A name from the file, shortened for a message.
fn shown(name: &str) -> String {
    let short: String = name.chars().take(40).collect();
    format!("\"{short}\"")
}

fn list<'a>(fields: &'a Object, key: &str) -> Res<&'a [Value]> {
    match fields.get(key) {
        None => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(Stop::unknown(format!("{key} is not a list"))),
    }
}

fn flag(fields: &Object, key: &str) -> Res<bool> {
    match fields.get(key) {
        None => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(Stop::unknown(format!("{key} is not true or false"))),
    }
}

/// The elements of a `Sequence`, left to right.
///
/// serde_json refuses JSON nested more than 128 levels deep, which bounds
/// the recursion through branches and block inputs.
fn series(sequence: &Value, storage: &mut bool) -> Res<Vec<Node>> {
    let fields = object(sequence, "Sequence", &["Elements"])?;
    let elements = list(fields, "Elements")?;
    let mut nodes = Vec::with_capacity(elements.len().min(1024));
    for (index, element) in elements.iter().enumerate() {
        let last = index + 1 == elements.len();
        nodes.push(match type_of(element) {
            "Contact" => contact(element)?,
            "Coil" => coil(element, storage)?,
            "Block" => block(element, storage)?,
            "ParallelClosed" => parallel(element, "ParallelClosed", storage)?,
            "ParallelOpen" if last => parallel(element, "ParallelOpen", storage)?,
            "ParallelOpen" => {
                return Err(Stop::NotSeriesParallel(
                    "an open branch (one that does not rejoin) is followed by more logic, which is not a series/parallel shape"
                        .into(),
                ))
            }
            "InVariable" => return Err(Stop::unknown("an input variable stands directly in the power path")),
            other => return Err(Stop::unknown(format!("element type {} is not known", shown(other)))),
        });
    }
    Ok(nodes)
}

fn parallel(element: &Value, kind: &str, storage: &mut bool) -> Res<Node> {
    let fields = object(element, kind, &["Branches"])?;
    let branches = list(fields, "Branches")?;
    if branches.is_empty() {
        return Err(Stop::unknown(format!("{kind} has no branches")));
    }
    let mut legs = Vec::with_capacity(branches.len().min(1024));
    for branch in branches {
        legs.push(Node::Series(series(branch, storage)?));
    }
    Ok(Node::Parallel(legs))
}

/// What an `Operand` says.
struct OperandParts {
    expression: String,
    negated: bool,
    storage: Option<i64>,
}

fn operand(value: Option<&Value>) -> Res<OperandParts> {
    let mut parts = OperandParts {
        expression: String::new(),
        negated: false,
        storage: None,
    };
    let Some(value) = value else { return Ok(parts) };
    let fields = object(value, "Operand", &["Expression", "Modifier"])?;
    match fields.get("Expression") {
        None => {}
        Some(Value::String(text)) => parts.expression = text.clone(),
        Some(_) => return Err(Stop::unknown("Expression is not text")),
    }
    if let Some(modifier) = fields.get("Modifier") {
        let modifier = object(modifier, "Modifier", &["Negation", "Storage"])?;
        parts.negated = flag(modifier, "Negation")?;
        match modifier.get("Storage") {
            None => {}
            Some(value) => match value.as_i64() {
                // 1 and 2 are the only values accepted.
                Some(number @ (1 | 2)) => parts.storage = Some(number),
                _ => {
                    return Err(Stop::unknown(format!(
                        "storage modifier {value} is not one of the values this reader knows (1, 2)"
                    )))
                }
            },
        }
    }
    Ok(parts)
}

fn contact(element: &Value) -> Res<Node> {
    let fields = object(element, "Contact", &["Operand"])?;
    let parts = operand(fields.get("Operand"))?;
    if parts.storage.is_some() {
        return Err(Stop::unknown("a contact has a storage modifier"));
    }
    Ok(Instruction::contact(parts.expression, parts.negated, Edge::None).into())
}

fn coil(element: &Value, storage: &mut bool) -> Res<Node> {
    let fields = object(element, "Coil", &["Operand"])?;
    let parts = operand(fields.get("Operand"))?;
    let mut instruction =
        Instruction::coil(parts.expression, parts.negated, Latch::None, Edge::None);
    if let Some(number) = parts.storage {
        // Kept as the file's number: which of 1 and 2 is set and which is
        // reset is not known, so no latch symbol is claimed.
        instruction = instruction.with_attr("storage", number.to_string());
        *storage = true;
    }
    Ok(instruction.into())
}

fn pin_name(fields: &Object) -> Res<Option<String>> {
    let Some(pin) = fields.get("Pin") else {
        return Ok(None);
    };
    let pin = object(pin, "Pin", &["Name"])?;
    match pin.get("Name") {
        None => Ok(None),
        Some(Value::String(name)) => Ok(non_empty(name)),
        Some(_) => Err(Stop::unknown("a pin name is not text")),
    }
}

fn block(element: &Value, storage: &mut bool) -> Res<Node> {
    let fields = object(
        element,
        "Block",
        &["BlockType", "Instance", "Inputs", "Outputs", "En", "Eno"],
    )?;
    let block_type = match fields.get("BlockType") {
        Some(Value::String(name)) if !name.is_empty() => name.clone(),
        _ => return Err(Stop::unknown("a block has no BlockType")),
    };
    let mut instruction = Instruction::new(block_type).with_role(Role::Block);
    let instance = operand(fields.get("Instance"))?;
    if instance.negated || instance.storage.is_some() {
        return Err(Stop::unknown("a block instance has a modifier"));
    }
    instruction.instance = non_empty(&instance.expression);
    if flag(fields, "En")? {
        instruction = instruction.with_attr("en", "true");
    }
    if flag(fields, "Eno")? {
        instruction = instruction.with_attr("eno", "true");
    }
    for input in list(fields, "Inputs")? {
        let input = object(input, "Input", &["Pin", "Sequence"])?;
        let mut pin = Operand {
            pin: pin_name(input)?,
            direction: Direction::Input,
            ..Operand::default()
        };
        let sequence = input
            .get("Sequence")
            .ok_or_else(|| Stop::unknown("a block input has no Sequence"))?;
        let elements = list(object(sequence, "Sequence", &["Elements"])?, "Elements")?;
        match elements {
            // An empty sequence is the pin the rung power enters.
            [] => {}
            [only] if type_of(only) == "InVariable" => {
                let parts = operand(object(only, "InVariable", &["Operand"])?.get("Operand"))?;
                if parts.storage.is_some() {
                    return Err(Stop::unknown("a block input has a storage modifier"));
                }
                if parts.expression.is_empty() {
                    // Would read the same as the power pin; keep the two apart.
                    return Err(Stop::unknown("a block input variable is empty"));
                }
                pin.negated = parts.negated;
                pin.value = OperandValue::Text(parts.expression);
            }
            _ => {
                pin.value = OperandValue::Power(Box::new(Node::Series(series(sequence, storage)?)))
            }
        }
        instruction.operands.push(pin);
    }
    for output in list(fields, "Outputs")? {
        let output = object(output, "Output", &["Pin", "OutVariable"])?;
        let mut pin = Operand {
            pin: pin_name(output)?,
            direction: Direction::Output,
            ..Operand::default()
        };
        if let Some(variable) = output.get("OutVariable") {
            let parts = operand(object(variable, "OutVariable", &["Operand"])?.get("Operand"))?;
            if parts.storage.is_some() {
                return Err(Stop::unknown("a block output has a storage modifier"));
            }
            pin.negated = parts.negated;
            if !parts.expression.is_empty() {
                pin.value = OperandValue::Text(parts.expression);
            }
        }
        instruction.operands.push(pin);
    }
    Ok(instruction.into())
}

/// JSON as indented text with object keys sorted. With `drop_network_id`
/// the top-level `Id` (random per network) is left out.
fn stable_json(value: &Value, drop_network_id: bool) -> String {
    let mut out = String::new();
    write_json(value, 0, drop_network_id, &mut out);
    out
}

fn write_json(value: &Value, depth: usize, drop_id: bool, out: &mut String) {
    let indent = |out: &mut String, depth: usize| {
        for _ in 0..depth {
            out.push_str("  ");
        }
    };
    match value {
        Value::Object(fields) => {
            let mut keys: Vec<&String> = fields
                .keys()
                .filter(|k| !(drop_id && k.as_str() == "Id"))
                .collect();
            keys.sort_unstable();
            out.push_str("{\n");
            for (index, key) in keys.iter().enumerate() {
                indent(out, depth + 1);
                out.push_str(&Value::String((*key).clone()).to_string());
                out.push_str(": ");
                if let Some(inner) = fields.get(*key) {
                    write_json(inner, depth + 1, false, out);
                }
                out.push_str(if index + 1 == keys.len() { "\n" } else { ",\n" });
            }
            indent(out, depth);
            out.push('}');
        }
        Value::Array(items) => {
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                indent(out, depth + 1);
                write_json(item, depth + 1, false, out);
                out.push_str(if index + 1 == items.len() {
                    "\n"
                } else {
                    ",\n"
                });
            }
            indent(out, depth);
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tree(sequence: Value) -> Res<Node> {
        network_tree(
            &json!({"$type": "Network", "Id": "x", "Sequence": sequence}),
            &mut false,
        )
    }

    #[test]
    fn a_network_that_is_commented_out_is_not_drawn() {
        let sequence = json!({"$type": "Sequence", "Elements": [contact_json("a")]});
        let commented = |flag: Value| {
            network_tree(
                &json!({"$type": "Network", "Id": "x", "Sequence": sequence.clone(), "OutCommented": flag}),
                &mut false,
            )
        };
        assert!(commented(json!(false)).is_ok());
        assert!(commented(json!(true)).is_err());
        assert!(commented(json!("yes")).is_err());
    }

    fn line(sequence: Value) -> String {
        rung_model::canonical::node_text(&tree(sequence).unwrap())
    }

    fn contact_json(name: &str) -> Value {
        json!({"$type": "Contact", "Operand": {"$type": "Operand", "Expression": name}})
    }

    #[test]
    fn open_branch_at_the_end_is_a_parallel() {
        let sequence = json!({"$type": "Sequence", "Elements": [
            contact_json("a"),
            {"$type": "ParallelOpen", "Branches": [
                {"$type": "Sequence", "Elements": [{"$type": "Coil", "Operand": {"$type": "Operand", "Expression": "x"}}]},
                {"$type": "Sequence", "Elements": [{"$type": "Coil", "Operand": {"$type": "Operand", "Expression": "y",
                    "Modifier": {"$type": "Modifier", "Storage": 2}}}]}
            ]}
        ]});
        assert_eq!(line(sequence), "contact(a) [coil(x),coil{storage=2}(y)]");
    }

    #[test]
    fn open_branch_in_the_middle_is_not_guessed() {
        let sequence = json!({"$type": "Sequence", "Elements": [
            {"$type": "ParallelOpen", "Branches": [{"$type": "Sequence"}, {"$type": "Sequence"}]},
            contact_json("a")
        ]});
        assert!(matches!(tree(sequence), Err(Stop::NotSeriesParallel(_))));
    }

    #[test]
    fn unknown_things_stop_the_conversion() {
        let unknown_type = json!({"$type": "Sequence", "Elements": [{"$type": "Jump"}]});
        assert!(matches!(tree(unknown_type), Err(Stop::Unknown(_))));
        let unknown_field = json!({"$type": "Sequence", "Elements": [
            {"$type": "Contact", "Edge": 1, "Operand": {"$type": "Operand", "Expression": "a"}}]});
        assert!(matches!(tree(unknown_field), Err(Stop::Unknown(_))));
        let storage_3 = json!({"$type": "Sequence", "Elements": [
            {"$type": "Coil", "Operand": {"$type": "Operand", "Expression": "a", "Modifier": {"$type": "Modifier", "Storage": 3}}}]});
        assert!(matches!(tree(storage_3), Err(Stop::Unknown(_))));
        let contact_storage = json!({"$type": "Sequence", "Elements": [
            {"$type": "Contact", "Operand": {"$type": "Operand", "Expression": "a", "Modifier": {"$type": "Modifier", "Storage": 1}}}]});
        assert!(matches!(tree(contact_storage), Err(Stop::Unknown(_))));
        assert!(matches!(tree(json!([1, 2])), Err(Stop::Unknown(_))));
        assert!(matches!(
            tree(json!({"$type": "Sequence", "Elements": 4})),
            Err(Stop::Unknown(_))
        ));
    }

    #[test]
    fn block_pins() {
        let sequence = json!({"$type": "Sequence", "Elements": [{
            "$type": "Block", "BlockType": "MOVE", "En": true, "Eno": true, "Instance": {"$type": "Operand"},
            "Inputs": [
                {"$type": "Input", "Pin": {"$type": "Pin", "Name": "EN"}, "Sequence": {"$type": "Sequence"}},
                {"$type": "Input", "Pin": {"$type": "Pin"}, "Sequence": {"$type": "Sequence", "Elements": [
                    {"$type": "InVariable", "Operand": {"$type": "Operand", "Expression": "5",
                     "Modifier": {"$type": "Modifier", "Negation": true}}}]}},
                {"$type": "Input", "Pin": {"$type": "Pin", "Name": "X"}, "Sequence": {"$type": "Sequence", "Elements": [
                    contact_json("a"), contact_json("b")]}}
            ],
            "Outputs": [
                {"$type": "Output", "Pin": {"$type": "Pin", "Name": "ENO"}},
                {"$type": "Output", "Pin": {"$type": "Pin"}, "OutVariable": {"$type": "OutVariable", "Operand": {"$type": "Operand", "Expression": "State"}}},
                {"$type": "Output", "Pin": {"$type": "Pin", "Name": "Q"}, "OutVariable": {"$type": "OutVariable", "Operand": {"$type": "Operand"}}}
            ]
        }]});
        assert_eq!(
            line(sequence),
            "MOVE{en=true,eno=true}(EN:=,:=!5,X:=<contact(a) contact(b)>,ENO=>,=>State,Q=>)"
        );
    }

    #[test]
    fn stable_json_sorts_keys_and_drops_the_network_id() {
        let a = json!({"Id": "abc", "$type": "Network", "Sequence": {"b": [1, "x"], "a": null, "Id": "kept"}});
        let text = stable_json(&a, true);
        assert!(!text.contains("abc"));
        assert!(text.contains("\"Id\": \"kept\""));
        assert!(text.find("\"a\"").unwrap() < text.find("\"b\"").unwrap());
    }
}
