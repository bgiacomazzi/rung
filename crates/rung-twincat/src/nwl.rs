//! The classic network editor of TwinCAT 3 (`<NWL>`), shared by ladder, FBD
//! and IL. It stores one expression tree per network, not a wire graph.
//!
//! There is no vendor documentation of this layout. A network is turned into
//! a rung only when it uses nothing but the shapes this module accepts; any
//! field, type or flag outside them keeps that network as normalised text
//! with a diagnostic. In particular, how classic ladder stores parallel
//! branches, set and reset coils, edge contacts and negated coils is not
//! known, so none of those is ever produced here.

use crate::archive::{self, elements, field, scalar, tag, text_of};
use crate::note::{non_empty, Converted, Note, Stop};
use rung_model::{
    Direction, Edge, Instruction, Latch, Node, OpaqueBlock, Operand, OperandValue, Role,
    RoutineBody, Rung, RungContent, MAX_NODE_DEPTH,
};
use rung_safe::xml::roxmltree;

type Xml<'a, 'i> = roxmltree::Node<'a, 'i>;
type Res<T> = Result<T, Stop>;

/// Converts an `<NWL>` element.
pub(crate) fn convert(nwl: Xml<'_, '_>) -> Converted {
    match convert_list(nwl) {
        Ok(converted) => converted,
        Err(stop) => Converted {
            body: RoutineBody::Opaque(OpaqueBlock::new("NWL", stop.reason(), &archive::stable_dump(nwl))),
            description: None,
            notes: vec![Note::warning(
                "opaque-network-list",
                None,
                format!(
                    "This classic network list is kept as text and not drawn: {}. \
                     The text leaves out generated ids; it may still differ between two saves of unchanged logic.",
                    stop.message()
                ),
            )],
        },
    }
}

fn root_object<'a, 'i>(nwl: Xml<'a, 'i>) -> Option<Xml<'a, 'i>> {
    let data = archive::child(archive::child(nwl, "XmlArchive")?, "Data")?;
    let found = elements(data).find(|o| o.attribute("t") == Some("NWLImplementationObject"));
    found
}

/// The view the editor opens the network list in (`Ld` for ladder).
pub(crate) fn view_mode(nwl: Xml<'_, '_>) -> Option<String> {
    let value = field(root_object(nwl)?, "DefaultViewMode")?;
    Some(scalar(&text_of(value)).to_string())
}

fn convert_list(nwl: Xml<'_, '_>) -> Res<Converted> {
    let root = root_object(nwl).ok_or_else(|| {
        Stop::unknown("no NWLImplementationObject was found (the content may be stored as Base64)")
    })?;
    known_fields(
        root,
        "the network list",
        &[
            "NetworkListComment",
            "DefaultViewMode",
            "NetworkList",
            "BranchCounter",
            "ValidIds",
        ],
    )?;
    let view = view_mode(nwl).unwrap_or_default();
    if view != "Ld" {
        return Err(Stop::unknown(format!(
            "its view mode is {}, and only the ladder view (\"Ld\") is read",
            shown(&view)
        )));
    }
    let networks =
        field(root, "NetworkList").ok_or_else(|| Stop::unknown("it has no NetworkList"))?;
    let mut converted = Converted {
        description: field(root, "NetworkListComment").and_then(|v| non_empty(scalar(&text_of(v)))),
        ..Converted::default()
    };
    let mut rungs = Vec::new();
    for (index, network) in elements(networks).enumerate() {
        let number = u32::try_from(index).unwrap_or(u32::MAX).saturating_add(1);
        rungs.push(convert_network(network, number, &mut converted.notes));
    }
    if rungs
        .iter()
        .any(|r| matches!(r.content, RungContent::Ladder(_)))
    {
        converted.notes.push(Note::warning(
            "classic-ladder-best-effort",
            None,
            "Classic network-editor ladder is read best-effort. \
             Contacts, negated contacts, coils and boxes are drawn; a network that uses anything else is kept as text.",
        ));
    }
    converted.body = RoutineBody::Rungs(rungs);
    Ok(converted)
}

fn convert_network(network: Xml<'_, '_>, number: u32, notes: &mut Vec<Note>) -> Rung {
    let text_field = |name: &str| field(network, name).and_then(|v| non_empty(scalar(&text_of(v))));
    let mut rung = Rung {
        number,
        title: text_field("Title"),
        comment: text_field("Comment"),
        ..Rung::default()
    };
    let result = network_tree(network).and_then(|tree| {
        if tree.depth() > MAX_NODE_DEPTH {
            Err(Stop::unknown(format!(
                "boxes are nested more than {MAX_NODE_DEPTH} levels deep"
            )))
        } else {
            Ok(tree)
        }
    });
    match result {
        Ok(tree) => {
            rung.label = text_field("Label");
            rung.content = RungContent::Ladder(tree);
        }
        Err(stop) => {
            rung.content = RungContent::Opaque(OpaqueBlock::new(
                "NWL",
                stop.reason(),
                &archive::stable_dump(network),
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

/// A name from the file, shortened for a message.
fn shown(name: &str) -> String {
    let short: String = name.chars().take(40).collect();
    format!("\"{short}\"")
}

/// Fails unless every child of `object` is a field named in `allowed`.
fn known_fields(object: Xml<'_, '_>, what: &str, allowed: &[&str]) -> Res<()> {
    for inner in elements(object) {
        match inner.attribute("n") {
            Some(name) if allowed.contains(&name) => {}
            Some(name) => {
                return Err(Stop::unknown(format!(
                    "{what} has a field {} this reader does not know",
                    shown(name)
                )))
            }
            None => return Err(Stop::unknown(format!("{what} has an unnamed part"))),
        }
    }
    Ok(())
}

fn is_null(node: Xml<'_, '_>) -> bool {
    tag(node) == "n"
}

/// A `v` holding `true` or `false`; a missing or null field is `false`.
fn boolean(object: Xml<'_, '_>, name: &str) -> Res<bool> {
    let Some(value) = field(object, name) else {
        return Ok(false);
    };
    if is_null(value) {
        return Ok(false);
    }
    match text_of(value).trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(Stop::unknown(format!(
            "{name} is {}, not true or false",
            shown(other)
        ))),
    }
}

/// A field that must be absent, null or an empty list.
fn must_be_empty(object: Xml<'_, '_>, name: &str, what: &str) -> Res<()> {
    match field(object, name) {
        Some(value)
            if !is_null(value)
                && (elements(value).next().is_some() || !text_of(value).trim().is_empty()) =>
        {
            Err(Stop::unknown(format!(
                "{what} has {name} content, which this reader does not know"
            )))
        }
        _ => Ok(()),
    }
}

/// The integer in a `Flags` object (`Fixed` and `Extensible` are editor
/// hints and are not read).
fn flags(object: Xml<'_, '_>, what: &str) -> Res<i64> {
    let Some(flags) = field(object, "Flags") else {
        return Ok(0);
    };
    known_fields(flags, "a Flags object", &["Flags", "Fixed", "Extensible"])?;
    let Some(value) = field(flags, "Flags") else {
        return Ok(0);
    };
    text_of(value)
        .trim()
        .parse::<i64>()
        .map_err(|_| Stop::unknown(format!("{what} has a flag value that is not a number")))
}

fn network_tree(network: Xml<'_, '_>) -> Res<Node> {
    known_fields(
        network,
        "the network",
        &[
            "ILActive",
            "FBDValid",
            "ILValid",
            "ILLines",
            "Comment",
            "Title",
            "Label",
            "OutCommented",
            "NetworkItems",
            "Connectors",
            "Id",
        ],
    )?;
    if boolean(network, "OutCommented")? {
        return Err(Stop::unknown("the network is commented out"));
    }
    if boolean(network, "ILActive")? {
        return Err(Stop::unknown("the network is written as instruction list"));
    }
    must_be_empty(network, "ILLines", "the network")?;
    must_be_empty(network, "Connectors", "the network")?;
    let Some(items) = field(network, "NetworkItems") else {
        return Ok(Node::wire());
    };
    let mut list = elements(items);
    let Some(item) = list.next() else {
        return Ok(Node::wire());
    };
    if list.next().is_some() {
        return Err(Stop::unknown(
            "the network has more than one item, and this reader does not know how they connect",
        ));
    }
    let nodes = match item_type(item, items)? {
        "BoxTreeAssign" => assign(item)?,
        "BoxTreeBox" => boxed(item)?,
        other => {
            return Err(Stop::unknown(format!(
                "the network item is a {}",
                shown(other)
            )))
        }
    };
    Ok(Node::Series(nodes))
}

/// The archive type of a list item: its own `t`, else the list's `cet`.
fn item_type<'a>(item: Xml<'a, '_>, list: Xml<'a, '_>) -> Res<&'a str> {
    item.attribute("t")
        .or_else(|| list.attribute("cet"))
        .ok_or_else(|| Stop::unknown("an item does not say what type it is"))
}

/// What an archive `Operand` object says.
struct OperandParts {
    /// `None` when the operand text is null.
    text: Option<String>,
    boolean: bool,
    flags: i64,
}

fn operand(object: Xml<'_, '_>) -> Res<OperandParts> {
    known_fields(
        object,
        "an operand",
        &[
            "Operand",
            "Type",
            "Comment",
            "SymbolComment",
            "Address",
            "Flags",
            "LValue",
            "Boolean",
            "IsInstance",
            "Id",
        ],
    )?;
    let text = match field(object, "Operand") {
        Some(value) if !is_null(value) => Some(scalar(&text_of(value)).to_string()),
        _ => None,
    };
    Ok(OperandParts {
        text,
        boolean: boolean(object, "Boolean")?,
        flags: flags(object, "an operand")?,
    })
}

/// The `Operand` object inside a `BoxTreeOperand`.
fn tree_operand(item: Xml<'_, '_>) -> Res<OperandParts> {
    known_fields(item, "an operand item", &["Operand", "Id"])?;
    match field(item, "Operand") {
        Some(inner) if !is_null(inner) => operand(inner),
        _ => Err(Stop::unknown("an operand item is empty")),
    }
}

/// A boolean operand standing in the power path: a contact. Flag value 0 is
/// a plain contact and 1 a negated one; every other value stops the network.
fn contact(parts: &OperandParts) -> Res<Node> {
    let negated = match parts.flags {
        0 => false,
        1 => true,
        other => {
            return Err(Stop::unknown(format!(
                "a contact has flag value {other}, which this reader does not know"
            )))
        }
    };
    let text = parts.text.clone().unwrap_or_default();
    Ok(Instruction::contact(text, negated, Edge::None).into())
}

/// `expression -> output(s)`: in ladder, the condition and its coil or coils.
fn assign(item: Xml<'_, '_>) -> Res<Vec<Node>> {
    known_fields(
        item,
        "an assignment",
        &["OutputItems", "Flags", "RValue", "Id"],
    )?;
    if flags(item, "an assignment")? != 0 {
        return Err(Stop::unknown(
            "an assignment has a non-zero flag value, which this reader does not know",
        ));
    }
    let value = field(item, "RValue")
        .filter(|v| !is_null(*v))
        .ok_or_else(|| Stop::unknown("an assignment has no condition"))?;
    let mut nodes = match value.attribute("t") {
        Some("BoxTreeOperand") => {
            let parts = tree_operand(value)?;
            if !parts.boolean {
                return Err(Stop::unknown(
                    "an assignment of a value that is not boolean",
                ));
            }
            vec![contact(&parts)?]
        }
        Some("BoxTreeBox") => boxed(value)?,
        other => {
            return Err(Stop::unknown(format!(
                "an assignment's condition is a {}",
                shown(other.unwrap_or(""))
            )))
        }
    };
    let mut coils = Vec::new();
    for output in output_items(item)? {
        let parts = match output {
            Some(object) => operand(object)?,
            None => return Err(Stop::unknown("an assignment has an empty output")),
        };
        if !parts.boolean {
            return Err(Stop::unknown(
                "an assignment to a variable that is not boolean",
            ));
        }
        if parts.flags != 0 {
            return Err(Stop::unknown(format!(
                "a coil has flag value {}, which this reader does not know",
                parts.flags
            )));
        }
        coils.push(Node::from(Instruction::coil(
            parts.text.unwrap_or_default(),
            false,
            Latch::None,
            Edge::None,
        )));
    }
    match coils.len() {
        0 => return Err(Stop::unknown("an assignment has no output")),
        1 => nodes.extend(coils),
        _ => nodes.push(Node::Parallel(coils)),
    }
    Ok(nodes)
}

/// The entries of `OutputItems/OutputItems`; `None` for a null entry.
fn output_items<'a, 'i>(owner: Xml<'a, 'i>) -> Res<Vec<Option<Xml<'a, 'i>>>> {
    let Some(holder) = field(owner, "OutputItems").filter(|h| !is_null(*h)) else {
        return Ok(Vec::new());
    };
    known_fields(holder, "an output list", &["OutputItems"])?;
    let Some(list) = field(holder, "OutputItems") else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for entry in elements(list) {
        if is_null(entry) {
            out.push(None);
        } else if tag(entry) == "o"
            && matches!(
                entry.attribute("t").or(list.attribute("cet")),
                Some("Operand")
            )
        {
            out.push(Some(entry));
        } else {
            return Err(Stop::unknown("an output is not an operand"));
        }
    }
    Ok(out)
}

/// The names in a `ParamList`; an unnamed pin is `None`.
fn pin_names(owner: Xml<'_, '_>, name: &str) -> Res<Vec<Option<String>>> {
    let Some(params) = field(owner, name).filter(|p| !is_null(*p)) else {
        return Ok(Vec::new());
    };
    known_fields(params, "a parameter list", &["Names", "Types"])?;
    let Some(names) = field(params, "Names") else {
        return Ok(Vec::new());
    };
    Ok(elements(names)
        .map(|v| {
            if is_null(v) {
                None
            } else {
                non_empty(scalar(&text_of(v)))
            }
        })
        .collect())
}

/// A box: a call of a function block, function, method or operator.
///
/// Returns the nodes of the power path that ends in the box, left to right.
/// The first input is where the rung enters a box: a boolean operand there
/// is a contact before the box, a box there comes before this one, and the
/// pin itself is left empty, as the build-4026 ladder format does with the
/// same logic. The other inputs are data pins.
///
/// The XML loader caps nesting (128 levels), which bounds this recursion.
fn boxed(item: Xml<'_, '_>) -> Res<Vec<Node>> {
    known_fields(
        item,
        "a box",
        &[
            "BoxType",
            "Instance",
            "OutputItems",
            "Flags",
            "InputFlags",
            "InputItems",
            "InputParam",
            "OutputParam",
            "CallType",
            "EN",
            "ENO",
            "STSnippet",
            "ContainsExtensibleInputs",
            "ProvidesSTSnippet",
            "Id",
        ],
    )?;
    if flags(item, "a box")? != 0 {
        return Err(Stop::unknown(
            "a box has a non-zero flag value, which this reader does not know",
        ));
    }
    must_be_empty(item, "InputFlags", "a box")?;
    must_be_empty(item, "STSnippet", "a box")?;
    let box_type = field(item, "BoxType")
        .map(|v| scalar(&text_of(v)).to_string())
        .unwrap_or_default();
    if box_type.is_empty() {
        return Err(Stop::unknown("a box has no type"));
    }
    let call_type = field(item, "CallType")
        .map(|v| text_of(v).trim().to_string())
        .unwrap_or_default();
    let inputs: Vec<Xml<'_, '_>> = field(item, "InputItems")
        .map(|l| elements(l).collect())
        .unwrap_or_default();
    let input_list = field(item, "InputItems");
    let input_type = |input: Xml<'_, '_>| -> Res<String> {
        let list_type = input_list.and_then(|l| l.attribute("cet"));
        input
            .attribute("t")
            .or(list_type)
            .map(str::to_string)
            .ok_or_else(|| Stop::unknown("a box input does not say what type it is"))
    };

    match call_type.as_str() {
        "And" => {
            // Feeds EN pins and coils: the inputs in series.
            if !box_type.eq_ignore_ascii_case("AND") || !output_items(item)?.is_empty() {
                return Err(Stop::unknown("an AND box in a form this reader does not know"));
            }
            let mut nodes = Vec::new();
            for input in inputs {
                if is_null(input) {
                    return Err(Stop::unknown("an AND box has an unconnected input"));
                }
                match input_type(input)?.as_str() {
                    "BoxTreeOperand" => {
                        let parts = tree_operand(input)?;
                        if !parts.boolean {
                            return Err(Stop::unknown(
                                "an AND box has an input that is not boolean",
                            ));
                        }
                        nodes.push(contact(&parts)?);
                    }
                    "BoxTreeBox" => nodes.extend(boxed(input)?),
                    other => {
                        return Err(Stop::unknown(format!(
                            "a box input is a {}",
                            shown(other)
                        )))
                    }
                }
            }
            return Ok(nodes);
        }
        "Or" => return Err(Stop::unknown(
            "an OR box: this reader does not know how the classic editor stores parallel ladder branches",
        )),
        _ => {}
    }

    let mut instruction = Instruction::new(box_type).with_role(Role::Block);
    if let Some(instance) = field(item, "Instance").filter(|i| !is_null(*i)) {
        let parts = operand(instance)?;
        if parts.flags != 0 {
            return Err(Stop::unknown("a box instance has a non-zero flag value"));
        }
        instruction.instance = parts.text.as_deref().and_then(non_empty);
    }
    if boolean(item, "EN")? {
        instruction = instruction.with_attr("en", "true");
    }
    if boolean(item, "ENO")? {
        instruction = instruction.with_attr("eno", "true");
    }

    let mut nodes = Vec::new();
    let input_names = pin_names(item, "InputParam")?;
    for (index, input) in inputs.into_iter().enumerate() {
        let mut pin = Operand {
            pin: input_names.get(index).cloned().flatten(),
            direction: Direction::Input,
            ..Operand::default()
        };
        if !is_null(input) {
            match input_type(input)?.as_str() {
                "BoxTreeOperand" => {
                    let parts = tree_operand(input)?;
                    if index == 0 && parts.boolean {
                        nodes.push(contact(&parts)?);
                    } else if parts.flags != 0 {
                        return Err(Stop::unknown(format!(
                            "a box input has flag value {}, which this reader does not know",
                            parts.flags
                        )));
                    } else if let Some(text) = parts.text.as_deref().and_then(non_empty) {
                        pin.value = OperandValue::Text(text);
                    }
                }
                "BoxTreeBox" => {
                    let inner = boxed(input)?;
                    if index == 0 {
                        nodes.extend(inner);
                    } else {
                        pin.value = OperandValue::Power(Box::new(Node::Series(inner)));
                    }
                }
                other => return Err(Stop::unknown(format!("a box input is a {}", shown(other)))),
            }
        }
        instruction.operands.push(pin);
    }
    let output_names = pin_names(item, "OutputParam")?;
    for (index, output) in output_items(item)?.into_iter().enumerate() {
        let mut pin = Operand {
            pin: output_names.get(index).cloned().flatten(),
            direction: Direction::Output,
            ..Operand::default()
        };
        if let Some(object) = output {
            let parts = operand(object)?;
            if parts.flags != 0 {
                return Err(Stop::unknown(format!(
                    "a box output has flag value {}, which this reader does not know",
                    parts.flags
                )));
            }
            if let Some(text) = parts.text.as_deref().and_then(non_empty) {
                pin.value = OperandValue::Text(text);
            }
        }
        instruction.operands.push(pin);
    }
    nodes.push(instruction.into());
    Ok(nodes)
}
