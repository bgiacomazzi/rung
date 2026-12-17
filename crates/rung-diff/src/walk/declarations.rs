//! Tags and data types.

use super::*;

/// Members (or parameters) that were added, removed or changed, as clauses.
pub(super) fn member_clauses(noun: &str, old: &[Tag], new: &[Tag]) -> Vec<String> {
    let old_names: Vec<&str> = old.iter().map(|tag| tag.name.as_str()).collect();
    let new_names: Vec<&str> = new.iter().map(|tag| tag.name.as_str()).collect();
    let matched = by_name(&old_names, &new_names);
    let mut out = Vec::new();
    for (index, partner) in matched.old_of_new.iter().enumerate() {
        let Some(tag) = new.get(index) else { continue };
        match partner.and_then(|at| old.get(at)) {
            None => out.push(format!("{noun} {} was added", tag.name)),
            Some(before) if declare::tag(before) != declare::tag(tag) => {
                out.push(format!("{noun} {} changed", tag.name));
            }
            Some(_) => {}
        }
    }
    for tag in matched.only_old.iter().filter_map(|&at| old.get(at)) {
        out.push(format!("{noun} {} was removed", tag.name));
    }
    out
}

/// True for the key of a timer or counter preset in a Rockwell tag's
/// settings: `PRE`, `[3].PRE`, `Delay.PRE`.
fn is_preset_key(key: &str) -> bool {
    key == "PRE" || key.ends_with(".PRE")
}

/// The sentence for a tag whose only difference is in timer or counter
/// presets, or `None` when something else differs too.
///
/// A preset lives in the tag's value, not on the rung (`TON(T1,?,?)`), so
/// this is where a changed preset is reported. A Logix timer counts
/// milliseconds, so a timer's preset is given with that unit.
fn preset_sentence(before: &Tag, tag: &Tag, scope: &str) -> Option<String> {
    let without = |tag: &Tag| {
        let mut plain = tag.clone();
        plain.config.retain(|key, _| !is_preset_key(key));
        plain
    };
    if declare::tag(&without(before)) != declare::tag(&without(tag)) {
        return None;
    }
    let keys: std::collections::BTreeSet<&String> = before
        .config
        .keys()
        .chain(tag.config.keys())
        .filter(|key| is_preset_key(key))
        .filter(|key| before.config.get(*key) != tag.config.get(*key))
        .collect();
    let name = &tag.name;
    let mut keys = keys.into_iter();
    let (Some(key), None) = (keys.next(), keys.next()) else {
        return Some(format!("Several presets in tag {name}{scope} changed."));
    };
    let path = key.strip_suffix("PRE").unwrap_or(key).trim_end_matches('.');
    let (kind, unit) = match tag.data_type.to_ascii_uppercase().as_str() {
        "TIMER" => ("timer ", " ms"),
        "COUNTER" => ("counter ", ""),
        _ => ("", ""),
    };
    let subject = match path {
        "" => format!("{kind}{name}"),
        path if path.starts_with('[') => format!("{name}{path}"),
        path => format!("{name}.{path}"),
    };
    let shown = |value: Option<&String>| match value {
        Some(value) if value.chars().all(|c| c.is_ascii_digit()) => format!("{value}{unit}"),
        Some(value) => value.clone(),
        None => "not set".to_string(),
    };
    Some(format!(
        "The preset of {subject}{scope} changed from {} to {}.",
        shown(before.config.get(key)),
        shown(tag.config.get(key))
    ))
}

impl Walk<'_> {
    /// Compares two tag lists of one scope: the controller's, or a program's
    /// when `program` is given.
    pub(super) fn tags(
        &mut self,
        old: &[Tag],
        new: &[Tag],
        program: Option<&str>,
        scope_safety: bool,
    ) {
        if old == new {
            return;
        }
        let place = |name: &str| match program {
            Some(program) => Location::program(program).with_detail(name),
            None => Location::project().with_detail(name),
        };
        let scope = match program {
            Some(program) => format!(" in {program}"),
            None => String::new(),
        };
        // A renamed tag is looked up under its new name.
        let old_names: Vec<&str> = old
            .iter()
            .map(|tag| {
                self.renames
                    .new_name(&tag.name)
                    .unwrap_or(tag.name.as_str())
            })
            .collect();
        let new_names: Vec<&str> = new.iter().map(|tag| tag.name.as_str()).collect();
        let matched = by_name(&old_names, &new_names);
        for (tag, partner) in new.iter().zip(&matched.old_of_new) {
            let location = place(&tag.name);
            let safety = scope_safety || tag.safety;
            let Some(before) = partner.and_then(|at| old.get(at)) else {
                let sentence = format!("Tag {} ({}) was added{scope}.", tag.name, tag.data_type);
                self.existence(
                    ChangeKind::Added,
                    What {
                        subject: Subject::Tag,
                        category: Category::Declaration,
                        location,
                        safety,
                    },
                    sentence,
                    &declare::tag(tag),
                );
                continue;
            };
            if before == tag {
                continue;
            }
            let renamed;
            let compared = if before.name == tag.name {
                before
            } else {
                renamed = Tag {
                    name: tag.name.clone(),
                    ..before.clone()
                };
                &renamed
            };
            let (a, b) = (declare::tag(compared), declare::tag(tag));
            if a != b {
                let name = &tag.name;
                let sentence = if before.data_type != tag.data_type {
                    format!(
                        "Tag {name}{scope} changed type from {} to {}.",
                        before.data_type, tag.data_type
                    )
                } else if before.initial_value != tag.initial_value {
                    format!(
                        "The initial value of tag {name}{scope} changed from {} to {}.",
                        or_nothing(&before.initial_value),
                        or_nothing(&tag.initial_value)
                    )
                } else if before.alias_for != tag.alias_for {
                    format!(
                        "Tag {name}{scope} now stands for {} instead of {}.",
                        or_nothing(&tag.alias_for),
                        or_nothing(&before.alias_for)
                    )
                } else if before.address != tag.address {
                    format!(
                        "The address of tag {name}{scope} changed from {} to {}.",
                        or_nothing(&before.address),
                        or_nothing(&tag.address)
                    )
                } else if let Some(sentence) = preset_sentence(compared, tag, &scope) {
                    sentence
                } else {
                    format!("The declaration of tag {name}{scope} changed.")
                };
                self.declared(
                    What {
                        subject: Subject::Tag,
                        category: Category::Declaration,
                        location: location.clone(),
                        safety: safety || before.safety,
                    },
                    sentence,
                    &a,
                    &b,
                );
            }
            self.documentation(
                Subject::Tag,
                location,
                format!("The description of tag {}{scope}", tag.name),
                &before.description,
                &tag.description,
            );
        }
        for tag in matched.only_old.iter().filter_map(|&at| old.get(at)) {
            let sentence = format!("Tag {} ({}) was removed{scope}.", tag.name, tag.data_type);
            self.existence(
                ChangeKind::Removed,
                What {
                    subject: Subject::Tag,
                    category: Category::Declaration,
                    location: place(&tag.name),
                    safety: scope_safety || tag.safety,
                },
                sentence,
                &declare::tag(tag),
            );
        }
        // Inputs, outputs and in-outs are a call signature: their order matters.
        let interface = |tag: &&Tag| {
            matches!(
                tag.usage,
                TagUsage::Input | TagUsage::Output | TagUsage::InOut
            )
        };
        let before: Vec<&str> = old
            .iter()
            .filter(interface)
            .map(|tag| {
                self.renames
                    .new_name(&tag.name)
                    .unwrap_or(tag.name.as_str())
            })
            .filter(|name| new.iter().filter(interface).any(|tag| tag.name == *name))
            .collect();
        let after: Vec<&str> = new
            .iter()
            .filter(interface)
            .map(|tag| tag.name.as_str())
            .filter(|name| before.contains(name))
            .collect();
        if before != after {
            let location = match program {
                Some(program) => Location::program(program),
                None => Location::project(),
            };
            let sentence = format!("The order of the input and output parameters{scope} changed.");
            let mut entry = change(
                ChangeKind::Changed,
                Subject::Tag,
                Category::Declaration,
                location,
                sentence,
            );
            entry.safety = scope_safety;
            entry.terms = vec![
                format!("- {}", before.join(", ")),
                format!("+ {}", after.join(", ")),
            ];
            self.push(entry);
        }
    }

    pub(super) fn data_types(&mut self, old: &[DataType], new: &[DataType]) {
        if old == new {
            return;
        }
        let old_names: Vec<&str> = old
            .iter()
            .map(|data_type| data_type.name.as_str())
            .collect();
        let new_names: Vec<&str> = new
            .iter()
            .map(|data_type| data_type.name.as_str())
            .collect();
        let matched = by_name(&old_names, &new_names);
        for (data_type, partner) in new.iter().zip(&matched.old_of_new) {
            let location = Location::project().with_detail(data_type.name.clone());
            let Some(before) = partner.and_then(|at| old.get(at)) else {
                let sentence = format!(
                    "Data type {} was added with {} {}.",
                    data_type.name,
                    data_type.members.len(),
                    plural(data_type.members.len(), "member", "members")
                );
                self.existence(
                    ChangeKind::Added,
                    What {
                        subject: Subject::DataType,
                        category: Category::Declaration,
                        location,
                        safety: data_type.safety,
                    },
                    sentence,
                    &declare::data_type(data_type),
                );
                continue;
            };
            let (a, b) = (declare::data_type(before), declare::data_type(data_type));
            if a != b {
                let clauses = member_clauses("member", &before.members, &data_type.members);
                let sentence = if clauses.is_empty() {
                    format!("The definition of data type {} changed.", data_type.name)
                } else {
                    format!(
                        "Data type {} changed: {}",
                        data_type.name,
                        lower_first(&sentence::sentence(&clauses))
                    )
                };
                self.declared(
                    What {
                        subject: Subject::DataType,
                        category: Category::Declaration,
                        location: location.clone(),
                        safety: before.safety || data_type.safety,
                    },
                    sentence,
                    &a,
                    &b,
                );
            }
            self.documentation(
                Subject::DataType,
                location,
                format!("The description of data type {}", data_type.name),
                &before.description,
                &data_type.description,
            );
        }
        for data_type in matched.only_old.iter().filter_map(|&at| old.get(at)) {
            let location = Location::project().with_detail(data_type.name.clone());
            let sentence = format!("Data type {} was removed.", data_type.name);
            self.existence(
                ChangeKind::Removed,
                What {
                    subject: Subject::DataType,
                    category: Category::Declaration,
                    location,
                    safety: data_type.safety,
                },
                sentence,
                &declare::data_type(data_type),
            );
        }
    }
}
