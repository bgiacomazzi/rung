//! Declarations and settings as comparable text.
//!
//! Tags, data types, Add-On Instruction definitions, tasks, modules and the
//! settings of programs and routines are compared through the model's own
//! canonical text: the same lines the project fingerprint is computed over.
//! That keeps "changed" here in step with the fingerprint (a description is
//! not a change; an initial value is), and the differing lines serve as the
//! exact terms.

use rung_model::{
    AddOn, Controller, DataType, Module, Program, Project, Routine, RoutineBody, Tag, Task,
};

/// Canonical lines of a controller holding only what `fill` puts in it,
/// without the two lines every project text starts with.
fn lines_of(fill: impl FnOnce(&mut Controller)) -> Vec<String> {
    let mut project = Project::default();
    fill(&mut project.controller);
    project
        .canonical_text()
        .lines()
        .skip(2)
        .map(|line| line.trim_end().to_string())
        .collect()
}

/// A tag declaration, members included.
pub(crate) fn tag(tag: &Tag) -> Vec<String> {
    lines_of(|controller| controller.tags.push(tag.clone()))
}

/// A data type with its members.
pub(crate) fn data_type(data_type: &DataType) -> Vec<String> {
    lines_of(|controller| controller.data_types.push(data_type.clone()))
}

/// An Add-On Instruction definition without its routines, which are compared
/// rung by rung like any others.
pub(crate) fn add_on(add_on: &AddOn) -> Vec<String> {
    let AddOn {
        name,
        description: _,
        revision,
        vendor,
        safety,
        protected,
        signature: _,
        parameters,
        local_tags,
        routines: _,
        config,
    } = add_on;
    lines_of(|controller| {
        controller.add_ons.push(AddOn {
            name: name.clone(),
            description: None,
            revision: revision.clone(),
            vendor: vendor.clone(),
            safety: *safety,
            protected: *protected,
            signature: None,
            parameters: parameters.clone(),
            local_tags: local_tags.clone(),
            routines: Vec::new(),
            config: config.clone(),
        })
    })
}

/// A task with its schedule.
pub(crate) fn task(task: &Task) -> Vec<String> {
    lines_of(|controller| controller.tasks.push(task.clone()))
}

/// A hardware module.
pub(crate) fn module(module: &Module) -> Vec<String> {
    lines_of(|controller| controller.modules.push(module.clone()))
}

/// The controller's own line and settings.
pub(crate) fn controller(controller: &Controller) -> Vec<String> {
    let mut project = Project::default();
    project.controller.name = controller.name.clone();
    project.controller.processor = controller.processor.clone();
    project.controller.revision = controller.revision.clone();
    project.controller.config = controller.config.clone();
    project
        .canonical_text()
        .lines()
        .skip(1)
        .map(|line| line.trim_end().to_string())
        .collect()
}

/// A program's own settings: no declaration, tags or routines. With
/// `with_name` false the name is left out too, so two programs can be
/// compared apart from their names.
pub(crate) fn program_settings(program: &Program, with_name: bool) -> Vec<String> {
    let Program {
        name,
        description: _,
        kind,
        safety,
        disabled,
        main_routine,
        fault_routine,
        folder: _,
        children,
        declaration: _,
        tags: _,
        routines: _,
        signature: _,
        config,
        // A hint for the cross-reference; not in the canonical text.
        qualified_only: _,
    } = program;
    lines_of(|controller| {
        controller.programs.push(Program {
            name: if with_name {
                name.clone()
            } else {
                String::new()
            },
            description: None,
            kind: kind.clone(),
            safety: *safety,
            disabled: *disabled,
            main_routine: main_routine.clone(),
            fault_routine: fault_routine.clone(),
            folder: None,
            children: children.clone(),
            declaration: None,
            tags: Vec::new(),
            routines: Vec::new(),
            signature: None,
            config: config.clone(),
            qualified_only: false,
        })
    })
}

/// Everything fingerprinted about a program except its name.
pub(crate) fn program_content(program: &Program) -> Vec<String> {
    lines_of(|controller| {
        controller.programs.push(Program {
            name: String::new(),
            ..program.clone()
        })
    })
}

/// A routine's own settings: language, kind, safety and configuration, with
/// no declaration and no body.
pub(crate) fn routine_settings(routine: &Routine) -> Vec<String> {
    let Routine {
        name,
        kind,
        language,
        source_language: _,
        safety,
        description: _,
        declaration: _,
        signature: _,
        pending_edits,
        folder: _,
        body: _,
        config,
    } = routine;
    lines_of(|controller| {
        controller.programs.push(Program {
            routines: vec![Routine {
                name: name.clone(),
                kind: kind.clone(),
                language: language.clone(),
                source_language: None,
                safety: *safety,
                description: None,
                declaration: None,
                signature: None,
                pending_edits: *pending_edits,
                folder: None,
                body: RoutineBody::Empty,
                config: config.clone(),
            }],
            ..Program::default()
        })
    })
    .into_iter()
    .skip(1) // the line of the program that carries it
    .collect()
}

/// A declaration kept as text, as lines.
pub(crate) fn text_lines(text: &Option<String>) -> Vec<String> {
    text.as_deref()
        .map(rung_model::text::split_lines)
        .unwrap_or_default()
}
