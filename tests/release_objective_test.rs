//! A release must say what it is for.
//!
//! The failure this guards against is not a wrong version number, it is a release page
//! that reads like a pile of commits. Somebody who opens the releases tab asks one
//! question: what can this build do that mine cannot. An entry that answers with a list
//! of `fix(lock): ...` subjects has answered a different question, and after a dozen of
//! those the tool looks like it is thrashing rather than shipping.
//!
//! So every entry opens with `**Objective:**` and one sentence. `Unreleased` is exempt
//! while it is empty, because a section that holds nothing has nothing to claim; the
//! first bullet put in it is the moment the sentence is owed.
//!
//! The rule is cheap to satisfy at the moment a change is written down and expensive to
//! reconstruct afterwards, which is why it is a test and not a habit.

const CHANGELOG: &str = include_str!("../CHANGELOG.md");

const PREFIX: &str = "**Objective:** ";

/// The shortest objective worth the name. Below this the line is a label, not a claim.
const MIN_CHARS: usize = 25;

const UNRELEASED: &str = "Unreleased";

#[derive(Debug)]
struct Entry {
    version: String,
    heading_line: usize,
    objective: Option<String>,
    objective_line: Option<usize>,
    first_section_line: Option<usize>,
    has_bullet: bool,
}

impl Entry {
    /// Whether this entry owes a sentence: everything does, except an empty `Unreleased`.
    fn needs_objective(&self) -> bool {
        self.version != UNRELEASED || self.has_bullet
    }
}

fn parse(text: &str) -> Vec<Entry> {
    let mut found: Vec<Entry> = Vec::new();

    for (index, line) in text.lines().enumerate() {
        let number = index + 1;

        if let Some(rest) = line.strip_prefix("## [") {
            let version = rest.split(']').next().unwrap_or_default().to_string();
            found.push(Entry {
                version,
                heading_line: number,
                objective: None,
                objective_line: None,
                first_section_line: None,
                has_bullet: false,
            });
            continue;
        }

        let Some(entry) = found.last_mut() else {
            continue;
        };

        if line.starts_with("- ") {
            entry.has_bullet = true;
        }

        if entry.first_section_line.is_none() && line.starts_with("### ") {
            entry.first_section_line = Some(number);
        }

        if entry.objective.is_none() {
            if let Some(text) = line.strip_prefix(PREFIX) {
                entry.objective = Some(text.trim().to_string());
                entry.objective_line = Some(number);
            }
        }
    }

    found
}

fn entries() -> Vec<Entry> {
    parse(CHANGELOG)
}

#[test]
fn every_entry_states_an_objective() {
    let entries = entries();
    assert!(
        entries.len() > 30,
        "the changelog parser found only {} entries, so it is broken rather than the file",
        entries.len()
    );

    let missing: Vec<String> = entries
        .iter()
        .filter(|e| e.needs_objective() && e.objective.is_none())
        .map(|e| format!("{} (line {})", e.version, e.heading_line))
        .collect();

    assert!(
        missing.is_empty(),
        "these entries do not say what the release is for:\n  {}\n\n\
         Add one line under the heading, before any section:\n\n  \
         **Objective:** what a user can now do that they could not before.",
        missing.join("\n  ")
    );
}

#[test]
fn an_objective_is_a_sentence_not_a_label() {
    for entry in entries() {
        let Some(objective) = &entry.objective else {
            continue;
        };

        assert!(
            objective.chars().count() >= MIN_CHARS,
            "{}: the objective is {} characters, which is a label rather than a claim: {:?}",
            entry.version,
            objective.chars().count(),
            objective
        );

        assert!(
            objective.ends_with('.'),
            "{}: the objective does not end in a full stop: {:?}",
            entry.version,
            objective
        );

        assert!(
            objective.starts_with(|c: char| c.is_uppercase()),
            "{}: the objective starts in lower case: {:?}",
            entry.version,
            objective
        );

        for banned in ["TBD", "TODO", "misc", "various", "stuff"] {
            assert!(
                !objective.to_lowercase().contains(&banned.to_lowercase()),
                "{}: the objective uses {:?}, which says nothing: {:?}",
                entry.version,
                banned,
                objective
            );
        }
    }
}

#[test]
fn the_objective_comes_before_the_details() {
    for entry in entries() {
        let (Some(objective_line), Some(section_line)) =
            (entry.objective_line, entry.first_section_line)
        else {
            continue;
        };

        assert!(
            objective_line < section_line,
            "{}: the objective is on line {} but the details start on line {}. \
             Lead with the sentence, so the first thing read is the reason.",
            entry.version,
            objective_line,
            section_line
        );
    }
}

#[test]
fn no_two_entries_claim_the_same_version() {
    let entries = entries();
    let mut seen: Vec<&str> = Vec::new();

    for entry in &entries {
        assert!(
            !seen.contains(&entry.version.as_str()),
            "{} appears twice; the release page would show the first one only",
            entry.version
        );
        seen.push(&entry.version);
    }
}

#[test]
fn the_next_release_has_a_place_to_be_written_down() {
    let entries = entries();
    let first = entries.first().expect("no entries in CHANGELOG.md");

    assert_eq!(
        first.version, UNRELEASED,
        "the first entry is {:?}, so the next release has no place to be written down",
        first.version
    );
}

#[test]
fn an_empty_unreleased_section_owes_nothing() {
    let parsed = parse("## [Unreleased]\n\n## [0.1.0]\n\nObjective as a header only.\n");
    let unreleased = &parsed[0];

    assert!(!unreleased.has_bullet);
    assert!(
        !unreleased.needs_objective(),
        "an Unreleased section with nothing in it should not be forced to invent an objective"
    );
}

#[test]
fn the_first_bullet_in_unreleased_owes_a_sentence() {
    let parsed = parse("## [Unreleased]\n\n### Added\n\n- a change with no reason above it\n");

    assert!(parsed[0].has_bullet);
    assert!(
        parsed[0].needs_objective() && parsed[0].objective.is_none(),
        "a change added to Unreleased must be forced to say what the release is for"
    );
}
