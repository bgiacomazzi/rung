//! Files made by hand in which one entry of a table is named by many
//! others, or stands for much more than it holds. Each is a megabyte or a
//! few on disk and would be a project of hundreds of megabytes, or minutes
//! of work. What is put together from the tables counts against the limit
//! the members were expanded within, so each is refused, and the same file
//! with few such names is read.

use crate::comments::testing::{description, routine_text};
use crate::comps::testing::payload;
use crate::container::testing::container;
use crate::dat::testing::dat;
use crate::dat::MAGIC_FAFA;
use crate::nameless::testing::object;
use crate::regions::testing::{region, regnlink, utf16};
use crate::synthetic_tests::{
    collection, object_record, quick_info, routine, tag, xml, CLASS_PROGRAM, END,
    PROGRAM_COMMENT_ID,
};
use crate::AcdReader;
use rung_model::reader::{ReadError, ReadOptions, Reader, Source};
use rung_model::Project;

const LADDER: u16 = 1;
const FUNCTION_BLOCK: u16 = 2;
/// The limit the hostile files are read within.
const LIMIT: u64 = 16 * 1024 * 1024;
/// The key the comments of the program's routines are filed under.
const PROGRAM_KEY: u32 = ((PROGRAM_COMMENT_ID as u32) << 16) | CLASS_PROGRAM as u32;

type Record = (u16, Vec<u8>);

/// A controller with one program (object 10, routines below 11), tags
/// below 3 and data types below 5, and `more` records after them.
fn comps(more: Vec<Record>) -> Vec<u8> {
    let mut records = vec![
        object_record(1, 0, "Line1", &payload(0x8E, 0, &[], &[])),
        collection(2, 1, "RxProgramCollection"),
        collection(3, 1, "RxTagCollection"),
        collection(5, 1, "RxDataTypeCollection"),
        object_record(
            10,
            2,
            "Filler",
            &payload(CLASS_PROGRAM, PROGRAM_COMMENT_ID, &[], &[]),
        ),
        collection(11, 10, "RxRoutineCollection"),
    ];
    records.extend(more);
    dat(&records)
}

fn fafa(bodies: Vec<Vec<u8>>) -> Vec<u8> {
    dat(&bodies
        .into_iter()
        .map(|body| (MAGIC_FAFA, body))
        .collect::<Vec<_>>())
}

fn read(members: &[(&str, &[u8])], limit: u64) -> Result<Project, ReadError> {
    let mut all: Vec<(&str, &[u8])> = Vec::new();
    let quick = quick_info("34.01");
    all.push(("QuickInfo.XML", &quick));
    all.extend_from_slice(members);
    let bytes = container(&all);
    let options = ReadOptions {
        max_expanded_bytes: limit,
        ..ReadOptions::default()
    };
    AcdReader.read(
        &Source::File {
            name: "Line1.ACD",
            bytes: &bytes,
        },
        &options,
    )
}

fn refused(result: Result<Project, ReadError>) -> bool {
    matches!(result, Err(ReadError::Refused { .. }))
}

/// `count` routines of the program in `language`, with ids from 1000 and
/// the own id `own_id(index)`.
fn routines(count: u32, language: u16, own_id: impl Fn(u32) -> u16) -> Vec<Record> {
    (0..count)
        .map(|index| routine(1000 + index, &format!("R{index}"), own_id(index), language))
        .collect()
}

#[test]
fn a_rung_on_the_chains_of_many_routines_counts_for_each() {
    // One rung of 20 kB on the chain of every routine.
    let file = |count: u32| {
        let links: Vec<_> = (0..count)
            .flat_map(|index| {
                [
                    (0, 0, 1000 + index, 1000 + index, 100),
                    (0, 1, 1000 + index, 100, END),
                ]
            })
            .collect();
        read(
            &[
                (
                    "Comps.Dat",
                    &comps(routines(count, LADDER, |index| index as u16 + 1)),
                ),
                (
                    "SbRegion.Dat",
                    &fafa(vec![region(100, "Rung NT", &utf16(&"x".repeat(20_000)))]),
                ),
                ("RegnLink.Dat", &regnlink(&links)),
            ],
            LIMIT,
        )
    };
    assert!(refused(file(2000)));
    let few = file(3).unwrap();
    assert_eq!(few.controller.programs[0].routines.len(), 3);
}

#[test]
fn references_written_as_names_count_as_written() {
    // A rung of 400,000 references, three bytes each, to a name of 60.
    let file = |references: usize, limit: u64| {
        let text = format!("XIC({});", "@50@".repeat(references));
        let mut records = routines(1, LADDER, |_| 1);
        records.push(object_record(
            0x50,
            3,
            &"N".repeat(60),
            &payload(0x6B, 0, &[], &[]),
        ));
        read(
            &[
                ("Comps.Dat", &comps(records)),
                (
                    "SbRegion.Dat",
                    &fafa(vec![region(100, "Rung NT", &utf16(&text))]),
                ),
                (
                    "RegnLink.Dat",
                    &regnlink(&[(0, 0, 1000, 1000, 100), (0, 1, 1000, 100, END)]),
                ),
            ],
            limit,
        )
    };
    assert!(refused(file(400_000, LIMIT)));
    assert!(file(400_000, 4 * LIMIT).is_ok());
}

#[test]
fn comments_find_their_rungs_without_going_through_the_chain_for_each() {
    // 60,000 rungs and a comment for each, listed backwards: each comment
    // looked for along the whole chain would be 3,600,000,000 steps.
    const RUNGS: u32 = 60_000;
    let region = |rung: u32| 100_000 + rung;
    let mut links = vec![(0, 0, 1000, 1000, region(1))];
    links.extend((1..=RUNGS).map(|rung| {
        (
            0,
            rung as u16,
            1000,
            region(rung),
            if rung == RUNGS { END } else { region(rung + 1) },
        )
    }));
    // Two rungs share the key 7 of the comment "seven", which then names neither.
    links[8].1 = 7;
    let comments: Vec<Vec<u8>> = (1..=RUNGS)
        .rev()
        .map(|rung| routine_text(PROGRAM_KEY, 1, Some(rung as u16), &format!("c{rung}")))
        .collect();
    let started = std::time::Instant::now();
    let project = read(
        &[
            ("Comps.Dat", &comps(routines(1, LADDER, |_| 1))),
            ("RegnLink.Dat", &regnlink(&links)),
            ("Comments.Dat", &fafa(comments)),
        ],
        ReadOptions::default().max_expanded_bytes,
    )
    .unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}",
        started.elapsed()
    );
    let rungs = match &project.controller.programs[0].routines[0].body {
        rung_model::RoutineBody::Rungs(rungs) => rungs,
        other => panic!("{other:?}"),
    };
    assert_eq!(rungs.len(), RUNGS as usize);
    assert_eq!(rungs[0].comment.as_deref(), Some("c1"));
    assert_eq!(rungs[59_999].comment.as_deref(), Some("c60000"));
    assert_eq!(rungs[6].comment, None);
    assert_eq!(rungs[7].comment, None);
}

#[test]
fn a_description_shared_by_many_routines_counts_for_each() {
    // Every routine states the own id 1, whose description is 100 kB.
    let file = |count: u32| {
        read(
            &[
                ("Comps.Dat", &comps(routines(count, LADDER, |_| 1))),
                (
                    "Comments.Dat",
                    &fafa(vec![routine_text(
                        PROGRAM_KEY,
                        1,
                        None,
                        &"d".repeat(100_000),
                    )]),
                ),
            ],
            LIMIT,
        )
    };
    assert!(refused(file(2000)));
    assert!(file(3).unwrap().controller.programs[0]
        .routines
        .iter()
        .all(|routine| routine.description.is_some()));
}

#[test]
fn a_description_shared_by_many_tags_counts_for_each() {
    // Every controller tag has the comment key of the one description.
    let file = |count: u32| {
        let tags = (0..count)
            .map(|index| tag(1000 + index, &format!("T{index}"), 0, 0x01, 0, false, false))
            .collect();
        read(
            &[
                ("Comps.Dat", &comps(tags)),
                (
                    "Comments.Dat",
                    &fafa(vec![description(0x6B, 0, 0, &"d".repeat(100_000))]),
                ),
            ],
            LIMIT,
        )
    };
    assert!(refused(file(2000)));
    assert!(file(3)
        .unwrap()
        .controller
        .tags
        .iter()
        .all(|tag| tag.description.is_some()));
}

#[test]
fn the_members_of_a_type_listed_once_count_for_every_type_of_that_name() {
    // A thousand data types named `T`, and one list of a thousand members.
    let file = |count: u32| {
        let types = (0..count)
            .map(|index| {
                object_record(
                    1000 + index,
                    5,
                    "T",
                    &payload(0x6C, 0, &[], &[(0x67, vec![0; 4]), (0x69, vec![0; 4])]),
                )
            })
            .collect();
        let members = "<Member Name=\"Speed\" DataType=\"DINT\"/>".repeat(1000);
        let listed = xml(&format!("<LogixTagInfo><DataTypes><DataType Name=\"T\"><Members>{members}</Members></DataType></DataTypes></LogixTagInfo>"));
        read(
            &[("Comps.Dat", &comps(types)), ("TagInfo.XML", &listed)],
            LIMIT,
        )
    };
    assert!(refused(file(1000)));
    assert_eq!(
        file(3).unwrap().controller.data_types[2].members.len(),
        1000
    );
}

#[test]
fn objects_below_more_than_one_routine_count_for_each() {
    // Every routine is, in the file of unnamed objects, the child of the
    // one before it, and below the last is a sheet whose compiled text is
    // 50 kB: each routine is given that text and walks all that follow it.
    let file = |count: u32| {
        let sheet = 5000;
        let mut below: Vec<Vec<u8>> = (1..count)
            .map(|index| object(1000 + index, 999 + index, &[]))
            .collect();
        below.push(object(sheet, 999 + count, &[]));
        read(
            &[
                (
                    "Comps.Dat",
                    &comps(routines(count, FUNCTION_BLOCK, |index| index as u16 + 1)),
                ),
                (
                    "SbRegion.Dat",
                    &fafa(vec![region(100, "REGION NT", &utf16(&"x".repeat(50_000)))]),
                ),
                (
                    "RegnLink.Dat",
                    &regnlink(&[(0, 0, sheet, sheet, 100), (0, 1, sheet, 100, END)]),
                ),
                ("Nameless.Dat", &fafa(below)),
            ],
            LIMIT,
        )
    };
    assert!(refused(file(2000)));
    assert_eq!(file(3).unwrap().controller.programs[0].routines.len(), 3);
}
