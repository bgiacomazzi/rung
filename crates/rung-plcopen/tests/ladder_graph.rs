//! From wiring graph to rung tree: modifiers, blocks, branches, and the
//! networks that are not series/parallel circuits.

mod support;

use rung_model::canonical;
use rung_model::{
    Edge, Instruction, Latch, Node, OpaqueReason, RoutineBody, RungContent, Severity,
};
use support::*;

fn single_rung(elements: &[String]) -> String {
    let project = read_str(&ladder(elements));
    let lines = rung_lines(&project, "P");
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines.into_iter().next().unwrap()
}

fn rung_fingerprint(elements: &[String]) -> String {
    let project = read_str(&ladder(elements));
    let rungs = routine(&project, "P", "P").rungs();
    assert_eq!(rungs.len(), 1);
    assert!(
        rungs[0].logic().is_some(),
        "expected ladder, got {}",
        rungs[0].canonical_line()
    );
    rungs[0].fingerprint().to_string()
}

#[test]
fn every_modifier_changes_the_rung_fingerprint() {
    let rung = |contact_attrs: &str, coil_attrs: &str| {
        rung_fingerprint(&[
            left_rail(1),
            contact_with(2, "a", &["1"], contact_attrs),
            coil_with(3, "b", &["2"], coil_attrs),
        ])
    };
    let plain = rung("", "");
    // Defaults written out are the same rung.
    assert_eq!(
        plain,
        rung(
            r#"negated="false" edge="none" storage="none""#,
            r#"negated="false" storage="none" edge="none""#
        )
    );
    let variants = [
        rung(r#"negated="true""#, ""),
        rung(r#"edge="rising""#, ""),
        rung(r#"edge="falling""#, ""),
        rung(r#"storage="set""#, ""),
        rung("", r#"negated="true""#),
        rung("", r#"storage="set""#),
        rung("", r#"storage="reset""#),
        rung("", r#"edge="rising""#),
        rung("", r#"edge="falling""#),
    ];
    for (i, variant) in variants.iter().enumerate() {
        assert_ne!(*variant, plain, "variant {i} equals the plain rung");
        for (j, other) in variants.iter().enumerate() {
            if i != j {
                assert_ne!(variant, other, "variants {i} and {j} are equal");
            }
        }
    }
}

#[test]
fn modifiers_reach_the_symbols_the_renderer_draws() {
    let project = read_str(&ladder(&[
        left_rail(1),
        contact_with(2, "a", &["1"], r#"negated="true" edge="falling""#),
        coil_with(3, "b", &["2"], r#"storage="reset""#),
    ]));
    let rung = &routine(&project, "P", "P").rungs()[0];
    let expected = Node::series(vec![
        Instruction::contact("a", true, Edge::Falling).into(),
        Instruction::coil("b", false, Latch::Reset, Edge::None).into(),
    ]);
    assert_eq!(rung.logic(), Some(&expected));
}

#[test]
fn block_details_change_the_rung_fingerprint() {
    let rung = |instance: &str, pin_attrs: &str, literal: &str, out: &str| {
        rung_fingerprint(&[
            left_rail(1),
            contact(2, "a", &["1"]),
            in_variable(3, literal),
            block(
                4,
                "TON",
                instance,
                &[("IN", &["2"], pin_attrs), ("PT", &["3"], "")],
                &["Q", "Q2"],
            ),
            coil(5, "b", &[out]),
        ])
    };
    let plain = rung("T1", "", "T#1s", "4.Q");
    assert_ne!(plain, rung("T2", "", "T#1s", "4.Q"), "instance");
    assert_ne!(
        plain,
        rung("T1", r#"negated="true""#, "T#1s", "4.Q"),
        "negated pin"
    );
    assert_ne!(
        plain,
        rung("T1", r#"edge="rising""#, "T#1s", "4.Q"),
        "edge on a pin"
    );
    assert_ne!(plain, rung("T1", "", "T#2s", "4.Q"), "operand");
    assert_ne!(
        plain,
        rung("T1", "", "T#1s", "4.Q2"),
        "which output drives the coil"
    );
    // No formal parameter means the first output that is not ENO: the same rung.
    assert_eq!(plain, rung("T1", "", "T#1s", "4"));
}

#[test]
fn the_default_output_skips_eno() {
    let line = single_rung(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        block(3, "MOVE", "", &[("EN", &["2"], "")], &["ENO", "OUT"]),
        coil(4, "b", &["3"]),
    ]);
    assert_eq!(
        line,
        "contact(a) MOVE{power_in=EN,power_out=OUT}(EN:=,ENO=>,OUT=>) coil(b)"
    );
}

#[test]
fn en_is_the_power_pin_even_when_it_is_not_first() {
    let line = single_rung(&[
        left_rail(1),
        contact(2, "go", &["1"]),
        contact(3, "x", &["1"]),
        block(
            4,
            "SEL",
            "",
            &[("G", &["3"], ""), ("EN", &["2"], "")],
            &["ENO"],
        ),
        coil(5, "done", &["4.ENO"]),
    ]);
    assert_eq!(
        line,
        "contact(go) SEL{power_in=EN,power_out=ENO}(G:=<contact(x)>,EN:=,ENO=>) coil(done)"
    );
}

#[test]
fn a_second_power_input_becomes_a_sub_rung_on_its_pin() {
    let line = single_rung(&[
        left_rail(1),
        contact(2, "set", &["1"]),
        contact(3, "r1", &["1"]),
        contact(4, "r2", &["3"]),
        block(
            5,
            "RS",
            "Latch",
            &[("S", &["2"], ""), ("R1", &["4"], r#"negated="true""#)],
            &["Q1"],
        ),
        coil(6, "q", &["5.Q1"]),
    ]);
    assert_eq!(
        line,
        "contact(set) RS@Latch{power_in=S,power_out=Q1}(S:=,R1:=!<contact(r1) contact(r2)>,Q1=>) coil(q)"
    );
}

#[test]
fn a_power_input_wired_straight_to_the_rail_is_a_plain_wire() {
    let line = single_rung(&[
        left_rail(1),
        contact(2, "set", &["1"]),
        block(
            3,
            "RS",
            "L",
            &[("S", &["2"], ""), ("R1", &["1"], "")],
            &["Q1"],
        ),
        coil(4, "q", &["3"]),
    ]);
    assert_eq!(
        line,
        "contact(set) RS@L{power_in=S,power_out=Q1}(S:=,R1:=<>,Q1=>) coil(q)"
    );
}

#[test]
fn variables_wired_to_block_pins_become_operands() {
    let line = single_rung(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        in_variable(3, "Speed_SP"),
        in_variable(4, "16#FF"),
        block(
            5,
            "LIMIT",
            "",
            &[
                ("EN", &["2"], ""),
                ("MN", &[], ""),
                ("IN", &["3"], ""),
                ("MX", &["4"], ""),
            ],
            &["ENO", "OUT"],
        ),
        out_variable(6, "Speed_Ref", &["5.OUT"]),
        out_variable(7, "Speed_Copy", &["5.OUT"]),
    ]);
    assert_eq!(
        line,
        "contact(a) LIMIT{power_in=EN}(EN:=,MN:=,IN:=Speed_SP,MX:=16#FF,ENO=>,OUT=>Speed_Ref,OUT=>Speed_Copy)"
    );
}

#[test]
fn jumps_and_returns_end_a_rung() {
    let project = read_str(&ladder(&[
        left_rail(1),
        contact(2, "skip", &["1"]),
        jump(3, "Done", &["2"]),
        left_rail(4),
        contact(5, "stop", &["4"]),
        return_(6, &["5"]),
        r#"<label localId="7" label="Done"><position x="0" y="0"/></label>"#.to_string(),
    ]));
    assert_eq!(
        rung_lines(&project, "P"),
        vec![
            "contact(skip) jump(Done)",
            "contact(stop) return()",
            "label Done"
        ]
    );
    assert!(project.diagnostics.is_empty());
}

#[test]
fn output_branches_and_series_coils() {
    // One net feeding a coil, and a contact that feeds a second coil.
    let line = single_rung(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        coil(3, "x", &["2"]),
        contact(4, "b", &["2"]),
        coil(5, "y", &["4"]),
        right_rail(6, &["3", "5"]),
    ]);
    assert_eq!(line, "contact(a) [coil(x),contact(b) coil(y)]");
}

#[test]
fn free_comments_become_the_routine_description() {
    let project = read_str(&ladder(&[
        r#"<comment localId="9" height="10" width="10"><position x="0" y="0"/><content><xhtml:p><![CDATA[Pump logic.]]></xhtml:p></content></comment>"#.to_string(),
        left_rail(1),
        contact(2, "a", &["1"]),
        coil(3, "b", &["2"]),
    ]));
    let routine = routine(&project, "P", "P");
    assert_eq!(routine.description.as_deref(), Some("Pump logic."));
    assert_eq!(routine.rungs().len(), 1);
    assert_eq!(routine.rungs()[0].comment, None);
}

fn opaque(elements: &[String]) -> (OpaqueReason, String, Vec<String>) {
    let project = read_str(&ladder(elements));
    let rungs = routine(&project, "P", "P").rungs();
    assert_eq!(rungs.len(), 1, "{:?}", rung_lines(&project, "P"));
    let RungContent::Opaque(block) = &rungs[0].content else {
        panic!("expected an opaque rung, got {}", rungs[0].canonical_line());
    };
    assert_eq!(block.kind, "Graph");
    assert_eq!(project.diagnostics.len(), 1, "{:?}", project.diagnostics);
    assert_eq!(project.diagnostics[0].severity, Severity::Warning);
    assert_eq!(project.diagnostics[0].location.rung, Some(1));
    (
        block.reason,
        block.text.clone(),
        codes(&project).into_iter().map(str::to_string).collect(),
    )
}

#[test]
fn a_bridge_is_kept_as_a_netlist_and_never_guessed() {
    // a feeds c and e; b and e feed d; c and d feed the coil.
    let (reason, text, codes) = opaque(&[
        left_rail(10),
        contact(11, "a", &["10"]),
        contact(12, "b", &["10"]),
        contact(13, "c", &["11"]),
        contact(14, "d", &["12", "15"]),
        contact(15, "e", &["11"]),
        coil(16, "x", &["13", "14"]),
    ]);
    assert_eq!(reason, OpaqueReason::NotSeriesParallel);
    assert_eq!(codes, vec!["not-series-parallel"]);
    assert_eq!(
        text,
        "n1 contact a <- rail\nn2 contact b <- rail\nn3 contact c <- n1\nn4 contact e <- n1\nn5 contact d <- n2, n4\nn6 coil x <- n3, n5"
    );
}

#[test]
fn the_netlist_does_not_depend_on_ids_or_positions() {
    let bridge = |base: u32, x: i32| {
        let id = |n: u32| (base + n * 3).to_string();
        let r = |n: u32| id(n);
        let at = |element: String| element.replace(r#"x="0""#, &format!(r#"x="{x}""#));
        ladder(&[
            at(left_rail(base)),
            at(contact(base + 3, "a", &[&r(0)])),
            at(contact(base + 6, "b", &[&r(0)])),
            at(contact(base + 9, "c", &[&r(1)])),
            at(contact(base + 12, "d", &[&r(2), &r(5)])),
            at(contact(base + 15, "e", &[&r(1)])),
            at(coil(base + 18, "x", &[&r(3), &r(4)])),
        ])
    };
    let (first, second) = (read_str(&bridge(10, 0)), read_str(&bridge(700, 55)));
    assert_eq!(first.fingerprint(), second.fingerprint());
    assert!(rung_lines(&first, "P")[0].starts_with("opaque Graph not-series-parallel"));
}

#[test]
fn a_cross_link_fails_the_shared_net_check() {
    // a feeds x; a and b both feed y. Tying a and b together would make b feed x.
    let (reason, _, codes) = opaque(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        contact(3, "b", &["1"]),
        contact(4, "x", &["2"]),
        contact(5, "y", &["2", "3"]),
        coil(6, "out", &["4", "5"]),
    ]);
    assert_eq!(reason, OpaqueReason::NotSeriesParallel);
    assert_eq!(codes, vec!["not-series-parallel"]);
}

#[test]
fn an_element_bridged_by_a_wire_is_not_guessed() {
    let (reason, text, _) = opaque(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        coil(3, "b", &["2", "1"]),
    ]);
    assert_eq!(reason, OpaqueReason::NotSeriesParallel);
    assert_eq!(text, "n1 contact a <- rail\nn2 coil b <- n1, rail");
}

#[test]
fn an_element_shared_by_the_rung_and_a_side_input_is_not_guessed() {
    let (reason, _, _) = opaque(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        contact(3, "b", &["2"]),
        block(
            4,
            "RS",
            "L",
            &[("S", &["3"], ""), ("R1", &["2"], "")],
            &["Q1"],
        ),
        coil(5, "q", &["4"]),
    ]);
    assert_eq!(reason, OpaqueReason::NotSeriesParallel);
}

#[test]
fn two_outputs_driving_the_rung_are_not_drawn_yet() {
    let (reason, text, codes) = opaque(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        block(3, "CTU", "C1", &[("CU", &["2"], "")], &["Q", "OVF"]),
        coil(4, "x", &["3.Q"]),
        coil(5, "y", &["3.OVF"]),
    ]);
    assert_eq!(reason, OpaqueReason::Unsupported);
    assert_eq!(codes, vec!["ladder-unsupported"]);
    assert_eq!(
        text,
        "n1 contact a <- rail\nn2 block CTU@C1\n  in CU <- n1\n  out Q\n  out OVF\nn3 coil x <- n2.\"Q\"\nn4 coil y <- n2.\"OVF\""
    );
}

#[test]
fn a_box_with_two_outputs_of_one_name_is_not_guessed() {
    let (reason, _, _) = opaque(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        block(3, "TON", "T1", &[("IN", &["2"], "")], &["Q", "Q"]),
        coil(4, "x", &["3.Q"]),
    ]);
    assert_eq!(reason, OpaqueReason::Unrecognised);
}

#[test]
fn function_block_wiring_inside_ladder_is_not_drawn_yet() {
    let (reason, _, codes) = opaque(&[
        in_variable(1, "a"),
        in_variable(2, "b"),
        block(
            3,
            "ADD",
            "",
            &[("IN1", &["1"], ""), ("IN2", &["2"], "")],
            &["OUT"],
        ),
        out_variable(4, "c", &["3.OUT"]),
    ]);
    assert_eq!(reason, OpaqueReason::Unsupported);
    assert_eq!(codes, vec!["ladder-unsupported"]);
}

#[test]
fn unknown_elements_and_values_are_not_interpreted() {
    let connector = r#"<connector localId="3" name="C1"><position x="0" y="0"/><connectionPointIn><connection refLocalId="2"/></connectionPointIn></connector>"#;
    let (reason, text, codes) =
        opaque(&[left_rail(1), contact(2, "a", &["1"]), connector.to_string()]);
    assert_eq!(reason, OpaqueReason::Unrecognised);
    assert_eq!(codes, vec!["ladder-unrecognised"]);
    assert_eq!(text, "n1 contact a <- rail\nconnector id=n2 name=\"C1\"\n  connectionPointIn\n    connection ref=n1");

    for attrs in [
        r#"negated="maybe""#,
        r#"edge="sideways""#,
        r#"storage="keep""#,
    ] {
        let (reason, text, _) = opaque(&[
            left_rail(1),
            contact_with(2, "a", &["1"], attrs),
            coil(3, "b", &["2"]),
        ]);
        assert_eq!(reason, OpaqueReason::Unrecognised, "{attrs}");
        assert!(text.contains(attrs), "{text}");
    }
}

#[test]
fn loose_ends_are_not_guessed() {
    // A contact wired to nothing on its input side.
    let (reason, _, _) = opaque(&[contact(2, "a", &[]), coil(3, "b", &["2"])]);
    assert_eq!(reason, OpaqueReason::Unrecognised);
    // A variable wired to nothing, sitting in a network through its consumer.
    let (reason, _, _) = opaque(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        out_variable(3, "x", &["2"]),
    ]);
    assert_eq!(reason, OpaqueReason::Unsupported);
    // A coil fed from a jump.
    let (reason, _, _) = opaque(&[left_rail(1), jump(2, "L", &["1"]), coil(3, "x", &["2"])]);
    assert_eq!(reason, OpaqueReason::Unrecognised);
}

#[test]
fn repeated_or_missing_ids_make_the_whole_body_opaque() {
    for elements in [
        vec![left_rail(1), contact(2, "a", &["1"]), coil(2, "b", &["2"])],
        vec![
            left_rail(1),
            contact(2, "a", &["1"]).replace(r#"localId="2""#, ""),
        ],
    ] {
        let project = read_str(&ladder(&elements));
        let routine = routine(&project, "P", "P");
        let RoutineBody::Opaque(block) = &routine.body else {
            panic!("expected an opaque body")
        };
        assert_eq!(block.kind, "LD");
        assert_eq!(block.reason, OpaqueReason::Unrecognised);
        assert!(block.text.contains("contact"));
        assert_eq!(codes(&project), vec!["ladder-unrecognised"]);
    }
}

#[test]
fn ids_are_compared_as_text_whatever_they_look_like() {
    let xml = ladder(&[left_rail(1), contact(2, "a", &["1"]), coil(3, "b", &["2"])])
        .replace(r#"localId="2""#, r#"localId=" 18446744073709551616 ""#)
        .replace(r#"refLocalId="2""#, r#"refLocalId="18446744073709551616""#)
        .replace(r#"localId="1""#, r#"localId="-1""#)
        .replace(r#"refLocalId="1""#, r#"refLocalId="-1""#);
    let project = read_str(&xml);
    assert_eq!(rung_lines(&project, "P"), vec!["contact(a) coil(b)"]);
}

// ---------------------------------------------------------------------------
// Property: any series/parallel tree, written as wiring, reads back as itself.

enum Shape {
    Contact(String),
    Series(Vec<Shape>),
    Parallel(Vec<Shape>),
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        // A small fixed generator: the test must be the same on every run.
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

fn random_series(random: &mut Random, depth: u32, names: &mut u32) -> Shape {
    let count = 1 + random.below(3);
    let mut children = Vec::new();
    for _ in 0..count {
        if depth > 0 && random.below(3) == 0 {
            children.push(random_parallel(random, depth - 1, names));
        } else {
            *names += 1;
            children.push(Shape::Contact(format!("c{names}")));
        }
    }
    // Two branches in a row are fine; a series of one is just its child.
    Shape::Series(children)
}

fn random_parallel(random: &mut Random, depth: u32, names: &mut u32) -> Shape {
    let count = 2 + random.below(2);
    Shape::Parallel(
        (0..count)
            .map(|_| random_series(random, depth, names))
            .collect(),
    )
}

/// Writes `shape` as elements fed by `inputs`; returns the ids of its outputs.
fn emit(shape: &Shape, inputs: &[u32], next_id: &mut u32, out: &mut Vec<String>) -> Vec<u32> {
    match shape {
        Shape::Contact(name) => {
            *next_id += 1;
            let refs: Vec<String> = inputs.iter().map(u32::to_string).collect();
            let refs: Vec<&str> = refs.iter().map(String::as_str).collect();
            out.push(contact(*next_id, name, &refs));
            vec![*next_id]
        }
        Shape::Series(children) => {
            let mut at = inputs.to_vec();
            for child in children {
                at = emit(child, &at, next_id, out);
            }
            at
        }
        Shape::Parallel(legs) => legs
            .iter()
            .flat_map(|leg| emit(leg, inputs, next_id, out))
            .collect(),
    }
}

fn expected(shape: &Shape) -> Node {
    match shape {
        Shape::Contact(name) => Instruction::contact(name.clone(), false, Edge::None).into(),
        Shape::Series(children) => Node::series(children.iter().map(expected).collect()),
        Shape::Parallel(legs) => {
            // A branch whose leg is nothing but another branch is, as wiring,
            // one branch with more legs: the wires cannot tell them apart.
            let mut flat = Vec::new();
            for leg in legs {
                match expected(leg).normalized() {
                    Node::Parallel(inner) => flat.extend(inner),
                    other => flat.push(other),
                }
            }
            Node::parallel(flat)
        }
    }
}

#[test]
fn any_series_parallel_tree_reads_back_as_itself() {
    let mut random = Random(20261130);
    for case in 0..300 {
        let mut names = 0;
        let shape = random_series(&mut random, 4, &mut names);
        let mut elements = vec![left_rail(1)];
        let mut next_id = 1;
        let ends = emit(&shape, &[1], &mut next_id, &mut elements);
        let refs: Vec<String> = ends.iter().map(u32::to_string).collect();
        let refs: Vec<&str> = refs.iter().map(String::as_str).collect();
        elements.push(coil(next_id + 1, "out", &refs));

        let want = Node::series(vec![
            expected(&shape),
            Instruction::coil("out", false, Latch::None, Edge::None).into(),
        ]);
        let project = read_str(&ladder(&elements));
        assert!(
            project.diagnostics.is_empty(),
            "case {case}: {:?}",
            project.diagnostics
        );
        let lines = rung_lines(&project, "P");
        assert_eq!(lines, vec![canonical::node_text(&want)], "case {case}");
    }
}

#[test]
fn a_right_rail_with_several_connection_points_ends_every_coil() {
    // The coil `x` feeds the right rail through the rail's second connection
    // point and nothing else; `y` hangs off the same contact.
    let rail = r#"<rightPowerRail localId="9"><position x="0" y="0"/><connectionPointIn><connection refLocalId="4"/></connectionPointIn><connectionPointIn><connection refLocalId="3"/></connectionPointIn></rightPowerRail>"#;
    let line = single_rung(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        coil(3, "x", &["2"]),
        coil(4, "y", &["2"]),
        rail.to_string(),
    ]);
    assert_eq!(line, "contact(a) [coil(x),coil(y)]");

    // A coil that reaches the right rail and also feeds another element is
    // two endings for one wire: not guessed.
    let (reason, _, _) = opaque(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        coil(3, "x", &["2"]),
        coil(4, "y", &["3"]),
        right_rail(9, &["3", "4"]),
    ]);
    assert_eq!(reason, OpaqueReason::NotSeriesParallel);
}

#[test]
fn several_left_rails_are_one_source() {
    let line = single_rung(&[
        left_rail(1),
        left_rail(2),
        contact(3, "a", &["1"]),
        contact(4, "b", &["2"]),
        coil(5, "x", &["3", "4"]),
    ]);
    assert_eq!(line, "[contact(a),contact(b)] coil(x)");
}

#[test]
fn indentation_around_a_variable_is_not_part_of_the_operand() {
    let tidy = ladder(&[
        left_rail(1),
        contact(2, "a", &["1"]),
        coil(3, "b[i + 1]", &["2"]),
    ]);
    let indented = tidy
        .replace(
            "<variable>a</variable>",
            "<variable>\n      a\n    </variable>",
        )
        .replace(
            "<variable>b[i + 1]</variable>",
            "<variable>  b[i + 1]\t</variable>",
        );
    assert_ne!(tidy, indented);
    let (first, second) = (read_str(&tidy), read_str(&indented));
    assert_eq!(rung_lines(&first, "P"), vec!["contact(a) coil(`b[i + 1]`)"]);
    assert_eq!(first.fingerprint(), second.fingerprint());
}
