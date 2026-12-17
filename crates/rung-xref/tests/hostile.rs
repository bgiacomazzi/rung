//! Whatever a project holds, building the index and asking it questions
//! must not panic, hang or overflow the stack.

mod common;

use common::*;
use rung_model::*;
use rung_xref::*;

/// A small deterministic generator, so a failure can be reproduced.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    /// Text made of the pieces most likely to trip a scanner.
    fn nasty(&mut self, max_pieces: usize) -> String {
        const PIECES: &[&str] = &[
            "a",
            "B",
            "Tag",
            "Motor1_Run_Cmd",
            "_",
            "1",
            "9",
            ".",
            "..",
            "[",
            "]",
            "(",
            ")",
            ":",
            ":=",
            "=>",
            "[:=]",
            "#",
            "\"",
            "'",
            "\\",
            "%",
            "^",
            "$",
            "/",
            "//",
            "*",
            "(*",
            "*)",
            "/*",
            "*/",
            " ",
            "\t",
            ",",
            ";",
            "?",
            "\n",
            "\r",
            "\u{0}",
            "\u{1b}[31m",
            "é",
            "ß",
            "İ",
            "ａ",
            "\u{202e}",
            "🙂",
            "T#",
            "16#",
            "e-",
            "THIS",
            "^.",
            "JSR",
            "GSV",
            "REGION",
            "END_IF",
            "IF",
            "FOR",
            "Local:1:O",
            "\\P.",
            "-",
            "+",
            "<",
            ">",
            "=",
        ];
        let count = self.below(max_pieces + 1);
        (0..count).map(|_| self.pick(PIECES)).collect()
    }

    fn operand(&mut self) -> Operand {
        let text = self.nasty(8);
        let kind = [
            OperandKind::Unknown,
            OperandKind::Tag,
            OperandKind::Literal,
            OperandKind::Expression,
            OperandKind::Placeholder,
            OperandKind::Name,
        ][self.below(6)];
        let access = [
            Access::Unknown,
            Access::Read,
            Access::Write,
            Access::ReadWrite,
        ][self.below(4)];
        let mut operand = match self.below(5) {
            0 => Operand::input(self.nasty(2), text),
            1 => Operand::output(self.nasty(2), text),
            2 => Operand::in_out(self.nasty(2), text),
            _ => Operand::positional(text),
        };
        operand.kind = kind;
        operand.access = access;
        operand
    }

    fn node(&mut self, depth: usize) -> Node {
        match self.below(if depth > 4 { 1 } else { 4 }) {
            0 => {
                let mut instruction = Instruction::new(self.nasty(2));
                instruction.role = [Role::Condition, Role::Action, Role::Block][self.below(3)];
                instruction.symbol = [
                    Symbol::NO_CONTACT,
                    Symbol::NC_CONTACT,
                    Symbol::COIL,
                    Symbol::Box,
                    Symbol::Jump,
                    Symbol::Label,
                ][self.below(6)];
                if self.below(4) == 0 {
                    instruction.instance = Some(self.nasty(3));
                }
                for _ in 0..self.below(5) {
                    instruction.operands.push(self.operand());
                }
                if self.below(6) == 0 {
                    instruction
                        .operands
                        .push(Operand::power(self.nasty(1), self.node(depth + 1)));
                }
                instruction.into()
            }
            1 => Node::parallel((0..self.below(4)).map(|_| self.node(depth + 1)).collect()),
            _ => Node::series((0..self.below(5)).map(|_| self.node(depth + 1)).collect()),
        }
    }

    fn tag(&mut self) -> Tag {
        Tag {
            name: self.nasty(3),
            data_type: self.nasty(2),
            description: (self.below(2) == 0).then(|| self.nasty(6)),
            alias_for: (self.below(3) == 0).then(|| self.nasty(4)),
            address: (self.below(5) == 0).then(|| self.nasty(3)),
            constant: self.below(4) == 0,
            ..Tag::default()
        }
    }

    fn routine(&mut self) -> Routine {
        let name = self.nasty(2);
        match self.below(5) {
            0 => {
                let lines: Vec<String> = (0..self.below(8)).map(|_| self.nasty(12)).collect();
                let language = [
                    Language::StructuredText,
                    Language::InstructionList,
                    Language::Other("x".into()),
                ][self.below(3)]
                .clone();
                Routine {
                    name,
                    language,
                    body: RoutineBody::Text(lines),
                    ..Routine::default()
                }
            }
            1 => {
                let reason = [
                    OpaqueReason::Unsupported,
                    OpaqueReason::Protected,
                    OpaqueReason::Unrecognised,
                ][self.below(3)];
                Routine::opaque(
                    name,
                    Language::FunctionBlock,
                    OpaqueBlock::new(self.nasty(1), reason, &self.nasty(30)),
                )
            }
            2 => Routine {
                name,
                ..Routine::default()
            },
            _ => {
                let rungs = (0..self.below(6))
                    .map(|n| {
                        let mut rung = match self.below(6) {
                            0 => Rung::opaque(
                                n as u32,
                                OpaqueBlock::new(
                                    "NWL",
                                    OpaqueReason::NotSeriesParallel,
                                    &self.nasty(20),
                                ),
                            ),
                            1 => Rung {
                                number: u32::MAX,
                                content: RungContent::Text {
                                    language: Language::StructuredText,
                                    lines: (0..self.below(4)).map(|_| self.nasty(10)).collect(),
                                },
                                ..Rung::default()
                            },
                            _ => Rung::ladder(n as u32, self.node(0)),
                        };
                        rung.comment = (self.below(2) == 0).then(|| self.nasty(8));
                        rung.title = (self.below(4) == 0).then(|| self.nasty(4));
                        rung
                    })
                    .collect();
                Routine::ladder(name, rungs)
            }
        }
    }

    fn project(&mut self) -> Project {
        let convention =
            [Convention::Rockwell, Convention::Iec, Convention::Siemens][self.below(3)];
        let mut project = Project::new(SourceFormat::RungJson, convention, "fuzz");
        let c = &mut project.controller;
        c.tags = (0..self.below(6)).map(|_| self.tag()).collect();
        c.add_ons = (0..self.below(2))
            .map(|_| AddOn {
                name: self.nasty(2),
                parameters: (0..self.below(3)).map(|_| self.tag()).collect(),
                local_tags: (0..self.below(3)).map(|_| self.tag()).collect(),
                routines: (0..self.below(3)).map(|_| self.routine()).collect(),
                ..AddOn::default()
            })
            .collect();
        c.programs = (0..self.below(4))
            .map(|_| Program {
                name: self.nasty(2),
                kind: [
                    ProgramKind::Program,
                    ProgramKind::FunctionBlock,
                    ProgramKind::DataBlock,
                    ProgramKind::Other("GVL".into()),
                ][self.below(4)]
                .clone(),
                qualified_only: self.below(3) == 0,
                main_routine: (self.below(2) == 0).then(|| self.nasty(2)),
                fault_routine: (self.below(4) == 0).then(|| self.nasty(2)),
                tags: (0..self.below(4)).map(|_| self.tag()).collect(),
                routines: (0..self.below(4)).map(|_| self.routine()).collect(),
                ..Program::default()
            })
            .collect();
        c.tasks = vec![Task {
            name: self.nasty(2),
            programs: vec![self.nasty(2), self.nasty(2)],
            ..Task::default()
        }];
        c.data_types = vec![DataType {
            name: self.nasty(2),
            ..DataType::default()
        }];
        project
    }
}

/// Asks the index everything it can be asked.
fn exercise(index: &Index, queries: &[String]) {
    let _ = index.usage();
    let _ = index.call_graph().uncalled();
    let _ = index.call_graph().unresolved();
    let _ = serde_json::to_string(index).unwrap();
    assert_eq!(index.tags().len(), index.len());
    for entry in index.tags() {
        let _ = index.lookup(&entry.name);
        let _ = index.turns_on(&entry.name);
        let _ = index.drives(&entry.name);
        let _ = index.card(&entry.name);
        let _ = index.ask(&entry.name);
        let _ = entry.references_to(&entry.name);
        for reference in &entry.references {
            let _ = index.lookup(&reference.operand);
            let _ = entry.references_to(&reference.operand);
        }
    }
    for node in &index.call_graph().routines {
        let _ = index.call_graph().callers_of(&node.program, &node.routine);
        let _ = index.call_graph().calls_from(&node.program, &node.routine);
    }
    for query in queries {
        let _ = index.lookup(query);
        let _ = index.lookup_all(query);
        let _ = index.lookup_in(query, query);
        let _ = index.turns_on(query);
        let _ = index.drives(query);
        let _ = index.card(query);
        let asked = index.ask(query);
        assert!(asked.matches.len() <= MAX_SCOPES && asked.more_scopes.len() <= MAX_LISTED);
        let _ = serde_json::to_string(&asked).unwrap();
        let _ = index.ask_in(query, query);
        let _ = index.container(query);
        let hits = index.search(query);
        assert!(hits.len() <= DEFAULT_SEARCH_LIMIT);
        assert!(hits.windows(2).all(|pair| pair[0].score >= pair[1].score));
    }
}

#[test]
fn random_projects_never_panic() {
    let mut rng = Rng(0x5EED_1234_ABCD_0001);
    for _ in 0..400 {
        let project = rng.project();
        let index = build(&project);
        let queries: Vec<String> = (0..6).map(|_| rng.nasty(5)).collect();
        exercise(&index, &queries);
        // The same project always gives the same index.
        assert_eq!(index, build(&project));
    }
}

#[test]
fn hostile_statement_lists_never_panic() {
    const WORDS: &[&str] = &[
        "A", "AN", "O", "=", "S", "R", "L", "T", "FP", "CALL", "JU", "SPA", "A(", ")", "NOP", "U",
        "", "x:", ":=", "é", "L STW",
    ];
    const OPERANDS: &[&str] = &[
        "#a",
        "\"b\"",
        "\"DB\".c",
        "#a.b[#c]",
        "DBW [#p]",
        "M 0.0",
        "%I0.1",
        "\"",
        "#",
        "'",
        "[",
        "a := #b",
        ":= :=",
        "\"FB\", \"DB\"",
        "#a // c",
        "//",
        "é.ü[ö",
        "0",
        "(",
        "",
    ];
    let mut rng = Rng(7);
    for convention in [Convention::Siemens, Convention::Iec, Convention::Rockwell] {
        let mut project = Project::new(SourceFormat::RungJson, convention, "fuzz");
        let mut db = Program::new("DB");
        db.kind = ProgramKind::DataBlock;
        db.tags = vec![tag("c", "Bool")];
        let mut fb = Program::new("FB");
        fb.kind = ProgramKind::FunctionBlock;
        fb.tags = vec![
            Tag::new("a", "Bool").with_usage(TagUsage::Input),
            Tag::new("b", "FB").with_usage(TagUsage::Output),
            Tag::new("p", "Int").with_usage(TagUsage::InOut),
        ];
        let lines: Vec<String> = (0..4_000)
            .map(|_| {
                let indent = ["", "    ", "\t"][rng.below(3)];
                format!("{indent}{} {}", rng.pick(WORDS), rng.pick(OPERANDS))
            })
            .collect();
        fb.routines = vec![
            Routine {
                name: "FB".into(),
                language: Language::InstructionList,
                body: RoutineBody::Text(lines.clone()),
                ..Routine::default()
            },
            Routine::ladder(
                "Nets",
                lines
                    .chunks(40)
                    .enumerate()
                    .map(|(number, chunk)| Rung {
                        number: number as u32,
                        content: RungContent::Text {
                            language: Language::InstructionList,
                            lines: chunk.to_vec(),
                        },
                        ..Rung::default()
                    })
                    .collect(),
            ),
        ];
        project.controller.programs = vec![db, fb];
        let index = build(&project);
        let queries: Vec<String> = ["a", "#a", "FB.a", "DB", "\"DB\".c", "p", "FB", "b"]
            .iter()
            .map(|q| q.to_string())
            .collect();
        exercise(&index, &queries);
    }
    // One logic string of very many checks ended by one write: its uses are
    // indexed, and the answer stays bounded.
    let mut project = Project::new(SourceFormat::RungJson, Convention::Siemens, "fuzz");
    let mut fc = Program::new("FC");
    let mut lines: Vec<String> = (0..30_000).map(|n| format!("A #x{}", n % 50)).collect();
    lines.push("= #out".into());
    fc.routines = vec![Routine {
        name: "FC".into(),
        language: Language::InstructionList,
        body: RoutineBody::Text(lines),
        ..Routine::default()
    }];
    project.controller.programs = vec![fc];
    let index = build(&project);
    let writers = index.turns_on("#out");
    assert_eq!(writers.len(), 1);
    assert!(writers[0].flow_skipped && writers[0].conditions.is_empty());
    assert_eq!(index.lookup("#x7").unwrap().references.len(), 600);
}

#[test]
fn hostile_queries_on_a_real_index() {
    let index = build(&logix_project());
    let long = "A".repeat(100_000);
    let brackets = "x[".repeat(10_000);
    let queries: Vec<String> = [
        "",
        " ",
        "\u{0}",
        ".",
        "..",
        "[",
        "]",
        "[]",
        "a[",
        "a]",
        "\\",
        "\\.",
        "\\a.",
        "#",
        "\"",
        "\"\"",
        "%",
        "^",
        "a^^^^",
        ".DN",
        "Motor1_StartDelay.",
        "Motor1_StartDelay..DN",
        "Motor1_StartDelay[",
        "Motor1_StartDelay[[[",
        "é",
        "İ",
        "\u{1b}[2J",
        "a b",
        "a\nb",
        "😀",
        "*",
        "(*",
        "//",
        "'",
        "T#5s",
        "16#FF",
        long.as_str(),
        brackets.as_str(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    exercise(&index, &queries);
    // A tag is found whatever is hung on the end of it.
    assert_eq!(
        index.lookup("Motor1_StartDelay[").unwrap().name,
        "Motor1_StartDelay"
    );
    assert_eq!(
        index.lookup("Motor1_StartDelay.").unwrap().name,
        "Motor1_StartDelay"
    );
}

#[test]
fn a_rung_nested_too_deeply_is_reported_and_skipped() {
    let mut node = ins("OTE", &["Deep_Tag"]);
    for level in 0..300 {
        node = if level % 2 == 0 {
            parallel(vec![node])
        } else {
            series(vec![node])
        };
    }
    let mut project = Project::new(SourceFormat::RungJson, Convention::Rockwell, "test");
    project.controller.programs = vec![Program {
        routines: vec![Routine::ladder(
            "R",
            vec![
                Rung::ladder(0, node),
                Rung::ladder(1, ins("OTE", &["Fine_Tag"])),
            ],
        )],
        ..Program::new("P")
    }];
    let index = build(&project);
    assert!(index.lookup("Deep_Tag").is_none());
    assert_eq!(index.lookup("Fine_Tag").unwrap().references.len(), 1);
    assert_eq!(index.diagnostics().len(), 1);
    assert_eq!(index.diagnostics()[0].code, "rung-too-deep");
    assert_eq!(
        index.diagnostics()[0].location,
        Location::routine("P", "R").with_rung(0)
    );
    assert_eq!(index.unread().rungs, 1);
}

#[test]
fn odd_but_legal_shapes() {
    let mut project = Project::new(SourceFormat::RungJson, Convention::Rockwell, "test");
    let c = &mut project.controller;
    // Empty names, a tag that is its own alias, a program and an Add-On
    // Instruction with one name, two programs with one name, a rung with no
    // instructions, an instruction with no operands, a routine named twice.
    c.tags = vec![
        tag("", "BOOL"),
        Tag {
            alias_for: Some("Self".into()),
            ..tag("Self", "BOOL")
        },
        Tag {
            alias_for: Some("".into()),
            ..tag("Empty_Alias", "BOOL")
        },
        Tag {
            alias_for: Some("Gone.Member[3]".into()),
            ..tag("Dangling", "BOOL")
        },
    ];
    c.add_ons = vec![AddOn {
        name: "Twin".into(),
        routines: vec![Routine::ladder("Logic", vec![])],
        ..AddOn::default()
    }];
    let routine = |name: &str| {
        Routine::ladder(
            name,
            vec![
                Rung::ladder(0, Node::wire()),
                Rung::ladder(0, Instruction::new("").into()),
                Rung::ladder(
                    u32::MAX,
                    series(vec![
                        ins("XIC", &[""]),
                        ins("Twin", &["Self"]),
                        jsr(""),
                        jsr("R"),
                    ]),
                ),
            ],
        )
    };
    c.programs = vec![
        Program {
            routines: vec![routine("R"), routine("R"), routine("")],
            ..Program::new("Twin")
        },
        Program {
            routines: vec![routine("R")],
            main_routine: Some("".into()),
            ..Program::new("Twin")
        },
        Program::new(""),
    ];
    let index = build(&project);
    exercise(
        &index,
        &["Twin".into(), "Self".into(), "R".into(), "".into()],
    );
    assert_eq!(index.lookup("Self").unwrap().references.len(), 4);
    assert!(index.lookup("Self").unwrap().aliases.is_empty());
    let report = index.usage();
    assert!(names_of(&report.unused).contains(&"Dangling"));
    // The recursive JSR(R) is a call like any other.
    assert!(!index.call_graph().callers_of("Twin", "R").is_empty());
}

#[test]
fn one_enormous_rung_gives_a_bounded_answer() {
    // XIC(A) OTE(A) over and over in one rung: every coil has all the
    // contacts before it in front of it.
    let set = logix();
    let rung = |pairs: usize| {
        let mut nodes = Vec::with_capacity(pairs * 2);
        for _ in 0..pairs {
            nodes.push(set.instruction("XIC", &["A"]).into());
            nodes.push(set.instruction("OTE", &["A"]).into());
        }
        let mut project = Project::new(SourceFormat::RungJson, Convention::Rockwell, "test");
        project.controller.programs = vec![Program {
            routines: vec![Routine::ladder("R", vec![Rung::ladder(0, series(nodes))])],
            ..Program::new("P")
        }];
        build(&project)
    };

    // Past MAX_FLOW_STEPS the uses are indexed and the power flow is not
    // worked out; the index says so.
    let huge = 50_000;
    let index = rung(huge);
    assert_eq!(index.lookup("A").unwrap().references.len(), huge * 2);
    assert_eq!(index.diagnostics()[0].code, "rung-too-large");
    let writers = index.turns_on("A");
    assert_eq!(writers.len(), huge);
    assert!(writers
        .iter()
        .all(|w| w.flow_skipped && w.conditions.is_empty()));
    let driven = index.drives("A");
    assert_eq!(driven.len(), 1);
    assert!(driven[0].flow_skipped && driven[0].outputs.is_empty());

    // Below it, long lists are cut and what is cut is counted.
    let pairs = MAX_FLOW_STEPS / 2;
    let index = rung(pairs);
    assert!(index.diagnostics().is_empty());
    let writers = index.turns_on("A");
    assert_eq!(writers.len(), pairs);
    assert_eq!(
        (writers[0].conditions.len(), writers[0].conditions_omitted),
        (1, 0)
    );
    let last = writers.last().unwrap();
    assert_eq!(
        (last.conditions.len(), last.conditions_omitted),
        (MAX_LISTED, pairs - MAX_LISTED)
    );
    assert!(!last.flow_skipped);

    let driven = index.drives("A");
    assert_eq!(driven.len(), 1);
    assert_eq!(
        (driven[0].conditions.len(), driven[0].conditions_omitted),
        (MAX_LISTED, pairs - MAX_LISTED)
    );
    assert_eq!(
        (driven[0].outputs.len(), driven[0].outputs_omitted),
        (MAX_LISTED, pairs - MAX_LISTED)
    );
    assert_eq!(index.card("A").unwrap().drives, 1);
}

#[test]
fn one_instruction_with_thousands_of_operands_keeps_a_small_index() {
    // JSR(x,p0,p1,...): each operand gets a reference, and each reference
    // carries a context line. The context must be cut, or the index grows
    // with the square of the operand count.
    let operands = 20_000;
    let mut texts = vec!["Sub".to_string(), "0".to_string()];
    texts.extend((0..operands).map(|n| format!("p{n}")));
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    let jsr = logix().instruction("JSR", &refs);
    let mut project = Project::new(SourceFormat::RungJson, Convention::Rockwell, "test");
    project.controller.programs = vec![Program {
        routines: vec![Routine::ladder(
            "R",
            vec![Rung::ladder(0, series(vec![jsr.into()]))],
        )],
        ..Program::new("P")
    }];
    let index = build(&project);
    let mut references = 0usize;
    let mut context_bytes = 0usize;
    for entry in index.tags() {
        for reference in &entry.references {
            references += 1;
            context_bytes += reference.context.len();
            assert!(reference.context.chars().count() <= 201, "context is cut");
        }
    }
    assert!(references >= operands, "{references} references");
    // 200 characters and the mark, at most four bytes each.
    assert!(context_bytes <= references * 804);
}

fn names_of(list: &[TagSummary]) -> Vec<&str> {
    list.iter().map(|t| t.name.as_str()).collect()
}

#[test]
fn a_project_from_untrusted_json_is_indexed() {
    // Fields missing, unknown operand kinds left at their defaults, text
    // where logic was expected.
    let json = r##"{
        "source": {"convention": "siemens"},
        "controller": {
            "tags": [{"name": "\"quoted\""}, {"name": "#hash"}, {"name": "a.b"}],
            "programs": [{
                "name": "\"B\"",
                "tags": [{"name": "x"}],
                "routines": [
                    {"name": "r", "body": {"rungs": [
                        {"number": 4294967295, "content": {"ladder": {"instruction": {"mnemonic": "\u0000", "operands": [
                            {"value": {"text": "\"quoted\".x[#hash[\"a.b\"]]"}},
                            {"value": {"power": {"series": []}}},
                            {"value": "empty"}
                        ]}}}},
                        {"content": {"text": {"language": "structured_text", "lines": ["#x := \"quoted\"; (*", "*) \"B\"(#x);"]}}}
                    ]}},
                    {"name": "t", "language": "structured_text", "body": {"text": ["(* open", "still open"]}}
                ]
            }]
        }
    }"##;
    let project: Project = serde_json::from_str(json).unwrap();
    let index = build(&project);
    exercise(&index, &["\"quoted\"".into(), "#x".into(), "x".into()]);
    assert_eq!(index.lookup_in("\"B\"", "#x").unwrap().writers().len(), 1);
}
