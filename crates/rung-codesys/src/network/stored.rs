//! The objects a network is stored as, and what both views read the same
//! way: operands and their flags, output lists, pin names, a box as a
//! block with pins, and how the items of a network join through stored
//! intermediate results.

use crate::value::{Object, Value};
use rung_model::{Direction, Instruction, Node, Operand, OperandValue, Role, MAX_NODE_DEPTH};
use std::collections::HashMap;

pub(super) const NETWORK: &str = "d9a99d73-b633-47db-b876-a752acb25871";
pub(super) const ASSIGN: &str = "9873c309-1f09-4ebf-9078-42d8057ef11b";
pub(super) const BOX: &str = "acfc6f68-8e3a-4af5-bf81-3dd512095a46";
pub(super) const TREE_OPERAND: &str = "9de7f100-1b87-424c-a62e-45b0cfc85ed2";
pub(super) const OPERAND: &str = "c9b2f165-48a2-4a45-8326-3952d8a3d708";
pub(super) const BRANCH: &str = "827b9ec2-2032-40da-9f4e-7670ca2d55a8";
pub(super) const POWER_IN: &str = "5f9848d3-568d-4cc5-9e31-8e28e9607ff1";
pub(super) const OPEN_PIN: &str = "505bff94-4c90-4e17-ac28-b8ac69d1b9e2";
pub(super) const STORED_RESULT: &str = "b1d55618-017c-4bc5-990a-55c2f27d9d3a";
const FLAGS: &str = "668066f2-6069-46b3-8962-8db8d13d7db2";
const OUTPUTS: &str = "f40d3e09-c02c-4522-a88c-dac23558cfc4";
const PARAMETERS: &str = "71496971-9e0c-4677-a832-b9583b571130";

/// Most stored results one network may define. Each can add a level of
/// nesting to the drawing.
const MAX_STORED: usize = MAX_NODE_DEPTH;

/// Why a network is kept as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stop(pub String);

pub(super) type Res<T> = Result<T, Stop>;

pub(super) fn stop<T>(message: impl Into<String>) -> Res<T> {
    Err(Stop(message.into()))
}

/// A name from the file, shortened for a message.
pub(super) fn shown(name: &str) -> String {
    let short: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    format!("\"{short}\"")
}

/// Fails unless every field of `object` is named in `allowed`.
pub(super) fn known_fields(object: &Object, what: &str, allowed: &[&str]) -> Res<()> {
    match object
        .fields
        .iter()
        .find(|(name, _)| !allowed.contains(&&**name))
    {
        Some((name, _)) => stop(format!(
            "{what} has a field {} this reader does not know",
            shown(name)
        )),
        None => Ok(()),
    }
}

/// The number in a flags object. `Fixed` and `Extensible` are editor state.
fn flag_number(flags: &Value, what: &str) -> Res<i64> {
    match flags {
        Value::Null => Ok(0),
        Value::Object(flags) if &*flags.type_id == FLAGS => {
            known_fields(flags, "a flags object", &["Flags", "Fixed", "Extensible"])?;
            Ok(flags.get("Flags").and_then(Value::as_i64).unwrap_or(0))
        }
        _ => stop(format!(
            "{what} has flags in a form this reader does not know"
        )),
    }
}

pub(super) fn flags(owner: &Object, what: &str) -> Res<i64> {
    owner
        .get("Flags")
        .map_or(Ok(0), |flags| flag_number(flags, what))
}

pub(super) fn typed(value: &Value) -> Option<(&str, &Object)> {
    value.as_object().map(|object| (&*object.type_id, object))
}

pub(super) fn call_type(item: &Object) -> &str {
    item.get("CallType").and_then(Value::as_name).unwrap_or("")
}

pub(super) fn deeper(depth: usize) -> Res<usize> {
    if depth >= MAX_NODE_DEPTH {
        return stop(format!(
            "the network is nested more than {MAX_NODE_DEPTH} levels deep"
        ));
    }
    Ok(depth + 1)
}

/// One leg of a parallel: a single node stays itself.
pub(super) fn leg(mut nodes: Vec<Node>) -> Node {
    if nodes.len() == 1 {
        nodes.remove(0)
    } else {
        Node::Series(nodes)
    }
}

/// What an operand object says.
pub(super) struct Parts<'o> {
    pub text: &'o str,
    pub flags: i64,
    /// The operand is marked boolean, or its recorded type is `BOOL`.
    pub boolean: bool,
}

pub(super) fn operand(object: &Object) -> Res<Parts<'_>> {
    if &*object.type_id != OPERAND {
        return stop("an operand is of a type this reader does not know");
    }
    known_fields(
        object,
        "an operand",
        &[
            "Address",
            "Boolean",
            "Comment",
            "Flags",
            "Id",
            "IsCoil",
            "IsInstance",
            "LValue",
            "Operand",
            "SymbolComment",
            "Type",
        ],
    )?;
    let boolean = object.flag("Boolean") == Some(true)
        || object
            .text("Type")
            .is_some_and(|t| t.eq_ignore_ascii_case("BOOL"));
    Ok(Parts {
        text: object.text("Operand").unwrap_or(""),
        flags: flags(object, "an operand")?,
        boolean,
    })
}

/// The operand inside an operand item, and whether the item is marked as a
/// contact (`None` in files written before the editor recorded that).
pub(super) fn tree_operand(item: &Object) -> Res<(Parts<'_>, Option<bool>)> {
    known_fields(item, "an operand item", &["Id", "IsContact", "Operand"])?;
    match item.object("Operand") {
        Some(inner) => Ok((operand(inner)?, item.flag("IsContact"))),
        None => stop("an operand item is empty"),
    }
}

/// Whether an operand's flag value says it is negated: 0 plain, 1 negated.
pub(super) fn negated(parts: &Parts<'_>, what: &str) -> Res<bool> {
    match parts.flags {
        0 => Ok(false),
        1 => Ok(true),
        other => stop(format!(
            "{what} has flag value {other}, which this reader does not know"
        )),
    }
}

pub(super) fn open_pin(item: &Object) -> Res<()> {
    known_fields(item, "an open pin", &["Id"])
}

/// The entries of the output list of an assignment or box; `None` for an
/// output nothing is connected to.
pub(super) fn outputs(owner: &Object) -> Res<Vec<Option<&Object>>> {
    let holder = match owner.get("OutputItems") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Object(holder)) if &*holder.type_id == OUTPUTS => holder,
        Some(_) => return stop("an output list is in a form this reader does not know"),
    };
    known_fields(holder, "an output list", &["OutputItems"])?;
    holder
        .list("OutputItems")
        .iter()
        .map(|entry| match entry {
            Value::Null => Ok(None),
            Value::Object(object) if &*object.type_id == OPERAND => Ok(Some(&**object)),
            _ => stop("an output is not an operand"),
        })
        .collect()
}

/// The pin names of a parameter list; an unnamed pin is `None`.
fn pin_names(owner: &Object, name: &str) -> Res<Vec<Option<String>>> {
    let list = match owner.get(name) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Object(list)) if &*list.type_id == PARAMETERS => list,
        Some(_) => return stop("a parameter list is in a form this reader does not know"),
    };
    known_fields(list, "a parameter list", &["Names", "Types"])?;
    Ok(list
        .list("Names")
        .iter()
        .map(|name| name.as_name().filter(|n| !n.is_empty()).map(str::to_string))
        .collect())
}

/// The name of pin number `index` (from 0): its own, or for a pin the file
/// leaves unnamed (the operands of an operator) the name the vendor's
/// PLCopen XML export writes, `In2` or `Out1`, counted from 1.
fn pin_name(names: &[Option<String>], index: usize, prefix: &str) -> String {
    names
        .get(index)
        .cloned()
        .flatten()
        .unwrap_or_else(|| format!("{prefix}{}", index + 1))
}

const BOX_FIELDS: &[&str] = &[
    "BoxType",
    "CallType",
    "ContainsExtensibleInputs",
    "EN",
    "ENO",
    "Flags",
    "Id",
    "InputFlags",
    "InputItems",
    "InputParam",
    "Instance",
    "IsBoxType",
    "OutputItems",
    "OutputParam",
    "ProvidesSTSnippet",
    "STSnippet",
];

/// The kinds of box drawn as a block. `None` (a box that holds structured
/// text) and anything not listed stay text.
const BLOCK_KINDS: &[&str] = &[
    "FunctionBlock",
    "Function",
    "Method",
    "Program",
    "Action",
    "Conversion",
    "And",
    "Or",
    "Xor",
    "Not",
    "Move",
    "Eq",
    "Ne",
    "Gt",
    "Ge",
    "Lt",
    "Le",
    "Add",
    "Sub",
    "Mul",
    "Div",
    "Mod",
    "Sel",
    "Mux",
    "Limit",
    "Min",
    "Max",
    "Abs",
    "Shl",
    "Shr",
    "Rol",
    "Ror",
    "Adr",
];

/// Newer files keep a flags object per input beside the box. All zero says
/// nothing; any other value keeps the network as text.
fn no_input_flags(item: &Object) -> Res<()> {
    match item.get("InputFlags") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::List(list)) => {
            for entry in list {
                if flag_number(entry, "a box input")? != 0 {
                    return stop(
                        "a box has a non-zero input flag, which this reader does not know",
                    );
                }
            }
            Ok(())
        }
        Some(_) => stop("a box has input flags in a form this reader does not know"),
    }
}

/// The instance name of a box, when it has one.
fn instance(item: &Object) -> Res<Option<&str>> {
    let Some(instance) = item.object("Instance") else {
        return Ok(None);
    };
    let parts = operand(instance)?;
    if parts.flags != 0 {
        return stop("a box instance has a non-zero flag value");
    }
    Ok(Some(parts.text).filter(|text| !text.is_empty()))
}

/// True when the box is the plain two-or-more-input gate called `name`
/// (`AND` or `OR`): no instance, no output written to a variable, no
/// `EN`, no flags.
pub(super) fn is_gate(item: &Object, name: &str) -> Res<bool> {
    if !call_type(item).eq_ignore_ascii_case(name) {
        return Ok(false);
    }
    known_fields(item, "a box", BOX_FIELDS)?;
    no_input_flags(item)?;
    let plain = flags(item, "a box")? == 0
        && item.flag("IsBoxType") != Some(true)
        && item.flag("EN") != Some(true)
        && item.flag("ENO") != Some(true)
        && item
            .text("BoxType")
            .is_some_and(|box_type| box_type.eq_ignore_ascii_case(name))
        && instance(item)?.is_none()
        && outputs(item)?.iter().all(Option::is_none);
    if plain {
        Ok(true)
    } else {
        stop(format!(
            "an {} in a form this reader does not know",
            name.to_ascii_uppercase()
        ))
    }
}

/// A row of elements left to right. `from` is the stored result the row
/// starts from, when it does not start at the rail.
#[derive(Default)]
pub(super) struct Line {
    pub from: Option<i64>,
    pub nodes: Vec<Node>,
}

/// What stands on one input of a box.
pub(super) enum Feed {
    /// Nothing.
    Open,
    /// A variable or literal written at the pin.
    Text { text: String, negated: bool },
    /// The row the box sits on comes in here.
    Main(Line),
    /// A sub-rung wired into the pin.
    Side(Node),
}

/// A box as a block with its pins. `feeds` has one entry per stored input.
/// When `continues`, the row goes on from the first output.
///
/// The kind of call (function block, function, method, operator) does not
/// change the drawing: the block is named by `BoxType` and its pins are the
/// stored ones.
pub(super) fn block(item: &Object, feeds: Vec<Feed>, continues: bool) -> Res<Line> {
    known_fields(item, "a box", BOX_FIELDS)?;
    if flags(item, "a box")? != 0 {
        return stop("a box has a non-zero flag value, which this reader does not know");
    }
    no_input_flags(item)?;
    if !matches!(item.get("STSnippet"), None | Some(Value::Null))
        && item.text("STSnippet") != Some("")
    {
        return stop("a box has STSnippet content, which this reader does not know");
    }
    let box_type = item.text("BoxType").unwrap_or("");
    if box_type.is_empty() {
        return stop("a box has no type");
    }
    let call = call_type(item);
    let instance = instance(item)?;
    // A function block call has an instance, a method call may, nothing else does.
    let instance_fits = match call {
        "FunctionBlock" => instance.is_some(),
        "Method" => true,
        _ => instance.is_none(),
    };
    if !BLOCK_KINDS.contains(&call) || !instance_fits {
        return stop(format!(
            "a box of the kind {} ({}) in a form this reader does not draw",
            shown(call),
            shown(box_type)
        ));
    }
    let input_names = pin_names(item, "InputParam")?;
    if item.flag("EN") == Some(true)
        && input_names.first().cloned().flatten().as_deref() != Some("EN")
    {
        return stop("a box with an EN pin whose first input is not named EN");
    }
    let mut instruction = Instruction::new(box_type).with_role(Role::Block);
    instruction.instance = instance.map(str::to_string);
    let mut line = Line::default();
    for (index, feed) in feeds.into_iter().enumerate() {
        let name = pin_name(&input_names, index, "In");
        let mut pin = Operand {
            pin: Some(name.clone()),
            direction: Direction::Input,
            ..Operand::default()
        };
        match feed {
            Feed::Open => {}
            Feed::Text { text, negated } => {
                pin.negated = negated;
                if !text.is_empty() {
                    pin.value = OperandValue::Text(text);
                }
            }
            Feed::Main(row) => {
                if instruction.attrs.contains_key("power_in") {
                    return stop("a box sits on two rows at once");
                }
                line = row;
                instruction.attrs.insert("power_in".to_string(), name);
            }
            Feed::Side(node) => pin.value = OperandValue::Power(Box::new(node)),
        }
        instruction.operands.push(pin);
    }
    let output_names = pin_names(item, "OutputParam")?;
    let outputs = outputs(item)?;
    if continues && outputs.is_empty() && instance.is_some() {
        return stop("the rung continues after a box that has no output");
    }
    for (index, output) in outputs.into_iter().enumerate() {
        let name = pin_name(&output_names, index, "Out");
        let mut pin = Operand {
            pin: Some(name.clone()),
            direction: Direction::Output,
            ..Operand::default()
        };
        if let Some(object) = output {
            let parts = operand(object)?;
            if parts.flags != 0 {
                return stop(format!(
                    "a box output has flag value {}, which this reader does not know",
                    parts.flags
                ));
            }
            if !parts.text.is_empty() {
                if index == 0 && continues {
                    return stop("the output the rung leaves a box by is also assigned, which this reader does not draw");
                }
                pin.value = OperandValue::Text(parts.text.to_string());
            }
        }
        if index == 0 && continues {
            instruction.attrs.insert("power_out".to_string(), name);
        }
        instruction.operands.push(pin);
    }
    line.nodes.push(instruction.into());
    Ok(line)
}

/// A stored intermediate result: its number, and what it stores. An item
/// without an input stands where the result is used.
pub(super) fn stored(item: &Object) -> Res<(i64, Option<&Value>)> {
    known_fields(item, "a stored result", &["Id", "Input", "VarId"])?;
    let Some(number) = item.get("VarId").and_then(Value::as_i64) else {
        return stop("a stored result has no number");
    };
    Ok((number, item.get("Input").filter(|input| !input.is_null())))
}

/// One item of a network: the row it draws, and the stored result the row
/// ends in when the item stores one.
pub(super) struct Part {
    pub defines: Option<i64>,
    pub line: Line,
}

/// Joins the items of a network into one rung. A row that starts from a
/// stored result is drawn after the row that stores it; several rows from
/// one result leave it side by side. Rows that start from nothing are one
/// circuit each: a ladder network has one, a function block diagram may
/// have several (`separate_rows`), drawn one under another.
pub(super) fn assemble(mut parts: Vec<Part>, separate_rows: bool) -> Res<Node> {
    if parts.iter().filter(|part| part.defines.is_some()).count() > MAX_STORED {
        return stop(format!(
            "the network stores more than {MAX_STORED} intermediate results"
        ));
    }
    let mut roots = Vec::new();
    let mut users: Vec<Vec<usize>> = vec![Vec::new(); parts.len()];
    let mut stored_by: HashMap<i64, usize> = HashMap::new();
    for (index, part) in parts.iter().enumerate() {
        match part.line.from.map(|number| stored_by.get(&number)) {
            None => roots.push(index),
            Some(Some(source)) => users
                .get_mut(*source)
                .into_iter()
                .for_each(|list| list.push(index)),
            Some(None) => return stop("a stored result is used before it is stored"),
        }
        if let Some(number) = part.defines {
            if stored_by.insert(number, index).is_some() {
                return stop("a stored result is stored twice");
            }
        }
    }
    match roots.as_slice() {
        [] if parts.is_empty() => Ok(Node::wire()),
        [root] => Ok(Node::Series(row(*root, &mut parts, &users)?)),
        [_, ..] if separate_rows => {
            let mut rows = Vec::with_capacity(roots.len());
            for root in &roots {
                rows.push(leg(row(*root, &mut parts, &users)?));
            }
            Ok(Node::Parallel(rows))
        }
        _ => stop("the items of the network do not join into one rung"),
    }
}

/// The row of part `index` followed by the rows that start from what it
/// stores. Recursion is bounded by `MAX_STORED`: every level is one stored
/// result further along.
fn row(index: usize, parts: &mut [Part], users: &[Vec<usize>]) -> Res<Vec<Node>> {
    let Some(part) = parts.get_mut(index) else {
        return Ok(Vec::new());
    };
    let mut nodes = std::mem::take(&mut part.line.nodes);
    let stores = part.defines.is_some();
    match users.get(index).map_or(&[][..], Vec::as_slice) {
        [] if stores => return stop("the network stores an intermediate result nothing uses"),
        [] => {}
        [only] => nodes.extend(row(*only, parts, users)?),
        several => {
            let mut legs = Vec::with_capacity(several.len());
            for user in several {
                let nodes = row(*user, parts, users)?;
                if nodes.is_empty() {
                    return stop("a stored result is used by an empty row");
                }
                legs.push(leg(nodes));
            }
            nodes.push(Node::Parallel(legs));
        }
    }
    Ok(nodes)
}
