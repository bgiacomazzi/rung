//! Two more public projects, none with an export to compare against. They
//! are not in the repository; set `RUNG_ACD_SAMPLES` to a folder that holds
//! them to run these.
//! Without it the tests pass without reading anything.

mod common;

use common::{codes, counts, listings, local_sample, read_acd, Counts};
use rung_model::Severity;

#[test]
fn kinematics_v33() {
    let Some(bytes) = local_sample("f3/test.ACD") else {
        return;
    };
    let project = read_acd(&bytes);
    assert_eq!(project.source.software_version.as_deref(), Some("33.00"));
    assert_eq!(
        counts(&project),
        Counts {
            programs: 2,
            add_ons: 4,
            routines: 13,
            rungs: 23,
            rungs_as_ladder: 23,
            rung_comments: 9,
            st_lines: 79,
            controller_tags: 159,
            program_tags: 26,
            data_types: 1,
            tasks: 2,
            modules: 1,
            ..Counts::default()
        }
    );
    assert!(
        project
            .diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "{:?}",
        project.diagnostics
    );
    assert!(!codes(&project).contains(&"unresolved-reference"));
    assert_eq!(
        listings(&bytes).iter().filter(|l| l.kind == "ST").count(),
        2
    );
}

#[test]
fn an_older_version_is_read_with_a_warning() {
    let Some(bytes) = local_sample("f5/Example.ACD") else {
        return;
    };
    let project = read_acd(&bytes);
    assert_eq!(project.source.software_version.as_deref(), Some("24.02"));
    let codes = codes(&project);
    assert!(codes.contains(&"untested-version"), "{codes:?}");
    assert_eq!(project.controller.programs.len(), 1);
    assert_eq!(project.controller.programs[0].routines.len(), 1);
    assert_eq!(project.controller.modules.len(), 4);
}
