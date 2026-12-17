//! The questions a page asks about what is open, each as a plain function
//! of the session, and [`dispatch`], which answers one by its name from
//! JSON arguments.
//!
//! The desktop app wraps the functions in its Tauri commands; the web build
//! calls [`dispatch`]. Both give the page the same answers, cleaned the
//! same way ([`crate::clean`]). No function here takes a path or reads a
//! file: a host opens things its own way and the page then refers to them
//! by number.

use crate::clean::Clean;
use crate::document::{MAX_HITS, MAX_LINES_PER_REQUEST, MAX_RUNGS_PER_REQUEST, MAX_TAG_ROWS};
use crate::facts::{Clock, Facts};
use crate::roles::{self, Card, Pointed};
use crate::session::{self, guarded, Shared};
use crate::view::{
    ChangeDetail, CompareRoles, CompareView, HitView, HoverCard, Opened, RoleMark, RolesView,
    RoutineView, RungView, TagScope, TagTable, XrefView,
};
use rung_label::TagRef;
use rung_render::DiffLayout;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

/// The commands [`dispatch`] answers for a page.
pub const FOR_THE_PAGE: &[&str] = &[
    "routine",
    "rungs",
    "lines",
    "tags",
    "hover",
    "xref",
    "search",
    "change",
    "roles",
    "routine_roles",
    "compare_roles",
    "compare_anyway",
    "swap_sides",
    "facts",
    "compare_facts",
    "close",
];

/// The commands [`dispatch`] answers for a host that runs the tag-role
/// model outside this code: it takes the cards, and gives back what the
/// model said.
pub const FOR_THE_LABELLING: &[&str] = &[
    "role_cards",
    "role_answers",
    "roles_done",
    "roles_none",
    "roles_stopped",
];

/// The most tags one answer of a host that runs the model may point out.
const MAX_POINTED: usize = 100_000;

/// The longest tag reference or search text a command accepts.
const MAX_TEXT: usize = 4_096;

fn check_text(text: &str) -> Result<(), String> {
    if text.len() > MAX_TEXT {
        return Err("That text is too long to look up.".to_string());
    }
    Ok(())
}

/// A routine's heading and size.
pub fn routine(shared: &Shared, doc: u32, routine: u32) -> Result<RoutineView, String> {
    session::document(shared, doc)?.routine(routine)
}

/// Some rungs of a routine, drawn by `rung-render`.
pub fn rungs(
    shared: &Shared,
    doc: u32,
    routine: u32,
    start: u32,
    count: u32,
) -> Result<Vec<RungView>, String> {
    let document = session::document(shared, doc)?;
    guarded("drawing the rungs", || {
        document.rungs(routine, start, count.min(MAX_RUNGS_PER_REQUEST as u32))
    })
}

/// Some lines of a text routine.
pub fn lines(
    shared: &Shared,
    doc: u32,
    routine: u32,
    start: u32,
    count: u32,
) -> Result<Vec<String>, String> {
    session::document(shared, doc)?.lines(routine, start, count.min(MAX_LINES_PER_REQUEST as u32))
}

/// A page of a tag table.
pub fn tags(
    shared: &Shared,
    doc: u32,
    scope: TagScope,
    start: u32,
    count: u32,
) -> Result<TagTable, String> {
    session::document(shared, doc)?.tags(scope, start, count.min(MAX_TAG_ROWS as u32))
}

/// The hover card of a tag (`kind` is `tag`) or of a routine named on a
/// rung (`name`).
pub fn hover(
    shared: &Shared,
    doc: u32,
    routine: Option<u32>,
    kind: &str,
    text: &str,
) -> Result<Option<HoverCard>, String> {
    check_text(text)?;
    let document = session::document(shared, doc)?;
    guarded("looking up the tag", || {
        Ok(document.hover(routine, kind, text))
    })
}

/// Every use of a tag.
pub fn xref(
    shared: &Shared,
    doc: u32,
    routine: Option<u32>,
    tag: &str,
) -> Result<XrefView, String> {
    check_text(tag)?;
    let document = session::document(shared, doc)?;
    guarded("building the cross-reference", || {
        Ok(document.xref(routine, tag))
    })
}

/// Search over tags, names, comments, logic and text.
pub fn search(shared: &Shared, doc: u32, query: &str, limit: u32) -> Result<Vec<HitView>, String> {
    check_text(query)?;
    let document = session::document(shared, doc)?;
    guarded("searching", || {
        Ok(document.search(query, limit.min(MAX_HITS as u32)))
    })
}

/// What the page is told of a change that is held back.
const NOT_LISTED: &str = "The changes of these two files are not listed.";

/// One change of a comparison, drawn by `rung-render`. `anyway`: the
/// changes of two different programs were asked for.
pub fn change(
    shared: &Shared,
    comparison: u32,
    index: u32,
    in_place: bool,
    anyway: bool,
) -> Result<ChangeDetail, String> {
    let comparison = session::comparison(shared, comparison)?;
    if !comparison.listed(anyway) {
        return Err(NOT_LISTED.to_string());
    }
    let layout = if in_place {
        DiffLayout::InPlace
    } else {
        DiffLayout::SideBySide
    };
    guarded("drawing the change", || comparison.change(index, layout))
}

/// The protective tags of a file, as the tag-role model sees them, or how
/// far the model is.
pub fn roles(shared: &Shared, doc: u32) -> Result<RolesView, String> {
    let document = session::document(shared, doc)?;
    guarded("listing the roles", || Ok(document.roles_view()))
}

/// The roles of the tags drawn in one routine.
pub fn routine_roles(shared: &Shared, doc: u32, routine: u32) -> Result<Vec<RoleMark>, String> {
    let document = session::document(shared, doc)?;
    guarded("looking up the roles", || document.routine_roles(routine))
}

/// The changes of a comparison that touch protective logic. `anyway`: the
/// changes of two different programs were asked for.
pub fn compare_roles(
    shared: &Shared,
    comparison: u32,
    anyway: bool,
) -> Result<CompareRoles, String> {
    let comparison = session::comparison(shared, comparison)?;
    if !comparison.listed(anyway) {
        return Err(NOT_LISTED.to_string());
    }
    guarded("looking up the roles", || Ok(comparison.roles()))
}

/// The comparison with the changes of two different programs listed:
/// `Compare anyway`.
pub fn compare_anyway(shared: &Shared, comparison: u32) -> Result<CompareView, String> {
    let comparison = session::comparison(shared, comparison)?;
    guarded("listing the changes", || Ok(comparison.view(true)))
}

/// The same comparison with old and new the other way round.
pub fn swap_sides(shared: &Shared, comparison: u32) -> Result<Opened, String> {
    session::swap_sides(shared, comparison)
}

/// What a file says about itself and what the computer says about the
/// file, with times on the clock of whoever is looking.
pub fn facts(shared: &Shared, doc: u32, clock: Clock) -> Result<Facts, String> {
    Ok(session::document(shared, doc)?.facts(&clock))
}

/// The facts of the two files of a comparison: old, then new.
pub fn compare_facts(shared: &Shared, comparison: u32, clock: Clock) -> Result<[Facts; 2], String> {
    let comparison = session::comparison(shared, comparison)?;
    Ok([comparison.old.facts(&clock), comparison.new.facts(&clock)])
}

/// Claims the labelling of a file and gives the cards to put to the model,
/// in the order the file declares its tags. Nothing when the file is
/// labelled already, or is being labelled.
pub fn role_cards(shared: &Shared, doc: u32) -> Result<Option<Vec<Card>>, String> {
    let document = session::document(shared, doc)?;
    if !document.roles().begin() {
        return Ok(None);
    }
    let reading = guarded("reading the tags", || {
        Ok(rung_roles::reading(&document.project))
    })?;
    document
        .roles()
        .read(reading.declared, reading.states.len());
    let cards: Vec<Card> = reading
        .states
        .into_iter()
        .map(|(tag, state)| Card {
            program: tag.program,
            name: tag.name,
            state,
        })
        .collect();
    document.roles().deal(
        cards
            .iter()
            .map(|card| (card.program.clone(), card.name.clone())),
    );
    Ok(Some(cards))
}

/// Keeps the tags the model has pointed out since the last call, and notes
/// that `done` of `total` cards are answered.
///
/// Only tags whose cards were handed out ([`role_cards`]) are kept, so what
/// is kept is never more than the file declares. An answer that names
/// another tag, or a kind there is not, is refused whole.
pub fn role_answers(
    shared: &Shared,
    doc: u32,
    done: u32,
    total: u32,
    shown: Vec<Pointed>,
) -> Result<(), String> {
    let document = session::document(shared, doc)?;
    let roles = document.roles();
    if shown.len() > MAX_POINTED {
        return Err("That is more tags than one answer may point out.".to_string());
    }
    let mut kept = Vec::with_capacity(shown.len());
    for pointed in shown {
        let kind = roles::kind_of(&pointed.kind)
            .ok_or_else(|| "That is not a kind of protective tag.".to_string())?;
        let fits = pointed.name.len() <= MAX_TEXT
            && pointed
                .program
                .as_ref()
                .is_none_or(|program| program.len() <= MAX_TEXT);
        if !fits || !roles.dealt(&pointed.program, &pointed.name) {
            return Err("That is not a tag of this file.".to_string());
        }
        kept.push((
            TagRef {
                program: pointed.program,
                name: pointed.name,
            },
            kind,
        ));
    }
    for (tag, kind) in kept {
        document.point_out(tag, kind);
    }
    document.roles().progress(done as usize, total as usize);
    Ok(())
}

/// Settles the labelling of a file: the model's name, a caution about it
/// ([`roles::note`]) and how many tags it answered for.
pub fn roles_done(
    shared: &Shared,
    doc: u32,
    model: &str,
    note: Option<String>,
    labelled: u32,
) -> Result<(), String> {
    session::document(shared, doc)?
        .roles()
        .finish(model, note, labelled as usize);
    Ok(())
}

/// Settles the labelling of a file on no model.
pub fn roles_none(shared: &Shared, doc: u32) -> Result<(), String> {
    session::document(shared, doc)?.roles().give_up();
    Ok(())
}

/// Settles the labelling of a file on a model that did not get through
/// its tags.
pub fn roles_stopped(shared: &Shared, doc: u32) -> Result<(), String> {
    session::document(shared, doc)?.roles().stop();
    Ok(())
}

/// Closes what the page no longer shows: the folder listing with this
/// number, or without one everything that is open.
pub fn close(shared: &Shared, listing: Option<u32>) -> Result<(), String> {
    match listing {
        Some(listing) => session::close_listing(shared, listing),
        None => session::close(shared),
    }
    Ok(())
}

/// The arguments of one command, by name, as the page sends them.
pub struct Args<'a> {
    command: &'a str,
    values: &'a Value,
}

impl<'a> Args<'a> {
    /// The arguments `values` (a JSON object) of `command`.
    pub fn new(command: &'a str, values: &'a Value) -> Self {
        Self { command, values }
    }

    /// The argument called `name`. One that is left out reads as null.
    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T, String> {
        let value = self.values.get(name).cloned().unwrap_or(Value::Null);
        serde_json::from_value(value).map_err(|_| {
            format!(
                "The page asked for {} without a usable {name}.",
                self.command
            )
        })
    }

    /// The yes or no called `name`. One that is left out is no.
    pub fn flag(&self, name: &str) -> Result<bool, String> {
        Ok(self.get::<Option<bool>>(name)?.unwrap_or(false))
    }
}

/// A command's result as the page gets it: the answer as JSON text, or a
/// sentence, both cleaned.
pub fn reply<T: Serialize>(result: Result<T, String>) -> Result<String, String> {
    let sentence = |problem: String| rung_safe::escape::terminal(&problem);
    let answer = result.map_err(sentence)?;
    serde_json::to_string(&Clean(answer)).map_err(|error| sentence(error.to_string()))
}

/// Answers the command called `command` with the arguments `args`, a JSON
/// object keyed as the page writes them. `None` for a name that is not in
/// [`FOR_THE_PAGE`] or [`FOR_THE_LABELLING`].
pub fn dispatch(shared: &Shared, command: &str, args: &Value) -> Option<Result<String, String>> {
    let a = Args::new(command, args);
    Some(match command {
        "routine" => reply((|| routine(shared, a.get("doc")?, a.get("routine")?))()),
        "rungs" => reply((|| {
            rungs(
                shared,
                a.get("doc")?,
                a.get("routine")?,
                a.get("start")?,
                a.get("count")?,
            )
        })()),
        "lines" => reply((|| {
            lines(
                shared,
                a.get("doc")?,
                a.get("routine")?,
                a.get("start")?,
                a.get("count")?,
            )
        })()),
        "tags" => reply((|| {
            tags(
                shared,
                a.get("doc")?,
                a.get("scope")?,
                a.get("start")?,
                a.get("count")?,
            )
        })()),
        "hover" => reply((|| {
            hover(
                shared,
                a.get("doc")?,
                a.get("routine")?,
                &a.get::<String>("kind")?,
                &a.get::<String>("text")?,
            )
        })()),
        "xref" => reply((|| {
            xref(
                shared,
                a.get("doc")?,
                a.get("routine")?,
                &a.get::<String>("tag")?,
            )
        })()),
        "search" => reply((|| {
            search(
                shared,
                a.get("doc")?,
                &a.get::<String>("query")?,
                a.get("limit")?,
            )
        })()),
        "change" => reply((|| {
            change(
                shared,
                a.get("comparison")?,
                a.get("index")?,
                a.get("inPlace")?,
                a.flag("anyway")?,
            )
        })()),
        "roles" => reply((|| roles(shared, a.get("doc")?))()),
        "routine_roles" => reply((|| routine_roles(shared, a.get("doc")?, a.get("routine")?))()),
        "compare_roles" => reply((|| {
            compare_roles(shared, a.get("comparison")?, a.flag("anyway")?)
        })()),
        "compare_anyway" => reply((|| compare_anyway(shared, a.get("comparison")?))()),
        "swap_sides" => reply((|| swap_sides(shared, a.get("comparison")?))()),
        "facts" => reply((|| facts(shared, a.get("doc")?, a.get("clock")?))()),
        "compare_facts" => reply((|| {
            compare_facts(shared, a.get("comparison")?, a.get("clock")?)
        })()),
        "role_cards" => reply((|| role_cards(shared, a.get("doc")?))()),
        "role_answers" => reply((|| {
            role_answers(
                shared,
                a.get("doc")?,
                a.get("done")?,
                a.get("total")?,
                a.get("shown")?,
            )
        })()),
        "roles_done" => reply((|| {
            roles_done(
                shared,
                a.get("doc")?,
                &a.get::<String>("model")?,
                a.get("note")?,
                a.get("labelled")?,
            )
        })()),
        "roles_none" => reply((|| roles_none(shared, a.get("doc")?))()),
        "roles_stopped" => reply((|| roles_stopped(shared, a.get("doc")?))()),
        "close" => reply((|| close(shared, a.get("listing")?))()),
        _ => return None,
    })
}
