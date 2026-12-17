//! Damaged and hostile input: the reader answers with an error or with a
//! project that carries diagnostics, and never panics or hangs.

mod support;

use rung_model::reader::{ReadError, ReadOptions, Reader, Source};
use rung_model::{OpaqueReason, RungContent};
use rung_plcopen::PlcopenReader;
use std::time::{Duration, Instant};
use support::*;

fn samples() -> Vec<Vec<u8>> {
    vec![
        shared_fixture("handwritten/plcopen_minimal.xml"),
        shared_fixture("malformed/plcopen_cycle.xml"),
        shared_fixture("third_party/plcopen/suifei_v201-project.xml"),
        own_fixture("codesys_dialect.xml"),
        own_fixture("hostile_graph.xml"),
    ]
}

#[test]
fn files_that_are_not_xml_are_errors() {
    assert!(matches!(try_read(b""), Err(ReadError::Malformed { .. })));
    assert!(matches!(
        try_read(b"\x00\x01\x02\x03 noise"),
        Err(ReadError::Malformed { .. })
    ));
    assert!(matches!(
        try_read(&[0xff, 0xfe, 0x00]),
        Err(ReadError::Malformed { .. })
    ));
    assert!(matches!(
        try_read(b"<project xmlns=\"http://www.plcopen.org/xml/tc6_0201\">"),
        Err(ReadError::Malformed { .. })
    ));
    assert!(matches!(
        try_read(b"\xff\xff<project/>"),
        Err(ReadError::Malformed { .. })
    ));
}

#[test]
fn doctype_and_entities_are_refused() {
    let external = br#"<?xml version="1.0"?><!DOCTYPE project [<!ENTITY x SYSTEM "file:///etc/passwd">]><project xmlns="http://www.plcopen.org/xml/tc6_0201"><contentHeader name="&x;"/></project>"#;
    assert!(matches!(try_read(external), Err(ReadError::Refused { .. })));
    assert!(matches!(
        try_read(&shared_fixture("malformed/billion_laughs.xml")),
        Err(ReadError::Refused { .. })
    ));
    assert!(matches!(
        try_read(&shared_fixture("malformed/deep_nesting.xml")),
        Err(ReadError::Refused { .. })
    ));
}

#[test]
fn other_xml_is_not_supported_rather_than_misread() {
    for xml in [
        "<RSLogix5000Content SchemaRevision=\"1.0\"/>",
        "<project/>",
        "<project xmlns=\"http://example.com/other\"/>",
        "<pou xmlns=\"http://www.plcopen.org/xml/tc6_0201\"/>",
    ] {
        assert!(
            matches!(try_read(xml.as_bytes()), Err(ReadError::Unsupported { .. })),
            "{xml}"
        );
    }
}

#[test]
fn the_size_limit_in_the_options_is_respected() {
    let bytes = shared_fixture("handwritten/plcopen_minimal.xml");
    let options = ReadOptions {
        max_file_bytes: 100,
        ..ReadOptions::default()
    };
    let result = PlcopenReader.read(
        &Source::File {
            name: "a.xml",
            bytes: &bytes,
        },
        &options,
    );
    assert!(
        matches!(result, Err(ReadError::Refused { .. })),
        "{result:?}"
    );
}

#[test]
fn marked_utf16_reads_like_utf8() {
    let utf8 = shared_fixture("handwritten/plcopen_minimal.xml");
    let text = String::from_utf8(utf8.clone()).unwrap();
    let mut utf16 = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    assert_eq!(read(&utf8).fingerprint(), read(&utf16).fingerprint());
}

#[test]
fn an_empty_project_is_a_project() {
    let project = read_str("<project xmlns=\"http://www.plcopen.org/xml/tc6_0201\"/>");
    assert!(project.controller.programs.is_empty());
    assert!(project.diagnostics.is_empty());
    let _ = project.fingerprint();
}

#[test]
fn the_cycle_fixture_is_kept_as_text_with_diagnostics() {
    let project = read(&shared_fixture("malformed/plcopen_cycle.xml"));
    let rungs = routine(&project, "Loop", "Loop").rungs();
    assert_eq!(rungs.len(), 2);
    assert!(rungs
        .iter()
        .all(|r| matches!(r.content, RungContent::Opaque(_))));
    assert_eq!(
        rung_lines(&project, "Loop")[0],
        "opaque Graph unrecognised `n1 contact a <- n2\\nn2 contact b <- ?, n1`"
    );
    assert_eq!(
        codes(&project),
        vec!["ladder-unrecognised", "ladder-unrecognised"]
    );
}

#[test]
fn wiring_loops_are_kept_as_text() {
    // A pure loop that the rail also feeds.
    let project = read_str(&ladder(&[
        left_rail(1),
        contact(2, "a", &["1", "3"]),
        contact(3, "b", &["2"]),
        coil(4, "c", &["3"]),
    ]));
    let line = &rung_lines(&project, "P")[0];
    assert!(
        line.starts_with("opaque Graph not-series-parallel"),
        "{line}"
    );
    // An element wired to itself.
    let project = read_str(&ladder(&[
        left_rail(1),
        contact(2, "a", &["2"]),
        coil(3, "c", &["2"]),
    ]));
    let line = &rung_lines(&project, "P")[0];
    assert!(
        line.starts_with("opaque Graph not-series-parallel"),
        "{line}"
    );
    // Two blocks feeding each other's side inputs.
    let project = read_str(&ladder(&[
        left_rail(1),
        block(
            2,
            "A",
            "",
            &[("EN", &["1"], ""), ("X", &["3"], "")],
            &["ENO"],
        ),
        block(
            3,
            "B",
            "",
            &[("EN", &["1"], ""), ("X", &["2"], "")],
            &["ENO"],
        ),
    ]));
    let line = &rung_lines(&project, "P")[0];
    assert!(line.starts_with("opaque Graph"), "{line}");
}

#[test]
fn the_hostile_graph_fixture_reads_with_diagnostics() {
    let project = read(&own_fixture("hostile_graph.xml"));
    assert!(!project.diagnostics.is_empty());
    let text = project.canonical_text();
    assert!(text.contains("opaque"));
    // Control characters in names are data; they must survive to the model
    // (printers strip them) and the canonical writer must cope.
    assert!(project
        .controller
        .programs
        .iter()
        .any(|p| p.name.contains('\u{202e}')));
}

/// `depth` branches nested inside each other: each level is a contact in
/// series with a branch whose second leg holds the next level.
fn nested_branches(depth: u32) -> Vec<String> {
    let mut elements = vec![left_rail(1)];
    let mut id = 1;
    let mut feed = vec!["1".to_string()];
    let mut open_ends: Vec<String> = Vec::new();
    for level in 0..depth {
        let refs: Vec<&str> = feed.iter().map(String::as_str).collect();
        id += 1;
        elements.push(contact(id, &format!("s{level}"), &refs));
        let series = id.to_string();
        id += 1;
        elements.push(contact(id, &format!("p{level}"), &[&series]));
        open_ends.push(id.to_string());
        feed = vec![series];
    }
    // The innermost leg ends in a contact of its own. (Wiring the last
    // series contact straight to the coil would bridge the last branch with
    // a plain wire, which is rightly refused.)
    id += 1;
    elements.push(contact(id, "last", &[feed[0].as_str()]));
    open_ends.push(id.to_string());
    let ends: Vec<&str> = open_ends.iter().map(String::as_str).collect();
    elements.push(coil(id + 1, "out", &ends));
    elements
}

#[test]
fn branches_nested_too_deep_are_kept_as_text() {
    let shallow = read_str(&ladder(&nested_branches(8)));
    assert!(shallow.diagnostics.is_empty(), "{:?}", shallow.diagnostics);
    let rung = &routine(&shallow, "P", "P").rungs()[0];
    assert!(rung.logic().is_some_and(|node| node.depth() > 8));

    let deep = read_str(&ladder(&nested_branches(400)));
    let rung = &routine(&deep, "P", "P").rungs()[0];
    let RungContent::Opaque(block) = &rung.content else {
        panic!("expected an opaque rung")
    };
    assert_eq!(block.reason, OpaqueReason::Unsupported);
    assert_eq!(codes(&deep), vec!["ladder-too-deep"]);
    let _ = deep.fingerprint();
}

#[test]
fn every_tree_that_reaches_the_model_is_within_the_depth_limit() {
    let mut drawn = 0;
    let mut kept_as_text = 0;
    for depth in 20..45 {
        let project = read_str(&ladder(&nested_branches(depth)));
        for rung in routine(&project, "P", "P").rungs() {
            match rung.logic() {
                Some(node) => {
                    assert!(
                        node.depth() <= rung_model::MAX_NODE_DEPTH,
                        "depth {depth} gave {}",
                        node.depth()
                    );
                    drawn += 1;
                }
                None => kept_as_text += 1,
            }
        }
    }
    // The limit falls inside this range: both sides of it were exercised.
    assert!(
        drawn > 0 && kept_as_text > 0,
        "{drawn} drawn, {kept_as_text} kept as text"
    );
}

#[test]
fn large_inputs_are_read_in_reasonable_time() {
    let started = Instant::now();
    // One rung of 20,000 contacts in a row.
    let mut elements = vec![left_rail(1)];
    for id in 2..20_002u32 {
        elements.push(contact(id, "c", &[&(id - 1).to_string()]));
    }
    let project = read_str(&ladder(&elements));
    let rungs = routine(&project, "P", "P").rungs();
    assert_eq!(rungs.len(), 1);
    assert_eq!(rungs[0].logic().map(|n| n.children().len()), Some(20_000));

    // 5,000 small rungs.
    let mut elements = Vec::new();
    for rung in 0..5_000u32 {
        let base = rung * 3 + 1;
        elements.push(left_rail(base));
        elements.push(contact(base + 1, "a", &[&base.to_string()]));
        elements.push(coil(base + 2, "b", &[&(base + 1).to_string()]));
    }
    let project = read_str(&ladder(&elements));
    assert_eq!(routine(&project, "P", "P").rungs().len(), 5_000);

    // One rung of 20,000 contacts in a wiring pattern that cannot be reduced.
    let mut elements = vec![left_rail(1)];
    for id in 2..20_002u32 {
        let earlier = if id > 3 {
            (id - 2).to_string()
        } else {
            "1".to_string()
        };
        elements.push(contact(id, "c", &[&(id - 1).to_string(), &earlier]));
    }
    let project = read_str(&ladder(&elements));
    assert_eq!(codes(&project), vec!["not-series-parallel"]);
    let _ = project.fingerprint();

    assert!(
        started.elapsed() < Duration::from_secs(20),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn cut_and_damaged_copies_never_panic() {
    for bytes in samples() {
        // Cut at a spread of lengths.
        for step in 0..=60 {
            let cut = bytes.len() * step / 60;
            if let Ok(project) = try_read(&bytes[..cut]) {
                let _ = project.fingerprint();
            }
        }
        // Damage one byte at a spread of positions, three ways.
        for step in 0..400usize {
            let position = (step * 7919 + 13) % bytes.len();
            for change in [0xa5u8, 0x01, 0x80] {
                let mut damaged = bytes.clone();
                damaged[position] ^= change;
                if let Ok(project) = try_read(&damaged) {
                    let _ = project.fingerprint();
                }
            }
        }
        // Remove a slice from the middle: unbalanced tags, dangling wires.
        for step in 1..40usize {
            let from = bytes.len() * step / 40;
            let to = (from + 97).min(bytes.len());
            let mut damaged = bytes[..from].to_vec();
            damaged.extend_from_slice(&bytes[to..]);
            if let Ok(project) = try_read(&damaged) {
                let _ = project.fingerprint();
            }
        }
    }
}

#[test]
fn wires_redirected_at_random_never_panic() {
    // Keep the XML well formed and scramble the wiring itself, so the damage
    // reaches the graph code instead of stopping at the XML parser.
    let text = String::from_utf8(own_fixture("codesys_dialect.xml")).unwrap();
    let mut seed: u64 = 99;
    for _ in 0..300 {
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find("refLocalId=\"") {
            let start = at + "refLocalId=\"".len();
            let end = start + rest[start..].find('"').unwrap();
            out.push_str(&rest[..start]);
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            if (seed >> 40) % 3 == 0 {
                out.push_str(&((seed >> 33) % 30).to_string());
            } else {
                out.push_str(&rest[start..end]);
            }
            rest = &rest[end..];
        }
        out.push_str(rest);
        let project = read_str(&out);
        let _ = project.fingerprint();
        for rung in routine(&project, "PLC_PRG", "PLC_PRG").rungs() {
            if let Some(node) = rung.logic() {
                assert!(node.depth() <= rung_model::MAX_NODE_DEPTH);
            }
        }
    }
}
