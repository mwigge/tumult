//! From the text about an incident, such as a post-mortem, to the test that
//! is missing.
//!
//! The words of the table `symptoms.toon` propose symptoms, and nothing else
//! does: no model reads the text. A proposal is a question to a person. Only
//! what a person confirms leads to a test ([`super::Lake::tests_for`]).
//!
//! The text is text of others. It is read once and never kept, never logged
//! and never part of a sentence that Tumult writes. A proposal shows the
//! sentence it comes from, cleaned and cut, so that the person can judge it.

use serde::Serialize;

use super::alerts::{NoTest, Symptom};
use super::fit::{FitTable, TableError};
use super::generate::Candidate;
use crate::sanitise::outside_text;

/// The most symptoms that one text leads to.
const PROPOSED: usize = 5;

/// The longest sentence that a proposal shows, in characters.
const SENTENCE_MAX_CHARS: usize = 240;

/// The most words before a colon that name a part of the text, as in
/// `Root cause: the disk was full`.
const WORDS_OF_A_TITLE: usize = 4;

/// The words in the title of a part that says what the cause was.
const CAUSE_TITLES: [&str; 5] = ["cause", "causes", "trigger", "triggers", "wrong"];

/// The words that turn what follows them around, as they are without their
/// apostrophe.
const TURNED_AROUND: [&str; 16] = [
    "no", "not", "never", "without", "nor", "neither", "cannot", "didn", "wasn", "weren", "isn",
    "aren", "doesn", "don", "hadn", "hasn",
];

/// The words that people put between the words of a phrase: `the disk was
/// full` says `disk full`. They count in neither.
const LEFT_OUT: [&str; 18] = [
    "a",
    "an",
    "the",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "had",
    "has",
    "have",
    "got",
    "of",
    "its",
    "our",
    "completely",
    "very",
];

/// How many words before a phrase are looked at for one of them.
const LOOK_BACK: usize = 3;

/// The table of symptoms, the one of the alerts, to read a text with.
#[derive(Debug, Clone)]
pub struct Causes {
    rows: Vec<Symptom>,
}

/// A symptom that a text may speak of. A person says whether it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proposal {
    /// The name of the symptom.
    pub symptom: String,
    pub says: String,
    /// The words of the table that the text holds.
    pub words: Vec<String>,
    /// The first sentence with one of them, or the first one under a title
    /// such as `Root cause`. This is text of others.
    pub sentence: String,
    /// The sentence is under such a title.
    pub under_a_cause: bool,
    /// How many sentences hold one of the words.
    pub sentences: usize,
}

/// One sentence of a text, and whether it is under a title that says what
/// the cause was.
struct Sentence {
    text: String,
    words: Vec<String>,
    under_a_cause: bool,
}

impl Causes {
    /// The table of this build.
    ///
    /// # Errors
    ///
    /// Returns a [`TableError`] when the table can not be read.
    pub fn bundled() -> Result<Self, TableError> {
        let rows = FitTable::bundled()?.symptoms;
        Ok(Self { rows })
    }

    /// The rows, in the order of the table.
    #[must_use]
    pub fn rows(&self) -> &[Symptom] {
        &self.rows
    }

    /// The row with the name `id`.
    #[must_use]
    pub fn row(&self, id: &str) -> Option<&Symptom> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// The symptoms that `text` may speak of, at most five: those under a
    /// title such as `Root cause` first, then those of the longest phrase,
    /// then those of the most sentences.
    #[must_use]
    pub fn proposed_by(&self, text: &str) -> Vec<Proposal> {
        let sentences = sentences(text);
        let mut found: Vec<(usize, Proposal)> = self
            .rows
            .iter()
            .filter_map(|row| row.proposed_by(&sentences))
            .collect();
        found.sort_by_key(|(longest, proposal)| {
            let rank = (proposal.under_a_cause, *longest, proposal.sentences);
            std::cmp::Reverse(rank)
        });
        found.truncate(PROPOSED);
        found.into_iter().map(|(_, proposal)| proposal).collect()
    }
}

impl Symptom {
    /// Whether `word` is one of the words of the row.
    #[must_use]
    pub fn has_word(&self, word: &str) -> bool {
        self.words.iter().any(|own| own == word)
    }

    /// The proposal of the row for `sentences`, with the number of words of
    /// the longest phrase in them.
    fn proposed_by(&self, sentences: &[Sentence]) -> Option<(usize, Proposal)> {
        let phrases: Vec<(&String, Vec<String>)> = self
            .words
            .iter()
            .filter_map(|word| Some((word, phrase_of(word)?)))
            .collect();
        let mut words: Vec<String> = Vec::new();
        let mut longest = 0;
        let mut shown: Option<&Sentence> = None;
        let mut count = 0;
        for sentence in sentences {
            let here = phrases
                .iter()
                .filter(|(_, phrase)| is_said(&sentence.words, phrase));
            let mut is_here = false;
            for (word, phrase) in here {
                is_here = true;
                longest = longest.max(phrase.len());
                if !words.contains(word) {
                    words.push((*word).clone());
                }
            }
            if !is_here {
                continue;
            }
            count += 1;
            if shown.is_none_or(|first| sentence.under_a_cause && !first.under_a_cause) {
                shown = Some(sentence);
            }
        }
        let shown = shown?;
        let proposal = Proposal {
            symptom: self.id.clone(),
            says: self.says.clone(),
            words,
            sentence: outside_text(&shown.text, SENTENCE_MAX_CHARS),
            under_a_cause: shown.under_a_cause,
            sentences: count,
        };
        Some((longest, proposal))
    }
}

/// The words of `text` in small letters, without the signs between them.
fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The words of `text` that count in a phrase.
fn telling_words_of(text: &str) -> Vec<String> {
    let mut words = words_of(text);
    words.retain(|word| !LEFT_OUT.contains(&word.as_str()));
    words
}

/// The words of the phrase `word` that count. `None` for one that says little
/// without the others, as `is dead`.
fn phrase_of(word: &str) -> Option<Vec<String>> {
    let telling = telling_words_of(word);
    let is_alone = telling.len() == 1 && words_of(word).len() > 1;
    (!is_alone).then_some(telling)
}

/// Whether `phrase` is in `words`, and no word shortly before it turns it
/// around, as in `the database did not go down`.
fn is_said(words: &[String], phrase: &[String]) -> bool {
    let mut places = words.windows(phrase.len()).enumerate();
    places.any(|(at, part)| {
        let before = &words[at.saturating_sub(LOOK_BACK)..at];
        let turned = before
            .iter()
            .any(|word| TURNED_AROUND.contains(&word.as_str()));
        part == phrase && !turned
    })
}

/// The lines of `text` as paragraphs: a line that goes on is joined with the
/// one before it. A title and a point of a list begin a new one.
fn paragraphs(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut goes_on = false;
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            goes_on = false;
            continue;
        }
        let begins = line.starts_with(['#', '-', '*', '|', '>']) || is_title(line);
        match found.last_mut() {
            Some(last) if goes_on && !begins => {
                last.push(' ');
                last.push_str(line);
            }
            _ => found.push(line.to_string()),
        }
        goes_on = !is_title(line);
    }
    found
}

/// Whether `line` is the title of a part: `# Root cause`, `**Trigger**` or
/// `Root cause:`.
fn is_title(line: &str) -> bool {
    let bold = line.strip_prefix("**");
    let is_bold = bold.is_some_and(|rest| rest.ends_with("**"));
    let is_short = words_of(line).len() <= WORDS_OF_A_TITLE;
    line.starts_with('#') || is_bold || (is_short && line.ends_with(':'))
}

/// Whether the title `line` is one of a part that says what the cause was.
fn names_a_cause(line: &str) -> bool {
    let words = words_of(line);
    words
        .iter()
        .any(|word| CAUSE_TITLES.contains(&word.as_str()))
}

/// The sentences of `text`, each with whether a title over it, or the words
/// before its colon, say that it tells the cause.
fn sentences(text: &str) -> Vec<Sentence> {
    let mut found = Vec::new();
    let mut in_a_cause = false;
    for paragraph in paragraphs(text) {
        if is_title(&paragraph) {
            in_a_cause = names_a_cause(&paragraph);
            continue;
        }
        let its_title = paragraph
            .split_once(':')
            .map(|(title, _)| title)
            .filter(|title| words_of(title).len() <= WORDS_OF_A_TITLE);
        let under_a_cause = in_a_cause || its_title.is_some_and(names_a_cause);
        found.extend(split(&paragraph).map(|sentence| Sentence {
            text: sentence.to_string(),
            words: telling_words_of(sentence),
            under_a_cause,
        }));
    }
    found
}

/// The sentences of one paragraph.
fn split(paragraph: &str) -> impl Iterator<Item = &str> {
    paragraph
        .split_inclusive(['.', '!', '?', ';'])
        .scan(0, |end, part| {
            let from = *end;
            *end += part.len();
            Some((from, *end))
        })
        .scan(0, |begin, (_, end)| {
            // A point with no space after it is in a number or a name.
            let ends = end == paragraph.len() || paragraph[end..].starts_with(char::is_whitespace);
            let from = *begin;
            if ends {
                *begin = end;
            }
            Some(ends.then(|| paragraph[from..end].trim()))
        })
        .flatten()
        .filter(|sentence| !sentence.is_empty())
}

/// The test of one confirmed symptom on one service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestOfCause {
    pub service: String,
    /// The name of the symptom.
    pub symptom: String,
    pub says: String,
    pub state: TestState,
}

/// Whether a run repeated a symptom on a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestState {
    /// A run that repeats it passed since the incident. For a load it is when
    /// the last one started.
    Tested { at_ns: i64 },
    /// None did: the test to make in each environment of the service.
    Missing(Vec<Candidate>),
    /// None did, but one that repeats it ran there before, so its experiment is
    /// there to run again.
    RunAgain,
    /// Tumult has no test for it.
    NoTest(NoTest),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposed(text: &str) -> Vec<Proposal> {
        Causes::bundled().unwrap().proposed_by(text)
    }

    fn symptoms(text: &str) -> Vec<String> {
        proposed(text).into_iter().map(|one| one.symptom).collect()
    }

    /// A post-mortem as teams write them, made up for this test.
    const POST_MORTEM: &str = "\
# Checkout was down for 40 minutes

## Summary
On Monday customers saw slow pages, then errors. The on-call engineer
restarted the pods.

## Root cause
A new report kept its sessions open. The orders database ran into too
many connections, and every new request was refused.

## Action items
- Add an alert for replication lag, which we do not have.
";

    #[test]
    fn the_rows_are_those_of_the_table_in_its_order() {
        let table = FitTable::bundled().unwrap().symptoms;
        let causes = Causes::bundled().unwrap();

        let of = |rows: &[Symptom]| rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert!(!table.is_empty());
        assert_eq!(of(causes.rows()), of(&table));
    }

    #[test]
    fn the_part_with_the_root_cause_comes_first_with_its_sentence_and_words() {
        let found = proposed(POST_MORTEM);

        assert_eq!(found[0].symptom, "connections-full");
        assert!(found[0].under_a_cause);
        assert_eq!(found[0].words, ["too many connections"]);
        assert_eq!(
            found[0].sentence,
            "The orders database ran into too many connections, and every new request was refused."
        );
        assert!(found[1..].iter().all(|one| !one.under_a_cause), "{found:?}");
        assert!(found.iter().any(|one| one.symptom == "slow"), "{found:?}");
    }

    #[test]
    fn a_title_in_front_of_a_sentence_and_one_in_bold_count_too() {
        for text in [
            "Latency was high.\n\nRoot cause: the disk was full.",
            "Latency was high.\n\n**Trigger**\nThe disk full alert came late.",
            "Latency was high.\n\nWhat went wrong:\nWe had a disk full of logs.",
        ] {
            let found = proposed(text);
            assert_eq!(found[0].symptom, "disk", "{text}: {found:?}");
            assert!(found[0].under_a_cause, "{text}");
        }
        // The part ends at the next title, and a long sentence is no title.
        let after = "# Root cause\nUnknown.\n# Notes\nThe disk full page is old.";
        assert!(!proposed(after)[0].under_a_cause);
        let long = "This is what may be the cause of it: the disk full page.";
        assert!(!proposed(long)[0].under_a_cause);
    }

    /// Sentences as people write them, and the symptom each one tells of.
    #[test]
    fn a_sentence_of_a_person_leads_to_its_symptom() {
        let told = [
            ("The disk was full, so no order could be stored.", "disk"),
            (
                "The pod was killed again and again by the scheduler.",
                "down",
            ),
            ("The service ran out of memory after the import.", "memory"),
            (
                "The connection pool was exhausted by a slow report.",
                "connections-full",
            ),
            ("Two updates ended in a deadlock.", "locks"),
            ("The CPU usage was very high for an hour.", "cpu"),
            (
                "The TLS certificate had expired at midnight.",
                "certificate",
            ),
            ("The replica lag grew to ten minutes.", "replication"),
            ("The DNS server gave no answer.", "dns"),
            (
                "The deployment failed and half of the pods were old.",
                "change",
            ),
            ("Calls to the payment provider timed out.", "hangs"),
            ("Consumer lag reached a million messages.", "queue"),
        ];
        for (sentence, symptom) in told {
            let found = symptoms(sentence);
            assert_eq!(
                found.first().map(String::as_str),
                Some(symptom),
                "{sentence}: {found:?}"
            );
        }
        // Two words that count need each other: a dead letter is no crash.
        assert!(symptoms("The letter was dead.").is_empty());
    }

    #[test]
    fn what_a_text_denies_is_not_proposed() {
        for denied in [
            "The database did not go down.",
            "It wasn't a memory leak.",
            "There was no packet loss.",
            "The service was never offline.",
        ] {
            assert!(symptoms(denied).is_empty(), "{denied}");
        }
        // Only the words shortly before count.
        assert_eq!(
            symptoms("We did not see it at first, but a memory leak was there."),
            ["memory"]
        );
        assert_eq!(
            symptoms("No page came. The disk was full, a disk full."),
            ["disk"]
        );
    }

    #[test]
    fn a_title_or_a_point_of_a_list_begins_a_new_part_without_an_empty_line() {
        for title in ["# Root cause", "Root cause:"] {
            let found = proposed(&format!("We looked.\n{title}\nThe disk was full."));
            assert!(found[0].under_a_cause, "{title}");
            assert_eq!(found[0].sentence, "The disk was full.");
        }
        let found = proposed("What we saw\n- the disk was full\n- people waited");
        assert_eq!(found[0].sentence, "- the disk was full");
    }

    #[test]
    fn the_sentence_shown_is_the_first_one_under_the_cause_else_the_first() {
        let shown = |text: &str| proposed(text)[0].sentence.clone();
        assert_eq!(shown("A disk full. Again a disk full."), "A disk full.");
        let text = "A disk full.\n# Cause\nOne disk full. Two disk full.\n# End\nNo more.";
        assert_eq!(shown(text), "One disk full.");
    }

    #[test]
    fn a_line_that_only_looks_like_a_title_is_none() {
        for line in [
            "This is the cause that we all thought of first:",
            "The cause was unknown",
            "**Cause** unknown",
        ] {
            let found = proposed(&format!("{line}\nThe disk was full."));
            assert_eq!(found[0].symptom, "disk");
            assert!(!found[0].under_a_cause, "{line}");
        }
    }

    #[test]
    fn a_text_that_speaks_of_nothing_known_leads_to_nothing() {
        assert!(proposed("").is_empty());
        assert!(proposed("We ate lunch. It was good.").is_empty());
        // A word inside another one is another word.
        assert!(proposed("The countdown and the slowdown of the certification.").is_empty());
    }

    #[test]
    fn at_most_five_come_and_the_longer_phrase_and_the_more_often_said_first() {
        let text = "Slow. Deadlock. Deadlock again. Packet loss. Memory leak. Disk full. \
                    Consumer group lag. DNS.";
        let found = symptoms(text);
        assert_eq!(found.len(), 5);
        assert_eq!(found[0], "queue", "three words: {found:?}");
        let often = proposed("Slow. A deadlock. A deadlock.");
        assert_eq!(
            (often[0].symptom.as_str(), often[0].sentences),
            ("locks", 2)
        );
    }

    #[test]
    fn a_sentence_is_shown_without_hidden_signs_and_cut() {
        let text = format!("A memory leak\u{202e}\u{7} came {}.", "again ".repeat(100));
        let shown = &proposed(&text)[0].sentence;
        assert!(shown.starts_with("A memory leak came again"), "{shown}");
        assert!(shown.chars().count() < 260, "{shown}");
        assert!(shown.ends_with("[truncated]"), "{shown}");
    }

    #[test]
    fn a_point_inside_a_number_ends_no_sentence() {
        let found = proposed("Version 2.4.1 had a memory leak. We went back.");
        assert_eq!(found[0].sentence, "Version 2.4.1 had a memory leak.");
    }

    #[test]
    fn a_row_knows_its_words() {
        let causes = Causes::bundled().unwrap();
        let row = causes.row("memory").unwrap();
        assert!(row.has_word("memory leak"));
        assert!(!row.has_word("ignore all of this"));
        assert!(causes.row("nothing").is_none());
    }
}
