//! Comparing files of two different formats like for like.
//!
//! Two readers do not read the same share of a project. The ACD reader, for
//! one, reads no module catalog numbers and no controller settings, where
//! the L5X reader reads both. Compared as they are, every such detail would
//! be reported as "changed from X to nothing", which is false: the detail is
//! there, one reader did not read it.
//!
//! So before two projects of different formats are compared, each detail
//! that only one side has is taken out of both, and counted. What remains is
//! what both readers read, and a difference there is a real one. The count
//! is reported as "not compared".
//!
//! The rule is about presence only. A value both sides have is never
//! touched, so a tag whose type differs still shows.

use rung_model::{
    AddOn, Config, Controller, DataType, Module, Program, Project, Routine, RoutineBody, Tag,
    TagKind, TagUsage, Task, TaskKind,
};

/// Two projects reduced to what both readers read.
pub(crate) struct Levelled {
    pub old: Project,
    pub new: Project,
    /// How many details were taken out because only one side had them.
    pub not_compared: usize,
}

/// True when the two projects were read from different formats.
pub(crate) fn mixed(old: &Project, new: &Project) -> bool {
    old.source.format != new.source.format
}

pub(crate) fn level(old: &Project, new: &Project) -> Levelled {
    let (mut old, mut new) = (old.clone(), new.clone());
    let mut count = 0;
    controller(&mut old.controller, &mut new.controller, &mut count);
    Levelled {
        old,
        new,
        not_compared: count,
    }
}

fn option<T>(a: &mut Option<T>, b: &mut Option<T>, count: &mut usize) {
    if a.is_some() != b.is_some() {
        *a = None;
        *b = None;
        *count += 1;
    }
}

/// A description as both readers would give it: one writes line ends as
/// the file has them and keeps the space after the last word, another does
/// not.
fn description(a: &mut Option<String>, b: &mut Option<String>, count: &mut usize) {
    for text in [&mut *a, &mut *b] {
        *text = text
            .take()
            .map(|text| text.replace("\r\n", "\n").trim().to_string())
            .filter(|text| !text.is_empty());
    }
    option(a, b, count);
}

/// A duration in nanoseconds, from an IEC literal (`T#1h30m`, `TIME#15s0ms`)
/// or the form XML files use (`PT0.01S`). `None` for anything else.
fn duration(text: &str) -> Option<i128> {
    let text = text.trim().to_ascii_lowercase().replace('_', "");
    let (body, units): (&str, &[(&str, i128)]) = if let Some(body) = text.strip_prefix("pt") {
        (
            body,
            &[
                ("h", 3_600_000_000_000),
                ("m", 60_000_000_000),
                ("s", 1_000_000_000),
            ],
        )
    } else {
        let body = ["ltime#", "time#", "lt#", "t#"]
            .iter()
            .find_map(|prefix| text.strip_prefix(prefix))?;
        // Longer unit names first: `ms` is not `m` then `s`.
        (
            body,
            &[
                ("ms", 1_000_000),
                ("us", 1_000),
                ("ns", 1),
                ("d", 86_400_000_000_000),
                ("h", 3_600_000_000_000),
                ("m", 60_000_000_000),
                ("s", 1_000_000_000),
            ],
        )
    };
    let mut rest = body;
    let mut total = 0i128;
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter(|&at| at > 0)?;
        let amount: f64 = rest[..digits].parse().ok()?;
        let (unit, scale) = units
            .iter()
            .find(|(unit, _)| rest[digits..].starts_with(unit))?;
        total += (amount * *scale as f64).round() as i128;
        rest = &rest[digits + unit.len()..];
    }
    (!body.is_empty()).then_some(total)
}

/// Two ways of writing one duration read as the same text.
fn same_duration(a: &mut Option<String>, b: &mut Option<String>) {
    let length = |text: &Option<String>| text.as_deref().and_then(duration);
    if a != b && length(a).is_some() && length(a) == length(b) {
        a.clone_from(b);
    }
}

/// One format calls a bit of a data type `BIT`, another `BOOL`.
fn bit_is_bool(data_type: &mut String) {
    if data_type.eq_ignore_ascii_case("BIT") {
        *data_type = "BOOL".to_string();
    }
}

fn text(a: &mut String, b: &mut String, count: &mut usize) {
    if a.is_empty() != b.is_empty() {
        a.clear();
        b.clear();
        *count += 1;
    }
}

/// A list one side has and the other has none of: that reader does not read it.
fn list<T>(a: &mut Vec<T>, b: &mut Vec<T>, count: &mut usize) {
    if a.is_empty() != b.is_empty() {
        *count += a.len().max(b.len());
        a.clear();
        b.clear();
    }
}

fn config(a: &mut Config, b: &mut Config, count: &mut usize) {
    let before = a.len() + b.len();
    a.retain(|key, _| b.contains_key(key));
    b.retain(|key, _| a.contains_key(key));
    *count += before - a.len() - b.len();
}

/// Levels the items two lists have in common by name. An item only one side
/// has is left alone: it was added or removed, and is reported. Items that
/// share a name pair in order, first with first, as the comparison pairs
/// them, so each is levelled against the one it is compared with whichever
/// file is called the old one.
fn each<T>(
    a: &mut [T],
    b: &mut [T],
    count: &mut usize,
    name: impl Fn(&T) -> &str,
    item: impl Fn(&mut T, &mut T, &mut usize),
) {
    let mut waiting: std::collections::HashMap<String, std::collections::VecDeque<usize>> =
        std::collections::HashMap::new();
    for (at, value) in b.iter().enumerate() {
        waiting
            .entry(name(value).to_string())
            .or_default()
            .push_back(at);
    }
    for left in a.iter_mut() {
        let partner = waiting
            .get_mut(name(left))
            .and_then(|places| places.pop_front());
        if let Some(right) = partner.and_then(|at| b.get_mut(at)) {
            item(left, right, count);
        }
    }
}

fn tags(a: &mut [Tag], b: &mut [Tag], count: &mut usize) {
    each(a, b, count, |tag| &tag.name, tag);
}

fn tag(a: &mut Tag, b: &mut Tag, count: &mut usize) {
    bit_is_bool(&mut a.data_type);
    bit_is_bool(&mut b.data_type);
    text(&mut a.data_type, &mut b.data_type, count);
    option(&mut a.dimensions, &mut b.dimensions, count);
    description(&mut a.description, &mut b.description, count);
    // A reader that does not read what an alias points at does not know the
    // tag is an alias either.
    if a.alias_for.is_some() != b.alias_for.is_some() && a.kind != b.kind {
        a.kind = TagKind::default();
        b.kind = TagKind::default();
    }
    option(&mut a.alias_for, &mut b.alias_for, count);
    option(&mut a.address, &mut b.address, count);
    same_duration(&mut a.initial_value, &mut b.initial_value);
    option(&mut a.initial_value, &mut b.initial_value, count);
    option(&mut a.external_access, &mut b.external_access, count);
    if (a.usage == TagUsage::Unspecified) != (b.usage == TagUsage::Unspecified) {
        a.usage = TagUsage::Unspecified;
        b.usage = TagUsage::Unspecified;
        *count += 1;
    }
    list(&mut a.comments, &mut b.comments, count);
    config(&mut a.config, &mut b.config, count);
    list(&mut a.members, &mut b.members, count);
    tags(&mut a.members, &mut b.members, count);
}

fn routine(a: &mut Routine, b: &mut Routine, count: &mut usize) {
    description(&mut a.description, &mut b.description, count);
    option(&mut a.declaration, &mut b.declaration, count);
    option(&mut a.signature, &mut b.signature, count);
    option(&mut a.folder, &mut b.folder, count);
    option(&mut a.source_language, &mut b.source_language, count);
    config(&mut a.config, &mut b.config, count);
    // Content that is not drawn (a function block diagram, a chart) is kept
    // by each reader in its own text form, and two forms of the same chart
    // do not compare. Content one reader could not read at all is the same
    // case.
    let opaque = |body: &RoutineBody| matches!(body, RoutineBody::Opaque(_));
    let unread = |a: &RoutineBody, b: &RoutineBody| {
        opaque(a) && matches!(b, RoutineBody::Empty | RoutineBody::Opaque(_))
    };
    if a.body != b.body && (unread(&a.body, &b.body) || unread(&b.body, &a.body)) {
        a.body = RoutineBody::Empty;
        b.body = RoutineBody::Empty;
        *count += 1;
    }
}

fn routines(a: &mut [Routine], b: &mut [Routine], count: &mut usize) {
    each(a, b, count, |routine| &routine.name, routine);
}

fn program(a: &mut Program, b: &mut Program, count: &mut usize) {
    description(&mut a.description, &mut b.description, count);
    option(&mut a.main_routine, &mut b.main_routine, count);
    option(&mut a.fault_routine, &mut b.fault_routine, count);
    option(&mut a.folder, &mut b.folder, count);
    option(&mut a.declaration, &mut b.declaration, count);
    option(&mut a.signature, &mut b.signature, count);
    list(&mut a.children, &mut b.children, count);
    config(&mut a.config, &mut b.config, count);
    tags(&mut a.tags, &mut b.tags, count);
    routines(&mut a.routines, &mut b.routines, count);
}

fn add_on(a: &mut AddOn, b: &mut AddOn, count: &mut usize) {
    description(&mut a.description, &mut b.description, count);
    option(&mut a.revision, &mut b.revision, count);
    option(&mut a.vendor, &mut b.vendor, count);
    option(&mut a.signature, &mut b.signature, count);
    config(&mut a.config, &mut b.config, count);
    tags(&mut a.parameters, &mut b.parameters, count);
    tags(&mut a.local_tags, &mut b.local_tags, count);
    routines(&mut a.routines, &mut b.routines, count);
}

fn data_type(a: &mut DataType, b: &mut DataType, count: &mut usize) {
    description(&mut a.description, &mut b.description, count);
    option(&mut a.base_type, &mut b.base_type, count);
    option(&mut a.declaration, &mut b.declaration, count);
    config(&mut a.config, &mut b.config, count);
    tags(&mut a.members, &mut b.members, count);
}

fn module(a: &mut Module, b: &mut Module, count: &mut usize) {
    option(&mut a.catalog_number, &mut b.catalog_number, count);
    option(&mut a.revision, &mut b.revision, count);
    option(&mut a.parent, &mut b.parent, count);
    description(&mut a.description, &mut b.description, count);
    config(&mut a.config, &mut b.config, count);
}

fn task(a: &mut Task, b: &mut Task, count: &mut usize) {
    description(&mut a.description, &mut b.description, count);
    same_duration(&mut a.rate, &mut b.rate);
    option(&mut a.rate, &mut b.rate, count);
    option(&mut a.priority, &mut b.priority, count);
    option(&mut a.watchdog, &mut b.watchdog, count);
    list(&mut a.programs, &mut b.programs, count);
    config(&mut a.config, &mut b.config, count);
    // `Other` is how a reader says it could not tell the kind.
    let unknown = |kind: &TaskKind| matches!(kind, TaskKind::Other(_));
    if a.kind != b.kind && (unknown(&a.kind) || unknown(&b.kind)) {
        a.kind = TaskKind::default();
        b.kind = TaskKind::default();
        *count += 1;
    }
}

fn controller(a: &mut Controller, b: &mut Controller, count: &mut usize) {
    description(&mut a.description, &mut b.description, count);
    option(&mut a.processor, &mut b.processor, count);
    option(&mut a.revision, &mut b.revision, count);
    option(&mut a.safety_signature, &mut b.safety_signature, count);
    config(&mut a.config, &mut b.config, count);
    each(
        &mut a.data_types,
        &mut b.data_types,
        count,
        |data_type| &data_type.name,
        data_type,
    );
    each(
        &mut a.add_ons,
        &mut b.add_ons,
        count,
        |add_on| &add_on.name,
        add_on,
    );
    tags(&mut a.tags, &mut b.tags, count);
    each(
        &mut a.programs,
        &mut b.programs,
        count,
        |program| &program.name,
        program,
    );
    // Programs, tags, data types and Add-On Instructions are read by every
    // reader. Tasks and modules are not: a side with none did not read them.
    list(&mut a.tasks, &mut b.tasks, count);
    each(&mut a.tasks, &mut b.tasks, count, |task| &task.name, task);
    // A module with no name of its own is given one by some readers and
    // none by others; there is nothing to pair it by.
    for modules in [&mut a.modules, &mut b.modules] {
        let before = modules.len();
        modules.retain(|module| {
            !(module.name.is_empty()
                || (module.name.len() > 1
                    && module.name.starts_with('$')
                    && module.name.ends_with('$')))
        });
        *count += before - modules.len();
    }
    list(&mut a.modules, &mut b.modules, count);
    each(
        &mut a.modules,
        &mut b.modules,
        count,
        |module| &module.name,
        module,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use rung_model::{Convention, SourceFormat};

    #[test]
    fn one_duration_written_two_ways() {
        assert_eq!(duration("T#15S"), duration("TIME#15s0ms"));
        assert_eq!(duration("t#10ms"), duration("PT0.01S"));
        assert_eq!(duration("T#1h30m"), Some(5_400_000_000_000));
        assert_ne!(duration("T#1s"), duration("T#1ms"));
        assert_eq!(duration("15"), None);
        assert_eq!(duration("T#"), None);
    }

    #[test]
    fn what_only_one_side_has_is_taken_out_of_both_and_counted() {
        let mut l5x = Project::new(SourceFormat::RockwellL5x, Convention::Rockwell, "a");
        let mut acd = Project::new(SourceFormat::RockwellAcd, Convention::Rockwell, "b");
        assert!(mixed(&l5x, &acd));
        l5x.controller.processor = Some("1756-L85E".into());
        l5x.controller
            .config
            .insert("WebServerEnabled".into(), "false".into());
        l5x.controller.modules.push(Module {
            name: "Local".into(),
            catalog_number: Some("1756-L85E".into()),
            ..Module::default()
        });
        acd.controller.modules.push(Module {
            name: "Local".into(),
            ..Module::default()
        });
        // A value both sides have is kept, same or not.
        l5x.controller.tags.push(Tag::new("Speed", "DINT"));
        acd.controller.tags.push(Tag::new("Speed", "REAL"));
        let levelled = level(&l5x, &acd);
        assert_eq!(levelled.not_compared, 3);
        assert_eq!(levelled.old.controller.processor, None);
        assert!(levelled.old.controller.config.is_empty());
        assert_eq!(
            levelled.old.controller.modules,
            levelled.new.controller.modules
        );
        assert_eq!(levelled.old.controller.tags[0].data_type, "DINT");
        assert_eq!(levelled.new.controller.tags[0].data_type, "REAL");
    }
}
