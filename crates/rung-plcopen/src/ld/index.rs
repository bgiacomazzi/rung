//! Step 1 of the ladder conversion: read every object of an `LD` or `FBD`
//! body into a flat list, with its pins and the wires that end on them.
//!
//! Wires are stored on the consumer: a `connectionPointIn` lists the
//! `refLocalId` of every producer wired to it. Local ids are kept as text and
//! only ever compared, so an id that is not a number, is negative or does not
//! fit any integer type is simply an id nothing else refers to.

use crate::dom::{self, Ns, Xml};
use crate::types::is_true;
use rung_model::{Edge, Latch};
use std::collections::HashMap;

/// The 3S-Smart Software Solutions (CODESYS) prefix of `addData` names.
pub(crate) const CODESYS_DATA: &str = "http://www.3s-software.com/plcopenxml/";

/// One wire ending on a pin.
#[derive(Debug, Clone)]
pub(crate) struct Wire<'d> {
    /// `refLocalId`: the producer.
    pub from: &'d str,
    /// `formalParameter`: which output of the producer, when the file says.
    pub formal: Option<&'d str>,
}

/// `negated`, `edge` and `storage` as written on an element or pin.
#[derive(Debug, Clone, Default)]
pub(crate) struct Modifiers {
    pub negated: bool,
    pub edge: Edge,
    pub latch: Latch,
}

impl Modifiers {
    /// True when nothing is set.
    pub(crate) fn is_plain(&self) -> bool {
        !self.negated && self.edge == Edge::None && self.latch == Latch::None
    }

    /// `negated=true`, `edge=rising`, ... for the modifiers that are set.
    pub(crate) fn pairs(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        match self.edge {
            Edge::None => {}
            Edge::Rising => out.push(("edge", "rising")),
            Edge::Falling => out.push(("edge", "falling")),
        }
        if self.negated {
            out.push(("negated", "true"));
        }
        match self.latch {
            Latch::None => {}
            Latch::Set => out.push(("storage", "set")),
            Latch::Reset => out.push(("storage", "reset")),
        }
        out
    }
}

/// An input or in-out pin of a block.
#[derive(Debug, Clone)]
pub(crate) struct InPin<'d> {
    pub name: &'d str,
    pub modifiers: Modifiers,
    pub wires: Vec<Wire<'d>>,
    /// An expression written straight on the connection point instead of a wire.
    pub expression: Option<String>,
}

/// An output pin of a block.
#[derive(Debug, Clone)]
pub(crate) struct OutPin<'d> {
    pub name: &'d str,
    pub modifiers: Modifiers,
    /// CODESYS writes the variable an output is assigned to here.
    pub expression: Option<String>,
}

/// What an object is.
#[derive(Debug, Clone)]
pub(crate) enum Kind<'d> {
    LeftRail,
    RightRail,
    Contact {
        variable: String,
    },
    Coil {
        variable: String,
    },
    Block {
        type_name: &'d str,
        instance: Option<&'d str>,
        inputs: Vec<InPin<'d>>,
        in_outs: Vec<InPin<'d>>,
        outputs: Vec<OutPin<'d>>,
    },
    InVariable {
        expression: String,
    },
    OutVariable {
        expression: String,
    },
    InOutVariable {
        expression: String,
    },
    Label {
        label: &'d str,
    },
    Jump {
        label: &'d str,
    },
    Return,
    Comment {
        text: Option<String>,
    },
    /// The CODESYS marker that starts a network; carries the network title.
    NetworkTitle {
        title: Option<String>,
    },
    /// The CODESYS record that repeats a parallel branch's wiring.
    ParallelBranch {
        mode: Option<&'d str>,
    },
    /// Anything else: connectors, continuations, action blocks, unknown
    /// vendor elements. Kept as an outline, never interpreted.
    Other,
}

/// One object of the body.
#[derive(Debug, Clone)]
pub(crate) struct Element<'d, 'i> {
    pub node: Xml<'d, 'i>,
    /// Element name as the file writes it.
    pub tag: &'i str,
    /// `localId`, trimmed. `None` when the attribute is missing.
    pub id: Option<&'d str>,
    /// Position among the body's objects.
    pub order: usize,
    /// `position` as drawn, when it is a number; zero otherwise.
    pub x: i64,
    pub y: i64,
    pub modifiers: Modifiers,
    /// Wires ending on the element's own single input (contact, coil,
    /// variable, jump, return, right rail).
    pub wires: Vec<Wire<'d>>,
    /// An expression on the element's own input instead of a wire.
    pub input_expression: Option<String>,
    pub execution_order: Option<&'d str>,
    pub kind: Kind<'d>,
    /// Set when an attribute holds a value the schema does not allow; the
    /// element is then never interpreted.
    pub unreadable: Option<String>,
}

impl Element<'_, '_> {
    /// Every wire ending on this element, on any pin.
    pub(crate) fn all_wires(&self) -> impl Iterator<Item = &Wire<'_>> {
        let pins: &[InPin<'_>] = match &self.kind {
            Kind::Block { inputs, .. } => inputs,
            _ => &[],
        };
        let more: &[InPin<'_>] = match &self.kind {
            Kind::Block { in_outs, .. } => in_outs,
            _ => &[],
        };
        self.wires
            .iter()
            .chain(pins.iter().flat_map(|pin| pin.wires.iter()))
            .chain(more.iter().flat_map(|pin| pin.wires.iter()))
    }

    /// True for contacts, coils, blocks, jumps and returns: the things that
    /// sit on a rung's power path.
    pub(crate) fn is_power(&self) -> bool {
        matches!(
            self.kind,
            Kind::Contact { .. }
                | Kind::Coil { .. }
                | Kind::Block { .. }
                | Kind::Jump { .. }
                | Kind::Return
        )
    }

    /// True when the element has an output that power can leave through.
    pub(crate) fn has_power_output(&self) -> bool {
        matches!(
            self.kind,
            Kind::Contact { .. } | Kind::Coil { .. } | Kind::Block { .. }
        )
    }
}

/// Every object of a body, and the way from a local id to its object.
#[derive(Debug)]
pub(crate) struct Index<'d, 'i> {
    pub elements: Vec<Element<'d, 'i>>,
    pub by_id: HashMap<&'d str, usize>,
    /// Problems that make the ids unusable: a missing or repeated `localId`.
    pub id_problem: Option<String>,
}

impl<'d, 'i> Index<'d, 'i> {
    /// The object a wire comes from.
    pub(crate) fn producer(&self, wire: &Wire<'_>) -> Option<usize> {
        self.by_id.get(wire.from).copied()
    }
}

/// Reads every object under an `LD` or `FBD` element.
pub(crate) fn read<'d, 'i: 'd>(ns: Ns<'_>, body: Xml<'d, 'i>) -> Index<'d, 'i> {
    let mut elements = Vec::new();
    let mut by_id = HashMap::new();
    let mut id_problem = None;
    for (order, node) in dom::elements(body).enumerate() {
        let element = read_element(ns, node, order);
        match element.id {
            Some(id) => {
                if by_id.insert(id, order).is_some() && id_problem.is_none() {
                    id_problem = Some("two elements have the same local id".to_string());
                }
            }
            None => {
                if id_problem.is_none() {
                    id_problem = Some(format!("a {} element has no local id", element.tag));
                }
            }
        }
        elements.push(element);
    }
    Index {
        elements,
        by_id,
        id_problem,
    }
}

fn read_element<'d, 'i: 'd>(ns: Ns<'_>, node: Xml<'d, 'i>, order: usize) -> Element<'d, 'i> {
    let tag = dom::local_name(node);
    let mut unreadable = None;
    let modifiers = read_modifiers(node, "negated", "edge", "storage", &mut unreadable);
    let (x, y) = match ns.child(node, "position") {
        Some(position) => (coordinate(position, "x"), coordinate(position, "y")),
        None => (0, 0),
    };
    // A right power rail may have several connection points; every other
    // element has at most one.
    let mut wires = Vec::new();
    let mut input_expression = None;
    for point in node
        .children()
        .filter(|child| ns.is(*child, "connectionPointIn"))
    {
        let (more, expression) = read_point(ns, point);
        wires.extend(more);
        input_expression = input_expression.or(expression);
    }
    // The variable or expression of an element. White space around it is
    // how the file was indented, not part of the operand.
    let own_text = |name: &str| {
        ns.child(node, name)
            .map(|child| dom::text(child).trim().to_string())
            .unwrap_or_default()
    };
    let kind = if !ns.owns(node) {
        Kind::Other
    } else {
        match tag {
            "leftPowerRail" => Kind::LeftRail,
            "rightPowerRail" => Kind::RightRail,
            "contact" => Kind::Contact {
                variable: own_text("variable"),
            },
            "coil" => Kind::Coil {
                variable: own_text("variable"),
            },
            "block" => read_block(ns, node, &mut unreadable),
            "inVariable" => Kind::InVariable {
                expression: own_text("expression"),
            },
            "outVariable" => Kind::OutVariable {
                expression: own_text("expression"),
            },
            "inOutVariable" => {
                // Six modifiers (`negatedIn`, `edgeOut`, ...) instead of three.
                let input =
                    read_modifiers(node, "negatedIn", "edgeIn", "storageIn", &mut unreadable);
                let output =
                    read_modifiers(node, "negatedOut", "edgeOut", "storageOut", &mut unreadable);
                if !input.is_plain() || !output.is_plain() {
                    unreadable = Some("an in-out variable carries modifiers".to_string());
                }
                Kind::InOutVariable {
                    expression: own_text("expression"),
                }
            }
            "label" => Kind::Label {
                label: dom::attr(node, "label").unwrap_or(""),
            },
            "jump" => Kind::Jump {
                label: dom::attr(node, "label").unwrap_or(""),
            },
            "return" => Kind::Return,
            "comment" => Kind::Comment {
                text: ns.child(node, "content").and_then(dom::formatted_note),
            },
            "vendorElement" => read_vendor_element(ns, node),
            _ => Kind::Other,
        }
    };
    Element {
        node,
        tag,
        id: dom::attr(node, "localId").map(str::trim),
        order,
        x,
        y,
        modifiers,
        wires,
        input_expression,
        execution_order: dom::attr(node, "executionOrderId").filter(|v| !v.is_empty()),
        kind,
        unreadable,
    }
}

fn coordinate(position: Xml<'_, '_>, name: &str) -> i64 {
    // Positions are xsd:decimal. Only their order matters here, so a
    // fraction is cut off and anything that is not a number counts as zero.
    let text = dom::attr(position, name).unwrap_or("").trim();
    let whole = text.split('.').next().unwrap_or("");
    whole.parse::<i64>().unwrap_or(0)
}

fn read_modifiers(
    node: Xml<'_, '_>,
    negated: &str,
    edge: &str,
    storage: &str,
    unreadable: &mut Option<String>,
) -> Modifiers {
    let mut out = Modifiers::default();
    match dom::attr(node, negated).map(str::trim) {
        None | Some("false") | Some("0") => {}
        Some(value) if is_true(value) => out.negated = true,
        Some(value) => *unreadable = Some(format!("{negated}=\"{value}\" is not true or false")),
    }
    match dom::attr(node, edge).map(str::trim) {
        None | Some("none") => {}
        Some("rising") => out.edge = Edge::Rising,
        Some("falling") => out.edge = Edge::Falling,
        Some(value) => *unreadable = Some(format!("{edge}=\"{value}\" is not a known edge")),
    }
    match dom::attr(node, storage).map(str::trim) {
        None | Some("none") => {}
        Some("set") => out.latch = Latch::Set,
        Some("reset") => out.latch = Latch::Reset,
        Some(value) => {
            *unreadable = Some(format!("{storage}=\"{value}\" is not a known storage mode"))
        }
    }
    out
}

/// The wires of a `connectionPointIn`, or the expression written in their place.
fn read_point<'d, 'i: 'd>(ns: Ns<'_>, point: Xml<'d, 'i>) -> (Vec<Wire<'d>>, Option<String>) {
    let wires = point
        .children()
        .filter(|child| ns.is(*child, "connection"))
        .map(|connection| Wire {
            from: dom::attr(connection, "refLocalId").unwrap_or("").trim(),
            formal: dom::attr(connection, "formalParameter"),
        })
        .collect();
    (wires, ns.child(point, "expression").map(dom::text))
}

fn read_block<'d, 'i: 'd>(
    ns: Ns<'_>,
    node: Xml<'d, 'i>,
    unreadable: &mut Option<String>,
) -> Kind<'d> {
    let mut read_inputs = |list: &str| -> Vec<InPin<'d>> {
        let Some(list) = ns.child(node, list) else {
            return Vec::new();
        };
        list.children()
            .filter(|child| ns.is(*child, "variable"))
            .map(|variable| {
                let (wires, expression) = match ns.child(variable, "connectionPointIn") {
                    Some(point) => read_point(ns, point),
                    None => (Vec::new(), None),
                };
                InPin {
                    name: dom::attr(variable, "formalParameter").unwrap_or(""),
                    modifiers: read_modifiers(variable, "negated", "edge", "storage", unreadable),
                    wires,
                    expression,
                }
            })
            .collect()
    };
    let inputs = read_inputs("inputVariables");
    let in_outs = read_inputs("inOutVariables");
    let outputs = match ns.child(node, "outputVariables") {
        Some(list) => list
            .children()
            .filter(|child| ns.is(*child, "variable"))
            .map(|variable| OutPin {
                name: dom::attr(variable, "formalParameter").unwrap_or(""),
                modifiers: read_modifiers(variable, "negated", "edge", "storage", unreadable),
                expression: ns
                    .child(variable, "connectionPointOut")
                    .and_then(|point| ns.child(point, "expression"))
                    .map(dom::text),
            })
            .collect(),
        None => Vec::new(),
    };
    Kind::Block {
        type_name: dom::attr(node, "typeName").unwrap_or(""),
        instance: dom::attr(node, "instanceName").filter(|name| !name.is_empty()),
        inputs,
        in_outs,
        outputs,
    }
}

/// The content element of the `addData/data` entry called `name`.
pub(crate) fn vendor_data<'d, 'i: 'd>(
    ns: Ns<'_>,
    node: Xml<'d, 'i>,
    name: &str,
) -> Option<Xml<'d, 'i>> {
    let add_data = ns.child(node, "addData")?;
    let data = add_data
        .children()
        .find(|child| ns.is(*child, "data") && dom::attr(*child, "name") == Some(name))?;
    dom::elements(data).next()
}

/// Recognises the two CODESYS vendor elements this reader knows; everything
/// else stays [`Kind::Other`].
fn read_vendor_element<'d, 'i: 'd>(ns: Ns<'_>, node: Xml<'d, 'i>) -> Kind<'d> {
    let element_type = vendor_data(ns, node, &format!("{CODESYS_DATA}fbdelementtype"));
    if let Some(element_type) = element_type {
        if dom::local_name(element_type) == "ElementType"
            && dom::text(element_type).trim() == "networktitle"
        {
            let title = ns
                .child(node, "alternativeText")
                .and_then(dom::formatted_note);
            return Kind::NetworkTitle { title };
        }
    }
    if let Some(branch) = vendor_data(ns, node, &format!("{CODESYS_DATA}ldparallelbranch")) {
        if dom::local_name(branch) == "ParallelBranch" {
            return Kind::ParallelBranch {
                mode: dom::attr(branch, "mode"),
            };
        }
    }
    Kind::Other
}
