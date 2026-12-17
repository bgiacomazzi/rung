//! The routine call graph.

use crate::index::Names;
use crate::names::fold;
use crate::types::{Call, CallGraph, CallKind, EntryKind, RoutineNode};
use rung_model::{Program, ProgramKind, Project};
use std::collections::{BTreeMap, BTreeSet};

/// Builds the graph from the calls found while walking the project.
pub(crate) fn graph(project: &Project, names: &Names, calls: Vec<Call>) -> CallGraph {
    let controller = &project.controller;
    let scheduled: BTreeSet<String> = controller
        .tasks
        .iter()
        .flat_map(|task| task.programs.iter().map(|name| fold(name)))
        .collect();

    let mut routines = Vec::new();
    for add_on in &controller.add_ons {
        for routine in &add_on.routines {
            routines.push(RoutineNode {
                program: add_on.name.clone(),
                routine: routine.name.clone(),
                in_add_on: true,
                entry: Some(EntryKind::AddOn),
                ..RoutineNode::default()
            });
        }
    }
    for program in &controller.programs {
        let body = names
            .programs
            .get(&fold(&program.name))
            .and_then(|owner| owner.body.as_deref());
        for routine in &program.routines {
            routines.push(RoutineNode {
                program: program.name.clone(),
                routine: routine.name.clone(),
                in_add_on: false,
                entry: entry_kind(program, &routine.name, body, &scheduled),
                ..RoutineNode::default()
            });
        }
    }

    // Program routines win over Add-On Instruction routines of the same name
    // pair; that pair cannot be told apart in a `Location`.
    let mut by_name: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (number, node) in routines.iter().enumerate().rev() {
        if node.in_add_on {
            by_name.insert((fold(&node.program), fold(&node.routine)), number);
        }
    }
    for (number, node) in routines.iter().enumerate().rev() {
        if !node.in_add_on {
            by_name.insert((fold(&node.program), fold(&node.routine)), number);
        }
    }
    let node_of = |program: Option<&str>, routine: Option<&str>| {
        by_name.get(&(fold(program?), fold(routine?))).copied()
    };
    for call in &calls {
        if let Some(node) = node_of(call.from.program.as_deref(), call.from.routine.as_deref()) {
            if let Some(node) = routines.get_mut(node) {
                node.calls += 1;
            }
        }
        if call.kind == CallKind::Unresolved {
            continue;
        }
        if let Some(node) = node_of(call.program.as_deref(), call.routine.as_deref()) {
            if let Some(node) = routines.get_mut(node) {
                node.callers += 1;
            }
        }
    }
    CallGraph { routines, calls }
}

fn entry_kind(
    program: &Program,
    routine: &str,
    body: Option<&str>,
    scheduled: &BTreeSet<String>,
) -> Option<EntryKind> {
    let is = |name: Option<&str>| name.is_some_and(|name| fold(name) == fold(routine));
    if is(program.main_routine.as_deref()) {
        Some(EntryKind::Main)
    } else if is(program.fault_routine.as_deref()) {
        Some(EntryKind::Fault)
    } else if is(body) && program.kind == ProgramKind::OrganizationBlock {
        Some(EntryKind::OrganizationBlock)
    } else if is(body) && scheduled.contains(&fold(&program.name)) {
        Some(EntryKind::Task)
    } else {
        None
    }
}

fn same(a: Option<&str>, b: &str) -> bool {
    a.is_some_and(|a| fold(a) == fold(b))
}

impl CallGraph {
    /// The calls that point at this routine. Letter case is ignored.
    pub fn callers_of(&self, program: &str, routine: &str) -> Vec<&Call> {
        self.calls
            .iter()
            .filter(|call| {
                call.kind != CallKind::Unresolved
                    && same(call.program.as_deref(), program)
                    && same(call.routine.as_deref(), routine)
            })
            .collect()
    }

    /// The calls this routine makes, in order.
    pub fn calls_from(&self, program: &str, routine: &str) -> Vec<&Call> {
        self.calls
            .iter()
            .filter(|call| {
                same(call.from.program.as_deref(), program)
                    && same(call.from.routine.as_deref(), routine)
            })
            .collect()
    }

    /// Routines that nothing calls and nothing schedules: not a main or
    /// fault routine, not the body of a scheduled program or of an
    /// organization block, not part of an Add-On Instruction.
    ///
    /// Only calls Rung could read count. A routine called from a function
    /// block diagram or a protected routine is listed here wrongly; check
    /// [`Index::unread`](crate::Index::unread) before trusting the list.
    pub fn uncalled(&self) -> Vec<&RoutineNode> {
        self.routines
            .iter()
            .filter(|node| node.entry.is_none() && node.callers == 0)
            .collect()
    }

    /// Subroutine calls whose target is not in the project.
    pub fn unresolved(&self) -> Vec<&Call> {
        self.calls
            .iter()
            .filter(|call| call.kind == CallKind::Unresolved)
            .collect()
    }
}
