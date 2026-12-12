//! Re-test after a change (DORA gap G19).
//!
//! DORA Art. 11(6)(a) asks that the continuity and recovery plans are
//! tested "in the event of any substantive changes to ICT systems
//! supporting critical or important functions". RTS 2024/1774 Art. 17(2)
//! asks a central counterparty or a central securities depository to test
//! its systems under stress after a significant change. Neither text says
//! what substantive is. The house rule here decides, and a recorded change
//! can say yes or no for itself.
//!
//! The rule is a pure function of the changes of one function, the tests
//! of that function and the house parameters `score.retest`
//! ([`RetestParams`]). The loader reads two kinds of change:
//!
//! - **observed**: a version of a service that the sightings rollup saw
//!   deployed in an environment, after another version ([`observed`]);
//! - **declared**: a row of `service_changes`, recorded by a person or a
//!   CI job.
//!
//! A change counts when all of these hold:
//!
//! 1. It is inside the window of the row.
//! 2. It settled: an observed version kept speaking for `settle_minutes`
//!    after it was deployed, so a canary rolled back sooner asks nothing.
//!    A declared change has nothing to settle. An observed change in spans
//!    that name no environment never counts.
//! 3. It is substantive. A declared `substantive: true` always is. A
//!    declared `false` never is, and it also cancels every other change of
//!    the same service, environment and version. Otherwise the version
//!    rule ([`substantive`]) compares the version with the one before it.
//!    A change with no version before it known is substantive: nothing
//!    shows it is small.
//! 4. Its version was not tested yet: no passing test of the row's kinds
//!    recorded this version of the service at or before the change. So a
//!    rollback to a tested version asks nothing, and nor does a version
//!    tested in staging before it reached production.
//!
//! The counted changes of one environment, from the first of them to
//! `debounce_hours` after it, ask for one re-test, which names them all. A
//! test that answers them ends the group sooner: a change after that test
//! asks for a new re-test, so a later change never takes an answer away. A
//! test of the row's kinds answers the re-test when it started after the
//! last of its changes, and either ran in its environment (any environment
//! when the changes name none) or recorded the version of its last change
//! for that service. A re-test nothing answered is asked until
//! `grace_days` after its last change, and overdue after that.

use std::collections::BTreeSet;

use tumult_core::compliance::{Selector, REQUIREMENTS};
use tumult_lake::VersionSighting;

use super::model::{day_of, format_day, Evidence, Outcome, DAY_NS};
use super::params::{RetestParams, VersionPart};

/// Nanoseconds in one minute.
const MINUTE_NS: i64 = 60_000_000_000;
/// Nanoseconds in one hour.
const HOUR_NS: i64 = 60 * MINUTE_NS;

/// Why a function's re-test cannot be worked out: nothing tells its
/// versions.
pub const NO_VERSION: &str =
    "no service of the function reports service.version, and no change of it is recorded";

/// Why a function's re-test cannot be worked out yet: the rollup of the
/// versions is incomplete.
pub const BACKFILL_RUNNING: &str =
    "the versions of the services are still being read back from the spans of an older lake";

/// Days back from the as-of time that a load reads changes for: the
/// longest window of a row read after a change.
#[must_use]
pub fn look_back_days() -> u32 {
    REQUIREMENTS
        .iter()
        .filter(|r| matches!(r.selector, Selector::AfterChange { .. }))
        .map(|r| r.window_days)
        .max()
        .unwrap_or(0)
}

/// Where a change comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChangeOrigin {
    /// The sightings rollup saw the version deployed.
    Observed,
    /// A person or a CI job recorded it in `service_changes`.
    Declared,
}

impl ChangeOrigin {
    /// Stable lower-case name used in API payloads.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Observed => "observed",
            Self::Declared => "declared",
        }
    }
}

/// One change of a service: a new version in an environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The id of a declared change; for an observed one, made from the
    /// service, the environment, the version and the time.
    pub id: String,
    /// The `service.name` that changed.
    pub service: String,
    /// The environment it changed in; `None` when the change names none.
    pub environment: Option<String>,
    /// The `service.version` it runs since the change.
    pub version: String,
    /// The version it ran before, when known.
    pub previous: Option<String>,
    /// When the change went live, in unix nanoseconds.
    pub at_ns: i64,
    pub origin: ChangeOrigin,
    /// What a declared change says: `Some(true)` substantive, `Some(false)`
    /// not. `None` when the house rule decides.
    pub substantive: Option<bool>,
    /// A commit, a pull request or a ticket.
    pub reference: Option<String>,
    /// The last time an observed version spoke there; `None` for a
    /// declared change.
    pub last_seen_ns: Option<i64>,
    /// The functions the service supports.
    pub functions: Vec<String>,
}

impl Change {
    /// A declared change of `service` to `version`, which the house rule
    /// judges, for `function`.
    #[must_use]
    pub fn declared(
        id: &str,
        service: &str,
        environment: Option<&str>,
        version: &str,
        at_ns: i64,
        function: &str,
    ) -> Self {
        Self {
            id: id.to_owned(),
            service: service.to_owned(),
            environment: environment.map(str::to_owned),
            version: version.to_owned(),
            previous: None,
            at_ns,
            origin: ChangeOrigin::Declared,
            substantive: None,
            reference: None,
            last_seen_ns: None,
            functions: vec![function.to_owned()],
        }
    }

    /// Whether the change is of a service of `function`.
    #[must_use]
    pub fn names(&self, function: &str) -> bool {
        self.functions.iter().any(|f| f == function)
    }
}

/// Every change the rule reads, for one legal entity.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Changes {
    pub list: Vec<Change>,
    /// The functions with a service that reports `service.version`.
    pub versioned: BTreeSet<String>,
    /// The sightings rollup is still being read back from an older lake,
    /// so it may miss versions and deployments.
    pub backfill_running: bool,
}

impl Changes {
    /// Why the re-test of `function` cannot be worked out as of
    /// `as_of_ns`: the rollup is incomplete, or no service of it reports
    /// a version and no change of it is recorded. `None` when it can.
    #[must_use]
    pub fn unknown(&self, function: &str, as_of_ns: i64) -> Option<&'static str> {
        if self.backfill_running {
            return Some(BACKFILL_RUNNING);
        }
        if self.versioned.contains(function) {
            return None;
        }
        let declared = self.list.iter().any(|c| {
            c.origin == ChangeOrigin::Declared && c.at_ns <= as_of_ns && c.names(function)
        });
        (!declared).then_some(NO_VERSION)
    }

    /// The changes of the services of `function`.
    #[must_use]
    pub fn of(&self, function: &str) -> Vec<&Change> {
        self.list.iter().filter(|c| c.names(function)).collect()
    }
}

/// Where a re-test stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetestState {
    /// Nothing answered it yet, and it is inside its grace days.
    Asked,
    /// Nothing answered it, and its grace days are over.
    Overdue,
    /// A test that answers it passed.
    Done,
    /// Tests answered it, and none passed.
    Failed,
}

impl RetestState {
    /// Stable lower-case name used in API payloads.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asked => "asked",
            Self::Overdue => "overdue",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// One re-test that changes of a function ask for, in one environment.
#[derive(Debug, Clone, PartialEq)]
pub struct Retest<'a> {
    /// The environment of the changes; `None` when they name none.
    pub environment: Option<&'a str>,
    /// The changes, oldest first. Never empty.
    pub changes: Vec<&'a Change>,
    /// When the last change went live: the re-test is asked from then.
    pub asked_at_ns: i64,
    /// When the re-test is overdue: `grace_days` after it was asked.
    pub due_at_ns: i64,
    pub state: RetestState,
    /// The tests that answer it, in input order.
    pub answers: Vec<&'a Evidence>,
}

impl<'a> Retest<'a> {
    /// The change that asked for the re-test: the first of them.
    #[must_use]
    pub fn cause(&self) -> &'a Change {
        self.changes[0]
    }

    /// Whether the re-test still waits for a test.
    #[must_use]
    pub fn is_open(&self) -> bool {
        matches!(self.state, RetestState::Asked | RetestState::Overdue)
    }

    /// The changes in words, such as `payments-api 1.5.0, ledger 2.1.0 in
    /// prod on 2026-11-02`.
    #[must_use]
    pub fn described(&self) -> String {
        let versions: Vec<String> = self
            .changes
            .iter()
            .map(|c| format!("{} {}", c.service, c.version))
            .collect();
        let place = self.environment.map_or_else(
            || "with no environment named".to_owned(),
            |e| format!("in {e}"),
        );
        format!(
            "{} {place} on {}",
            versions.join(", "),
            format_day(day_of(self.asked_at_ns))
        )
    }
}

/// What the rule reads besides the changes and the tests: the kinds of
/// test that answer a re-test, the window of the row and the house
/// parameters.
#[derive(Debug, Clone, Copy)]
pub struct Rule<'r> {
    /// The test kinds that count; an empty list accepts every kind.
    pub kinds: &'r [&'r str],
    /// Days back from the as-of time in which a change counts.
    pub window_days: u32,
    pub params: &'r RetestParams,
}

/// Whether a change from `previous` to `version` is substantive under the
/// house rule. Build metadata after `+` never counts, so a version that
/// differs only there is no change at all. With [`VersionPart::Any`] any
/// other difference is substantive. Otherwise two semantic versions
/// (`1.4.2`, `v1.4.2`, `1.5.0-rc.1`) are substantive when they differ in
/// the major number, the minor number with `Minor` or `Patch`, or the
/// patch number with `Patch`. Version text that is not a semantic version
/// is substantive on any change.
#[must_use]
pub fn substantive(previous: &str, version: &str, part: VersionPart) -> bool {
    let (before, after) = (without_build(previous), without_build(version));
    if before == after {
        return false;
    }
    let (Some(old), Some(new)) = (semver(before), semver(after)) else {
        return true;
    };
    let compared = match part {
        VersionPart::Major => 1,
        VersionPart::Minor => 2,
        VersionPart::Patch => 3,
        VersionPart::Any => return true,
    };
    old[..compared] != new[..compared]
}

/// `text` without its build metadata.
fn without_build(text: &str) -> &str {
    text.split_once('+').map_or(text, |(core, _)| core)
}

/// The major, minor and patch numbers of a semantic version, with an
/// optional `v` before it and a pre-release after it; `None` for other
/// text.
fn semver(text: &str) -> Option<[u64; 3]> {
    let text = text.strip_prefix('v').unwrap_or(text);
    let core = text.split_once('-').map_or(text, |(core, _)| core);
    let mut parts = core.split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        *number = whole_number(parts.next()?)?;
    }
    parts.next().is_none().then_some(numbers)
}

/// A number written with digits only: no sign, no space.
fn whole_number(text: &str) -> Option<u64> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The changes the sightings of one service show as of `as_of_ns`: each
/// version deployed in a named environment after another version. A
/// sighting stands for the latest deployment of its version, and the
/// version before it is the other version of that environment first seen
/// last before it. The first version a service reports is no change.
#[must_use]
pub fn observed(
    service: &str,
    functions: &[String],
    sightings: &[VersionSighting],
    as_of_ns: i64,
) -> Vec<Change> {
    sightings
        .iter()
        .filter(|s| s.last_deployed_ns <= as_of_ns)
        .filter_map(|s| {
            let environment = s.environment.as_deref()?;
            let previous =
                previous_version(sightings, environment, &s.version, s.last_deployed_ns)?;
            Some(Change {
                id: format!(
                    "{service}@{environment}:{}:{}",
                    s.version, s.last_deployed_ns
                ),
                service: service.to_owned(),
                environment: Some(environment.to_owned()),
                version: s.version.clone(),
                previous: Some(previous),
                at_ns: s.last_deployed_ns,
                origin: ChangeOrigin::Observed,
                substantive: None,
                reference: None,
                last_seen_ns: Some(s.last_seen_ns),
                functions: functions.to_vec(),
            })
        })
        .collect()
}

/// The version of a service in `environment` before `version` went live
/// at `at_ns`: of the other versions first seen there before then, the
/// one first seen last. `None` when there is none.
#[must_use]
pub fn previous_version(
    sightings: &[VersionSighting],
    environment: &str,
    version: &str,
    at_ns: i64,
) -> Option<String> {
    sightings
        .iter()
        .filter(|o| o.environment.as_deref() == Some(environment))
        .filter(|o| o.version != version && o.first_seen_ns < at_ns)
        .max_by(|a, b| (a.first_seen_ns, &a.version).cmp(&(b.first_seen_ns, &b.version)))
        .map(|o| o.version.clone())
}

/// The re-tests that the changes of one function ask for as of
/// `as_of_ns`, given the tests of that function: one per environment and
/// debounce window, or up to a test that answers it, in the order of the
/// environment, then of time.
#[must_use]
pub fn retests<'a>(
    changes: &[&'a Change],
    tests: &[&'a Evidence],
    rule: &Rule<'_>,
    as_of_ns: i64,
) -> Vec<Retest<'a>> {
    let mut counted: Vec<&'a Change> = changes
        .iter()
        .copied()
        .filter(|c| counts(c, changes, tests, rule, as_of_ns))
        .collect();
    counted.sort_by(|a, b| (&a.environment, a.at_ns, &a.id).cmp(&(&b.environment, b.at_ns, &b.id)));
    counted.dedup_by(|a, b| a.id == b.id);
    debounced(counted, tests, rule)
        .into_iter()
        .filter_map(|group| retest(group, tests, rule, as_of_ns))
        .collect()
}

/// The open re-test a function needs: the one asked first that no test
/// answered yet. `None` when the function needs no re-test.
#[must_use]
pub fn open<'r, 'a>(retests: &'r [Retest<'a>]) -> Option<&'r Retest<'a>> {
    retests
        .iter()
        .filter(|r| r.is_open())
        .min_by_key(|r| (r.asked_at_ns, r.environment))
}

/// The re-test of each environment that a row counts: the latest one that
/// is answered or overdue. A re-test still inside its grace days is not
/// counted yet, so an environment counts its re-test before it.
#[must_use]
pub fn standing<'r, 'a>(retests: &'r [Retest<'a>]) -> Vec<&'r Retest<'a>> {
    let mut latest: Vec<&Retest<'a>> = Vec::new();
    for retest in retests.iter().filter(|r| r.state != RetestState::Asked) {
        match latest.last_mut() {
            Some(held) if held.environment == retest.environment => *held = retest,
            _ => latest.push(retest),
        }
    }
    latest
}

/// Whether a change counts for a re-test (see the module text).
fn counts(
    change: &Change,
    all: &[&Change],
    tests: &[&Evidence],
    rule: &Rule<'_>,
    as_of_ns: i64,
) -> bool {
    change.at_ns <= as_of_ns
        && day_of(as_of_ns) - day_of(change.at_ns) <= i64::from(rule.window_days)
        && settled(change, rule.params, as_of_ns)
        && is_substantive(change, all, rule.params.version_part)
        && !tested_before(change, tests, rule.kinds)
}

/// A declared change has nothing to settle. An observed one settled when
/// it named an environment and its version kept speaking there for the
/// settle time.
fn settled(change: &Change, params: &RetestParams, as_of_ns: i64) -> bool {
    if change.origin == ChangeOrigin::Declared {
        return true;
    }
    if change.environment.is_none() {
        return false;
    }
    let spoke_until = change.last_seen_ns.unwrap_or(change.at_ns).min(as_of_ns);
    spoke_until - change.at_ns >= i64::from(params.settle_minutes) * MINUTE_NS
}

/// What the change declares, else the house rule, unless a declared
/// `false` for its service, environment and version cancels it.
fn is_substantive(change: &Change, all: &[&Change], part: VersionPart) -> bool {
    if let Some(declared) = change.substantive {
        return declared;
    }
    let cancelled = all.iter().any(|other| {
        other.origin == ChangeOrigin::Declared
            && other.substantive == Some(false)
            && other.service == change.service
            && other.environment == change.environment
            && other.version == change.version
    });
    if cancelled {
        return false;
    }
    change
        .previous
        .as_deref()
        .is_none_or(|previous| substantive(previous, &change.version, part))
}

/// Whether a test is of a kind the row counts.
fn of_kind(test: &Evidence, kinds: &[&str]) -> bool {
    test.kind
        .as_deref()
        .is_some_and(|k| kinds.is_empty() || kinds.contains(&k))
}

/// Whether a test recorded the version a change went to, for its service.
fn records(test: &Evidence, change: &Change) -> bool {
    test.version.as_deref() == Some(change.version.as_str())
        && test.services.contains(&change.service)
}

/// Whether a passing test of the row's kinds recorded the change's version
/// of its service at or before the change.
fn tested_before(change: &Change, tests: &[&Evidence], kinds: &[&str]) -> bool {
    tests.iter().any(|t| {
        of_kind(t, kinds)
            && t.outcome == Outcome::Passed
            && t.at_ns <= change.at_ns
            && records(t, change)
    })
}

/// The changes of one environment, sorted by time, cut into groups. A
/// group ends `debounce_hours` after its first change, or at a test that
/// answers it, whichever comes first.
fn debounced<'a>(
    counted: Vec<&'a Change>,
    tests: &[&Evidence],
    rule: &Rule<'_>,
) -> Vec<Vec<&'a Change>> {
    let window = i64::from(rule.params.debounce_hours) * HOUR_NS;
    let mut groups: Vec<Vec<&'a Change>> = Vec::new();
    for change in counted {
        match groups.last_mut() {
            Some(group) if joins(group, change, tests, rule.kinds, window) => group.push(change),
            _ => groups.push(vec![change]),
        }
    }
    groups
}

/// Whether `change` joins `group`: it is of the same environment, inside
/// the debounce window of the first change of the group, and no test
/// answered the group before it went live.
fn joins(
    group: &[&Change],
    change: &Change,
    tests: &[&Evidence],
    kinds: &[&str],
    window: i64,
) -> bool {
    let (first, last) = (group[0], group[group.len() - 1]);
    first.environment == change.environment
        && change.at_ns - first.at_ns <= window
        && !answering(tests, kinds, last).any(|t| t.at_ns <= change.at_ns)
}

/// The tests of `kinds` that answer a re-test whose last change is
/// `last`: each started after it, and ran in its environment (any
/// environment when it names none) or recorded its version.
fn answering<'t, 'a: 't>(
    tests: &'t [&'a Evidence],
    kinds: &'t [&'t str],
    last: &'t Change,
) -> impl Iterator<Item = &'a Evidence> + 't {
    let environment = last.environment.as_deref();
    tests
        .iter()
        .copied()
        .filter(move |t| of_kind(t, kinds) && t.at_ns > last.at_ns)
        .filter(move |t| {
            environment.is_none() || t.env.as_deref() == environment || records(t, last)
        })
}

/// The re-test one group of changes asks for, with the tests that answer
/// it and its state as of `as_of_ns`.
fn retest<'a>(
    changes: Vec<&'a Change>,
    tests: &[&'a Evidence],
    rule: &Rule<'_>,
    as_of_ns: i64,
) -> Option<Retest<'a>> {
    let last = *changes.last()?;
    let environment = last.environment.as_deref();
    let answers: Vec<&'a Evidence> = answering(tests, rule.kinds, last).collect();
    let due_at_ns = last.at_ns + i64::from(rule.params.grace_days) * DAY_NS;
    let state = if answers.iter().any(|t| t.outcome == Outcome::Passed) {
        RetestState::Done
    } else if !answers.is_empty() {
        RetestState::Failed
    } else if as_of_ns > due_at_ns {
        RetestState::Overdue
    } else {
        RetestState::Asked
    };
    Some(Retest {
        environment,
        changes,
        asked_at_ns: last.at_ns,
        due_at_ns,
        state,
        answers,
    })
}

#[cfg(test)]
mod tests {
    use super::super::model::parse_day;
    use super::*;

    const F: &str = "cif-0001";
    const SERVICE: &str = "payments-api";

    /// Noon of a day.
    fn ns(day: &str) -> i64 {
        parse_day(day).unwrap() * DAY_NS + DAY_NS / 2
    }

    fn rule(params: &RetestParams) -> Rule<'_> {
        Rule {
            kinds: &["dr", "chaos"],
            window_days: 365,
            params,
        }
    }

    /// An observed change of the service in `env` from `previous` to
    /// `version` at `at`, whose version then spoke for a day.
    fn seen_in(env: &str, version: &str, previous: &str, at: i64) -> Change {
        Change {
            id: format!("{SERVICE}@{env}:{version}:{at}"),
            service: SERVICE.into(),
            environment: Some(env.into()),
            version: version.into(),
            previous: Some(previous.into()),
            at_ns: at,
            origin: ChangeOrigin::Observed,
            substantive: None,
            reference: None,
            last_seen_ns: Some(at + DAY_NS),
            functions: vec![F.into()],
        }
    }

    fn seen(version: &str, previous: &str, at: i64) -> Change {
        seen_in("prod", version, previous, at)
    }

    /// A declared change in prod that says what it is.
    fn declared(id: &str, version: &str, substantive: Option<bool>, at: i64) -> Change {
        Change {
            substantive,
            ..Change::declared(id, SERVICE, Some("prod"), version, at, F)
        }
    }

    /// A passed dr run against the service in `env` at `at`.
    fn run(id: &str, env: &str, at: i64) -> Evidence {
        Evidence {
            env: Some(env.into()),
            services: vec![SERVICE.into()],
            ..Evidence::run(id, F, "dr", at)
        }
    }

    /// The same run, with the version it recorded.
    fn run_on(id: &str, env: &str, version: &str, at: i64) -> Evidence {
        Evidence {
            version: Some(version.into()),
            ..run(id, env, at)
        }
    }

    fn failed(evidence: Evidence) -> Evidence {
        Evidence {
            outcome: Outcome::Failed,
            ..evidence
        }
    }

    /// The state of each re-test and the ids of its changes.
    fn asked(
        changes: &[Change],
        tests: &[Evidence],
        params: &RetestParams,
        as_of: i64,
    ) -> Vec<(RetestState, Vec<String>)> {
        let changes: Vec<&Change> = changes.iter().collect();
        let tests: Vec<&Evidence> = tests.iter().collect();
        retests(&changes, &tests, &rule(params), as_of)
            .into_iter()
            .map(|r| (r.state, r.changes.iter().map(|c| c.id.clone()).collect()))
            .collect()
    }

    fn ids(changes: &[&Change]) -> Vec<String> {
        changes.iter().map(|c| c.id.clone()).collect()
    }

    #[test]
    fn the_version_rule_counts_a_new_minor_or_major_version_and_any_change_of_other_text() {
        use VersionPart::{Any, Major, Minor, Patch};
        for (previous, version, part, want) in [
            ("1.2.3", "1.2.4", Minor, false),
            ("1.2.3", "1.3.0", Minor, true),
            ("1.2.3", "2.0.0", Minor, true),
            ("1.3.0", "1.2.9", Minor, true),
            ("v1.2.3", "1.2.4", Minor, false),
            ("v1.2.3", "v1.3.0", Minor, true),
            ("1.5.0-rc.1", "1.5.0", Minor, false),
            ("1.5.0-rc.1", "1.5.0", Patch, false),
            ("1.5.0-rc.1", "1.5.0", Any, true),
            ("1.2.3", "1.2.4", Patch, true),
            ("1.2.3", "1.2.4", Any, true),
            ("1.2.3", "1.3.0", Major, false),
            ("1.2.3", "2.0.0", Major, true),
            // Build metadata never counts: no change at all.
            ("1.2.3", "1.2.3+build.7", Any, false),
            ("1.5.0+build.5", "1.5.0+build.6", Any, false),
            ("a01dbef8+1", "a01dbef8+2", Minor, false),
            ("1.2.3", "1.2.3", Any, false),
            // Text that is not a semantic version: any change counts.
            ("a01dbef8", "5114f85", Minor, true),
            ("main", "main", Minor, false),
            ("1.2", "1.2.1", Minor, true),
            ("1.2.3.4", "1.2.3.5", Minor, true),
            ("1.2.3", "1.2.x", Minor, true),
            ("1.2.3", "1.2.+4", Minor, true),
            ("1.2.3", "1..3", Minor, true),
            ("1.2.3", "", Minor, true),
        ] {
            assert_eq!(
                substantive(previous, version, part),
                want,
                "{previous} to {version} under {part:?}"
            );
        }
    }

    #[test]
    fn a_new_minor_version_asks_for_a_retest_and_a_new_patch_version_does_not() {
        let params = RetestParams::default();
        let at = ns("2026-11-02");
        let as_of = ns("2026-11-10");
        let minor = seen("1.5.0", "1.4.2", at);
        let patch = seen("1.4.3", "1.4.2", at);

        assert_eq!(
            asked(std::slice::from_ref(&minor), &[], &params, as_of),
            [(RetestState::Asked, vec![minor.id.clone()])]
        );
        assert_eq!(asked(std::slice::from_ref(&patch), &[], &params, as_of), []);
        let patch_rule = RetestParams {
            version_part: VersionPart::Patch,
            ..params
        };
        assert_eq!(asked(&[patch], &[], &patch_rule, as_of).len(), 1);
    }

    #[test]
    fn a_declared_change_says_itself_whether_it_is_substantive() {
        let params = RetestParams::default();
        let at = ns("2026-11-02");
        let as_of = ns("2026-11-10");
        let state = |changes: &[Change]| {
            asked(changes, &[], &params, as_of)
                .into_iter()
                .map(|(_, ids)| ids)
                .collect::<Vec<_>>()
        };
        let mut said_yes = declared("c-yes", "1.4.3", Some(true), at);
        said_yes.previous = Some("1.4.2".into());
        assert_eq!(
            state(&[said_yes]),
            [["c-yes"]],
            "a patch declared substantive"
        );

        let said_no = declared("c-no", "1.5.0", Some(false), at);
        assert_eq!(
            state(std::slice::from_ref(&said_no)),
            Vec::<Vec<&str>>::new()
        );
        let observed = seen("1.5.0", "1.4.2", at);
        assert_eq!(
            state(&[observed.clone(), said_no.clone()]),
            Vec::<Vec<&str>>::new(),
            "a declared no cancels the observed change of its version"
        );
        let other_version = seen("1.6.0", "1.5.0", at);
        assert_eq!(
            state(&[other_version.clone(), said_no.clone()]),
            [[other_version.id.clone()]]
        );
        let other_env = seen_in("staging", "1.5.0", "1.4.2", at);
        assert_eq!(
            state(&[other_env.clone(), said_no]),
            [[other_env.id.clone()]]
        );

        // Left to the house rule: against the version before it, and
        // substantive when that is not known.
        let mut judged = declared("c-rule", "1.5.0", None, at);
        assert_eq!(state(&[judged.clone()]), [["c-rule"]]);
        judged.previous = Some("1.5.0-rc.2".into());
        assert_eq!(state(&[judged.clone()]), Vec::<Vec<&str>>::new());
        judged.previous = Some("1.4.2".into());
        assert_eq!(state(&[judged]), [["c-rule"]]);
    }

    #[test]
    fn an_observed_version_counts_once_it_kept_speaking_for_the_settle_time() {
        let params = RetestParams::default();
        let at = ns("2026-11-02");
        let minutes = |n: i64| n * MINUTE_NS;
        let mut canary = seen("1.5.0", "1.4.2", at);
        canary.last_seen_ns = Some(at + minutes(14));
        assert_eq!(asked(&[canary.clone()], &[], &params, ns("2026-11-10")), []);
        canary.last_seen_ns = Some(at + minutes(15));
        assert_eq!(
            asked(&[canary.clone()], &[], &params, ns("2026-11-10")).len(),
            1
        );
        canary.last_seen_ns = Some(at + DAY_NS);
        assert_eq!(asked(&[canary.clone()], &[], &params, at + minutes(14)), []);
        assert_eq!(
            asked(&[canary.clone()], &[], &params, at + minutes(15)).len(),
            1
        );
        canary.last_seen_ns = None;
        assert_eq!(asked(&[canary], &[], &params, ns("2026-11-10")), []);

        // A declared change has nothing to settle.
        let ci = declared("c-1", "1.5.0", Some(true), at);
        assert_eq!(asked(&[ci], &[], &params, at).len(), 1);

        // Spans that name no environment never count.
        let mut nowhere = seen("1.5.0", "1.4.2", at);
        nowhere.environment = None;
        assert_eq!(asked(&[nowhere], &[], &params, ns("2026-11-10")), []);
    }

    #[test]
    fn the_changes_inside_the_debounce_window_ask_for_one_retest_naming_them_all() {
        let params = RetestParams::default();
        let at = ns("2026-11-02");
        let hour = 3_600_000_000_000;
        let first = seen("1.5.0", "1.4.2", at);
        let next_day = seen("1.6.0", "1.5.0", at + 24 * hour);
        let later = seen("1.7.0", "1.6.0", at + 24 * hour + 1);
        let staging = seen_in("staging", "1.5.0", "1.4.2", at);

        let found = asked(
            &[
                later.clone(),
                staging.clone(),
                next_day.clone(),
                first.clone(),
            ],
            &[],
            &params,
            ns("2026-11-10"),
        );

        assert_eq!(
            found,
            [
                (
                    RetestState::Asked,
                    vec![first.id.clone(), next_day.id.clone()]
                ),
                (RetestState::Asked, vec![later.id.clone()]),
                (RetestState::Asked, vec![staging.id.clone()]),
            ]
        );
        let no_window = RetestParams {
            debounce_hours: 0,
            ..params
        };
        assert_eq!(
            asked(&[first, next_day], &[], &no_window, ns("2026-11-10")).len(),
            2
        );
    }

    #[test]
    fn a_test_between_two_changes_inside_the_debounce_window_keeps_answering_the_first() {
        let params = RetestParams::default();
        let at = ns("2026-11-02");
        let first = seen("1.6.0", "1.5.0", at);
        let second = seen("1.7.0", "1.6.0", at + 3 * HOUR_NS);
        let changes = [first.clone(), second.clone()];
        let as_of = ns("2026-11-10");
        let between = at + HOUR_NS;
        let split = |state| {
            vec![
                (state, vec![first.id.clone()]),
                (RetestState::Asked, vec![second.id.clone()]),
            ]
        };
        let state_with = |test: Evidence| asked(&changes, &[test], &params, as_of);

        let pass = run("dr-between", "prod", between);
        assert_eq!(state_with(pass.clone()), split(RetestState::Done));
        assert_eq!(
            state_with(failed(pass.clone())),
            split(RetestState::Failed),
            "a failed test answers it too"
        );
        assert_eq!(
            state_with(run_on("staging-run", "staging", "1.6.0", between)),
            split(RetestState::Done),
            "a test on the version of the first change, in another environment"
        );
        assert_eq!(
            state_with(run("at-the-change", "prod", second.at_ns)),
            split(RetestState::Done),
            "a test that starts as the second change goes live"
        );
        assert_eq!(
            state_with(run("staging-run", "staging", between)),
            [(
                RetestState::Asked,
                vec![first.id.clone(), second.id.clone()]
            )],
            "a test that answers nothing keeps one re-test"
        );

        let all = [&first, &second];
        let found = retests(&all, &[&pass], &rule(&params), as_of);
        let open = open(&found).expect("the second change waits");
        assert_eq!(ids(&open.changes), [second.id.as_str()]);
        let counted: Vec<RetestState> = standing(&found).iter().map(|r| r.state).collect();
        assert_eq!(counted, [RetestState::Done], "the row keeps the answer");
    }

    #[test]
    fn the_order_of_the_changes_and_a_repeated_change_never_change_the_answer() {
        let params = RetestParams::default();
        let a = seen("1.5.0", "1.4.2", ns("2026-11-02"));
        let b = seen("1.6.0", "1.5.0", ns("2026-11-20"));
        let c = seen_in("staging", "1.6.0", "1.5.0", ns("2026-11-19"));
        let as_of = ns("2026-12-01");
        let once = asked(&[a.clone(), b.clone(), c.clone()], &[], &params, as_of);
        let shuffled = asked(
            &[c.clone(), b.clone(), a.clone(), b.clone(), a, c],
            &[],
            &params,
            as_of,
        );
        assert_eq!(once.len(), 3);
        assert_eq!(shuffled, once);
    }

    #[test]
    fn a_retest_is_asked_for_its_grace_days_then_overdue() {
        let params = RetestParams::default();
        let at = ns("2026-11-02");
        let change = seen("1.5.0", "1.4.2", at);
        let due = at + 30 * DAY_NS;
        let changes = [&change];

        let on_time = retests(&changes, &[], &rule(&params), due);
        assert_eq!(on_time[0].state, RetestState::Asked);
        assert_eq!(on_time[0].asked_at_ns, at);
        assert_eq!(on_time[0].due_at_ns, due);
        let late = retests(&changes, &[], &rule(&params), due + 1);
        assert_eq!(late[0].state, RetestState::Overdue);
    }

    #[test]
    fn a_change_outside_the_window_of_the_row_asks_nothing() {
        let params = RetestParams::default();
        let change = seen("1.5.0", "1.4.2", ns("2025-11-02"));
        assert_eq!(
            asked(
                std::slice::from_ref(&change),
                &[],
                &params,
                ns("2026-11-02")
            )
            .len(),
            1
        );
        assert_eq!(
            asked(
                std::slice::from_ref(&change),
                &[],
                &params,
                ns("2026-11-03")
            ),
            []
        );
        // Nor does a change after the day asked about.
        assert_eq!(asked(&[change], &[], &params, ns("2025-11-01")), []);
    }

    #[test]
    fn a_test_after_the_change_in_its_environment_or_on_its_version_answers_the_retest() {
        let params = RetestParams::default();
        let at = ns("2026-11-02");
        let as_of = ns("2026-11-10");
        let change = seen("1.5.0", "1.4.2", at);
        let state =
            |tests: &[Evidence]| asked(std::slice::from_ref(&change), tests, &params, as_of)[0].0;
        let after = ns("2026-11-03");

        assert_eq!(state(&[run("prod-run", "prod", after)]), RetestState::Done);
        assert_eq!(
            state(&[run_on("staging-run", "staging", "1.5.0", after)]),
            RetestState::Done,
            "a run on the changed version clears it in any environment"
        );
        assert_eq!(
            state(&[run("staging-run", "staging", after)]),
            RetestState::Asked
        );
        assert_eq!(
            state(&[run_on("staging-run", "staging", "1.4.2", after)]),
            RetestState::Asked
        );
        let mut elsewhere = run_on("other-run", "staging", "1.5.0", after);
        elsewhere.services = vec!["ledger".into()];
        assert_eq!(state(&[elsewhere]), RetestState::Asked, "another service");
        assert_eq!(
            state(&[run("before", "prod", ns("2026-11-01"))]),
            RetestState::Asked
        );
        assert_eq!(state(&[run("same-time", "prod", at)]), RetestState::Asked);
        let security = Evidence {
            kind: Some("security".into()),
            ..run("pentest", "prod", after)
        };
        assert_eq!(
            state(&[security]),
            RetestState::Asked,
            "not a kind of the row"
        );
        assert_eq!(
            state(&[failed(run("fail", "prod", after))]),
            RetestState::Failed
        );
        assert_eq!(
            state(&[
                failed(run("fail", "prod", after)),
                run("pass", "prod", ns("2026-11-04"))
            ]),
            RetestState::Done
        );
        // Answered late, the re-test is done all the same.
        let late = asked(
            std::slice::from_ref(&change),
            &[run("late", "prod", ns("2026-12-20"))],
            &params,
            ns("2026-12-21"),
        );
        assert_eq!(late[0].0, RetestState::Done);

        let changes = [&change];
        let pass = run("pass", "prod", after);
        let found = retests(&changes, &[&pass], &rule(&params), as_of);
        assert_eq!(found[0].answers, [&pass]);
    }

    #[test]
    fn a_change_with_no_environment_named_is_answered_by_a_test_in_any_environment() {
        let params = RetestParams::default();
        let at = ns("2026-11-02");
        let change = Change::declared("c-1", SERVICE, None, "1.5.0", at, F);
        let found = asked(
            &[change],
            &[run("staging-run", "staging", ns("2026-11-03"))],
            &params,
            ns("2026-11-10"),
        );
        assert_eq!(found, [(RetestState::Done, vec!["c-1".to_string()])]);
    }

    #[test]
    fn a_rollback_to_a_tested_version_asks_nothing() {
        let params = RetestParams::default();
        let at = ns("2026-11-02");
        let as_of = ns("2026-11-10");
        let rollback = seen("1.4.2", "1.5.0", at);
        let state = |tests: &[Evidence]| {
            asked(std::slice::from_ref(&rollback), tests, &params, as_of)
                .into_iter()
                .map(|(state, _)| state)
                .collect::<Vec<_>>()
        };

        assert_eq!(
            state(&[run_on("old", "prod", "1.4.2", ns("2026-10-01"))]),
            []
        );
        assert_eq!(
            state(&[run_on("staging", "staging", "1.4.2", ns("2026-10-01"))]),
            [],
            "tested in staging before it reached prod"
        );
        assert_eq!(state(&[run_on("same-time", "prod", "1.4.2", at)]), []);
        assert_eq!(
            state(&[failed(run_on("old", "prod", "1.4.2", ns("2026-10-01")))]),
            [RetestState::Asked]
        );
        assert_eq!(
            state(&[run_on("old", "prod", "1.3.0", ns("2026-10-01"))]),
            [RetestState::Asked]
        );
        let mut other = run_on("old", "prod", "1.4.2", ns("2026-10-01"));
        other.services = vec!["ledger".into()];
        assert_eq!(state(&[other]), [RetestState::Asked]);
        let security = Evidence {
            kind: Some("security".into()),
            ..run_on("old", "prod", "1.4.2", ns("2026-10-01"))
        };
        assert_eq!(state(&[security]), [RetestState::Asked]);
    }

    #[test]
    fn the_open_retest_names_its_first_change_and_the_day_it_was_asked() {
        let params = RetestParams::default();
        let staging = seen_in("staging", "1.5.0", "1.4.2", ns("2026-11-01"));
        let first = seen("1.5.0", "1.4.2", ns("2026-11-02"));
        let second = seen("1.6.0", "1.5.0", ns("2026-11-02") + 1);
        let changes = [&staging, &first, &second];
        let staging_run = run("staging-run", "staging", ns("2026-11-03"));
        let tests = [&staging_run];

        let found = retests(&changes, &tests, &rule(&params), ns("2026-11-10"));
        let open = open(&found).expect("prod waits for a re-test");
        assert_eq!(open.environment, Some("prod"));
        assert_eq!(open.cause().id, first.id);
        assert_eq!(ids(&open.changes), [first.id.clone(), second.id.clone()]);
        assert_eq!(open.asked_at_ns, second.at_ns);
        assert!(open.is_open());
        assert_eq!(
            open.described(),
            "payments-api 1.5.0, payments-api 1.6.0 in prod on 2026-11-02"
        );

        let prod_run = run("prod-run", "prod", ns("2026-11-03"));
        let all = [&staging_run, &prod_run];
        let answered = retests(&changes, &all, &rule(&params), ns("2026-11-10"));
        assert!(answered.iter().all(|r| !r.is_open()));
        assert_eq!(super::open(&answered), None);
    }

    #[test]
    fn a_row_counts_per_environment_the_latest_retest_past_its_grace_days_or_answered() {
        let params = RetestParams::default();
        let old = seen("1.5.0", "1.4.2", ns("2026-09-01"));
        let new = seen("1.6.0", "1.5.0", ns("2026-11-20"));
        let staging = seen_in("staging", "1.6.0", "1.5.0", ns("2026-09-02"));
        let pass = run("pass", "prod", ns("2026-09-03"));
        let changes = [&old, &new, &staging];
        let tests = [&pass];

        let found = retests(&changes, &tests, &rule(&params), ns("2026-11-25"));
        let states: Vec<(Option<&str>, RetestState)> =
            found.iter().map(|r| (r.environment, r.state)).collect();
        assert_eq!(
            states,
            [
                (Some("prod"), RetestState::Done),
                (Some("prod"), RetestState::Asked),
                (Some("staging"), RetestState::Overdue),
            ]
        );
        let counted: Vec<(Option<&str>, RetestState)> = standing(&found)
            .iter()
            .map(|r| (r.environment, r.state))
            .collect();
        assert_eq!(
            counted,
            [
                (Some("prod"), RetestState::Done),
                (Some("staging"), RetestState::Overdue)
            ]
        );
        let overdue_too = retests(&changes, &tests, &rule(&params), ns("2026-12-25"));
        let counted: Vec<RetestState> = standing(&overdue_too).iter().map(|r| r.state).collect();
        assert_eq!(counted, [RetestState::Overdue, RetestState::Overdue]);
    }

    fn sighting(env: Option<&str>, version: &str, first: i64, deployed: i64) -> VersionSighting {
        VersionSighting {
            environment: env.map(str::to_owned),
            version: version.into(),
            first_seen_ns: first,
            last_seen_ns: deployed + DAY_NS,
            last_deployed_ns: deployed,
            deployments: 1,
            sanitized: false,
        }
    }

    #[test]
    fn the_sightings_show_each_later_version_as_a_change_from_the_one_before() {
        let (t1, t2, t3) = (ns("2026-10-01"), ns("2026-10-10"), ns("2026-10-20"));
        let functions = vec![F.to_string()];
        let mut sightings = vec![
            sighting(Some("prod"), "1.4.2", t1, t1),
            sighting(Some("prod"), "1.5.0", t2, t2),
            sighting(Some("staging"), "1.5.0", t1, t1),
            sighting(None, "1.6.0", t1, t2),
        ];

        let found = observed(SERVICE, &functions, &sightings, t3);
        assert_eq!(found.len(), 1, "{found:?}");
        let change = &found[0];
        assert_eq!(change.id, format!("{SERVICE}@prod:1.5.0:{t2}"));
        assert_eq!(change.service, SERVICE);
        assert_eq!(change.environment.as_deref(), Some("prod"));
        assert_eq!(change.version, "1.5.0");
        assert_eq!(change.previous.as_deref(), Some("1.4.2"));
        assert_eq!(change.at_ns, t2);
        assert_eq!(change.origin, ChangeOrigin::Observed);
        assert_eq!(change.last_seen_ns, Some(t2 + DAY_NS));
        assert_eq!(change.functions, functions);
        assert_eq!(observed(SERVICE, &functions, &sightings, t2 - 1), []);
        assert_eq!(observed(SERVICE, &functions, &sightings, t2).len(), 1);

        // 1.4.2 came back at t3: a rollback from 1.5.0.
        sightings[0].last_deployed_ns = t3;
        let found = observed(SERVICE, &functions, &sightings, t3);
        let pairs: Vec<(&str, Option<&str>)> = found
            .iter()
            .map(|c| (c.version.as_str(), c.previous.as_deref()))
            .collect();
        assert_eq!(pairs, [("1.4.2", Some("1.5.0")), ("1.5.0", Some("1.4.2"))]);
    }

    #[test]
    fn the_version_before_is_the_other_version_first_seen_last_before_the_change() {
        let (t1, t2, t3) = (ns("2026-10-01"), ns("2026-10-10"), ns("2026-10-20"));
        let sightings = vec![
            sighting(Some("prod"), "1.4.2", t1, t1),
            sighting(Some("prod"), "1.5.0", t2, t2),
            sighting(Some("staging"), "1.9.0", t2 + 1, t2 + 1),
        ];
        let before = |version: &str, at: i64| previous_version(&sightings, "prod", version, at);
        assert_eq!(before("1.6.0", t3).as_deref(), Some("1.5.0"));
        assert_eq!(before("1.5.0", t3).as_deref(), Some("1.4.2"));
        assert_eq!(before("1.6.0", t2).as_deref(), Some("1.4.2"));
        assert_eq!(before("1.6.0", t1), None);
        assert_eq!(previous_version(&sightings, "test", "1.6.0", t3), None);
    }

    #[test]
    fn a_function_with_no_version_reported_and_no_change_recorded_is_unknown() {
        let at = ns("2026-11-02");
        let mut changes = Changes::default();
        assert_eq!(changes.unknown(F, at), Some(NO_VERSION));
        changes.versioned.insert(F.into());
        assert_eq!(changes.unknown(F, at), None);
        assert_eq!(changes.unknown("cif-0002", at), Some(NO_VERSION));

        let mut declared_only = Changes::default();
        declared_only.list.push(Change::declared(
            "c-1",
            SERVICE,
            Some("prod"),
            "1.5.0",
            at,
            F,
        ));
        assert_eq!(declared_only.unknown(F, at), None);
        assert_eq!(declared_only.unknown(F, at - 1), Some(NO_VERSION));
        assert_eq!(declared_only.unknown("cif-0002", at), Some(NO_VERSION));
        declared_only.list[0].origin = ChangeOrigin::Observed;
        assert_eq!(declared_only.unknown(F, at), Some(NO_VERSION));

        changes.backfill_running = true;
        assert_eq!(changes.unknown(F, at), Some(BACKFILL_RUNNING));
    }

    #[test]
    fn the_changes_of_a_function_are_those_of_its_services() {
        let at = ns("2026-11-02");
        let changes = Changes {
            list: vec![
                Change::declared("c-1", SERVICE, Some("prod"), "1.5.0", at, F),
                Change::declared("c-2", "ledger", Some("prod"), "2.0.0", at, "cif-0002"),
            ],
            ..Changes::default()
        };
        assert_eq!(ids(&changes.of(F)), ["c-1"]);
        assert_eq!(ids(&changes.of("cif-0002")), ["c-2"]);
        assert_eq!(changes.of("cif-0003"), Vec::<&Change>::new());
    }

    #[test]
    fn a_load_reads_the_changes_of_the_longest_window_of_a_row_read_after_a_change() {
        assert_eq!(look_back_days(), 365);
    }

    #[test]
    fn the_states_and_origins_have_stable_names() {
        let names: Vec<&str> = [
            RetestState::Asked,
            RetestState::Overdue,
            RetestState::Done,
            RetestState::Failed,
        ]
        .iter()
        .map(|s| s.as_str())
        .collect();
        assert_eq!(names, ["asked", "overdue", "done", "failed"]);
        assert_eq!(ChangeOrigin::Observed.as_str(), "observed");
        assert_eq!(ChangeOrigin::Declared.as_str(), "declared");
    }
}
