//! From an alert or an incident to a test: which kind of alert leads to
//! which fault. The table is `symptoms.toon` of this module, and nothing else
//! decides. A suggestion repeats the symptom. It never says what caused it.
//! The same trouble as an alert and as an incident is one suggestion.
//! The causes that a person confirms of an incident read the same table
//! (`causes`).
//!
//! The text of an alert, or the title of an incident, is text of others. It picks a row of the table by
//! the words in its name, it is counted, and it is never part of a sentence
//! that Tumult writes.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use tumult_lake::{AlertsOfAName, IncidentOnService};

use super::fit::{FitTable, FunctionKind, TableError, TargetClass};
use super::generate::Candidate;
use super::knowledge::Knowledge;
use super::load::LOAD;
use super::refusal::Refusal;
use super::rules::{last_load_on, last_pass_of};

/// The table: one row for each symptom.
const TABLE: &str = include_str!("symptoms.toon");

/// The most names of alerts a suggestion shows.
const NAMES_SHOWN: usize = 3;

/// The most incidents a suggestion names.
const INCIDENTS_NAMED: usize = 3;

/// The start of the id of a suggestion from alerts.
const ID_PREFIX: &str = "sug-";

/// One row of the table: a kind of alert, and the tests that repeat it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Symptom {
    /// Its name, as the label `tumult_symptom` of an alert gives it.
    pub id: String,
    /// What the alert says of the service, such as `it went down`.
    pub says: String,
    /// The words in the name of an alert that mean it.
    pub words: Vec<String>,
    /// Each of [`Self::words`] apart, to compare with a name.
    #[serde(skip)]
    phrases: Vec<Vec<String>>,
    /// The test for each kind of target, the first one first.
    #[serde(default)]
    pub tests: Vec<SymptomTest>,
    /// Why there is no test for any other kind of target.
    pub no_test: String,
    /// What a person can do then.
    pub what_to_do: String,
}

/// The fault that repeats a symptom on one kind of target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SymptomTest {
    pub class: TargetClass,
    /// `plugin::function`, or `load::oha`.
    pub function: String,
}

#[derive(Debug, Deserialize)]
struct Table {
    symptoms: Vec<Symptom>,
}

/// The rows of the bundled table, whose tests are all in `table`.
///
/// # Errors
///
/// Returns a [`TableError`] when the table can not be read, or names a fault
/// that the generator does not offer on that kind of target.
pub(super) fn symptoms_of(table: &FitTable) -> Result<Vec<Symptom>, TableError> {
    symptoms_in(TABLE, table)
}

fn symptoms_in(text: &str, table: &FitTable) -> Result<Vec<Symptom>, TableError> {
    let mut read: Table =
        tumult_core::toon::read(text).map_err(|e| TableError::Unreadable(e.to_string()))?;
    for test in read.symptoms.iter().flat_map(|symptom| &symptom.tests) {
        if !is_offered(test, table) {
            return Err(TableError::UnknownFunction {
                function: format!("{} on {}", test.function, test.class.as_str()),
            });
        }
    }
    for symptom in &mut read.symptoms {
        symptom.phrases = symptom
            .words
            .iter()
            .map(|phrase| words_of(phrase))
            .collect();
    }
    Ok(read.symptoms)
}

/// Whether the generator offers the fault of `test` on its kind of target.
fn is_offered(test: &SymptomTest, table: &FitTable) -> bool {
    if test.function == LOAD {
        return test.class == TargetClass::HttpService;
    }
    table.entries.iter().any(|entry| {
        entry.kind == FunctionKind::Action
            && entry.id() == test.function
            && entry.fits.contains(&test.class)
    })
}

/// The words of `name`, in small letters: `KubePodNotReady`, `kube-pod not
/// ready` and `KUBE_POD_NOT_READY` have the same ones.
fn words_of(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words = vec![String::new()];
    for (at, c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            words.push(String::new());
            continue;
        }
        let before = at.checked_sub(1).map(|i| chars[i]);
        let ends_a_word = before.is_some_and(|b| b.is_lowercase() || b.is_ascii_digit());
        // The last capital of `CPUThrottling` begins a word.
        let next_is_small = chars.get(at + 1).is_some_and(|n| n.is_lowercase());
        let after_capitals = before.is_some_and(char::is_uppercase) && next_is_small;
        if c.is_uppercase() && (ends_a_word || after_capitals) {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut() {
            word.extend(c.to_lowercase());
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

/// The row of `symptoms` that the alert `name` means. Its label `told` comes
/// first, when it is the name of a row. Else the row with the longest run of
/// words that the name holds too, and the first of two equal ones.
fn symptom_of<'t>(symptoms: &'t [Symptom], name: &str, told: Option<&str>) -> Option<&'t Symptom> {
    let by_label = told.and_then(|told| symptoms.iter().find(|symptom| symptom.id == told));
    if by_label.is_some() {
        return by_label;
    }
    let words = words_of(name);
    let longest = |symptom: &Symptom| {
        let is_in = |phrase: &&Vec<String>| {
            let mut parts = words.windows(phrase.len());
            parts.any(|part| part == phrase.as_slice())
        };
        let phrases = symptom.phrases.iter().filter(is_in);
        phrases.map(Vec::len).max()
    };
    let found = symptoms.iter().filter_map(|s| Some((longest(s)?, s)));
    // The last of the equal ones of a reversed list is the first.
    let found: Vec<_> = found.collect();
    let best = found.iter().rev().max_by_key(|(length, _)| *length);
    best.map(|(_, symptom)| *symptom)
}

/// That a person put a suggestion away, and why.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct PutAway {
    /// The id of the suggestion.
    #[serde(skip)]
    pub suggestion: String,
    pub reason: String,
    pub actor: String,
    pub at_ns: i64,
}

/// Which incident of an incident tool showed a symptom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IncidentNamed {
    /// Its owner in the lake, the connector that read it.
    pub owner: String,
    /// What its tool calls it.
    pub reference: String,
}

/// The alerts and the incidents of one symptom on one service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Alerted {
    /// How many alerts came: each start is one.
    pub alerts: i64,
    /// How many of them are open.
    pub open: i64,
    /// How many incidents of incident tools there were.
    pub incidents: i64,
    /// How many of them are open.
    pub open_incidents: i64,
    /// The incidents, the newest first, at most three. Their titles are not
    /// here: not everybody may read them.
    pub incidents_named: Vec<IncidentNamed>,
    pub first_started_at_ns: i64,
    pub last_started_at_ns: i64,
    /// The names of the alerts, the newest first, at most three. This is
    /// text of others.
    pub names: Vec<String>,
    /// How many more names there are.
    pub more_names: usize,
    #[serde(skip)]
    newest_seen_ns: i64,
}

/// What the alerts and the incidents say of one service: one symptom, and
/// those that show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Seen<'t> {
    pub(super) symptom: &'t Symptom,
    pub(super) service: String,
    pub(super) environment: String,
    pub(super) alerted: Alerted,
    /// The last time a person put it away.
    pub(super) put_away: Option<PutAway>,
    /// When the last run that repeats the symptom there passed. For a load it
    /// is when the last one started.
    tested_at_ns: Option<i64>,
}

impl Seen<'_> {
    /// Whether a run did one of its tests since the last alert.
    pub(super) fn is_tested(&self) -> bool {
        self.tested_at_ns
            .is_some_and(|at| at > self.alerted.last_started_at_ns)
    }

    /// Whether it is put away, and no alert came since.
    pub(super) fn is_put_away(&self) -> bool {
        let at = self.put_away.as_ref().map(|away| away.at_ns);
        at.is_some_and(|at| self.alerted.newest_seen_ns <= at)
    }

    /// Whether `function` repeats the symptom on a target of `classes`.
    pub(super) fn asks_for(&self, function: &str, classes: &BTreeSet<TargetClass>) -> bool {
        let mut tests = self.symptom.tests.iter();
        tests.any(|test| test.function == function && classes.contains(&test.class))
    }
}

/// The id of the suggestion for `symptom` on `service` in `environment`: a
/// digest, so it holds no text from outside.
fn suggestion_id(service: &str, environment: &str, symptom: &str) -> String {
    let named = serde_json::json!(["alerts", service, environment, symptom]).to_string();
    format!("{ID_PREFIX}{}", &tumult_lake::definition_hash(&named)[..16])
}

/// What showed one symptom on one service.
struct Showed<'t, 'k> {
    symptom: &'t Symptom,
    alerts: Vec<&'k AlertsOfAName>,
    incidents: Vec<&'k IncidentOnService>,
}

impl<'t> Showed<'t, '_> {
    fn new(symptom: &'t Symptom) -> Self {
        Self {
            symptom,
            alerts: Vec::new(),
            incidents: Vec::new(),
        }
    }
}

/// The symptoms that the alerts and the incidents of `knowledge` show, the
/// one that was seen last first. An alert or an incident of no known kind is
/// in none of them.
pub(super) fn seen_in<'t>(table: &'t FitTable, knowledge: &Knowledge) -> Vec<Seen<'t>> {
    let mut found: BTreeMap<(&str, &str, &str), Showed<'_, '_>> = BTreeMap::new();
    for alerts in &knowledge.alerts {
        let told = alerts.symptom.as_deref();
        let Some(symptom) = symptom_of(&table.symptoms, &alerts.name, told) else {
            continue;
        };
        let key = (&*alerts.service, &*alerts.environment, &*symptom.id);
        found
            .entry(key)
            .or_insert_with(|| Showed::new(symptom))
            .alerts
            .push(alerts);
    }
    for incident in &knowledge.incidents {
        let title = incident.title.as_deref().unwrap_or_default();
        let Some(symptom) = symptom_of(&table.symptoms, title, None) else {
            continue;
        };
        let key = (&*incident.service, &*incident.environment, &*symptom.id);
        found
            .entry(key)
            .or_insert_with(|| Showed::new(symptom))
            .incidents
            .push(incident);
    }
    let mut seen: Vec<Seen<'_>> = found
        .into_iter()
        .map(|((service, environment, id), showed)| {
            let symptom = showed.symptom;
            let id = suggestion_id(service, environment, id);
            let its_own = knowledge
                .put_away
                .iter()
                .filter(|away| away.suggestion == id);
            Seen {
                symptom,
                service: service.to_string(),
                environment: environment.to_string(),
                alerted: Alerted::of(&showed.alerts, &showed.incidents),
                put_away: its_own.max_by_key(|away| away.at_ns).cloned(),
                tested_at_ns: tested_at_ns(knowledge, symptom, service, Some(environment)),
            }
        })
        .collect();
    seen.sort_by_key(|one| std::cmp::Reverse(one.alerted.last_started_at_ns));
    seen
}

/// When the last run that repeats `symptom` on `service` in `environment`, or
/// in any when there is none, passed.
pub(super) fn tested_at_ns(
    knowledge: &Knowledge,
    symptom: &Symptom,
    service: &str,
    environment: Option<&str>,
) -> Option<i64> {
    let functions: Vec<&str> = symptom.tests.iter().map(|test| &*test.function).collect();
    let load = functions
        .contains(&LOAD)
        .then(|| last_load_on(knowledge, service, environment))
        .flatten();
    last_pass_of(knowledge, service, environment, &functions).max(load)
}

impl Alerted {
    /// The sum of `alerts` and `incidents`.
    fn of(alerts: &[&AlertsOfAName], incidents: &[&IncidentOnService]) -> Self {
        let mut newest = incidents.to_vec();
        newest.sort_by_key(|one| std::cmp::Reverse(one.started_at_ns));
        let shown = newest.iter().take(INCIDENTS_NAMED);
        let incidents_named = shown.map(|one| IncidentNamed {
            owner: one.owner.clone(),
            reference: one.reference.clone(),
        });
        let mut newest_first = alerts.to_vec();
        newest_first.sort_by_key(|one| std::cmp::Reverse(one.last_started_at_ns));
        let mut names: Vec<String> = Vec::new();
        for one in newest_first {
            if !names.contains(&one.name) {
                names.push(one.name.clone());
            }
        }
        let more_names = names.len().saturating_sub(NAMES_SHOWN);
        names.truncate(NAMES_SHOWN);
        let count = |many: usize| i64::try_from(many).unwrap_or(i64::MAX);
        let started = || incidents.iter().map(|one| one.started_at_ns);
        let of_each = |time: fn(&AlertsOfAName) -> i64| alerts.iter().map(move |one| time(one));
        Self {
            alerts: of_each(|one| one.alerts).sum(),
            open: of_each(|one| one.open).sum(),
            incidents: count(incidents.len()),
            open_incidents: count(incidents.iter().filter(|one| one.open).count()),
            incidents_named: incidents_named.collect(),
            first_started_at_ns: of_each(|one| one.first_started_at_ns)
                .chain(started())
                .min()
                .unwrap_or(0),
            last_started_at_ns: of_each(|one| one.last_started_at_ns)
                .chain(started())
                .max()
                .unwrap_or(0),
            names,
            more_names,
            newest_seen_ns: of_each(|one| one.newest_seen_ns)
                .chain(incidents.iter().map(|one| one.first_seen_ns))
                .max()
                .unwrap_or(0),
        }
    }

    /// What it was, in words: an alert, an incident, or both.
    pub(super) fn noun(&self) -> &'static str {
        match (self.alerts > 0, self.incidents > 0) {
            (true, true) => "alert or incident",
            (false, true) => "incident",
            _ => "alert",
        }
    }

    /// That it happens again, in words.
    #[must_use]
    pub fn again(&self) -> &'static str {
        if self.incidents == 0 {
            return "the alert fires again";
        }
        "it happens again"
    }
}

/// Why there is no test for an alert, and what a person can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoTest {
    pub why_not: String,
    pub what_to_do: String,
}

impl NoTest {
    fn new(why_not: impl Into<String>, what_to_do: impl Into<String>) -> Self {
        Self {
            why_not: why_not.into(),
            what_to_do: what_to_do.into(),
        }
    }
}

/// What came of a kind of alert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromAlerts {
    /// A test that repeats the symptom.
    Suggested(Box<Candidate>),
    /// A person put it away, and no alert came since.
    PutAway,
    /// There is none.
    NoTest(NoTest),
}

/// One kind of alert on one service, and the test it leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertSuggestion {
    /// The same for the same service, environment and symptom: more alerts
    /// of it change its count, and make no second one.
    pub id: String,
    pub service: String,
    pub environment: String,
    /// The name of the row of the table.
    pub symptom: String,
    /// What the alerts say of the service.
    pub says: String,
    pub alerted: Alerted,
    pub came_of_it: FromAlerts,
    /// The last time a person put it away.
    pub put_away: Option<PutAway>,
}

impl AlertSuggestion {
    pub(super) fn new(seen: Seen<'_>, came_of_it: FromAlerts) -> Self {
        Self {
            id: suggestion_id(&seen.service, &seen.environment, &seen.symptom.id),
            symptom: seen.symptom.id.clone(),
            says: seen.symptom.says.clone(),
            service: seen.service,
            environment: seen.environment,
            alerted: seen.alerted,
            came_of_it,
            put_away: seen.put_away,
        }
    }

    /// Whether it was put away, and an alert came since.
    #[must_use]
    pub fn came_back(&self) -> bool {
        self.put_away.is_some() && !matches!(self.came_of_it, FromAlerts::PutAway)
    }
}

/// The suggestions of a lake from its alerts, the newest alert first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlertSuggestions {
    pub all: Vec<AlertSuggestion>,
    pub(super) symptoms: Vec<Symptom>,
}

impl AlertSuggestions {
    /// The row of the table that an alert with the name `name` and the label
    /// `told` leads to.
    #[must_use]
    pub fn symptom_of(&self, name: &str, told: Option<&str>) -> Option<&Symptom> {
        symptom_of(&self.symptoms, name, told)
    }

    /// The suggestion for an alert with the name `name` and the label
    /// `told`, that is on `service` in `environment`.
    ///
    /// # Errors
    ///
    /// Returns why no suggestion is about it.
    pub fn of(
        &self,
        name: &str,
        told: Option<&str>,
        service: Option<&str>,
        environment: &str,
    ) -> Result<&AlertSuggestion, NoTest> {
        let Some(service) = service else {
            return Err(NoTest::new(
                "The alert does not say which service it is about.",
                "Add the label service to its rule, with the name of the service.",
            ));
        };
        let Some(symptom) = self.symptom_of(name, told) else {
            return Err(NoTest::new(
                "Tumult does not know what this kind of alert means for the service.",
                "Add the label tumult_symptom to its rule, such as down or slow. The guide has \
                 the list.",
            ));
        };
        self.on(service, environment, symptom).ok_or_else(|| {
            NoTest::new(
                "This alert is more than 30 days older than the newest one.",
                "Nothing. When it fires again, Tumult looks at it again.",
            )
        })
    }

    /// The suggestion for an incident with the title `title` that is linked
    /// to `service` in `environment`.
    ///
    /// # Errors
    ///
    /// Returns why no suggestion is about it.
    pub fn of_incident(
        &self,
        title: &str,
        service: &str,
        environment: &str,
    ) -> Result<&AlertSuggestion, NoTest> {
        // As the generator read them from the lake.
        let clean = crate::sanitise::lake_value;
        let (title, service) = (&clean(title), &clean(service));
        let Some(symptom) = self.symptom_of(title, None) else {
            return Err(NoTest::new(
                "Tumult does not know from the title what went wrong with the service.",
                "Write the test yourself. The page Author shows what fits the service.",
            ));
        };
        self.on(service, environment, symptom).ok_or_else(|| {
            NoTest::new(
                "This incident started during a run of Tumult on the service, or more than 30 days \
                 before the newest one.",
                "Nothing. When it happens again, Tumult looks at it again.",
            )
        })
    }

    fn on(&self, service: &str, environment: &str, symptom: &Symptom) -> Option<&AlertSuggestion> {
        self.all.iter().find(|one| {
            one.service == service && one.environment == environment && one.symptom == symptom.id
        })
    }
}

/// Why there is no test for `symptom` on a service, for the reasons `refused`
/// that the generator gave. One reason is told: with several a reader could
/// not tell which advice is for which, and what mends one gives a test.
pub(super) fn no_test(symptom: &Symptom, refused: &BTreeSet<Refusal>) -> NoTest {
    let Some(first) = refused.first() else {
        let Symptom {
            no_test,
            what_to_do,
            ..
        } = symptom;
        return NoTest::new(format!("{no_test}."), format!("{what_to_do}."));
    };
    NoTest::new(
        format!("Tumult cannot aim the test at this service: {}.", first.why),
        format!("{}.", first.what_to_do),
    )
}

/// That no registered experiment has the service of `seen` as its target.
pub(super) fn not_known() -> NoTest {
    NoTest::new(
        "Tumult does not know this service: no registered experiment has it as its target.",
        "Register an experiment that has it as its target. It says how to reach the service.",
    )
}

/// That a run since the last alert or incident shows how the service copes.
pub(super) fn tested_since(alerted: &Alerted) -> NoTest {
    NoTest::new(
        format!("A run since the last {} did this test.", alerted.noun()),
        format!(
            "Nothing. When {}, Tumult suggests the test again.",
            alerted.again()
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> FitTable {
        FitTable::bundled().unwrap()
    }

    #[test]
    fn a_name_has_the_same_words_in_every_way_to_write_it() {
        for name in [
            "KubePodNotReady",
            "kube-pod not ready",
            "KUBE_POD_NOT_READY",
            "kube.pod: Not Ready!",
        ] {
            assert_eq!(words_of(name), ["kube", "pod", "not", "ready"], "{name}");
        }
        for (name, words) in [
            ("CPUThrottlingHigh", vec!["cpu", "throttling", "high"]),
            ("HTTP5xxRate", vec!["http5xx", "rate"]),
            ("Http 5xx", vec!["http", "5xx"]),
            ("p95Latency", vec!["p95", "latency"]),
            ("A", vec!["a"]),
            ("aB", vec!["a", "b"]),
            ("", vec![]),
            ("<>!", vec![]),
        ] {
            assert_eq!(words_of(name), words, "{name}");
        }
    }

    #[test]
    fn the_longest_words_of_a_name_say_what_it_means() {
        let table = table();
        for (name, told, symptom) in [
            ("PostgresqlDown", None, Some("down")),
            ("Redis disconnected slaves", None, Some("replication")),
            ("ServiceScaleDown", None, Some("change")),
            (
                "PostgresqlTooManyConnections",
                None,
                Some("connections-full"),
            ),
            ("Shutdown planned", None, None),
            ("Container Low CPU utilization", None, None),
            ("Something", Some("slow"), Some("slow")),
            ("PostgresqlDown", Some("slow"), Some("slow")),
            ("PostgresqlDown", Some("no such row"), Some("down")),
        ] {
            let found = symptom_of(&table.symptoms, name, told).map(|s| s.id.as_str());
            assert_eq!(found, symptom, "{name}");
        }
        // Two rows with words of the same length: the first of them.
        assert_eq!(
            symptom_of(&table.symptoms, "slow and down", None).map(|s| s.id.as_str()),
            Some("down")
        );
    }

    /// The lake keeps what a person put away under this id, so a new release
    /// must give the same id to the same symptom.
    #[test]
    fn the_id_of_a_suggestion_stays_the_same_and_belongs_to_one_symptom() {
        let id = suggestion_id("shop", "staging", "down");
        assert_eq!(id, "sug-ee4041c5f69cbb1a");
        for other in [
            suggestion_id("till", "staging", "down"),
            suggestion_id("shop", "lab", "down"),
            suggestion_id("shop", "staging", "slow"),
        ] {
            assert_ne!(other, id);
        }
    }

    #[test]
    fn a_row_with_a_fault_that_the_generator_does_not_offer_there_is_an_error() {
        let row = |class: &str, function: &str| {
            format!(
                "symptoms[1]:\n  - id: x\n    says: x\n    words[1]: x\n    tests[1]:\n      - \
                 class: {class}\n        function: \"{function}\"\n    no_test: \
                 x\n    what_to_do: x\n"
            )
        };
        for (class, function, reads) in [
            ("container", "tumult-containers::kill-container", true),
            ("redis", "tumult-containers::kill-container", false),
            ("container", "tumult-containers::stop-container", false),
            ("redis", "tumult-db-redis::redis-ping", false),
            ("http-service", LOAD, true),
            ("container", LOAD, false),
        ] {
            let read = symptoms_in(&row(class, function), &table());
            assert_eq!(read.is_ok(), reads, "{class} {function}: {read:?}");
        }
    }
}
