//! Words every surface says the same way: the command line, the saved
//! page, the app and the report all take them from here.

use rung_diff::{ChangeKind, ProjectDiff};
use rung_model::{Convention, Language, ProgramKind};

/// A count with its noun: `1 rung`, `3 rungs`.
pub fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The software that wrote a file, with its version, when the file says.
/// Some files repeat the product name inside the version text.
pub fn software(software: Option<&str>, version: Option<&str>) -> Option<String> {
    match (software, version) {
        (Some(software), Some(version)) if version.starts_with(software) => {
            Some(version.to_string())
        }
        (Some(software), Some(version)) => Some(format!("{software} {version}")),
        (Some(software), None) => Some(software.to_string()),
        (None, Some(version)) => Some(format!("version {version}")),
        (None, None) => None,
    }
}

/// The processor or CPU a program is for, with its firmware revision, when
/// the file says.
pub fn processor(processor: Option<&str>, revision: Option<&str>) -> Option<String> {
    processor.map(|processor| match revision {
        Some(revision) => format!("{processor} rev {revision}"),
        None => processor.to_string(),
    })
}

/// The short language badge an editor shows beside a routine.
pub fn language_badge(language: &Language, convention: Convention) -> String {
    let siemens = convention == Convention::Siemens;
    match language {
        Language::Ladder if siemens => "LAD".into(),
        Language::Ladder => "LD".into(),
        Language::StructuredText if siemens => "SCL".into(),
        Language::StructuredText => "ST".into(),
        Language::FunctionBlock => "FBD".into(),
        Language::SequentialChart => "SFC".into(),
        Language::InstructionList if siemens => "STL".into(),
        Language::InstructionList => "IL".into(),
        Language::Other(name) => name
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(4)
            .collect::<String>()
            .to_uppercase(),
    }
}

/// What a program is when it is not a plain program.
pub fn program_kind(kind: &ProgramKind) -> Option<&str> {
    Some(match kind {
        ProgramKind::Program => return None,
        ProgramKind::FunctionBlock => "function block",
        ProgramKind::Function => "function",
        ProgramKind::OrganizationBlock => "organization block",
        ProgramKind::DataBlock => "data",
        ProgramKind::EquipmentPhase => "equipment phase",
        ProgramKind::Sequence => "equipment sequence",
        ProgramKind::Interface => "interface",
        ProgramKind::Other(name) => name,
    })
}

/// What happened to something, as one word.
pub fn change_kind(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "added",
        ChangeKind::Removed => "removed",
        ChangeKind::Changed => "changed",
        ChangeKind::Moved => "moved",
        ChangeKind::Renamed => "renamed",
    }
}

/// The changes counted by kind: `3 changes: 1 added, 2 changed`.
pub fn change_counts(diff: &ProjectDiff) -> String {
    let kinds = [
        ChangeKind::Added,
        ChangeKind::Removed,
        ChangeKind::Changed,
        ChangeKind::Moved,
        ChangeKind::Renamed,
    ];
    let counted: Vec<String> = kinds
        .into_iter()
        .map(|kind| {
            (
                diff.changes
                    .iter()
                    .filter(|change| change.kind == kind)
                    .count(),
                kind,
            )
        })
        .filter(|(count, _)| *count > 0)
        .map(|(count, kind)| format!("{count} {}", change_kind(kind)))
        .collect();
    format!(
        "{}: {}",
        plural(diff.changes.len(), "change", "changes"),
        counted.join(", ")
    )
}

/// The rungs that are the same in both files, counted in the word the
/// files' editor has for them: `12 rungs unchanged.`
pub fn unchanged(diff: &ProjectDiff, convention: Convention) -> String {
    let (one, many) = match convention {
        Convention::Rockwell => ("rung", "rungs"),
        Convention::Iec | Convention::Siemens => ("network", "networks"),
    };
    format!("{} unchanged.", plural(diff.unchanged_rungs, one, many))
}

/// A comparison in a sentence or two: nothing for files that were not
/// compared, the one line there is for files with no changes, and the
/// counts otherwise.
pub fn diff_summary(diff: &ProjectDiff, convention: Convention) -> String {
    if diff.refused() {
        // Not compared: the verdict line says why.
        return String::new();
    }
    if diff.changes.is_empty() {
        return diff.no_changes_line().to_string();
    }
    let lead = if diff.same_logic() {
        "The logic is the same in both files. "
    } else {
        ""
    };
    format!(
        "{lead}{}. {}",
        change_counts(diff),
        unchanged(diff, convention)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_that_names_its_product_is_not_named_twice() {
        assert_eq!(
            software(Some("RSLogix 5000"), Some("RSLogix 5000 v20")).as_deref(),
            Some("RSLogix 5000 v20")
        );
        assert_eq!(
            software(Some("Studio 5000"), Some("35.01")).as_deref(),
            Some("Studio 5000 35.01")
        );
        assert_eq!(software(None, Some("3.5")).as_deref(), Some("version 3.5"));
        assert_eq!(
            processor(Some("1756-L83E"), Some("35.11")).as_deref(),
            Some("1756-L83E rev 35.11")
        );
        assert_eq!(processor(None, Some("35.11")), None);
    }

    #[test]
    fn badges_follow_the_editor_of_the_file() {
        assert_eq!(
            language_badge(&Language::Ladder, Convention::Siemens),
            "LAD"
        );
        assert_eq!(
            language_badge(&Language::StructuredText, Convention::Rockwell),
            "ST"
        );
        assert_eq!(
            language_badge(&Language::Other("graph-7".into()), Convention::Iec),
            "GRAP"
        );
    }
}
