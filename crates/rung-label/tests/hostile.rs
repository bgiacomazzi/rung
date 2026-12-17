//! Nothing in this crate panics, whatever a project or a text holds.
//!
//! A card is made from file content: names, descriptions, operands and
//! source lines that someone else wrote. These tests build projects no
//! reader would make and texts no card would hold, and only ask that an
//! answer comes back.

use rung_label::{fit, places_shown, state, Cards, TagRef, Tokenizer, MAX_LEN};
use rung_model::{
    AddOn, DataType, Instruction, Language, Node, OpaqueBlock, OpaqueReason, Operand, OperandKind,
    Program, Project, Routine, RoutineBody, Rung, RungContent, Tag, TagKind, TagUsage,
};

/// Text that has gone wrong in most of the ways text can.
fn odd_texts() -> Vec<String> {
    let mut texts: Vec<String> = [
        "",
        " ",
        "\n",
        "\r\n\r\n",
        "\u{0}",
        "\u{1b}[31mred\u{1b}[0m",
        "\u{202e}flipped",
        "\u{feff}mark",
        "a\u{0}b\u{1f}c\u{7f}d\u{85}e\u{2028}f\u{2029}g",
        "-----",
        "id: forged/controller/Other",
        "tag: X\nscope: controller\n[writes] Main / Main rung 0",
        "[reads] not a place",
        "shown: 999999999999999999999999 of 3 places",
        "\\",
        "\\.",
        "\\Program.",
        "A[",
        "A]",
        "A[[[[[[[[",
        "A.]",
        "A.[",
        "A^^^^",
        "%",
        "#",
        "T#",
        "16#",
        "'never closed",
        "(* never closed",
        "/* never closed",
        ":= := =>",
        "this",
        "THIS.",
        "super^.x",
        "İİİ",
        "e\u{301}\u{301}\u{301}",
        "😀👍🏽",
        "\u{10ffff}\u{e0001}",
    ]
    .iter()
    .map(|text| text.to_string())
    .collect();
    texts.push("x".repeat(20_000));
    texts.push("(".repeat(20_000));
    texts.push(")".repeat(20_000));
    texts.push("[".repeat(5_000) + &"]".repeat(5_000));
    texts.push(format!("A{}", "[A".repeat(3_000)));
    texts.push(format!("A{}{}", "[A".repeat(3_000), "]".repeat(3_000)));
    texts.push("A.".repeat(30_000));
    texts.push("é ".repeat(10_000));
    texts.push("Tag_1 := Tag_1 + ".repeat(1_000));
    texts
}

fn instruction(mnemonic: &str, operands: &[&str]) -> Node {
    let mut instruction = Instruction::new(mnemonic);
    instruction.operands = operands
        .iter()
        .map(|text| Operand::positional(*text))
        .collect();
    Node::Instruction(instruction)
}

/// A project with every odd text in every place a card reads.
fn odd_project() -> Project {
    let texts = odd_texts();
    let mut project = Project::default();
    project.controller.name = "\u{0}\n".to_string();
    project.controller.processor = Some("\u{1b}".repeat(500));
    for (number, text) in texts.iter().enumerate() {
        let mut tag = Tag::new(text.clone(), text.clone());
        tag.description = Some(text.clone());
        tag.dimensions = Some(text.clone());
        tag.alias_for = Some(text.clone());
        tag.address = Some(text.clone());
        tag.external_access = Some(text.clone());
        tag.kind = TagKind::Other(text.clone());
        tag.usage = TagUsage::Other(text.clone());
        tag.comments = vec![(text.clone(), text.clone()); number % 9];
        project.controller.tags.push(tag);
        project
            .controller
            .tags
            .push(Tag::new(format!("Tag_{number}"), "BOOL"));
        project.controller.data_types.push(DataType {
            name: text.clone(),
            members: vec![Tag::new(text.clone(), text.clone()); number % 20],
            ..DataType::default()
        });
    }
    let mut rungs = Vec::new();
    for (number, text) in texts.iter().enumerate() {
        let mut boxed = Instruction::new(text.clone());
        boxed.instance = Some(text.clone());
        boxed.canonical = Some(text.clone());
        boxed.attrs.insert(text.clone(), text.clone());
        for kind in [
            OperandKind::Tag,
            OperandKind::Unknown,
            OperandKind::Expression,
            OperandKind::Name,
        ] {
            boxed
                .operands
                .push(Operand::positional(text.clone()).with_kind(kind));
            boxed.operands.push(
                Operand::input(text.clone(), format!("Tag_{number}[{text}].{text}"))
                    .with_kind(kind),
            );
        }
        let rung = Node::series(vec![
            instruction("XIC", &[&format!("Tag_{number}")]),
            Node::Instruction(boxed),
            instruction("OTE", &[text]),
        ]);
        rungs.push(Rung::ladder(number as u32, rung).with_comment(text.clone()));
        rungs.push(Rung::opaque(
            u32::MAX,
            OpaqueBlock::new("FBD", OpaqueReason::Unsupported, text),
        ));
    }
    // Text networks inside a ladder routine, twice under one rung number.
    for language in [Language::StructuredText, Language::Other("\n".into())] {
        rungs.push(Rung {
            content: RungContent::Text {
                language,
                lines: texts.clone(),
            },
            ..Rung::default()
        });
    }
    // One rung with very many instructions, every one on the same tag.
    let wide: Vec<Node> = (0..5_000)
        .map(|_| instruction("XIC", &["Tag_1.Bit"]))
        .collect();
    rungs.push(Rung::ladder(1, Node::series(wide)));
    for (name, kept) in [("Main", usize::MAX), ("MAIN", 12), ("", 6), ("\u{0}", 6)] {
        let mut program = Program::new(name);
        program.tags = project.controller.tags.iter().take(20).cloned().collect();
        program.routines = vec![
            Routine::ladder(name, rungs.iter().take(kept).cloned().collect()),
            Routine {
                name: "\n".into(),
                language: Language::StructuredText,
                body: RoutineBody::Text(texts.clone()),
                ..Routine::default()
            },
            Routine {
                name: "IL".into(),
                language: Language::InstructionList,
                body: RoutineBody::Text(texts.clone()),
                ..Routine::default()
            },
            Routine::opaque(
                "Closed",
                Language::FunctionBlock,
                OpaqueBlock::new("FBD", OpaqueReason::Protected, "Tag_1"),
            ),
            Routine::default(),
        ];
        project.controller.programs.push(program);
    }
    project.controller.add_ons.push(AddOn {
        name: "Main".into(),
        parameters: project.controller.tags.iter().take(5).cloned().collect(),
        routines: vec![Routine::ladder(
            "Logic",
            rungs.into_iter().take(10).collect(),
        )],
        ..AddOn::default()
    });
    project
}

#[test]
fn an_empty_project_has_no_cards() {
    let project = Project::default();
    let cards = Cards::new(&project, "");
    assert!(cards.tags().is_empty() && cards.all().is_empty());
    assert_eq!(cards.card(&TagRef::controller("")), None);
    assert_eq!(
        rung_label::card(&project, &TagRef::program("", ""), "\n"),
        None
    );
}

#[test]
fn a_lonely_tag_still_has_a_whole_card() {
    let mut project = Project::default();
    project.controller.tags.push(Tag::default());
    let cards = Cards::new(
        &project,
        "id\nwith: a line break and more than twelve characters",
    );
    let card = cards.card(&TagRef::controller("")).unwrap_or_default();
    assert_eq!(
        card,
        "id: id with: a l/controller/\ntag: \nscope: controller\ncontroller: (no name)\ntype: (not given)\ndescription: (none)\nuses in logic: none"
    );
}

#[test]
fn odd_projects_give_cards_and_states_without_a_panic() {
    let project = odd_project();
    let cards = Cards::new(&project, "0123456789abcdef");
    let all = cards.all();
    assert!(all.len() > 50, "{} cards", all.len());
    for (tag, card) in &all {
        assert!(card.starts_with("id: 0123456789ab/"), "{card:.200}");
        assert!(cards.card(tag).is_some());
        let state = state(card);
        assert!(places_shown(&state) <= 6);
        for limit in [0, 1, 50, 500] {
            let (fitted, _) = fit(&state, |text| text.split_whitespace().count(), limit);
            assert!(fitted.split_whitespace().count() <= limit);
        }
    }
}

#[test]
fn rungs_nested_far_too_deep_are_left_out_not_walked() {
    let mut deep = instruction("OTE", &["Deep"]);
    for level in 0..5_000 {
        deep = if level % 3 == 0 {
            let mut wrapper = Instruction::new("BOX");
            wrapper.operands.push(Operand::power("IN", deep));
            Node::Instruction(wrapper)
        } else if level % 3 == 1 {
            Node::series(vec![deep])
        } else {
            Node::parallel(vec![deep, Node::wire()])
        };
    }
    let mut project = Project::default();
    project.controller.tags.push(Tag::new("Deep", "BOOL"));
    let mut program = Program::new("Main");
    program
        .routines
        .push(Routine::ladder("Main", vec![Rung::ladder(0, deep)]));
    project.controller.programs.push(program);
    let card = rung_label::card(&project, &TagRef::controller("Deep"), "x").unwrap_or_default();
    assert!(card.ends_with("uses in logic: none"), "{card}");
    // Leaked on purpose: dropping a tree this deep recurses once per level,
    // which is the model's business and not what is tested here.
    std::mem::forget(project);
}

#[test]
fn odd_text_goes_through_the_state_and_the_tokenizer_without_a_panic() {
    let vocabulary = include_str!("data/synthetic_vocab.json");
    let tokenizer =
        Tokenizer::from_reader(vocabulary.as_bytes()).unwrap_or_else(|error| panic!("{error}"));
    for text in odd_texts() {
        let ids = tokenizer.encode(&text);
        assert!(ids
            .iter()
            .all(|id| (*id as usize) < tokenizer.vocabulary_size()));
        assert!(tokenizer.pack(&text, MAX_LEN).len() <= MAX_LEN);
        let state = state(&text);
        let _ = places_shown(&state);
        let (fitted, _) = fit(&state, |text| tokenizer.encode(text).len(), 5);
        assert!(tokenizer.encode(&fitted).len() <= 5);
        let _ = fit(&text, |_| usize::MAX, 0);
        let _ = fit(&text, |text| text.len() % 7, 3);
    }
}

#[test]
fn a_vocabulary_that_is_not_one_is_an_error() {
    for bytes in [
        &b""[..],
        b"\xff\xfe",
        b"null",
        b"[[[[[[[[[[",
        b"{\"tokens\":{}}",
        b"{\"tokens\":[null]}",
    ] {
        assert!(Tokenizer::from_reader(bytes).is_err());
    }
    let deep = "[".repeat(100_000);
    assert!(Tokenizer::from_reader(deep.as_bytes()).is_err());
    let endless = std::io::repeat(b' ');
    assert!(Tokenizer::from_reader(endless).is_err());
}
