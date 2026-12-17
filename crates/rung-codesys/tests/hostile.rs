//! Damaged and hostile files: every one is an error or a project with
//! diagnostics. None may panic, hang or allocate past the caps.

mod support;

use rung_codesys::Allowance;
use rung_model::reader::{ReadError, ReadOptions};
use support::*;

fn read(bytes: &[u8]) -> Result<rung_model::Project, ReadError> {
    rung_codesys::read_bytes("hostile.project", bytes, &ReadOptions::default())
}

/// A small deterministic generator, so that a failure can be repeated.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn a_truncated_file_is_an_error_at_every_length() {
    let bytes = sample().zip();
    let step = (bytes.len() / 400).max(1);
    for length in (0..bytes.len())
        .step_by(step)
        .chain([1, 3, 4, 15, 16, 17, 21, 22])
    {
        let cut = &bytes[..length.min(bytes.len() - 1)];
        assert!(
            read(cut).is_err(),
            "a file cut to {} bytes read as a project",
            cut.len()
        );
    }
}

#[test]
fn flipped_bits_in_the_zip_never_panic() {
    let bytes = sample().zip();
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    for _ in 0..3_000 {
        let mut damaged = bytes.clone();
        for _ in 0..(1 + dice.next() % 3) {
            let at = (dice.next() % damaged.len() as u64) as usize;
            damaged[at] ^= 1 << (dice.next() % 8);
        }
        let _ = read(&damaged);
    }
}

/// Members are damaged before they are packed, so the zip itself is sound
/// and the damage reaches the object decoder.
#[test]
fn flipped_bits_and_cut_members_inside_a_sound_zip_never_panic() {
    let builder = sample();
    let members = builder.all_members();
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    for round in 0..4_000 {
        let mut damaged = members.clone();
        let which = (dice.next() % damaged.len() as u64) as usize;
        let bytes = &mut damaged[which].1;
        if bytes.is_empty() {
            continue;
        }
        if round % 4 == 0 {
            let keep = (dice.next() % bytes.len() as u64) as usize;
            bytes.truncate(keep);
        } else {
            for _ in 0..(1 + dice.next() % 4) {
                let at = (dice.next() % bytes.len() as u64) as usize;
                bytes[at] ^= 1 << (dice.next() % 8);
            }
        }
        if let Ok(project) = read(&pack(&damaged)) {
            // Whatever was read stays small: nothing was invented from a count.
            assert!(project.controller.programs.len() <= 8);
        }
    }
}

fn with_member(name_ends: &str, change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let builder = sample();
    let mut members = builder.all_members();
    let member = members
        .iter_mut()
        .find(|(name, _)| name.ends_with(name_ends))
        .unwrap();
    change(&mut member.1);
    pack(&members)
}

#[test]
fn counts_that_lie_do_not_allocate() {
    // A string table that claims four thousand million entries.
    let bytes = with_member("string_table__.auxiliary", |table| {
        table.splice(0..1, [0xff, 0xff, 0xff, 0xff, 0x0f]);
    });
    assert!(matches!(read(&bytes), Err(ReadError::Malformed { .. })));

    // A schema table that claims as many schemas, and one with as many fields.
    let bytes = with_member("schema_table__.auxiliary", |table| {
        table.splice(0..1, [0xff, 0xff, 0xff, 0xff, 0x0f]);
    });
    assert!(matches!(read(&bytes), Err(ReadError::Malformed { .. })));
    let bytes = with_member("schema_table__.auxiliary", |table| {
        table.splice(3..4, [0xff, 0xff, 0xff, 0xff, 0x0f]);
    });
    assert!(matches!(read(&bytes), Err(ReadError::Malformed { .. })));

    // A string whose stated length runs past the table.
    let bytes = with_member("string_table__.auxiliary", |table| {
        table.splice(2..3, [0xff, 0xff, 0xff, 0x7f]);
    });
    assert!(matches!(read(&bytes), Err(ReadError::Malformed { .. })));
}

#[test]
fn a_member_whose_lengths_lie_is_an_unreadable_object_not_a_crash() {
    // Data length far past the end of the member, in every object.
    let builder = sample();
    let mut members = builder.all_members();
    for (name, bytes) in &mut members {
        if name.ends_with(".object") {
            bytes[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        }
    }
    let project = read(&pack(&members)).unwrap();
    assert!(project.controller.programs.is_empty());
    assert!(project
        .diagnostics
        .iter()
        .any(|d| d.code == "objects-unreadable"));

    // The same in every description: nothing of the project is left.
    let mut members = builder.all_members();
    for (name, bytes) in &mut members {
        if name.ends_with(".meta") {
            bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        }
    }
    assert!(matches!(
        read(&pack(&members)),
        Err(ReadError::Malformed { .. })
    ));
}

#[test]
fn a_list_that_claims_more_elements_than_bytes_is_refused() {
    let mut tables = Tables::default();
    let object = obj(POU, vec![("Items", V::List(vec![V::Int(1)]))]);
    let mut member = tables.member(&object);
    // 0x0f, schema 1, then the list: 0x41, count. Raise the count.
    let at = 20 + 3;
    assert_eq!(member[at], 1);
    member.splice(at..=at, [0xff, 0xff, 0xff, 0xff, 0x0f]);
    let length = (member.len() - 20) as u32;
    member[16..20].copy_from_slice(&length.to_le_bytes());
    let strings =
        rung_codesys::tables::Strings::parse(&tables.string_table(), &Allowance::new(u64::MAX))
            .unwrap();
    let schemas = rung_codesys::tables::Schemas::parse(
        &tables.schema_table(),
        &strings,
        &Allowance::new(u64::MAX),
    )
    .unwrap();
    let error =
        rung_codesys::member::decode(&member, &strings, &schemas, &Allowance::new(u64::MAX))
            .unwrap_err();
    assert!(error.0.contains("larger than the data"), "{}", error.0);
}

#[test]
fn objects_nested_past_the_cap_are_refused() {
    let mut tables = Tables::default();
    let mut value = V::Int(1);
    for _ in 0..5_000 {
        value = V::List(vec![value]);
    }
    let member = tables.member(&obj(POU, vec![("Deep", value)]));
    let strings =
        rung_codesys::tables::Strings::parse(&tables.string_table(), &Allowance::new(u64::MAX))
            .unwrap();
    let schemas = rung_codesys::tables::Schemas::parse(
        &tables.schema_table(),
        &strings,
        &Allowance::new(u64::MAX),
    )
    .unwrap();
    let error =
        rung_codesys::member::decode(&member, &strings, &schemas, &Allowance::new(u64::MAX))
            .unwrap_err();
    assert!(error.0.contains("nested"), "{}", error.0);
}

#[test]
fn a_parent_chain_that_loops_ends() {
    let mut b = Builder::default();
    // Two folders that name each other as parent, and a program under one.
    let first = "00000001-0000-4000-8000-000000000000";
    let second = "00000002-0000-4000-8000-000000000000";
    assert_eq!(b.add(second, "A", DEVICE, obj(DEVICE, vec![])), first);
    assert_eq!(b.add(first, "B", DEVICE, obj(DEVICE, vec![])), second);
    b.add(first, "P", POU, code("PROGRAM P", ";"));
    let project = read(&b.zip()).unwrap();
    assert_eq!(project.controller.programs.len(), 1);
}

#[test]
fn the_size_limits_in_the_options_are_respected() {
    let bytes = sample().zip();
    let options = ReadOptions {
        max_expanded_bytes: 64,
        ..ReadOptions::default()
    };
    let error = rung_codesys::read_bytes("big.project", &bytes, &options).unwrap_err();
    assert!(
        matches!(
            error,
            ReadError::Refused { .. } | ReadError::TooLarge { .. }
        ),
        "{error:?}"
    );
}

#[test]
fn a_member_name_from_the_file_cannot_reach_outside_the_project() {
    // A description whose identifier is a path: it is not a GUID, so no
    // member is looked up by it and the object is left out.
    let mut tables = Tables::default();
    let meta = obj(
        META,
        vec![
            ("Guid", guid("../../../etc/passwd")),
            ("ParentGuid", guid(NO_PARENT)),
            ("Name", text("x")),
            ("TypeGuid", guid(POU)),
        ],
    );
    let good = sample();
    let mut members = good.all_members();
    // The extra description brings its own tables, as a member may.
    let mut data = tables.member(&meta);
    let (strings, schemas) = (tables.string_table(), tables.schema_table());
    let body = data.split_off(20);
    data[8..12].copy_from_slice(&(strings.len() as u32).to_le_bytes());
    data[12..16].copy_from_slice(&(schemas.len() as u32).to_le_bytes());
    data.extend(strings);
    data.extend(schemas);
    data.extend(body);
    members.push((
        "ffffffff-0000-4000-8000-000000000000.meta".to_string(),
        data,
    ));
    let project = read(&pack(&members)).unwrap();
    assert_eq!(project.controller.programs.len(), 3);
    assert!(project
        .diagnostics
        .iter()
        .any(|d| d.code == "objects-unreadable"));
}

const NETWORK: &str = "d9a99d73-b633-47db-b876-a752acb25871";
const ASSIGN: &str = "9873c309-1f09-4ebf-9078-42d8057ef11b";
const BOX: &str = "acfc6f68-8e3a-4af5-bf81-3dd512095a46";
const TREE_OPERAND: &str = "9de7f100-1b87-424c-a62e-45b0cfc85ed2";
const OPERAND: &str = "c9b2f165-48a2-4a45-8326-3952d8a3d708";
const STORED_RESULT: &str = "b1d55618-017c-4bc5-990a-55c2f27d9d3a";
const OUTPUTS: &str = "f40d3e09-c02c-4522-a88c-dac23558cfc4";

fn variable(name: &str) -> V {
    obj(
        OPERAND,
        vec![
            ("Operand", text(name)),
            ("Type", text("BOOL")),
            ("Boolean", V::Bool(true)),
        ],
    )
}

fn contact(name: &str) -> V {
    obj(TREE_OPERAND, vec![("Operand", variable(name))])
}

fn gate(name: &str, kind: &str, inputs: Vec<V>) -> V {
    obj(
        BOX,
        vec![
            ("BoxType", text(name)),
            ("CallType", named(kind)),
            ("InputItems", V::List(inputs)),
        ],
    )
}

fn assign(value: V, target: &str) -> V {
    obj(
        ASSIGN,
        vec![
            ("RValue", value),
            (
                "OutputItems",
                obj(
                    OUTPUTS,
                    vec![("OutputItems", V::List(vec![variable(target)]))],
                ),
            ),
        ],
    )
}

fn stored(number: i32, input: Option<V>) -> V {
    let mut fields = vec![("VarId", V::Int(number))];
    fields.extend(input.map(|input| ("Input", input)));
    obj(STORED_RESULT, fields)
}

/// Reads one network in the ladder view and in the diagram view. Each must
/// come out as a rung no deeper than the model allows, or as text.
fn read_network(items: Vec<V>) -> Vec<bool> {
    let mut drawn = Vec::new();
    for view in ["Ld", "Fbd"] {
        let network = obj(NETWORK, vec![("NetworkItems", V::List(items.clone()))]);
        let pou = obj(
            POU,
            vec![
                ("Interface", interface("PROGRAM Networks")),
                (
                    "Implementation",
                    obj(
                        NETWORK_EDITOR,
                        vec![
                            ("DefaultViewMode", named(view)),
                            ("NetworkList", V::List(vec![network])),
                        ],
                    ),
                ),
            ],
        );
        let mut b = sample();
        b.add(NO_PARENT, "Networks", POU, pou);
        let project = read(&b.zip()).unwrap();
        // A member nested past the decoder's cap is refused whole.
        let Some(program) = project
            .controller
            .programs
            .iter()
            .find(|p| p.name == "Networks")
        else {
            drawn.push(false);
            continue;
        };
        let rung_model::RoutineBody::Rungs(rungs) = &program.routines[0].body else {
            panic!("expected rungs")
        };
        drawn.push(match &rungs[0].content {
            rung_model::RungContent::Ladder(node) => {
                assert!(node.depth() <= rung_model::MAX_NODE_DEPTH);
                true
            }
            _ => false,
        });
    }
    drawn
}

#[test]
fn stored_results_that_loop_never_recurse() {
    // A result stored from itself, two that store each other, one used
    // and never stored, one stored twice.
    let itself = vec![
        stored(
            1,
            Some(gate("AND", "And", vec![stored(1, None), contact("a")])),
        ),
        assign(stored(1, None), "x"),
    ];
    assert_eq!(read_network(itself), [false, false]);
    let each_other = vec![
        stored(
            1,
            Some(gate("AND", "And", vec![stored(2, None), contact("a")])),
        ),
        stored(
            2,
            Some(gate("AND", "And", vec![stored(1, None), contact("b")])),
        ),
        assign(stored(2, None), "x"),
    ];
    assert_eq!(read_network(each_other), [false, false]);
    assert_eq!(
        read_network(vec![assign(stored(i32::MIN, None), "x")]),
        [false, false]
    );
    let twice = vec![
        stored(
            i32::MAX,
            Some(gate("OR", "Or", vec![contact("a"), contact("b")]))
        );
        2
    ];
    assert_eq!(read_network(twice), [false, false]);
}

#[test]
fn a_long_chain_of_stored_results_is_text_not_a_deep_drawing() {
    let mut items = vec![stored(
        0,
        Some(gate("OR", "Or", vec![contact("a"), contact("b")])),
    )];
    for number in 1..5_000 {
        items.push(stored(
            number,
            Some(gate(
                "AND",
                "And",
                vec![stored(number - 1, None), contact("c")],
            )),
        ));
        items.push(assign(stored(number - 1, None), "x"));
    }
    items.push(assign(stored(4_999, None), "y"));
    assert_eq!(read_network(items), [false, false]);
}

#[test]
fn many_rows_from_one_stored_result_are_read_in_one_pass() {
    // Wide, not deep: 4,000 rows leave one stored result. The names differ
    // so that the member does not compress like an archive made to fill
    // memory, which the zip reader refuses.
    let mut items = vec![stored(
        7,
        Some(gate("OR", "Or", vec![contact("a"), contact("b")])),
    )];
    items.extend((0..4_000u32).map(|row| {
        let name = format!("{:08x}", row.wrapping_mul(2_654_435_761));
        assign(
            gate("AND", "And", vec![stored(7, None), contact(&name)]),
            &format!("out_{name}"),
        )
    }));
    let started = std::time::Instant::now();
    assert_eq!(read_network(items), [true, true]);
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[test]
fn gates_nested_past_the_caps_are_never_drawn() {
    let mut value = contact("a");
    for _ in 0..120 {
        value = gate("OR", "Or", vec![value, contact("b")]);
    }
    assert_eq!(read_network(vec![assign(value, "x")]), [false, false]);
}

/// A device with an application, for tests that add their own objects.
fn application() -> (Builder, String) {
    let mut b = Builder::default();
    let device = b.add(NO_PARENT, "Controller", DEVICE, obj(DEVICE, vec![]));
    let app = b.add(
        &device,
        "Application",
        APPLICATION,
        obj(APPLICATION, vec![]),
    );
    (b, app)
}

/// A string is stored once and referred to by number. A body of an editor
/// nobody knows is kept as text, value by value, so each reference would be
/// a copy of the string.
fn body_referring_to_one_string(times: usize, length: usize) -> Vec<u8> {
    let long = "x".repeat(length);
    let values = V::List((0..times).map(|_| text(&long)).collect());
    let unknown_editor = "0badc0de-0000-4000-8000-000000000000";
    let (mut b, app) = application();
    b.add(
        &app,
        "Chart",
        POU,
        obj(
            POU,
            vec![(
                "Implementation",
                obj(unknown_editor, vec![("Values", values)]),
            )],
        ),
    );
    b.zip()
}

#[test]
fn many_references_to_one_long_string_count_against_the_allowance() {
    let options = ReadOptions {
        max_expanded_bytes: 16 << 20,
        ..ReadOptions::default()
    };
    let few = body_referring_to_one_string(20, 100_000);
    let project = rung_codesys::read_bytes("few.project", &few, &options).unwrap();
    assert_eq!(project.controller.programs.len(), 1);

    // Two thousand references: 200 MB of text from a file a thousandth the size.
    let many = body_referring_to_one_string(2_000, 100_000);
    assert!(many.len() < 200_000, "{} bytes", many.len());
    let error = rung_codesys::read_bytes("many.project", &many, &options).unwrap_err();
    assert!(matches!(error, ReadError::TooLarge { .. }), "{error:?}");
    assert!(
        error.to_string().contains("expands to more than"),
        "{error}"
    );
    assert!(matches!(
        rung_codesys::latest_change("many.project", &many, &options),
        Ok(Some(_))
    ));
}

#[test]
fn a_schema_with_more_fields_than_the_allowance_has_room_for_is_not_allocated() {
    // One object type with fifty thousand fields, and an object of it cut
    // off after the first: the fields are counted before room is made.
    let fields: Vec<(String, V)> = (0..50_000)
        .map(|at| (format!("f{at}"), V::Int(at)))
        .collect();
    let wide = obj(
        POU,
        fields
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect(),
    );
    let mut tables = Tables::default();
    let member = tables.member(&wide);
    let strings =
        rung_codesys::tables::Strings::parse(&tables.string_table(), &Allowance::new(u64::MAX))
            .unwrap();
    let schemas = rung_codesys::tables::Schemas::parse(
        &tables.schema_table(),
        &strings,
        &Allowance::new(u64::MAX),
    )
    .unwrap();
    assert!(
        rung_codesys::member::decode(&member, &strings, &schemas, &Allowance::new(u64::MAX))
            .is_ok()
    );
    let error = rung_codesys::member::decode(&member, &strings, &schemas, &Allowance::new(1 << 20))
        .unwrap_err();
    assert!(
        error.0.contains("more than the size allowed"),
        "{}",
        error.0
    );
}

#[test]
fn members_that_claim_one_guid_are_one_object() {
    let (mut b, app) = application();
    let pou = b.add(&app, "p000", POU, code("PROGRAM p000", ";"));
    // Three hundred more descriptions of the same object, and as many
    // methods under it, named so that they sort between one another.
    for at in 1..=300 {
        let again = obj(
            META,
            vec![
                ("Guid", guid(&pou)),
                ("ParentGuid", guid(&app)),
                ("Name", text(&format!("p{at:03}"))),
                ("TypeGuid", guid(POU)),
            ],
        );
        let again = b.tables.member(&again);
        b.members
            .push((format!("{at:08x}-1111-4000-8000-000000000000.meta"), again));
        let method = obj(
            META,
            vec![
                (
                    "Guid",
                    guid(&format!("{at:08x}-2222-4000-8000-000000000000")),
                ),
                ("ParentGuid", guid(&pou)),
                ("Name", text(&format!("p{at:03}x"))),
                ("TypeGuid", guid(METHOD)),
            ],
        );
        let method = b.tables.member(&method);
        b.members
            .push((format!("{at:08x}-2222-4000-8000-000000000000.meta"), method));
    }
    let project = read(&b.zip()).unwrap();
    assert_eq!(project.controller.programs.len(), 1);
    // Each method without content is counted once, not once per description.
    let unread = project
        .diagnostics
        .iter()
        .find(|note| note.code == "objects-unreadable")
        .unwrap();
    assert!(
        unread.message.starts_with("300 object(s)"),
        "{}",
        unread.message
    );
}

#[test]
fn asking_whose_a_damaged_file_is_never_panics() {
    let bytes = sample().zip();
    let options = ReadOptions::default();
    assert!(rung_codesys::claims("line.zip", &bytes, &options));
    let mut dice = Dice(0x6a09_e667_f3bc_c908);
    for round in 0..2_000 {
        let mut damaged = bytes.clone();
        if round % 4 == 0 {
            damaged.truncate((dice.next() % bytes.len() as u64) as usize);
        } else {
            let at = (dice.next() % damaged.len() as u64) as usize;
            damaged[at] ^= 1 << (dice.next() % 8);
        }
        let _ = rung_codesys::claims("line.project", &damaged, &options);
        let _ = rung_codesys::latest_change("line.project", &damaged, &options);
    }
    // A zip the caps refuse is this reader's to refuse only under its own names.
    let small = ReadOptions {
        max_expanded_bytes: 64,
        ..ReadOptions::default()
    };
    assert!(rung_codesys::claims("line.project", &bytes, &small));
    assert!(!rung_codesys::claims("line.zip", &bytes, &small));
    assert!(!rung_codesys::claims("line.zap19", &bytes, &small));
}

/// What the members of a project expand to, all together.
fn expanded_size(members: &[(String, Vec<u8>)]) -> u64 {
    members.iter().map(|(_, bytes)| bytes.len() as u64).sum()
}

fn too_large(name: &str, bytes: &[u8], options: &ReadOptions) {
    let error = rung_codesys::read_bytes(name, bytes, options).unwrap_err();
    assert!(
        matches!(error, ReadError::TooLarge { .. }),
        "{name}: {error:?}"
    );
}

#[test]
fn the_shared_tables_count_against_the_allowance_before_they_are_built() {
    // A string table with two hundred thousand more entries than it needs,
    // each a few bytes in the file and several times that in memory.
    let padding = 200_000u32;
    let mut members = sample().all_members();
    let honest =
        rung_codesys::read_bytes("honest.project", &pack(&members), &ReadOptions::default())
            .unwrap();
    let table = &mut members
        .iter_mut()
        .find(|(name, _)| name.ends_with("string_table__.auxiliary"))
        .unwrap()
        .1;
    let count = u32::from(table[0]);
    assert!(count < 0x80, "the sample's string count is one byte");
    let mut padded = Vec::new();
    varint(count + padding, &mut padded);
    padded.extend(&table[1..]);
    for at in 0..padding {
        varint(0x0100_0000 + at, &mut padded);
        padded.push(0);
    }
    *table = padded;
    let bytes = pack(&members);
    // With room to spare it is the same project.
    let roomy =
        rung_codesys::read_bytes("padded.project", &bytes, &ReadOptions::default()).unwrap();
    assert_eq!(roomy.fingerprint(), honest.fingerprint());
    // With room for the file's own bytes and a little more, it is too large:
    // the table would take several megabytes that nobody allowed.
    let tight = ReadOptions {
        max_expanded_bytes: expanded_size(&members) + 256 * 1024,
        ..ReadOptions::default()
    };
    too_large("padded.project", &bytes, &tight);

    // The same for a schema with two hundred thousand fields.
    let mut members = sample().all_members();
    let table = &mut members
        .iter_mut()
        .find(|(name, _)| name.ends_with("schema_table__.auxiliary"))
        .unwrap()
        .1;
    let count = u32::from(table[0]);
    assert!(count < 0x7f, "the sample's schema count is one byte");
    let mut wide = vec![table[0] + 1];
    wide.extend(&table[1..]);
    varint(count + 1, &mut wide);
    varint(0, &mut wide);
    varint(padding, &mut wide);
    for _ in 0..padding {
        wide.extend([0x00, 0x00]);
    }
    *table = wide;
    let bytes = pack(&members);
    let roomy = rung_codesys::read_bytes("wide.project", &bytes, &ReadOptions::default()).unwrap();
    assert_eq!(roomy.fingerprint(), honest.fingerprint());
    let tight = ReadOptions {
        max_expanded_bytes: expanded_size(&members) + 256 * 1024,
        ..ReadOptions::default()
    };
    too_large("wide.project", &bytes, &tight);
}

#[test]
fn text_put_together_from_short_lines_counts_against_the_allowance() {
    // Each line of a text document is a few bytes that refer to a string.
    // Many lines that refer to one short string are megabytes of text from
    // kilobytes of file, in every routine that has such a body.
    let line = "x".repeat(60);
    let body = vec![line.as_str(); 20_000].join("\n");
    let (mut b, app) = application();
    for at in 0..8 {
        b.add(&app, &format!("P{at}"), POU, code("PROGRAM P", &body));
    }
    let members = b.all_members();
    let bytes = b.zip();
    let roomy = rung_codesys::read_bytes("lines.project", &bytes, &ReadOptions::default()).unwrap();
    assert_eq!(roomy.controller.programs.len(), 8);
    // Room for one such body and what decoding it takes, not for eight.
    let one_body = 20_000 * 61;
    let tight = ReadOptions {
        max_expanded_bytes: expanded_size(&members) + 3 * one_body,
        ..ReadOptions::default()
    };
    too_large("lines.project", &bytes, &tight);
}

#[test]
fn a_description_too_large_to_decode_is_too_large_not_damaged() {
    // The description of one object holds a list that takes far more room
    // decoded than the allowance has. The project is then too large; it is
    // not a project with one damaged object.
    let (mut b, app) = application();
    b.add(&app, "PLC_PRG", POU, code("PROGRAM PLC_PRG", "x := 1;"));
    let id = "0000ffff-0000-4000-8000-000000000000";
    let meta = obj(
        META,
        vec![
            ("Guid", guid(id)),
            ("ParentGuid", guid(&app)),
            ("Name", text("Wide")),
            ("TypeGuid", guid(POU)),
            ("Timestamp", V::Long(638_000_000_000_000_000)),
            ("Padding", V::List(vec![V::Bool(true); 400_000])),
        ],
    );
    let member = b.tables.member(&meta);
    b.members.push((format!("{id}.meta"), member));
    let members = b.all_members();
    let bytes = b.zip();
    assert!(rung_codesys::read_bytes("wide.project", &bytes, &ReadOptions::default()).is_ok());
    let tight = ReadOptions {
        max_expanded_bytes: expanded_size(&members) + 64 * 1024,
        ..ReadOptions::default()
    };
    too_large("wide.project", &bytes, &tight);
}

#[test]
fn a_date_outside_the_calendar_is_no_date() {
    // The newest change is asked for on its own; a count of steps that is
    // no date (before year one, or past year 9999) must not come back as one.
    let project_with = |timestamp: i64| {
        let mut b = Builder::default();
        b.add(NO_PARENT, "Controller", DEVICE, obj(DEVICE, vec![]));
        let id = "0000fffe-0000-4000-8000-000000000000";
        let meta = obj(
            META,
            vec![
                ("Guid", guid(id)),
                ("ParentGuid", guid(NO_PARENT)),
                ("Name", text("Odd")),
                ("TypeGuid", guid(POU)),
                ("Timestamp", V::Long(timestamp)),
            ],
        );
        let member = b.tables.member(&meta);
        b.members.push((format!("{id}.meta"), member));
        b.zip()
    };
    let options = ReadOptions::default();
    let sound = rung_codesys::latest_change(
        "a.project",
        &project_with(638_000_000_000_000_001),
        &options,
    )
    .unwrap();
    assert_eq!(
        sound,
        Some(638_000_000_000_000_001 / 10_000_000 - 62_135_596_800)
    );
    // The newest count is past the last second of year 9999: there is no
    // date, as there is none on the project shown.
    for odd in [i64::MAX, 3_155_378_976_000_000_000] {
        assert_eq!(
            rung_codesys::latest_change("a.project", &project_with(odd), &options).unwrap(),
            None,
            "{odd}"
        );
        let shown = rung_codesys::read_bytes("a.project", &project_with(odd), &options).unwrap();
        assert!(shown.source.dates.is_empty(), "{odd}");
    }
    // A count before year one is older than any honest one and decides nothing.
    let honest = 638_000_000_000_000_000 / 10_000_000 - 62_135_596_800;
    for odd in [-1, i64::MIN] {
        assert_eq!(
            rung_codesys::latest_change("a.project", &project_with(odd), &options).unwrap(),
            Some(honest),
            "{odd}"
        );
    }
}
