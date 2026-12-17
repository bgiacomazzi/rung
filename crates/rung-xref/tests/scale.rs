//! A project the size of a large plant: tens of thousands of rungs.

mod common;

use common::*;
use rung_model::*;
use rung_xref::*;
use std::time::{Duration, Instant};

const PROGRAMS: usize = 40;
const ROUTINES: usize = 10;
const RUNGS: usize = 50;

/// 40 programs x 10 routines x 50 rungs = 20,000 rungs, 100,000
/// instructions, 20,000 structured text lines, 6,000 declared tags.
fn plant() -> Project {
    let set = logix();
    let ins =
        |mnemonic: &str, operands: &[&str]| -> Node { set.instruction(mnemonic, operands).into() };
    let mut project = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "scale");
    for n in 0..2000 {
        project.controller.tags.push(
            tag(&format!("Global_{n:04}"), "DINT")
                .with_description(format!("Shared value number {n}")),
        );
    }
    for p in 0..PROGRAMS {
        let mut program = Program::new(format!("Area{p:02}"));
        program.main_routine = Some("R00".into());
        for n in 0..100 {
            program.tags.push(
                Tag::new(format!("P{p:02}_Motor{n:02}_Run"), "BOOL")
                    .with_description(format!("Area {p} motor {n} running")),
            );
        }
        for r in 0..ROUTINES {
            let mut rungs = Vec::with_capacity(RUNGS);
            for g in 0..RUNGS {
                let motor = (r * RUNGS + g) % 100;
                let global = (p * 53 + r * 7 + g) % 2000;
                let rung = Rung::ladder(
                    g as u32,
                    Node::series(vec![
                        Node::parallel(vec![
                            ins("XIC", &[&format!("P{p:02}_Motor{motor:02}_Run")]),
                            ins("XIC", &[&format!("Seal_{p}_{r}_{g}.Bit[Global_{global:04}]")]),
                        ]),
                        ins("XIO", &["Estop_Chain.Tripped"]),
                        ins("MOV", &[&format!("Global_{global:04}"), &format!("Speeds[{motor}].Reference")]),
                        ins("OTE", &[&format!("P{p:02}_Motor{:02}_Run", (motor + 1) % 100)]),
                    ]),
                )
                .with_comment(format!("Area {p} routine {r}: start permissive for motor {motor}, interlocked with the estop chain."));
                rungs.push(rung);
            }
            if r == 0 {
                for target in 1..ROUTINES {
                    rungs.push(Rung::ladder(
                        (RUNGS + target) as u32,
                        jsr(&format!("R{target:02}")),
                    ));
                }
            }
            program
                .routines
                .push(Routine::ladder(format!("R{r:02}"), rungs));
        }
        let text: String = (0..500)
            .map(|n| format!("IF Global_{:04} > {n} THEN P{p:02}_Motor{:02}_Run := FALSE; END_IF; // check {n}\n", (p * 31 + n) % 2000, n % 100))
            .collect();
        program
            .routines
            .push(Routine::structured_text("Checks", &text));
        project.controller.programs.push(program);
    }
    project
}

fn timed<T>(what: &str, work: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let out = work();
    let took = start.elapsed();
    println!("{what}: {took:?}");
    (out, took)
}

#[test]
fn twenty_thousand_rungs() {
    let project = plant();
    assert_eq!(
        project.rung_count(),
        PROGRAMS * (ROUTINES * RUNGS + ROUTINES - 1)
    );

    let (index, build_time) = timed("build", || build(&project));

    // Every one of the 20,000 rungs reads the estop chain.
    let estop = index.lookup("Estop_Chain.Tripped").unwrap();
    assert_eq!(estop.references.len(), PROGRAMS * ROUTINES * RUNGS);
    assert!(estop.declaration.is_none());

    // One motor of one area: read once and written once in every second
    // routine in ladder, and written five times in the checks.
    let motor = index.lookup_in("Area07", "P07_Motor42_Run").unwrap();
    assert_eq!(motor.references.len(), ROUTINES + 5);
    assert_eq!(motor.writers().len(), ROUTINES / 2 + 5);

    let (writers, _) = timed("turns_on", || index.turns_on("\\Area07.P07_Motor42_Run"));
    assert_eq!(writers.len(), ROUTINES / 2 + 5);
    assert_eq!(writers[0].conditions.len(), 3);
    let (driven, drives_time) = timed("drives (20,000 rungs)", || index.drives("Estop_Chain"));
    assert_eq!(driven.len(), PROGRAMS * ROUTINES * RUNGS);
    assert_eq!(driven[0].outputs.len(), 2);

    let (report, usage_time) = timed("usage", || index.usage());
    assert!(report.unused.is_empty());
    assert_eq!(index.call_graph().calls.len(), PROGRAMS * (ROUTINES - 1));
    assert_eq!(index.call_graph().uncalled().len(), PROGRAMS);

    // Searches: a name, a phrase in comments, a member in logic, a miss.
    let (hits, name_time) = timed("search name", || index.search("P07_Motor42_Run"));
    assert_eq!(
        (hits[0].kind, hits[0].text.as_str()),
        (HitKind::Tag, "P07_Motor42_Run")
    );
    let (hits, phrase_time) = timed("search phrase", || index.search("estop chain permissive"));
    assert_eq!(hits.len(), DEFAULT_SEARCH_LIMIT);
    assert!(hits.iter().all(|h| h.kind == HitKind::Comment));
    let (hits, logic_time) = timed("search logic", || index.search("Speeds[42].Reference"));
    assert_eq!(hits.len(), DEFAULT_SEARCH_LIMIT);
    let (hits, miss_time) = timed("search miss", || index.search("no_such_text_in_this_plant"));
    assert!(hits.is_empty());
    let (hits, broad_time) = timed("search one letter", || index.search("a"));
    assert_eq!(hits.len(), DEFAULT_SEARCH_LIMIT);

    // Generous bounds for an unoptimised build on a busy machine; the
    // point is that nothing is quadratic. Run with `-- --nocapture` to see
    // the measured times.
    assert!(
        build_time < Duration::from_secs(30),
        "build took {build_time:?}"
    );
    for (what, took) in [
        ("drives", drives_time),
        ("usage", usage_time),
        ("name search", name_time),
        ("phrase search", phrase_time),
        ("logic search", logic_time),
        ("missed search", miss_time),
        ("broad search", broad_time),
    ] {
        assert!(took < Duration::from_secs(5), "{what} took {took:?}");
    }
}
