//! The project tree, in the order the vendor's own editor shows it.
//!
//! A Rockwell file is laid out like the Controller Organizer: the
//! controller and its tags, tasks with their programs in scheduled order,
//! then Add-On Instructions, data types and the I/O configuration. Files in
//! the other conventions keep the folders the file itself records (a TIA
//! workspace's "Program blocks", a TwinCAT project's "POUs") and the order
//! the reader kept, which is the editor's.

use crate::document::badge;
use crate::view::{TagScope, Target, TreeNode};
use rung_model::{Convention, Module, Program, Project, Routine, RoutineKind, TaskKind};
use std::collections::HashSet;

/// Below this many routines every program starts expanded.
const OPEN_ALL_BELOW: usize = 60;
/// Deepest nesting of child programs and of modules followed.
const MAX_NESTING: usize = 16;

/// The heading over the tree.
pub fn title(convention: Convention) -> &'static str {
    match convention {
        Convention::Rockwell => "Controller Organizer",
        Convention::Siemens => "Project tree",
        Convention::Iec => "Project",
    }
}

fn group(label: impl Into<String>, children: Vec<TreeNode>) -> TreeNode {
    TreeNode {
        label: label.into(),
        kind: "group",
        children,
        open: true,
        ..TreeNode::default()
    }
}

fn named(name: &str) -> String {
    if name.is_empty() {
        "(unnamed)".to_string()
    } else {
        name.to_string()
    }
}

fn tags_leaf(label: &str, count: usize, scope: TagScope) -> TreeNode {
    TreeNode {
        label: label.to_string(),
        kind: "tags",
        note: Some(count.to_string()),
        target: Some(Target::Tags { scope }),
        ..TreeNode::default()
    }
}

fn routine_note(routine: &Routine) -> Option<String> {
    let mut notes: Vec<&str> = Vec::new();
    match &routine.kind {
        RoutineKind::Routine => {}
        RoutineKind::Action => notes.push("action"),
        RoutineKind::Method => notes.push("method"),
        RoutineKind::PropertyGet => notes.push("get"),
        RoutineKind::PropertySet => notes.push("set"),
        RoutineKind::Transition => notes.push("transition"),
        RoutineKind::Other(name) => notes.push(name),
    }
    if routine.safety {
        notes.push("safety");
    }
    if routine.is_protected() {
        notes.push("protected");
    }
    if routine.pending_edits {
        notes.push("online edits");
    }
    (!notes.is_empty()).then(|| notes.join(", "))
}

fn routine_leaf(routine: &Routine, number: u32, convention: Convention) -> TreeNode {
    TreeNode {
        label: named(&routine.name),
        kind: "routine",
        badge: Some(badge(&routine.language, convention)),
        note: routine_note(routine),
        target: Some(Target::routine(number)),
        ..TreeNode::default()
    }
}

fn program_note(program: &Program, with_kind: bool) -> Option<String> {
    let mut notes: Vec<&str> = Vec::new();
    if with_kind {
        notes.extend(rung_render::words::program_kind(&program.kind));
    }
    if program.safety {
        notes.push("safety");
    }
    if program.disabled {
        notes.push("disabled");
    }
    (!notes.is_empty()).then(|| notes.join(", "))
}

/// Builds the tree for one project and hands out routine numbers as it goes.
struct Builder<'a> {
    project: &'a Project,
    convention: Convention,
    /// Routine number of each program's first routine.
    program_base: Vec<u32>,
    /// Routine number of each Add-On Instruction's first routine.
    add_on_base: Vec<u32>,
    open_programs: bool,
}

impl<'a> Builder<'a> {
    fn new(project: &'a Project) -> Self {
        // The numbering is that of `Project::routines`: Add-On Instruction
        // routines first, then program routines.
        let controller = &project.controller;
        let mut next = 0u32;
        let mut number = |count: usize| {
            let base = next;
            next = next.saturating_add(u32::try_from(count).unwrap_or(u32::MAX));
            base
        };
        let add_on_base = controller
            .add_ons
            .iter()
            .map(|a| number(a.routines.len()))
            .collect();
        let program_base = controller
            .programs
            .iter()
            .map(|p| number(p.routines.len()))
            .collect();
        Self {
            project,
            convention: project.source.convention,
            program_base,
            add_on_base,
            open_programs: (next as usize) < OPEN_ALL_BELOW,
        }
    }

    fn routine_number(&self, program: usize, routine: usize) -> u32 {
        self.program_base
            .get(program)
            .copied()
            .unwrap_or(0)
            .saturating_add(u32::try_from(routine).unwrap_or(u32::MAX))
    }

    /// A Logix program: its tags, then its routines, then its child programs.
    fn rockwell_program(
        &self,
        index: usize,
        emitted: &mut [bool],
        depth: usize,
    ) -> Option<TreeNode> {
        let controller = &self.project.controller;
        let program = controller.programs.get(index)?;
        if std::mem::replace(emitted.get_mut(index)?, true) {
            return None;
        }
        let mut children = vec![tags_leaf(
            "Program Tags",
            program.tags.len(),
            TagScope::Program {
                index: index as u32,
            },
        )];
        for (position, routine) in program.routines.iter().enumerate() {
            children.push(routine_leaf(
                routine,
                self.routine_number(index, position),
                self.convention,
            ));
        }
        if depth < MAX_NESTING {
            for child in &program.children {
                let found = controller.programs.iter().position(|p| &p.name == child);
                children.extend(found.and_then(|at| self.rockwell_program(at, emitted, depth + 1)));
            }
        }
        Some(TreeNode {
            label: named(&program.name),
            kind: "program",
            note: program_note(program, true),
            children,
            open: self.open_programs,
            ..TreeNode::default()
        })
    }

    fn rockwell(&self) -> Vec<TreeNode> {
        let controller = &self.project.controller;
        let mut out = Vec::new();
        out.push(group(
            format!("Controller {}", controller.name),
            vec![tags_leaf(
                "Controller Tags",
                controller.tags.len(),
                TagScope::Controller,
            )],
        ));

        let mut emitted = vec![false; controller.programs.len()];
        // A child program is drawn under its parent, wherever the parent is.
        let children: HashSet<&str> = controller
            .programs
            .iter()
            .flat_map(|p| p.children.iter().map(String::as_str))
            .collect();
        let mut tasks = Vec::new();
        for task in &controller.tasks {
            let mut programs = Vec::new();
            for name in &task.programs {
                let found = controller.programs.iter().position(|p| &p.name == name);
                programs.extend(found.and_then(|at| self.rockwell_program(at, &mut emitted, 0)));
            }
            let mut notes: Vec<String> = vec![match &task.kind {
                TaskKind::Continuous => "continuous".to_string(),
                TaskKind::Periodic => match &task.rate {
                    Some(rate) => format!("periodic, {rate}"),
                    None => "periodic".to_string(),
                },
                TaskKind::Event => "event".to_string(),
                TaskKind::Other(name) => name.clone(),
            }];
            if task.safety {
                notes.push("safety".into());
            }
            if task.inhibited {
                notes.push("inhibited".into());
            }
            tasks.push(TreeNode {
                label: named(&task.name),
                kind: "task",
                note: Some(notes.join(", ")),
                children: programs,
                open: true,
                ..TreeNode::default()
            });
        }
        let mut loose = Vec::new();
        for index in 0..controller.programs.len() {
            let is_child = controller
                .programs
                .get(index)
                .is_some_and(|p| children.contains(p.name.as_str()));
            if !is_child {
                loose.extend(self.rockwell_program(index, &mut emitted, 0));
            }
        }
        // A child whose parent is missing from the file still has to show.
        for index in 0..controller.programs.len() {
            loose.extend(self.rockwell_program(index, &mut emitted, 0));
        }
        if controller.tasks.is_empty() {
            if !loose.is_empty() {
                out.push(group("Programs", loose));
            }
        } else {
            if !loose.is_empty() {
                tasks.push(group("Unscheduled", loose));
            }
            out.push(group("Tasks", tasks));
        }

        let mut assets = Vec::new();
        if !controller.add_ons.is_empty() {
            let add_ons = controller
                .add_ons
                .iter()
                .enumerate()
                .map(|(index, add_on)| {
                    let scope = index as u32;
                    let mut children = vec![
                        tags_leaf(
                            "Parameters",
                            add_on.parameters.len(),
                            TagScope::Parameters { index: scope },
                        ),
                        tags_leaf(
                            "Local Tags",
                            add_on.local_tags.len(),
                            TagScope::LocalTags { index: scope },
                        ),
                    ];
                    let base = self.add_on_base.get(index).copied().unwrap_or(0);
                    for (position, routine) in add_on.routines.iter().enumerate() {
                        children.push(routine_leaf(
                            routine,
                            base.saturating_add(position as u32),
                            self.convention,
                        ));
                    }
                    let mut notes: Vec<&str> = Vec::new();
                    if add_on.protected {
                        notes.push("protected");
                    }
                    if add_on.safety {
                        notes.push("safety");
                    }
                    TreeNode {
                        label: named(&add_on.name),
                        kind: "addOn",
                        note: (!notes.is_empty()).then(|| notes.join(", ")),
                        children,
                        ..TreeNode::default()
                    }
                })
                .collect();
            assets.push(TreeNode {
                open: self.open_programs,
                ..group("Add-On Instructions", add_ons)
            });
        }
        if !controller.data_types.is_empty() {
            assets.push(TreeNode {
                open: false,
                ..group("Data Types", self.data_types())
            });
        }
        if !assets.is_empty() {
            out.push(group("Assets", assets));
        }
        if !controller.modules.is_empty() || controller.processor.is_some() {
            let mut io = Vec::new();
            if let Some(processor) = &controller.processor {
                let label = match &controller.revision {
                    Some(revision) => format!("{processor}, firmware {revision}"),
                    None => processor.clone(),
                };
                io.push(TreeNode {
                    label,
                    kind: "module",
                    ..TreeNode::default()
                });
            }
            io.extend(self.modules());
            out.push(TreeNode {
                open: false,
                ..group("I/O Configuration", io)
            });
        }
        out
    }

    fn data_types(&self) -> Vec<TreeNode> {
        self.project
            .controller
            .data_types
            .iter()
            .enumerate()
            .map(|(index, data_type)| TreeNode {
                label: named(&data_type.name),
                kind: "type",
                note: data_type.safety.then(|| "safety".to_string()),
                target: Some(Target::Tags {
                    scope: TagScope::DataType {
                        index: index as u32,
                    },
                }),
                ..TreeNode::default()
            })
            .collect()
    }

    fn module_node(&self, module: &Module, depth: usize) -> TreeNode {
        let modules = &self.project.controller.modules;
        let mut children = Vec::new();
        if depth < MAX_NESTING && !module.name.is_empty() {
            for child in modules.iter().filter(|m| {
                m.parent.as_deref() == Some(module.name.as_str()) && m.name != module.name
            }) {
                children.push(self.module_node(child, depth + 1));
            }
        }
        let mut notes: Vec<&str> = Vec::new();
        notes.extend(module.catalog_number.as_deref());
        if module.inhibited {
            notes.push("inhibited");
        }
        TreeNode {
            label: named(&module.name),
            kind: "module",
            note: (!notes.is_empty()).then(|| notes.join(", ")),
            children,
            open: depth < 1,
            ..TreeNode::default()
        }
    }

    /// Modules as a tree by parent. A module whose parent is not in the file
    /// (or is itself) sits at the top.
    fn modules(&self) -> Vec<TreeNode> {
        let modules = &self.project.controller.modules;
        let names: HashSet<&str> = modules.iter().map(|m| m.name.as_str()).collect();
        modules
            .iter()
            .filter(|module| match module.parent.as_deref() {
                Some(parent) => parent == module.name || !names.contains(parent),
                None => true,
            })
            .map(|module| self.module_node(module, 0))
            .collect()
    }

    /// A block or POU. Its body routine (the one that carries its name) opens
    /// from the row itself; actions, methods and the interface sit below it.
    fn object(&self, index: usize, program: &Program) -> TreeNode {
        let mut children = Vec::new();
        if !program.tags.is_empty() || program.declaration.is_some() {
            children.push(tags_leaf(
                "Variables",
                program.tags.len(),
                TagScope::Program {
                    index: index as u32,
                },
            ));
        }
        let mut body: Option<(u32, &Routine)> = None;
        for (position, routine) in program.routines.iter().enumerate() {
            let number = self.routine_number(index, position);
            if body.is_none() && routine.name == program.name {
                body = Some((number, routine));
            } else {
                children.push(routine_leaf(routine, number, self.convention));
            }
        }
        let mut note: Vec<String> = Vec::new();
        note.extend(program_note(program, true));
        note.extend(body.and_then(|(_, routine)| routine_note(routine)));
        let note = (!note.is_empty()).then(|| note.join(", "));
        match body {
            Some((number, routine)) => TreeNode {
                label: named(&program.name),
                kind: "routine",
                badge: Some(badge(&routine.language, self.convention)),
                note,
                target: Some(Target::routine(number)),
                children,
                open: false,
            },
            None if program.routines.is_empty() => TreeNode {
                label: named(&program.name),
                kind: "tags",
                note,
                target: Some(Target::Tags {
                    scope: TagScope::Program {
                        index: index as u32,
                    },
                }),
                ..TreeNode::default()
            },
            None => TreeNode {
                label: named(&program.name),
                kind: "program",
                note,
                children,
                open: self.open_programs,
                ..TreeNode::default()
            },
        }
    }

    fn folders(&self) -> Vec<TreeNode> {
        let mut root: Vec<TreeNode> = Vec::new();
        for (index, program) in self.project.controller.programs.iter().enumerate() {
            let mut level = &mut root;
            let folder = program.folder.as_deref().unwrap_or("");
            for part in folder
                .split(['/', '\\'])
                .filter(|part| !part.is_empty())
                .take(MAX_NESTING)
            {
                let at = match level
                    .iter()
                    .position(|node| node.kind == "group" && node.label == part)
                {
                    Some(at) => at,
                    None => {
                        level.push(group(part, Vec::new()));
                        level.len() - 1
                    }
                };
                level = &mut level[at].children;
            }
            level.push(self.object(index, program));
        }
        root
    }

    fn other(&self) -> Vec<TreeNode> {
        let controller = &self.project.controller;
        let siemens = self.convention == Convention::Siemens;
        let mut children = self.folders();
        if !controller.tags.is_empty() {
            let label = if siemens {
                "PLC tags"
            } else {
                "Global variables"
            };
            children.push(tags_leaf(
                label,
                controller.tags.len(),
                TagScope::Controller,
            ));
        }
        if !controller.data_types.is_empty() {
            let label = if siemens {
                "PLC data types"
            } else {
                "Data types"
            };
            children.push(TreeNode {
                open: false,
                ..group(label, self.data_types())
            });
        }
        if !controller.tasks.is_empty() {
            let tasks = controller
                .tasks
                .iter()
                .map(|task| TreeNode {
                    label: named(&task.name),
                    kind: "task",
                    note: task.rate.clone(),
                    children: task
                        .programs
                        .iter()
                        .map(|name| TreeNode {
                            label: named(name),
                            kind: "program",
                            target: controller
                                .programs
                                .iter()
                                .position(|p| &p.name == name)
                                .filter(|at| {
                                    controller
                                        .programs
                                        .get(*at)
                                        .is_some_and(|p| !p.routines.is_empty())
                                })
                                .map(|at| Target::routine(self.routine_number(at, 0))),
                            ..TreeNode::default()
                        })
                        .collect(),
                    open: true,
                    ..TreeNode::default()
                })
                .collect();
            children.push(group("Tasks", tasks));
        }
        vec![group(named(&controller.name), children)]
    }
}

/// The tree of a project.
pub fn build(project: &Project) -> Vec<TreeNode> {
    let builder = Builder::new(project);
    match builder.convention {
        Convention::Rockwell => builder.rockwell(),
        Convention::Iec | Convention::Siemens => builder.other(),
    }
}

/// The routine to show when a file opens: what runs first if the file says,
/// otherwise the first routine with something to draw.
pub fn first_routine(project: &Project) -> Option<u32> {
    let controller = &project.controller;
    let routines = project.routines();
    let number_of = |program: &Program, routine: &str| {
        routines.iter().position(|item| {
            !item.in_add_on && item.owner == program.name && item.routine.name == routine
        })
    };
    let main = controller
        .tasks
        .iter()
        .flat_map(|task| task.programs.iter())
        .filter_map(|name| controller.programs.iter().find(|p| &p.name == name))
        .chain(controller.programs.iter())
        .find_map(|program| {
            program
                .main_routine
                .as_deref()
                .and_then(|main| number_of(program, main))
        });
    let drawable = |in_add_on: bool| {
        routines.iter().position(|item| {
            item.in_add_on == in_add_on && crate::document::has_rungs(item.routine)
        })
    };
    let with_content = routines
        .iter()
        .position(|item| !matches!(item.routine.body, rung_model::RoutineBody::Empty));
    main.or_else(|| drawable(false))
        .or_else(|| drawable(true))
        .or(with_content)
        .or(if routines.is_empty() { None } else { Some(0) })
        .and_then(|number| u32::try_from(number).ok())
}
