//! The network editor's lists: ladder, function block diagram and
//! instruction list are three views of one stored form, an expression tree
//! per network.
//!
//! A network is drawn only when every object, field and flag in it is one
//! this reader knows the meaning of. Anything else keeps that one network
//! as text, with a diagnostic that says which part stopped it.
//!
//! Every routine with a drawn network says the drawing is best-effort.

mod blocks;
mod ladder;
mod stored;

use crate::body::{Body, Note};
use crate::dump;
use crate::value::{Object, Value};
use crate::wire::Allowance;
use rung_model::{
    Language, Node, OpaqueBlock, OpaqueReason, RoutineBody, Rung, RungContent, MAX_NODE_DEPTH,
};
use stored::{known_fields, operand, stop, Res, Stop, NETWORK};

/// The view a network list opens in.
fn view(implementation: &Object) -> (&'static str, Language) {
    match implementation
        .get("DefaultViewMode")
        .and_then(Value::as_name)
    {
        Some("Ld") => ("LD", Language::Ladder),
        Some("Fbd") => ("FBD", Language::FunctionBlock),
        Some("Il") => ("IL", Language::InstructionList),
        _ => ("NWL", Language::Other("NWL".to_string())),
    }
}

fn text_field(object: &Object, name: &str) -> Option<String> {
    object
        .text(name)
        .map(|text| text.replace("\r\n", "\n"))
        .map(|text| text.trim_end().to_string())
        .filter(|t| !t.is_empty())
}

/// Reads the implementation object of the network editor.
pub(crate) fn read(implementation: &Object, allowance: &Allowance) -> Body {
    let (editor, language) = view(implementation);
    let mut notes = Vec::new();
    let mut rungs = Vec::new();
    let mut drawn = 0usize;
    for (index, network) in implementation.list("NetworkList").iter().enumerate() {
        let number = u32::try_from(index).unwrap_or(u32::MAX).saturating_add(1);
        let Some(network) = network
            .as_object()
            .filter(|object| &*object.type_id == NETWORK)
        else {
            rungs.push(Rung {
                number,
                content: RungContent::Opaque(OpaqueBlock::new(
                    editor,
                    OpaqueReason::Unrecognised,
                    "",
                )),
                ..Rung::default()
            });
            notes.push(Note::warning(
                "opaque-network",
                Some(number),
                "This entry of the network list is not a network.",
            ));
            continue;
        };
        let mut rung = Rung {
            number,
            title: text_field(network, "Title"),
            comment: text_field(network, "Comment"),
            ..Rung::default()
        };
        rung.label = text_field(network, "Label");
        // A network written as instruction list keeps its lines in any
        // view: one marked so, or one that holds lines and nothing else.
        let only_lines =
            !network.list("ILLines").is_empty() && network.list("NetworkItems").is_empty();
        if network.flag("ILActive") == Some(true) || only_lines {
            if let Ok(lines) = instruction_lines(network) {
                rung.content = RungContent::Text {
                    language: Language::InstructionList,
                    lines,
                };
                rungs.push(rung);
                continue;
            }
        }
        match drawing(network, &language) {
            Ok(tree) => {
                drawn += 1;
                rung.content = RungContent::Ladder(tree);
            }
            Err(Stop(message)) => {
                rung.content = RungContent::Opaque(OpaqueBlock::new(
                    editor,
                    OpaqueReason::Unsupported,
                    &dump::text(network, allowance),
                ));
                notes.push(Note::warning(
                    "opaque-network",
                    Some(number),
                    format!("This network is kept as text and not drawn: {message}."),
                ));
            }
        }
        rungs.push(rung);
    }
    if drawn > 0 {
        notes.push(best_effort(&language));
    }
    Body {
        language,
        editor: editor.to_string(),
        body: RoutineBody::Rungs(rungs),
        description: text_field(implementation, "NetworkListComment"),
        notes,
    }
}

fn best_effort(language: &Language) -> Note {
    if *language == Language::Ladder {
        Note::warning(
            "codesys-ladder-best-effort",
            None,
            "Ladder in a CODESYS project file is read best-effort. Contacts, coils, set and reset coils, \
             series, parallel branches and blocks are drawn; a network that uses anything else is kept as text.",
        )
    } else {
        Note::warning(
            "codesys-fbd-best-effort",
            None,
            "Function block diagrams in a CODESYS project file are read best-effort. Each network is drawn \
             as a row of blocks, left to right, with the blocks on other inputs wired into their pins; the editor's own layout is not stored. \
             A network that uses anything else is kept as text.",
        )
    }
}

/// The lines of a network written as instruction list: operator, operand
/// and the punctuation stored around them, in stored order.
fn instruction_lines(network: &Object) -> Res<Vec<String>> {
    let mut lines = Vec::new();
    for line in network.list("ILLines") {
        let Some(line) = line.as_object() else {
            return stop("an instruction list line is empty");
        };
        known_fields(
            line,
            "an instruction list line",
            &["Operator", "Prefix", "Operand", "Postfix", "Id"],
        )?;
        let operand = match line.object("Operand") {
            Some(object) => operand(object)?.text.to_string(),
            None => String::new(),
        };
        let parts = [
            line.text("Operator").unwrap_or(""),
            line.text("Prefix").unwrap_or(""),
            &operand,
        ];
        let mut text = parts
            .iter()
            .filter(|part| !part.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        text.push_str(line.text("Postfix").unwrap_or(""));
        lines.push(text);
    }
    if lines.is_empty() {
        return stop("the network has no instruction list lines");
    }
    Ok(lines)
}

/// The drawing of one network in the view its list opens in.
fn drawing(network: &Object, language: &Language) -> Res<Node> {
    known_fields(
        network,
        "the network",
        &[
            "Comment",
            "Connectors",
            "FBDValid",
            "ILActive",
            "ILLines",
            "ILValid",
            "Id",
            "Label",
            "NetworkItems",
            "OutCommented",
            "Title",
            "Collapsed",
        ],
    )?;
    if network.flag("OutCommented") == Some(true) {
        return stop("the network is commented out");
    }
    if network.flag("ILActive") == Some(true) || !network.list("ILLines").is_empty() {
        return stop("the network is written as instruction list");
    }
    if !network.list("Connectors").is_empty() {
        return stop("the network has connectors, which this reader does not know");
    }
    let items = network.list("NetworkItems");
    let tree = match language {
        Language::Ladder => ladder::rung(items)?,
        Language::FunctionBlock => blocks::diagram(items)?,
        _ => return stop("the network list opens in a view this reader does not draw"),
    };
    if tree.depth() > MAX_NODE_DEPTH {
        return stop(format!(
            "the network is nested more than {MAX_NODE_DEPTH} levels deep"
        ));
    }
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::stored::{
        ASSIGN, BOX, BRANCH, OPEN_PIN, OPERAND, POWER_IN, STORED_RESULT, TREE_OPERAND,
    };
    use super::*;
    use rung_model::RungContent;
    use std::sync::Arc;

    fn read(implementation: &Object) -> Body {
        super::read(implementation, &Allowance::new(u64::MAX))
    }

    const FLAGS: &str = "668066f2-6069-46b3-8962-8db8d13d7db2";
    const OUTPUTS: &str = "f40d3e09-c02c-4522-a88c-dac23558cfc4";
    const PARAMETERS: &str = "71496971-9e0c-4677-a832-b9583b571130";

    fn object(type_id: &str, fields: Vec<(&str, Value)>) -> Value {
        Value::Object(Box::new(Object {
            type_id: Arc::from(type_id),
            fields: fields
                .into_iter()
                .map(|(name, value)| (Arc::from(name), value))
                .collect(),
        }))
    }

    fn text(value: &str) -> Value {
        Value::Text(Arc::from(value))
    }

    fn named(value: &str) -> Value {
        Value::Named {
            of: Arc::from("{00000000-0000-0000-0000-000000000000}"),
            text: Arc::from(value),
        }
    }

    fn flag_object(number: i64) -> Value {
        object(
            FLAGS,
            vec![("Flags", Value::Int(number)), ("Fixed", Value::Bool(false))],
        )
    }

    fn variable(name: &str, kind: &str, number: i64) -> Value {
        object(
            OPERAND,
            vec![
                ("Operand", text(name)),
                ("Type", text(kind)),
                ("Flags", flag_object(number)),
            ],
        )
    }

    fn contact_item(name: &str, number: i64) -> Value {
        object(
            TREE_OPERAND,
            vec![
                ("Operand", variable(name, "BOOL", number)),
                ("IsContact", Value::Bool(true)),
            ],
        )
    }

    fn data(name: &str) -> Value {
        object(TREE_OPERAND, vec![("Operand", variable(name, "TIME", 0))])
    }

    fn output_list(outputs: Vec<Value>) -> Value {
        object(OUTPUTS, vec![("OutputItems", Value::List(outputs))])
    }

    fn assign_to(condition: Value, coils: Vec<Value>) -> Value {
        object(
            ASSIGN,
            vec![
                ("Flags", flag_object(0)),
                ("RValue", condition),
                ("OutputItems", output_list(coils)),
            ],
        )
    }

    fn names(list: &[&str]) -> Value {
        object(
            PARAMETERS,
            vec![(
                "Names",
                Value::List(list.iter().map(|name| text(name)).collect()),
            )],
        )
    }

    fn and(inputs: Vec<Value>) -> Value {
        object(
            BOX,
            vec![
                ("BoxType", text("AND")),
                ("CallType", named("And")),
                ("Flags", flag_object(0)),
                ("InputItems", Value::List(inputs)),
            ],
        )
    }

    fn branch_of(input: Value, trees: Vec<Value>) -> Value {
        object(
            BRANCH,
            vec![
                ("Input", input),
                ("Mode", named("Sequential")),
                ("Trees", Value::List(trees)),
            ],
        )
    }

    fn power_in() -> Value {
        object(
            POWER_IN,
            vec![("Flags", flag_object(0)), ("Input", Value::Null)],
        )
    }

    fn timer(first: Value) -> Value {
        object(
            BOX,
            vec![
                ("BoxType", text("TON")),
                ("CallType", named("FunctionBlock")),
                ("Instance", variable("T1", "TON", 0)),
                ("Flags", flag_object(0)),
                ("InputItems", Value::List(vec![first, data("T#5S")])),
                ("InputParam", names(&["IN", "PT"])),
                ("OutputParam", names(&["Q", "ET"])),
                (
                    "OutputItems",
                    output_list(vec![Value::Null, variable("", "", 0)]),
                ),
            ],
        )
    }

    fn network(items: Vec<Value>) -> Value {
        object(
            NETWORK,
            vec![
                ("Title", text("")),
                ("Comment", text("first")),
                ("NetworkItems", Value::List(items)),
            ],
        )
    }

    fn list(view: &str, networks: Vec<Value>) -> Object {
        match object(
            "25e509de-33d4-4447-93f8-c9e4ea381c8b",
            vec![
                ("DefaultViewMode", named(view)),
                ("NetworkList", Value::List(networks)),
            ],
        ) {
            Value::Object(object) => *object,
            _ => unreachable!(),
        }
    }

    fn lines(body: &Body) -> Vec<String> {
        match &body.body {
            RoutineBody::Rungs(rungs) => rungs.iter().map(Rung::canonical_line).collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn contacts_coils_and_latches() {
        let body = read(&list(
            "Ld",
            vec![
                network(vec![assign_to(
                    contact_item("start", 0),
                    vec![variable("run", "BOOL", 0)],
                )]),
                network(vec![assign_to(
                    and(vec![contact_item("a", 1), contact_item("b", 0)]),
                    vec![variable("x", "BOOL", 2), variable("y", "BOOL", 3)],
                )]),
            ],
        ));
        assert_eq!(body.language, Language::Ladder);
        assert_eq!(
            lines(&body),
            [
                "contact(start) coil(run)",
                "contact{negated=true}(a) contact(b) [coil{latch=set}(x),coil{latch=reset}(y)]"
            ]
        );
        let RoutineBody::Rungs(rungs) = &body.body else {
            panic!()
        };
        assert_eq!(rungs[0].comment.as_deref(), Some("first"));
        assert_eq!(
            body.notes.iter().map(|note| note.code).collect::<Vec<_>>(),
            ["codesys-ladder-best-effort"]
        );
    }

    #[test]
    fn branches_join_or_split() {
        // (a or b) in front of two coils side by side.
        let joined = branch_of(
            Value::Null,
            vec![contact_item("a", 0), contact_item("b", 0)],
        );
        let split = branch_of(
            joined,
            vec![
                assign_to(power_in(), vec![variable("x", "BOOL", 0)]),
                assign_to(contact_item("c", 0), vec![variable("y", "BOOL", 0)]),
            ],
        );
        let body = read(&list("Ld", vec![network(vec![split])]));
        assert_eq!(
            lines(&body),
            ["[contact(a),contact(b)] [coil(x),contact(c) coil(y)]"]
        );
    }

    #[test]
    fn a_function_block_sits_in_the_rung() {
        let body = read(&list(
            "Ld",
            vec![
                network(vec![assign_to(
                    timer(contact_item("go", 0)),
                    vec![variable("done", "BOOL", 0)],
                )]),
                network(vec![timer(power_in())]),
            ],
        ));
        assert_eq!(
            lines(&body),
            [
                "contact(go) TON@T1{power_in=IN,power_out=Q}(IN:=,PT:=T#5S,Q=>,ET=>) coil(done)",
                "TON@T1{power_in=IN}(IN:=,PT:=T#5S,Q=>,ET=>)",
            ]
        );
    }

    #[test]
    fn an_operator_with_en_names_its_unnamed_pins_by_position() {
        let mover = object(
            BOX,
            vec![
                ("BoxType", text("MOVE")),
                ("CallType", named("Move")),
                ("EN", Value::Bool(true)),
                ("ENO", Value::Bool(true)),
                ("IsBoxType", Value::Bool(true)),
                ("Flags", flag_object(0)),
                ("InputItems", Value::List(vec![power_in(), data("5")])),
                ("InputParam", names(&["EN"])),
                ("OutputParam", names(&["ENO", ""])),
                (
                    "OutputItems",
                    output_list(vec![Value::Null, variable("step", "INT", 0)]),
                ),
            ],
        );
        let row = and(vec![
            contact_item("go", 0),
            mover,
            object(OPEN_PIN, vec![("Id", Value::Int(4))]),
        ]);
        let body = read(&list("Ld", vec![network(vec![row])]));
        assert_eq!(
            lines(&body),
            ["contact(go) MOVE{power_in=EN}(EN:=,In2:=5,ENO=>,Out2=>step)"]
        );
    }

    fn kept(item: Value) -> String {
        let body = read(&list("Ld", vec![network(vec![item])]));
        let RoutineBody::Rungs(rungs) = &body.body else {
            panic!()
        };
        assert!(
            matches!(rungs[0].content, RungContent::Opaque(_)),
            "{:?}",
            rungs[0].content
        );
        assert_eq!(rungs[0].comment.as_deref(), Some("first"));
        body.notes
            .iter()
            .find(|note| note.code == "opaque-network")
            .map(|note| note.message.clone())
            .unwrap_or_default()
    }

    fn gate(name: &str, kind: &str, inputs: Vec<Value>) -> Value {
        object(
            BOX,
            vec![
                ("BoxType", text(name)),
                ("CallType", named(kind)),
                ("Flags", flag_object(0)),
                ("InputItems", Value::List(inputs)),
            ],
        )
    }

    fn or(inputs: Vec<Value>) -> Value {
        gate("OR", "Or", inputs)
    }

    fn stored(number: i64, input: Option<Value>) -> Value {
        let mut fields = vec![("VarId", Value::Int(number))];
        fields.extend(input.map(|input| ("Input", input)));
        object(STORED_RESULT, fields)
    }

    /// An operator with `EN` whose result is the rung going on.
    fn compare(first: Value, left: &str, right: &str) -> Value {
        object(
            BOX,
            vec![
                ("BoxType", text("EQ")),
                ("CallType", named("Eq")),
                ("EN", Value::Bool(true)),
                ("Flags", flag_object(0)),
                (
                    "InputItems",
                    Value::List(vec![first, data(left), data(right)]),
                ),
                ("InputParam", names(&["EN"])),
            ],
        )
    }

    #[test]
    fn an_or_box_is_a_parallel_branch() {
        let condition = and(vec![
            contact_item("stop", 1),
            or(vec![
                contact_item("start", 0),
                and(vec![contact_item("run", 0), contact_item("ok", 0)]),
            ]),
        ]);
        let body = read(&list(
            "Ld",
            vec![network(vec![assign_to(
                condition,
                vec![variable("run", "BOOL", 0)],
            )])],
        ));
        assert_eq!(
            lines(&body),
            ["contact{negated=true}(stop) [contact(start),contact(run) contact(ok)] coil(run)"]
        );
    }

    #[test]
    fn a_stored_result_splits_the_rung() {
        // step = 1 -> set a, and with ok -> reset b.
        let items = vec![
            stored(7, Some(compare(contact_item("on", 0), "step", "1"))),
            assign_to(stored(7, None), vec![variable("a", "BOOL", 2)]),
            assign_to(
                and(vec![stored(7, None), contact_item("ok", 0)]),
                vec![variable("b", "BOOL", 3)],
            ),
        ];
        let body = read(&list("Ld", vec![network(items)]));
        assert_eq!(
            lines(&body),
            ["contact(on) EQ{power_in=EN}(EN:=,In2:=step,In3:=1) [coil{latch=set}(a),contact(ok) coil{latch=reset}(b)]"]
        );
    }

    #[test]
    fn stored_results_chain_and_start_at_the_rail() {
        let items = vec![
            stored(1, Some(power_in())),
            stored(2, Some(and(vec![stored(1, None), contact_item("a", 0)]))),
            assign_to(stored(2, None), vec![variable("x", "BOOL", 0)]),
            assign_to(
                and(vec![stored(2, None), contact_item("b", 0)]),
                vec![variable("y", "BOOL", 0)],
            ),
            assign_to(
                and(vec![stored(1, None), contact_item("c", 0)]),
                vec![variable("z", "BOOL", 0)],
            ),
        ];
        let body = read(&list("Ld", vec![network(items)]));
        assert_eq!(
            lines(&body),
            ["[contact(a) [coil(x),contact(b) coil(y)],contact(c) coil(z)]"]
        );
    }

    #[test]
    fn a_stored_result_that_does_not_split_a_rung_stays_text() {
        let used_mid_rung = vec![
            stored(1, Some(contact_item("a", 0))),
            assign_to(
                and(vec![contact_item("b", 0), stored(1, None)]),
                vec![variable("x", "BOOL", 0)],
            ),
        ];
        assert!(kept_items(used_mid_rung).contains("middle of a rung"));
        let used_in_a_branch = vec![
            stored(1, Some(contact_item("a", 0))),
            assign_to(
                or(vec![stored(1, None), contact_item("b", 0)]),
                vec![variable("x", "BOOL", 0)],
            ),
        ];
        assert!(kept_items(used_in_a_branch).contains("middle of a rung"));
        let never_stored = vec![assign_to(stored(9, None), vec![variable("x", "BOOL", 0)])];
        assert!(kept_items(never_stored).contains("before it is stored"));
        let never_used = vec![stored(1, Some(contact_item("a", 0)))];
        assert!(kept_items(never_used).contains("nothing uses"));
        let twice = vec![
            stored(1, Some(contact_item("a", 0))),
            stored(1, Some(contact_item("b", 0))),
            assign_to(stored(1, None), vec![variable("x", "BOOL", 0)]),
        ];
        assert!(kept_items(twice).contains("stored twice"));
        let two_circuits = vec![
            assign_to(contact_item("a", 0), vec![variable("x", "BOOL", 0)]),
            assign_to(contact_item("b", 0), vec![variable("y", "BOOL", 0)]),
        ];
        assert!(kept_items(two_circuits).contains("do not join"));
    }

    #[test]
    fn calls_of_any_kind_are_blocks_and_a_box_feeds_a_pin() {
        let call = object(
            BOX,
            vec![
                ("BoxType", text("Scale")),
                ("CallType", named("Function")),
                ("EN", Value::Bool(true)),
                ("ENO", Value::Bool(true)),
                ("Flags", flag_object(0)),
                (
                    "InputItems",
                    Value::List(vec![
                        contact_item("go", 0),
                        gate("SUB", "Sub", vec![data("raw"), data("zero")]),
                        data("2"),
                    ]),
                ),
                ("InputParam", names(&["EN", "in", "gain"])),
                ("OutputParam", names(&["ENO", "Scale"])),
                (
                    "OutputItems",
                    output_list(vec![Value::Null, variable("out", "REAL", 0)]),
                ),
            ],
        );
        let body = read(&list("Ld", vec![network(vec![call])]));
        assert_eq!(lines(&body), ["contact(go) Scale{power_in=EN}(EN:=,in:=<SUB(In1:=raw,In2:=zero)>,gain:=2,ENO=>,Scale=>out)"]);
    }

    fn kept_items(items: Vec<Value>) -> String {
        let body = read(&list("Ld", vec![network(items)]));
        let RoutineBody::Rungs(rungs) = &body.body else {
            panic!()
        };
        assert!(
            matches!(rungs[0].content, RungContent::Opaque(_)),
            "{:?}",
            rungs[0].content
        );
        body.notes
            .iter()
            .find(|note| note.code == "opaque-network")
            .map(|note| note.message.clone())
            .unwrap_or_default()
    }

    #[test]
    fn what_is_not_known_stays_text_and_says_why() {
        assert!(kept(assign_to(
            contact_item("a", 16),
            vec![variable("x", "BOOL", 0)]
        ))
        .contains("flag value 16"));
        assert!(kept(assign_to(
            contact_item("a", 0),
            vec![variable("x", "BOOL", 4)]
        ))
        .contains("flag value 4"));
        assert!(kept(assign_to(
            contact_item("a", 0),
            vec![variable("n", "INT", 0)]
        ))
        .contains("not marked boolean"));
        let odd = object(
            ASSIGN,
            vec![
                ("Flags", flag_object(0)),
                ("RValue", contact_item("a", 0)),
                ("Surprise", Value::Int(1)),
            ],
        );
        assert!(kept(odd).contains("\"Surprise\""));
        let other_mode = object(
            BRANCH,
            vec![
                ("Input", Value::Null),
                ("Mode", named("BoxShortCircuit")),
                ("Trees", Value::List(vec![])),
            ],
        );
        assert!(kept(other_mode).contains("BoxShortCircuit"));
        // A box that holds structured text, an input flag beside the box,
        // an OR with a flag of its own.
        let execute = object(
            BOX,
            vec![
                ("BoxType", text("EXECUTE")),
                ("CallType", named("None")),
                ("STSnippet", text("a := 1;")),
            ],
        );
        assert!(kept(execute).contains("STSnippet"));
        let flagged_input = object(
            BOX,
            vec![
                ("BoxType", text("AND")),
                ("CallType", named("And")),
                (
                    "InputFlags",
                    Value::List(vec![flag_object(1), flag_object(0)]),
                ),
                (
                    "InputItems",
                    Value::List(vec![contact_item("a", 0), contact_item("b", 0)]),
                ),
            ],
        );
        assert!(
            kept(assign_to(flagged_input, vec![variable("x", "BOOL", 0)])).contains("input flag")
        );
        let mut flagged_or = or(vec![contact_item("a", 0), contact_item("b", 0)]);
        if let Value::Object(object) = &mut flagged_or {
            object.fields.retain(|(name, _)| &**name != "Flags");
            object.fields.push((Arc::from("Flags"), flag_object(1)));
        }
        assert!(
            kept(assign_to(flagged_or, vec![variable("x", "BOOL", 0)])).contains("OR in a form")
        );
        let commented = object(
            NETWORK,
            vec![
                ("OutCommented", Value::Bool(true)),
                ("NetworkItems", Value::List(vec![])),
            ],
        );
        let body = read(&list("Fbd", vec![commented]));
        assert!(body
            .notes
            .iter()
            .any(|note| note.message.contains("commented out")));
    }

    #[test]
    fn deep_nesting_stops_instead_of_recursing() {
        // The decoder never yields values nested deeper than its own cap,
        // so this is as deep as a stored network can be.
        let mut item = contact_item("a", 0);
        for _ in 0..100 {
            item = and(vec![item]);
        }
        assert!(kept(assign_to(item, vec![variable("x", "BOOL", 0)])).contains("levels deep"));
    }

    fn diagram(items: Vec<Value>) -> Vec<String> {
        lines(&read(&list("Fbd", vec![network(items)])))
    }

    #[test]
    fn a_diagram_is_a_row_of_blocks() {
        // x := (a AND NOT b) OR c, with the OR's second input a block of its own.
        let value = or(vec![
            and(vec![data("a"), contact_item("b", 1)]),
            gate("NOT", "Not", vec![data("c")]),
        ]);
        let body = read(&list(
            "Fbd",
            vec![network(vec![assign_to(
                value,
                vec![variable("x", "BOOL", 0)],
            )])],
        ));
        assert_eq!(body.language, Language::FunctionBlock);
        assert_eq!(
            lines(&body),
            ["AND(In1:=a,In2:=!b) OR{power_in=In1}(In1:=,In2:=<NOT(In1:=c)>,Out1=>x)"]
        );
        assert_eq!(
            body.notes.iter().map(|note| note.code).collect::<Vec<_>>(),
            ["codesys-fbd-best-effort"]
        );
    }

    #[test]
    fn diagram_outputs_go_to_pins_or_latches() {
        // A function block: Q to two variables, ET written at its own pin.
        assert_eq!(
            diagram(vec![assign_to(
                timer(data("go")),
                vec![variable("done", "BOOL", 0), variable("lamp", "BOOL", 0)]
            )]),
            ["TON@T1(IN:=go,PT:=T#5S,Q=>done,Q=>lamp,ET=>)"]
        );
        // Set and reset outputs are coils after the block.
        assert_eq!(
            diagram(vec![assign_to(
                and(vec![data("a"), data("b")]),
                vec![variable("x", "BOOL", 2), variable("y", "BOOL", 3)]
            )]),
            ["AND(In1:=a,In2:=b) [coil{latch=set}(x),coil{latch=reset}(y)]"]
        );
        // One variable straight to another.
        assert_eq!(
            diagram(vec![assign_to(
                contact_item("a", 1),
                vec![variable("x", "BOOL", 0)]
            )]),
            ["assign(:=!a,=>x)"]
        );
    }

    #[test]
    fn a_stored_variable_is_written_at_each_pin_and_rows_stand_apart() {
        let items = vec![
            stored(5, Some(data("word"))),
            assign_to(
                gate("WORD_TO_BYTE", "Conversion", vec![stored(5, None)]),
                vec![variable("low", "BYTE", 0)],
            ),
            assign_to(
                gate("SHR", "Shr", vec![stored(5, None), data("8")]),
                vec![variable("high", "WORD", 0)],
            ),
        ];
        assert_eq!(
            diagram(items),
            ["[WORD_TO_BYTE(In1:=word,Out1=>low),SHR(In1:=word,In2:=8,Out1=>high)]"]
        );
    }

    #[test]
    fn a_stored_block_output_feeds_the_rows_after_it() {
        let items = vec![
            stored(5, Some(gate("ADD", "Add", vec![data("a"), data("b")]))),
            assign_to(stored(5, None), vec![variable("sum", "INT", 0)]),
            assign_to(
                gate("GT", "Gt", vec![stored(5, None), data("9")]),
                vec![variable("big", "BOOL", 0)],
            ),
        ];
        assert_eq!(
            diagram(items),
            ["ADD(In1:=a,In2:=b) [assign(=>sum),GT{power_in=In1}(In1:=,In2:=9,Out1=>big)]"]
        );
        // Not by a first input: no row to draw it on.
        let items = vec![
            stored(5, Some(gate("ADD", "Add", vec![data("a"), data("b")]))),
            assign_to(stored(5, None), vec![variable("sum", "INT", 0)]),
            assign_to(
                gate("GT", "Gt", vec![data("9"), stored(5, None)]),
                vec![variable("small", "BOOL", 0)],
            ),
        ];
        let body = read(&list("Fbd", vec![network(items)]));
        assert!(body
            .notes
            .iter()
            .any(|note| note.message.contains("feeds several places")));
    }

    #[test]
    fn a_diagram_with_a_result_stored_twice_stays_text() {
        // Number 5 is a variable first and a block later: the pins that
        // name it cannot be told apart.
        let items = vec![
            stored(5, Some(data("a"))),
            assign_to(
                gate("GT", "Gt", vec![stored(5, None), data("1")]),
                vec![variable("x", "BOOL", 0)],
            ),
            stored(5, Some(gate("ADD", "Add", vec![data("b"), data("c")]))),
            assign_to(stored(5, None), vec![variable("y", "INT", 0)]),
        ];
        let body = read(&list("Fbd", vec![network(items)]));
        let RoutineBody::Rungs(rungs) = &body.body else {
            panic!()
        };
        assert!(
            matches!(rungs[0].content, RungContent::Opaque(_)),
            "{:?}",
            rungs[0].content
        );
        assert!(body
            .notes
            .iter()
            .any(|note| note.message.contains("stored twice")));
    }

    #[test]
    fn other_views_keep_each_network_as_text() {
        let body = read(&list(
            "Il",
            vec![network(vec![assign_to(
                contact_item("a", 0),
                vec![variable("x", "BOOL", 0)],
            )])],
        ));
        assert_eq!(body.language, Language::InstructionList);
        let RoutineBody::Rungs(rungs) = &body.body else {
            panic!()
        };
        let RungContent::Opaque(block) = &rungs[0].content else {
            panic!()
        };
        assert!(block.text.contains("Operand = a"));
        assert_eq!(
            body.notes.iter().map(|note| note.code).collect::<Vec<_>>(),
            ["opaque-network"]
        );
    }

    #[test]
    fn lines_without_a_tree_are_instruction_list_in_any_view() {
        let line = object(
            "6a53a656-0000-0000-0000-000000000000",
            vec![
                ("Operator", text("LD")),
                ("Operand", variable("a", "BOOL", 0)),
            ],
        );
        let network = object(
            NETWORK,
            vec![
                ("ILActive", Value::Bool(false)),
                ("ILLines", Value::List(vec![line])),
            ],
        );
        let body = read(&list("Fbd", vec![network]));
        let RoutineBody::Rungs(rungs) = &body.body else {
            panic!()
        };
        assert_eq!(
            rungs[0].content,
            RungContent::Text {
                language: Language::InstructionList,
                lines: vec!["LD a".to_string()]
            }
        );
    }

    #[test]
    fn instruction_list_lines_are_text() {
        let line = |operator: &str, name: &str| {
            object(
                "6a53a656-0000-0000-0000-000000000000",
                vec![
                    ("Operator", text(operator)),
                    ("Operand", variable(name, "BOOL", 0)),
                ],
            )
        };
        let network = object(
            NETWORK,
            vec![
                ("ILActive", Value::Bool(true)),
                (
                    "ILLines",
                    Value::List(vec![line("LD", "a"), line("ST", "b")]),
                ),
            ],
        );
        let body = read(&list("Il", vec![network]));
        let RoutineBody::Rungs(rungs) = &body.body else {
            panic!()
        };
        assert_eq!(
            rungs[0].content,
            RungContent::Text {
                language: Language::InstructionList,
                lines: vec!["LD a".to_string(), "ST b".to_string()]
            }
        );
    }
}
