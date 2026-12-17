//! A POU, action or transition `body` as a routine.
//!
//! Structured text and instruction list stay text. Ladder becomes rungs.
//! Function block diagrams and sequential function charts are kept as opaque
//! blocks with a normalised text form, and a diagnostic says so.

use crate::dom::{self, Ns, Xml};
use crate::ld::index::{vendor_data, CODESYS_DATA};
use crate::ld::{self, index, netlist};
use crate::outline;
use rung_model::{
    Diagnostic, Language, Location, OpaqueBlock, OpaqueReason, Routine, RoutineBody, RoutineKind,
};

/// Reads one `body` element into a routine called `name` inside `program`.
pub(crate) fn read(
    ns: Ns<'_>,
    body: Xml<'_, '_>,
    program: &str,
    name: &str,
    kind: RoutineKind,
    diagnostics: &mut Vec<Diagnostic>,
) -> Routine {
    let location = Location::routine(program, name);
    let mut routine = Routine {
        name: name.to_string(),
        kind,
        ..Routine::default()
    };
    let mut notes: Vec<String> = ns
        .child(body, "documentation")
        .and_then(dom::formatted_note)
        .into_iter()
        .collect();

    // The schema allows exactly one language element, then addData and
    // documentation. Vendor data on a body is reported with the rest of the
    // file's vendor data.
    let content = dom::elements(body)
        .find(|child| !ns.is(*child, "addData") && !ns.is(*child, "documentation"));
    // CODESYS keeps a continuous function chart as vendor data beside an
    // empty structured text element.
    if let Some(chart) = vendor_data(ns, body, &format!("{CODESYS_DATA}cfc")) {
        routine.language = Language::Other("CFC".to_string());
        routine.source_language = Some("CFC".to_string());
        let text = outline::of_element(chart);
        routine.body =
            RoutineBody::Opaque(OpaqueBlock::new("CFC", OpaqueReason::Unsupported, &text));
        diagnostics.push(Diagnostic::warning(
            "opaque-cfc",
            location,
            "Continuous function charts are not drawn. The routine is kept and compared as text.",
        ));
        return routine;
    }
    let Some(content) = content else {
        routine.language = Language::Other("unknown".to_string());
        diagnostics.push(Diagnostic::warning(
            "body-empty",
            location,
            "This routine has no body in any of the five standard languages. If the file keeps it as vendor data, Rung does not read it.",
        ));
        return routine;
    };
    let tag = dom::local_name(content);
    routine.source_language = Some(tag.to_string());
    let language = if ns.owns(content) { tag } else { "" };
    match language {
        "ST" | "IL" => {
            routine.language = if tag == "ST" {
                Language::StructuredText
            } else {
                Language::InstructionList
            };
            routine.body =
                RoutineBody::Text(rung_model::text::split_lines(&dom::formatted_text(content)));
        }
        "LD" => {
            routine.language = Language::Ladder;
            let ladder = ld::read(ns, content, &location, diagnostics);
            routine.body = ladder.body;
            notes.extend(ladder.floating_comments);
        }
        "FBD" => {
            routine.language = Language::FunctionBlock;
            let index = index::read(ns, content);
            let mut members = Vec::new();
            for element in &index.elements {
                match &element.kind {
                    index::Kind::Comment { text } => notes.extend(text.clone()),
                    _ => members.push(element.order),
                }
            }
            if !members.is_empty() {
                let text = if index.id_problem.is_some() {
                    outline::of_children(content)
                } else {
                    netlist::write(&index, &members, true)
                };
                routine.body =
                    RoutineBody::Opaque(OpaqueBlock::new("FBD", OpaqueReason::Unsupported, &text));
                diagnostics.push(Diagnostic::warning(
                    "opaque-fbd",
                    location,
                    "Function block diagrams are not drawn yet. The routine is kept and compared as text.",
                ));
            }
        }
        "SFC" => {
            routine.language = Language::SequentialChart;
            if dom::elements(content).next().is_some() {
                let text = outline::of_children(content);
                routine.body =
                    RoutineBody::Opaque(OpaqueBlock::new("SFC", OpaqueReason::Unsupported, &text));
                diagnostics.push(Diagnostic::warning(
                    "opaque-sfc",
                    location,
                    "Sequential function charts are not drawn yet. The routine is kept and compared as text; the text follows the order of elements in the file, so a re-export that reorders them shows as a change.",
                ));
            }
        }
        _ => {
            routine.language = Language::Other(tag.to_string());
            let text = outline::of_element(content);
            routine.body =
                RoutineBody::Opaque(OpaqueBlock::new(tag, OpaqueReason::Unrecognised, &text));
            diagnostics.push(Diagnostic::warning(
                "opaque-body",
                location,
                format!(
                    "This routine is written as \"{tag}\", which is not one of the five standard languages. It is kept and compared as text."
                ),
            ));
        }
    }
    if !notes.is_empty() {
        routine.description = Some(notes.join("\n\n"));
    }
    routine
}
