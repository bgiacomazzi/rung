//! The cards of every fixture project, compared character for character
//! with the cards committed for the same file.
//!
//! The expected files are under `tests/fixtures/label_cards`, one per
//! fixture file that opens. They are this crate's own output, written by
//! this test when `RUNG_LABEL_WRITE_EXPECTED` is set and read as a diff
//! before they are committed (see the crate's README): a change to the card
//! text shows up here as a change to review, and needs a new
//! [`rung_label::CARD_VERSION`].

use rung_formats::{open, ReadOptions};
use rung_label::Cards;
use std::path::{Path, PathBuf};

const FOLDERS: [&str; 3] = ["handwritten", "malformed", "third_party"];
const SEPARATOR: &str = "\n-----\n";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn files_under(folder: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// The cards of one fixture file as one text, in the expected file's form;
/// `None` when no reader opens the file.
fn cards_of(path: &Path) -> Option<Vec<String>> {
    let project = open(path, &ReadOptions::default()).ok()?;
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let cards = Cards::new(&project, &rung_model::sha256_hex(&bytes));
    Some(cards.all().into_iter().map(|(_, card)| card).collect())
}

fn with_cards_suffix(path: PathBuf) -> PathBuf {
    let mut name = path.into_os_string();
    name.push(".cards");
    PathBuf::from(name)
}

/// Every file to open with where its expected cards are: the shared
/// fixtures, then the made-up projects that belong to this crate.
fn sources() -> Vec<(PathBuf, PathBuf)> {
    let mut shared = Vec::new();
    for folder in FOLDERS {
        files_under(&fixtures().join(folder), &mut shared);
    }
    let mut own = Vec::new();
    files_under(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/projects"),
        &mut own,
    );
    own.retain(|path| {
        path.extension()
            .is_none_or(|extension| extension != "cards")
    });
    let expected_shared = |path: &PathBuf| {
        let relative = path.strip_prefix(fixtures()).unwrap_or(path);
        with_cards_suffix(fixtures().join("label_cards").join(relative))
    };
    let shared = shared
        .into_iter()
        .map(|path| (expected_shared(&path), path))
        .map(|(expected, path)| (path, expected));
    shared
        .chain(
            own.into_iter()
                .map(|path| (path.clone(), with_cards_suffix(path))),
        )
        .collect()
}

#[test]
fn every_fixture_card_is_the_committed_card() {
    let writing = std::env::var_os("RUNG_LABEL_WRITE_EXPECTED").is_some();
    let (mut projects, mut compared) = (0, 0);
    let mut differences = Vec::new();
    for (path, expected) in &sources() {
        let Some(cards) = cards_of(path) else {
            if writing {
                let _ = std::fs::remove_file(expected);
            }
            assert!(
                !expected.exists(),
                "{} no longer opens but has expected cards",
                path.display()
            );
            continue;
        };
        if writing {
            let text = if cards.is_empty() {
                String::new()
            } else {
                cards.join(SEPARATOR) + "\n"
            };
            if let Some(folder) = expected.parent() {
                std::fs::create_dir_all(folder)
                    .unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
            }
            std::fs::write(expected, text)
                .unwrap_or_else(|error| panic!("{}: {error}", expected.display()));
        }
        let text = std::fs::read_to_string(expected).unwrap_or_else(|error| {
            panic!(
                "{}: {error}. Regenerate the expected cards (crates/rung-label/README.md).",
                expected.display()
            )
        });
        let wanted: Vec<&str> = match text.strip_suffix('\n') {
            Some(text) => text.split(SEPARATOR).collect(),
            None => Vec::new(),
        };
        projects += 1;
        if cards.len() != wanted.len() {
            differences.push(format!(
                "{}: {} cards, expected {}",
                path.display(),
                cards.len(),
                wanted.len()
            ));
            continue;
        }
        for (card, wanted) in cards.iter().zip(&wanted) {
            compared += 1;
            if card != wanted {
                differences.push(format!(
                    "{}\n--- expected\n{wanted}\n--- found\n{card}",
                    path.display()
                ));
            }
        }
    }
    println!(
        "{projects} projects, {compared} cards compared, {} differ",
        differences.len()
    );
    assert!(
        differences.is_empty(),
        "{} cards differ:\n\n{}",
        differences.len(),
        differences.join("\n\n")
    );
    assert!(
        projects >= 40 && compared >= 400,
        "expected the fixture files: {projects} projects, {compared} cards"
    );
}

#[test]
fn one_card_is_the_same_whichever_way_it_is_asked_for() {
    let path = fixtures().join("handwritten/rockwell_minimal.L5X");
    let project = open(&path, &ReadOptions::default()).unwrap_or_else(|error| panic!("{error}"));
    let cards = Cards::new(&project, "0123456789abcdef");
    let all = cards.all();
    assert_eq!(cards.tags().len(), all.len());
    for (tag, card) in &all {
        assert_eq!(cards.card(tag).as_ref(), Some(card));
        assert_eq!(
            rung_label::card(&project, tag, "0123456789abcdef").as_ref(),
            Some(card)
        );
        assert!(card.starts_with("id: 0123456789ab/"), "{card}");
    }
    assert_eq!(
        cards.card(&rung_label::TagRef::controller("No_Such_Tag")),
        None
    );
}

/// Over every fixture project: a card asked for by its tag is the card the
/// whole list holds for that tag, the first when two tags are written the
/// same, and a tag written in another letter case has none.
#[test]
fn every_card_asked_for_by_its_tag_is_the_one_in_the_list() {
    let (mut projects, mut asked) = (0, 0);
    for (path, _) in &sources() {
        let Ok(project) = open(path, &ReadOptions::default()) else {
            continue;
        };
        let cards = Cards::new(&project, "");
        let mut seen = std::collections::HashSet::new();
        for (tag, card) in cards.all() {
            if seen.insert(tag.clone()) {
                asked += 1;
                assert_eq!(cards.card(&tag), Some(card), "{}: {tag:?}", path.display());
            }
            let other_case = rung_label::TagRef {
                program: tag.program.clone(),
                name: tag.name.to_uppercase() + "_",
            };
            assert_eq!(
                cards.card(&other_case),
                None,
                "{}: {other_case:?}",
                path.display()
            );
        }
        projects += 1;
    }
    assert!(
        projects >= 40 && asked >= 400,
        "expected the fixture files: {projects} projects, {asked} cards"
    );
}
