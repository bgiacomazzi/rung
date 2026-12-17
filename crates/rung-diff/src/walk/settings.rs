//! The controller, its tasks and its modules.

use super::*;

impl Walk<'_> {
    pub(super) fn controller(&mut self, old: &Controller, new: &Controller) {
        let (a, b) = (declare::controller(old), declare::controller(new));
        if a != b {
            let sentence = if old.name != new.name {
                format!(
                    "The controller was renamed from {} to {}.",
                    old.name, new.name
                )
            } else if old.revision != new.revision {
                format!(
                    "The controller revision changed from {} to {}.",
                    or_nothing(&old.revision),
                    or_nothing(&new.revision)
                )
            } else if old.processor != new.processor {
                format!(
                    "The processor changed from {} to {}.",
                    or_nothing(&old.processor),
                    or_nothing(&new.processor)
                )
            } else {
                "The controller settings changed.".to_string()
            };
            self.declared(
                What {
                    subject: Subject::Controller,
                    category: Category::Configuration,
                    location: Location::project(),
                    safety: false,
                },
                sentence,
                &a,
                &b,
            );
        }
        self.documentation(
            Subject::Controller,
            Location::project(),
            "The description of the controller".to_string(),
            &old.description,
            &new.description,
        );
    }

    pub(super) fn tasks(&mut self, old: &[Task], new: &[Task]) {
        if old == new {
            return;
        }
        let old_names: Vec<&str> = old.iter().map(|task| task.name.as_str()).collect();
        let new_names: Vec<&str> = new.iter().map(|task| task.name.as_str()).collect();
        let matched = by_name(&old_names, &new_names);
        for (task, partner) in new.iter().zip(&matched.old_of_new) {
            let location = Location::project().with_detail(task.name.clone());
            let Some(before) = partner.and_then(|at| old.get(at)) else {
                let sentence = format!("Task {} was added.", task.name);
                self.existence(
                    ChangeKind::Added,
                    What {
                        subject: Subject::Task,
                        category: Category::Configuration,
                        location,
                        safety: task.safety,
                    },
                    sentence,
                    &declare::task(task),
                );
                continue;
            };
            let (a, b) = (declare::task(before), declare::task(task));
            if a != b {
                let name = &task.name;
                let sentence = if before.rate != task.rate {
                    format!(
                        "The rate of task {name} changed from {} to {}.",
                        or_nothing(&before.rate),
                        or_nothing(&task.rate)
                    )
                } else if before.programs != task.programs {
                    format!("The programs scheduled in task {name} changed.")
                } else if before.inhibited != task.inhibited {
                    format!(
                        "Task {name} {}.",
                        if task.inhibited {
                            "was inhibited"
                        } else {
                            "is no longer inhibited"
                        }
                    )
                } else {
                    format!("The settings of task {name} changed.")
                };
                self.declared(
                    What {
                        subject: Subject::Task,
                        category: Category::Configuration,
                        location: location.clone(),
                        safety: before.safety || task.safety,
                    },
                    sentence,
                    &a,
                    &b,
                );
            }
            self.documentation(
                Subject::Task,
                location,
                format!("The description of task {}", task.name),
                &before.description,
                &task.description,
            );
        }
        for task in matched.only_old.iter().filter_map(|&at| old.get(at)) {
            let location = Location::project().with_detail(task.name.clone());
            let sentence = format!("Task {} was removed.", task.name);
            self.existence(
                ChangeKind::Removed,
                What {
                    subject: Subject::Task,
                    category: Category::Configuration,
                    location,
                    safety: task.safety,
                },
                sentence,
                &declare::task(task),
            );
        }
    }

    pub(super) fn modules(&mut self, old: &[Module], new: &[Module]) {
        if old == new {
            return;
        }
        let old_names: Vec<&str> = old.iter().map(|module| module.name.as_str()).collect();
        let new_names: Vec<&str> = new.iter().map(|module| module.name.as_str()).collect();
        let matched = by_name(&old_names, &new_names);
        let catalog = |module: &Module| match &module.catalog_number {
            Some(number) => format!(" ({number})"),
            None => String::new(),
        };
        for (module, partner) in new.iter().zip(&matched.old_of_new) {
            let location = Location::project().with_detail(module.name.clone());
            let Some(before) = partner.and_then(|at| old.get(at)) else {
                let sentence = format!("Module {}{} was added.", module.name, catalog(module));
                self.existence(
                    ChangeKind::Added,
                    What {
                        subject: Subject::Module,
                        category: Category::Configuration,
                        location,
                        safety: false,
                    },
                    sentence,
                    &declare::module(module),
                );
                continue;
            };
            let (a, b) = (declare::module(before), declare::module(module));
            if a != b {
                let name = &module.name;
                let sentence = if before.catalog_number != module.catalog_number {
                    format!(
                        "Module {name} changed from {} to {}.",
                        or_nothing(&before.catalog_number),
                        or_nothing(&module.catalog_number)
                    )
                } else if before.revision != module.revision {
                    format!(
                        "The revision of module {name} changed from {} to {}.",
                        or_nothing(&before.revision),
                        or_nothing(&module.revision)
                    )
                } else if before.inhibited != module.inhibited {
                    format!(
                        "Module {name} {}.",
                        if module.inhibited {
                            "was inhibited"
                        } else {
                            "is no longer inhibited"
                        }
                    )
                } else {
                    format!("The configuration of module {name} changed.")
                };
                self.declared(
                    What {
                        subject: Subject::Module,
                        category: Category::Configuration,
                        location: location.clone(),
                        safety: false,
                    },
                    sentence,
                    &a,
                    &b,
                );
            }
            self.documentation(
                Subject::Module,
                location,
                format!("The description of module {}", module.name),
                &before.description,
                &module.description,
            );
        }
        for module in matched.only_old.iter().filter_map(|&at| old.get(at)) {
            let location = Location::project().with_detail(module.name.clone());
            let sentence = format!("Module {}{} was removed.", module.name, catalog(module));
            self.existence(
                ChangeKind::Removed,
                What {
                    subject: Subject::Module,
                    category: Category::Configuration,
                    location,
                    safety: false,
                },
                sentence,
                &declare::module(module),
            );
        }
    }
}
