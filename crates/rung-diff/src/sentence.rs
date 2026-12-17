//! Sentences and exact terms for what happened inside a rung.
//!
//! Every sentence here is a template filled in by code. Nothing is inferred
//! about what the plant does: a sentence says what changed on the rung and,
//! where ladder logic itself makes the consequence certain (a contact in
//! parallel is a bypass, a contact taken out of a series is one condition
//! fewer), says that too. Anything the templates do not cover gets a generic
//! sentence that is still correct.

use crate::names::{self, Class};
use crate::tree::Event;
use rung_model::{Instruction, Symbol};

/// A sentence (without its full stop) and the exact terms for one event.
pub(crate) struct Described {
    pub clause: String,
    pub terms: Vec<String>,
}

/// Joins the clauses of one rung into a sentence. A rung with many changes
/// names the first few and counts the rest.
pub(crate) fn sentence(clauses: &[String]) -> String {
    const SHOWN: usize = 3;
    let mut out = clauses
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    if clauses.len() > SHOWN {
        let rest = clauses.len() - SHOWN;
        out.push_str(&format!(
            "; and {rest} more {}",
            plural(rest, "change", "changes")
        ));
    }
    out.push('.');
    capitalise(&out)
}

/// `word` for one, `words` otherwise.
pub(crate) fn plural<'a>(count: usize, word: &'a str, words: &'a str) -> &'a str {
    if count == 1 {
        word
    } else {
        words
    }
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            first.to_ascii_uppercase().to_string() + chars.as_str()
        }
        _ => text.to_string(),
    }
}

/// "was" or "were".
fn was(count: usize) -> &'static str {
    plural(count, "was", "were")
}

fn added_terms(instructions: &[Instruction]) -> Vec<String> {
    instructions
        .iter()
        .map(|i| format!("+ {}", names::exact(i)))
        .collect()
}

fn removed_terms(instructions: &[Instruction]) -> Vec<String> {
    instructions
        .iter()
        .map(|i| format!("- {}", names::exact(i)))
        .collect()
}

/// Describes one event.
pub(crate) fn describe(event: &Event) -> Described {
    match event {
        Event::Added {
            instructions,
            branch,
            in_leg,
            shorted,
        } => Described {
            clause: added(instructions, *branch, *in_leg, *shorted),
            terms: added_terms(instructions),
        },
        Event::Removed {
            instructions,
            branch,
            in_leg,
            shorted,
        } => Described {
            clause: removed(instructions, *branch, *in_leg, *shorted),
            terms: removed_terms(instructions),
        },
        Event::BranchAdded { added, around } => Described {
            clause: branch_added(added, around),
            terms: if added.is_empty() {
                vec![format!(
                    "+ empty branch around {}",
                    names::labels(&around.concat())
                )]
            } else {
                added_terms(added)
            },
        },
        Event::BranchRemoved {
            removed,
            legs,
            around,
        } => Described {
            clause: branch_removed(removed, *legs, around),
            terms: if removed.is_empty() {
                vec![format!(
                    "- empty branch around {}",
                    names::labels(&around.concat())
                )]
            } else {
                removed_terms(removed)
            },
        },
        Event::Changed { old, new } => changed(old, new),
        Event::Replaced { old, new } => Described {
            clause: replaced(old, new),
            terms: vec![
                format!("- {}", names::exact(old)),
                format!("+ {}", names::exact(new)),
            ],
        },
    }
}

/// One leg of a branch named as a unit: `XIO F`, or `the leg with XIC B,
/// XIC C and XIC D`.
fn leg_name(leg: &[Instruction]) -> String {
    match leg {
        [one] => names::label(one),
        many => format!("the leg with {}", names::labels(many)),
    }
}

/// The ways power can pass a branch, joined by "or". At most three legs are
/// named; the rest are counted.
fn paths(legs: &[&Vec<Instruction>]) -> String {
    const SHOWN: usize = 3;
    let mut named: Vec<String> = legs.iter().take(SHOWN).map(|leg| leg_name(leg)).collect();
    if legs.len() > SHOWN {
        let rest = legs.len() - SHOWN;
        named.push(format!("{rest} more {}", plural(rest, "leg", "legs")));
    }
    named.join(" or through ")
}

/// A timer or counter with its preset, where the rung states one.
fn with_preset(instruction: &Instruction) -> String {
    let label = names::label(instruction);
    match names::preset(instruction) {
        Some(preset) => format!("{label} with a preset of {preset}"),
        None => label,
    }
}

/// What a series is part of: the whole rung, or one leg of a parallel.
fn series_of(in_leg: bool) -> &'static str {
    if in_leg {
        "that branch"
    } else {
        "the rung"
    }
}

/// A timer or counter introduced with its kind and preset; anything else by its label.
fn introduced(instruction: &Instruction) -> String {
    match names::class(instruction) {
        Class::Timer => format!("timer {}", with_preset(instruction)),
        Class::Counter => format!("counter {}", with_preset(instruction)),
        _ => names::label(instruction),
    }
}

fn added(instructions: &[Instruction], branch: bool, in_leg: bool, shorted: bool) -> String {
    let part = series_of(in_leg);
    let all_conditions = !instructions.is_empty() && instructions.iter().all(names::is_condition);
    if let ([one], false) = (instructions, branch) {
        return match names::class(one) {
            Class::Timer => format!("timer {} was added", with_preset(one)),
            Class::Counter => format!("counter {} was added", with_preset(one)),
            Class::Contact | Class::Condition => format!(
                "{} was added in series, which adds a condition to {part}",
                names::label(one)
            ),
            Class::Coil | Class::Action => format!("output {} was added", names::label(one)),
            Class::Other => format!("{} was added", names::label(one)),
        };
    }
    if instructions.is_empty() {
        return "an empty branch was added".to_string();
    }
    let what = if branch { "a branch with " } else { "" };
    let verb = if branch {
        "was"
    } else {
        was(instructions.len())
    };
    let list = names::labels(instructions);
    if branch && shorted && all_conditions {
        // One leg is a plain wire: the branch always passes power.
        format!(
            "{what}{list} {verb} added in series; one of its legs is empty, so it adds no \
             condition to {part}"
        )
    } else if all_conditions {
        format!("{what}{list} {verb} added in series, which adds a condition to {part}")
    } else {
        format!("{what}{list} {verb} added")
    }
}

fn removed(instructions: &[Instruction], branch: bool, in_leg: bool, shorted: bool) -> String {
    let part = series_of(in_leg);
    let all_conditions = !instructions.is_empty() && instructions.iter().all(names::is_condition);
    if let ([one], false) = (instructions, branch) {
        return match names::class(one) {
            Class::Timer => format!("timer {} was removed", names::label(one)),
            Class::Counter => format!("counter {} was removed", names::label(one)),
            Class::Contact | Class::Condition => format!(
                "{} was removed from the series, which removes a condition from {part}",
                names::label(one)
            ),
            Class::Coil | Class::Action => format!("output {} was removed", names::label(one)),
            Class::Other => format!("{} was removed", names::label(one)),
        };
    }
    if instructions.is_empty() {
        return "an empty branch was removed".to_string();
    }
    let what = if branch { "the branch with " } else { "" };
    let verb = if branch {
        "was"
    } else {
        was(instructions.len())
    };
    let list = names::labels(instructions);
    if branch && shorted && all_conditions {
        // One leg was a plain wire: the branch passed power whatever the
        // other legs held, so taking it out removes no condition.
        format!(
            "{what}{list} {verb} removed from the series; one of its legs was empty, so it was \
             already bypassed and no condition is removed from {part}"
        )
    } else if all_conditions {
        format!(
            "{what}{list} {verb} removed from the series, which removes a condition from {part}"
        )
    } else {
        format!("{what}{list} {verb} removed")
    }
}

fn branch_added(added: &[Instruction], around: &[Vec<Instruction>]) -> String {
    let flat = around.concat();
    let beside = names::labels(&flat);
    let bypass = !flat.is_empty() && flat.iter().all(names::is_condition);
    let already_shorted = around.iter().any(Vec::is_empty);
    if added.is_empty() {
        return if bypass {
            format!(
                "an empty branch was added around {beside}, which is a bypass: {beside} no longer \
                 {} any effect",
                plural(flat.len(), "has", "have")
            )
        } else {
            format!("an empty branch was added around {beside}")
        };
    }
    let list = names::labels(added);
    let verb = was(added.len());
    if bypass && added.iter().all(names::is_condition) {
        if already_shorted {
            format!(
                "{list} {verb} added in parallel with {beside}; the branch already had an empty \
                 leg, so no condition changes"
            )
        } else {
            // True however many legs were there: the new one is a way past all of them.
            format!(
                "{list} {verb} added in parallel with {beside}, which is a bypass: power can now \
                 pass without {beside}"
            )
        }
    } else if let [one] = added {
        format!(
            "{} was added on a parallel branch beside {beside}",
            introduced(one)
        )
    } else {
        format!("{list} {verb} added on a parallel branch beside {beside}")
    }
}

fn branch_removed(removed: &[Instruction], legs: usize, around: &[Vec<Instruction>]) -> String {
    let flat = around.concat();
    let beside = names::labels(&flat);
    let bypass = !flat.is_empty() && flat.iter().all(names::is_condition);
    let still_shorted = around.iter().any(Vec::is_empty);
    let real: Vec<&Vec<Instruction>> = around.iter().filter(|leg| !leg.is_empty()).collect();
    // "Must now pass through" is only true of one remaining leg. With more,
    // any one of them will do, and each is named as a unit.
    let must = if real.len() == 1 {
        format!("power must now pass through {beside}")
    } else {
        format!("power must now pass through {}", paths(&real))
    };
    if removed.is_empty() {
        return if bypass {
            format!("the empty branch around {beside} was removed, which removes a bypass: {must}")
        } else {
            format!("the empty branch around {beside} was removed")
        };
    }
    let list = names::labels(removed);
    let verb = was(removed.len());
    if bypass && removed.iter().all(names::is_condition) {
        if still_shorted {
            format!(
                "{list} {verb} removed from the branch in parallel with {beside}; the branch \
                 still has an empty leg, so no condition changes"
            )
        } else if real.len() == 1 {
            format!(
                "{list} {verb} removed from the branch in parallel with {beside}, which removes a \
                 bypass: {must}"
            )
        } else {
            let total = real.len() + legs;
            format!(
                "{list} {verb} removed from the branch, which removes {} of its {total} parallel \
                 paths: power can still pass through {}",
                if legs == 1 {
                    "one".to_string()
                } else {
                    legs.to_string()
                },
                paths(&real)
            )
        }
    } else {
        format!("{list} {verb} removed from the parallel branch beside {beside}")
    }
}

fn replaced(old: &Instruction, new: &Instruction) -> String {
    let same_operand =
        names::main_operand(old).is_some() && names::main_operand(old) == names::main_operand(new);
    match (old.symbol, new.symbol) {
        (
            Symbol::Contact {
                negated: a,
                edge: ea,
            },
            Symbol::Contact {
                negated: b,
                edge: eb,
            },
        ) if same_operand && a != b && ea == eb => {
            return format!(
                "{} was replaced by {}, which inverts the condition",
                names::label(old),
                names::label(new)
            );
        }
        (Symbol::Coil { .. }, Symbol::Coil { .. }) if same_operand => {
            return format!(
                "the output {} changed from {} to {}",
                names::main_operand(new).unwrap_or_default(),
                old.mnemonic,
                new.mnemonic
            );
        }
        _ => {}
    }
    let new_label = match names::class(new) {
        Class::Timer | Class::Counter => with_preset(new),
        _ => names::label(new),
    };
    format!("{} was replaced by {new_label}", names::label(old))
}

/// One difference between two forms of the same instruction.
struct Difference {
    /// Position among the operands, when it is an operand.
    operand: Option<usize>,
    /// What it is called in the exact terms.
    name: String,
    old: String,
    new: String,
}

fn differences(old: &Instruction, new: &Instruction) -> Option<Vec<Difference>> {
    if old.operands.len() != new.operands.len() {
        return None;
    }
    let mut out = Vec::new();
    if old.instance != new.instance {
        out.push(Difference {
            operand: None,
            name: "instance".to_string(),
            old: old
                .instance
                .clone()
                .unwrap_or_else(|| "nothing".to_string()),
            new: new
                .instance
                .clone()
                .unwrap_or_else(|| "nothing".to_string()),
        });
    }
    for (index, (a, b)) in old.operands.iter().zip(&new.operands).enumerate() {
        if a.pin != b.pin || a.direction != b.direction {
            return None;
        }
        if a.value == b.value && a.negated == b.negated {
            continue;
        }
        let name =
            names::operand_name(new, index).unwrap_or_else(|| format!("operand {}", index + 1));
        let show = |operand: &rung_model::Operand| {
            let words = names::value_words(&operand.value);
            if operand.negated {
                format!("not {words}")
            } else {
                words
            }
        };
        out.push(Difference {
            operand: Some(index),
            name,
            old: show(a),
            new: show(b),
        });
    }
    let keys: std::collections::BTreeSet<&String> =
        old.attrs.keys().chain(new.attrs.keys()).collect();
    for key in keys {
        let (a, b) = (old.attrs.get(key), new.attrs.get(key));
        if a != b {
            out.push(Difference {
                operand: None,
                name: format!("setting {key}"),
                old: a.cloned().unwrap_or_else(|| "nothing".to_string()),
                new: b.cloned().unwrap_or_else(|| "nothing".to_string()),
            });
        }
    }
    Some(out)
}

fn changed(old: &Instruction, new: &Instruction) -> Described {
    let label = names::label(new);
    let Some(found) = differences(old, new).filter(|found| !found.is_empty()) else {
        return Described {
            clause: format!("{} changed to {}", names::exact(old), names::exact(new)),
            terms: vec![
                format!("- {}", names::exact(old)),
                format!("+ {}", names::exact(new)),
            ],
        };
    };
    let single = new.operands.len() == 1 && new.instance.is_none();
    // Named by its main operand when both files name it so: the terms then
    // read the same whichever file is called the old one.
    let short = match names::main_operand(old) {
        Some(operand) if names::main_operand(new) == Some(operand) => {
            format!("{} {operand}", new.mnemonic)
        }
        _ => new.mnemonic.clone(),
    };
    let terms = found
        .iter()
        .map(|d| match d.operand {
            Some(_) if single => format!("~ {} {} -> {}", new.mnemonic, d.old, d.new),
            _ => format!("~ {short} {} {} -> {}", d.name, d.old, d.new),
        })
        .collect();
    let clause = match found.as_slice() {
        [one] => one_difference(old, new, one),
        many => format!(
            "{} {} of {label} changed",
            many.len(),
            if many.iter().all(|d| d.operand.is_some()) {
                "operands"
            } else {
                "settings"
            }
        ),
    };
    Described { clause, terms }
}

fn one_difference(old: &Instruction, new: &Instruction, difference: &Difference) -> String {
    let (from, to) = (&difference.old, &difference.new);
    let mnemonic = &new.mnemonic;
    let Some(index) = difference.operand else {
        return format!(
            "the {} of {} changed from {from} to {to}",
            difference.name,
            names::label(new)
        );
    };
    let single = new.operands.len() == 1 && new.instance.is_none();
    // Named by something that did not change, so the sentence does not name
    // the instruction by the very operand it reports.
    let steady = if names::main_operand(old) == names::main_operand(new) {
        names::label(new)
    } else {
        mnemonic.clone()
    };
    match names::class(new) {
        Class::Coil if single => {
            format!("the output changed: {mnemonic} now writes {to} instead of {from}")
        }
        Class::Contact if single => {
            format!("the condition changed: {mnemonic} now reads {to} instead of {from}")
        }
        _ => match names::operand_name(new, index) {
            Some(name) if name == "preset" => format!(
                "the preset of {steady} changed from {} to {}",
                names::with_unit(old, from),
                names::with_unit(new, to)
            ),
            Some(name) => format!("the {name} of {steady} changed from {from} to {to}"),
            None => format!(
                "operand {} of {steady} changed from {from} to {to}",
                index + 1
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_clauses_are_counted_not_listed() {
        let clauses: Vec<String> = (1..=5).map(|n| format!("thing {n} changed")).collect();
        assert_eq!(
            sentence(&clauses),
            "Thing 1 changed; thing 2 changed; thing 3 changed; and 2 more changes."
        );
        assert_eq!(sentence(&clauses[..1]), "Thing 1 changed.");
    }

    #[test]
    fn a_mnemonic_at_the_start_keeps_its_case() {
        assert_eq!(
            sentence(&["XIC a was added".to_string()]),
            "XIC a was added."
        );
        assert_eq!(
            sentence(&["contact a was added".to_string()]),
            "Contact a was added."
        );
    }
}
