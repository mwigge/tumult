//! The rules that say why a fault is worth a run on a target. Each rule is
//! a small function of what the lake knows about the target and the fault.
//! A rule that fires names itself and its inputs. No rule reads anything
//! but the lake and the graph.

use std::collections::BTreeMap;

use serde::Serialize;
use tumult_lake::RunVerdict;

use super::alerts::{Alerted, Seen};
use super::knowledge::{FaultRun, Knowledge, Peak, SloOn};

/// Nanoseconds in one day.
const DAY_NS: i64 = tumult_risk::model::DAY_NS;

/// A fault whose last run is older than this, from the newest run of the
/// lake, is due again: 30 days, the window of the risk scan.
pub(super) const LONG_AGO_NS: i64 = tumult_risk::model::STALE_AFTER_NS;

/// The rules, the most urgent first. The order of a candidate is the order
/// of the first rule that fired for it.
pub const RULES: [&str; 7] = [
    FINDING_WITHOUT_RETEST,
    ALERTED_WITHOUT_TEST,
    SLO_WITHOUT_EXPERIMENT,
    DEPENDENCY_WITHOUT_FALLBACK,
    PEAK_WITHOUT_LOAD_TEST,
    NEVER_TESTED,
    TESTED_LONG_AGO,
];

pub const FINDING_WITHOUT_RETEST: &str = "finding-without-retest";
pub const ALERTED_WITHOUT_TEST: &str = "alerted-without-test";
pub const SLO_WITHOUT_EXPERIMENT: &str = "slo-without-experiment";
pub const DEPENDENCY_WITHOUT_FALLBACK: &str = "dependency-without-fallback";
pub const PEAK_WITHOUT_LOAD_TEST: &str = "peak-without-load-test";
pub const NEVER_TESTED: &str = "never-tested";
pub const TESTED_LONG_AGO: &str = "tested-long-ago";

/// The input that holds the names of alerts: text of others.
const ALERT_NAMES: &str = "alert_names_from_outside";

/// A rule that fired, with what it read.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Fired {
    /// The name of the rule.
    pub rule: &'static str,
    /// What it read, by name.
    pub inputs: BTreeMap<String, String>,
    /// Why, in one sentence.
    pub says: String,
}

impl Fired {
    /// The place of the rule in [`RULES`].
    #[must_use]
    pub fn rank(&self) -> usize {
        RULES
            .iter()
            .position(|rule| *rule == self.rule)
            .unwrap_or(RULES.len())
    }
}

/// What the rules read about one fault on one target.
pub(crate) struct Facts<'a> {
    pub(crate) target: &'a str,
    /// The runs of this fault on this target that came to a verdict on it,
    /// oldest first. A run that ended before its fault, or was broken off,
    /// tested nothing: the fault is as it was before that run.
    pub(crate) runs: Vec<&'a FaultRun>,
    /// Whether a run of any fault on this target passed.
    pub(crate) passed_on_target: bool,
    /// The SLOs of the target.
    pub(crate) slos: Vec<&'a SloOn>,
    /// The services that depend on the target.
    pub(crate) dependents: Vec<&'a str>,
    pub(crate) as_of_ns: Option<i64>,
}

impl<'a> Facts<'a> {
    /// The facts of `function` on the target named `target` in
    /// `environment`. A run or an SLO of another environment says nothing of
    /// it; one that names no environment counts.
    pub(crate) fn of(
        knowledge: &'a Knowledge,
        target: &'a str,
        environment: Option<&'a str>,
        function: &'a str,
    ) -> Self {
        let there = move |named: Option<&str>| is_there(named, environment);
        let on_target = knowledge
            .runs
            .iter()
            .filter(move |run| run.target == target && there(run.environment.as_deref()));
        let passed_on_target = on_target
            .clone()
            .any(|run| tumult_lake::run_verdict(&run.status) == Some(RunVerdict::Pass));
        let tested = |status: &str| {
            tumult_lake::run_verdict(status).is_some_and(|v| v != RunVerdict::NoEvidence)
        };
        let mut runs: Vec<&FaultRun> = on_target
            .filter(|run| run.function == function && tested(&run.status))
            .collect();
        runs.sort_by_key(|run| run.started_at_ns);
        Self {
            target,
            runs,
            passed_on_target,
            slos: knowledge
                .slos
                .iter()
                .filter(|slo| slo.service == target && there(slo.environment.as_deref()))
                .collect(),
            dependents: knowledge
                .depends_on
                .iter()
                .filter(|(_, dependency)| dependency == target)
                .map(|(dependent, _)| dependent.as_str())
                .collect(),
            as_of_ns: knowledge.as_of_ns,
        }
    }
}

/// Every rule that fires for `facts`, the most urgent first.
pub(crate) fn fire(facts: &Facts<'_>) -> Vec<Fired> {
    [
        finding_without_retest(facts),
        slo_without_experiment(facts),
        dependency_without_fallback(facts),
        never_tested(facts),
        tested_long_ago(facts),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn inputs<const N: usize>(pairs: [(&str, String); N]) -> BTreeMap<String, String> {
    pairs
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect()
}

/// The status of a run whose own steps did not work: an action failed, a load
/// left no evidence, or no look saw a planned outage. It says nothing of the
/// target.
const FAILED: &str = "failed";

/// The last judged run of the fault failed, and no run passed after it.
pub(crate) fn finding_without_retest(facts: &Facts<'_>) -> Option<Fired> {
    let last = facts.runs.iter().rev().find(|run| {
        tumult_lake::run_verdict(&run.status).is_some_and(|v| v != RunVerdict::NoEvidence)
    })?;
    if tumult_lake::run_verdict(&last.status) != Some(RunVerdict::Fail) {
        return None;
    }
    Some(Fired {
        rule: FINDING_WITHOUT_RETEST,
        inputs: inputs([
            ("last_status", last.status.clone()),
            ("last_started_at_ns", last.started_at_ns.to_string()),
        ]),
        says: if last.status.eq_ignore_ascii_case(FAILED) {
            format!(
                "The last test of this kind on {} failed: a step of it did not do what the plan \
                 says, so it shows nothing yet.",
                facts.target
            )
        } else {
            format!(
                "The last test of this kind on {} did not pass, and no run since shows a fix.",
                facts.target
            )
        },
    })
}

/// The time `ns` as a person reads it.
fn day_and_time(ns: i64) -> String {
    chrono::DateTime::from_timestamp_nanos(ns)
        .format("%Y-%m-%d %H:%M UTC")
        .to_string()
}

/// How many alerts and incidents came, and when.
fn what_came(alerted: &Alerted) -> String {
    let last = day_and_time(alerted.last_started_at_ns);
    let one = match (alerted.alerts, alerted.incidents) {
        (1, 0) => Some("An alert"),
        (0, 1) => Some("An incident"),
        _ => None,
    };
    if let Some(one) = one {
        return format!("{one} came on {last}");
    }
    let many = |count: i64, one: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{count} {one}s")),
    };
    let both = [
        many(alerted.alerts, "alert"),
        many(alerted.incidents, "incident"),
    ];
    let both: Vec<String> = both.into_iter().flatten().collect();
    let first = day_and_time(alerted.first_started_at_ns);
    format!(
        "{} came, the first on {first} and the last on {last}",
        both.join(" and ")
    )
}

/// Alerts or incidents of other tools showed the symptom `seen` on the
/// target, and no run that repeats it passed since. A person who put the
/// suggestion away stops it until one comes after that.
///
/// The sentence holds no text of an alert or an incident.
pub(crate) fn alerted_without_test(seen: &Seen<'_>) -> Option<Fired> {
    if seen.is_tested() || seen.is_put_away() {
        return None;
    }
    let alerted = &seen.alerted;
    let came = what_came(alerted);
    let noun = alerted.noun();
    let again = seen.put_away.as_ref().map_or(String::new(), |away| {
        format!(
            " A person put this suggestion away on {}, and an {noun} came again after that.",
            day_and_time(away.at_ns)
        )
    });
    let mut read = inputs([
        ("symptom", seen.symptom.id.clone()),
        ("alerts", alerted.alerts.to_string()),
        ("open", alerted.open.to_string()),
        (
            "first_started_at_ns",
            alerted.first_started_at_ns.to_string(),
        ),
        ("last_started_at_ns", alerted.last_started_at_ns.to_string()),
        (ALERT_NAMES, serde_json::json!(alerted.names).to_string()),
    ]);
    if let Some(away) = &seen.put_away {
        read.insert("put_away_at_ns".to_string(), away.at_ns.to_string());
    }
    if alerted.incidents > 0 {
        read.insert("incidents".to_string(), alerted.incidents.to_string());
        let open = alerted.open_incidents.to_string();
        read.insert("open_incidents".to_string(), open);
    }
    Some(Fired {
        rule: ALERTED_WITHOUT_TEST,
        inputs: read,
        says: format!(
            "{came}. What it says of {}: {}. This test repeats the symptom. It does not show what \
             caused the {noun}.{again}",
            seen.service, seen.symptom.says
        ),
    })
}

/// The target has an SLO in use that no run has measured.
pub(crate) fn slo_without_experiment(facts: &Facts<'_>) -> Option<Fired> {
    let unmeasured: Vec<&str> = facts
        .slos
        .iter()
        .filter(|slo| !slo.measured)
        .map(|slo| slo.slo_id.as_str())
        .collect();
    if unmeasured.is_empty() {
        return None;
    }
    let slos = unmeasured.join(", ");
    Some(Fired {
        rule: SLO_WITHOUT_EXPERIMENT,
        inputs: inputs([("slos", slos.clone())]),
        says: format!(
            "{} has an SLO that no run has measured: {slos}.",
            facts.target
        ),
    })
}

/// Other services depend on the target, and no run on it has passed: no
/// run shows that they cope when it fails.
pub(crate) fn dependency_without_fallback(facts: &Facts<'_>) -> Option<Fired> {
    if facts.dependents.is_empty() || facts.passed_on_target {
        return None;
    }
    let dependents = facts.dependents.join(", ");
    Some(Fired {
        rule: DEPENDENCY_WITHOUT_FALLBACK,
        inputs: inputs([("dependents", dependents.clone())]),
        says: format!(
            "{dependents} depend on {}, and no passed run shows how they cope when it fails.",
            facts.target
        ),
    })
}

/// Whether something of the environment `named` is one of `environment` too.
fn is_there(named: Option<&str>, environment: Option<&str>) -> bool {
    named.is_none() || environment.is_none() || named == environment
}

/// When the last run of one of `functions` on `target` in `environment` that
/// passed started.
pub(crate) fn last_pass_of(
    knowledge: &Knowledge,
    target: &str,
    environment: Option<&str>,
    functions: &[&str],
) -> Option<i64> {
    let passed = |run: &&FaultRun| {
        run.target == target
            && is_there(run.environment.as_deref(), environment)
            && functions.contains(&run.function.as_str())
            && tumult_lake::run_verdict(&run.status) == Some(RunVerdict::Pass)
    };
    let passed = knowledge.runs.iter().filter(passed);
    passed.map(|run| run.started_at_ns).max()
}

/// When the last load on `target` in `environment` started.
pub(crate) fn last_load_on(
    knowledge: &Knowledge,
    target: &str,
    environment: Option<&str>,
) -> Option<i64> {
    knowledge
        .loaded
        .iter()
        .filter(|run| run.target == target && is_there(run.environment.as_deref(), environment))
        .map(|run| run.last_at_ns)
        .max()
}

/// The busiest minute of the service `target` in `environment`.
pub(crate) fn busiest_minute<'a>(
    knowledge: &'a Knowledge,
    target: &str,
    environment: Option<&str>,
) -> Option<&'a Peak> {
    knowledge
        .peaks
        .iter()
        .filter(|peak| peak.service == target && is_there(peak.environment.as_deref(), environment))
        .max_by_key(|peak| (peak.requests, std::cmp::Reverse(peak.at_ns)))
}

/// The busiest minute `peak` of a service in `environment`, when no run put a
/// load on it.
pub(crate) fn peak_without_load_test(
    knowledge: &Knowledge,
    peak: &Peak,
    environment: Option<&str>,
) -> Option<Fired> {
    let target = &peak.service;
    if last_load_on(knowledge, target, environment).is_some() {
        return None;
    }
    Some(Fired {
        rule: PEAK_WITHOUT_LOAD_TEST,
        inputs: inputs([
            ("requests_in_a_minute", peak.requests.to_string()),
            ("minute_at_ns", peak.at_ns.to_string()),
            ("latency_p95_ms", format!("{:.1}", peak.p95_ms)),
        ]),
        says: format!(
            "The busiest minute of {target} held {} requests, and no run put a load on it.",
            peak.requests
        ),
    })
}

/// No run injected the fault on the target.
pub(crate) fn never_tested(facts: &Facts<'_>) -> Option<Fired> {
    if !facts.runs.is_empty() {
        return None;
    }
    Some(Fired {
        rule: NEVER_TESTED,
        inputs: inputs([("runs", "0".to_string())]),
        says: format!("No test of this kind ran on {} yet.", facts.target),
    })
}

/// The last run of the fault on the target is more than 30 days older
/// than the newest run of the lake.
pub(crate) fn tested_long_ago(facts: &Facts<'_>) -> Option<Fired> {
    let last = facts.runs.last()?;
    let as_of = facts.as_of_ns?;
    let age = as_of - last.started_at_ns;
    if age <= LONG_AGO_NS {
        return None;
    }
    let days = age / DAY_NS;
    Some(Fired {
        rule: TESTED_LONG_AGO,
        inputs: inputs([
            ("last_started_at_ns", last.started_at_ns.to_string()),
            ("as_of_ns", as_of.to_string()),
            ("days", days.to_string()),
        ]),
        says: format!(
            "The last test of this kind on {} is {days} days older than the newest run.",
            facts.target
        ),
    })
}

impl Fired {
    /// The rule for a reader of a draft, who sees only the environment of the
    /// target: the newest run of the lake may be in another one, so its time
    /// goes. The names of alerts go too: SQL that a caller wrote can read a
    /// stored draft, and may not read an alert.
    pub(crate) fn for_a_draft(mut self) -> Self {
        self.inputs.remove(ALERT_NAMES);
        if self.rule != TESTED_LONG_AGO {
            return self;
        }
        self.inputs
            .retain(|name, _| name.as_str() == "last_started_at_ns");
        self.says = format!(
            "The last test of this kind here is more than {} days old.",
            LONG_AGO_NS / DAY_NS
        );
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: &str = "tumult-db-redis::simulate-hang";

    fn run(status: &str, day: i64) -> FaultRun {
        FaultRun {
            target: "cache".into(),
            function: F.into(),
            status: status.into(),
            started_at_ns: day * DAY_NS,
            environment: None,
        }
    }

    /// A run that tested nothing is no run of the fault, and only a pass of
    /// any fault says that the target held.
    #[test]
    fn the_facts_of_a_fault_hold_the_runs_that_tested_the_target() {
        for (status, runs, passed) in [
            ("completed", 1, true),
            ("deviated", 1, false),
            ("halted", 1, false),
            ("aborted", 0, false),
            ("no such status", 0, false),
        ] {
            let knowledge = Knowledge {
                runs: vec![run(status, 1)],
                ..Knowledge::default()
            };
            let facts = Facts::of(&knowledge, "cache", None, F);
            assert_eq!(
                (facts.runs.len(), facts.passed_on_target),
                (runs, passed),
                "{status}"
            );
        }
    }

    fn facts(runs: &[FaultRun], as_of_day: Option<i64>) -> Facts<'_> {
        Facts {
            target: "cache",
            runs: runs.iter().collect(),
            passed_on_target: false,
            slos: Vec::new(),
            dependents: Vec::new(),
            as_of_ns: as_of_day.map(|day| day * DAY_NS),
        }
    }

    #[test]
    fn a_finding_without_retest_fires_on_a_last_judged_failure_only() {
        let cases: [(&[(&str, i64)], bool); 6] = [
            (&[], false),
            (&[("completed", 1)], false),
            (&[("deviated", 1)], true),
            (&[("failed", 1), ("completed", 2)], false),
            (&[("completed", 1), ("failed", 2)], true),
            (&[("failed", 1), ("aborted", 2)], true),
        ];
        for (history, fires) in cases {
            let runs: Vec<FaultRun> = history.iter().map(|(s, d)| run(s, *d)).collect();
            let fired = finding_without_retest(&facts(&runs, Some(3)));
            assert_eq!(fired.is_some(), fires, "{history:?}");
            if let Some(fired) = fired {
                assert_eq!(fired.rule, FINDING_WITHOUT_RETEST);
                assert_eq!(
                    fired.inputs["last_status"],
                    history
                        .iter()
                        .rev()
                        .find(|(s, _)| *s != "aborted")
                        .unwrap()
                        .0
                );
            }
        }
    }

    /// The name of the function has a field of its own beside the reasons.
    #[test]
    fn a_reason_speaks_of_the_test_and_names_no_function() {
        let says = |status: &str, as_of| {
            let fired = fire(&facts(&[run(status, 1)], Some(as_of)));
            fired.into_iter().map(|f| f.says).collect::<Vec<_>>()
        };
        assert_eq!(
            says("halted", 2),
            ["The last test of this kind on cache did not pass, and no run since shows a fix."]
        );
        assert_eq!(
            says("failed", 2),
            [
                "The last test of this kind on cache failed: a step of it did not do what the \
                 plan says, so it shows nothing yet."
            ]
        );
        assert_eq!(
            says("completed", 91),
            ["The last test of this kind on cache is 90 days older than the newest run."]
        );
        let never = never_tested(&facts(&[], None)).unwrap();
        assert_eq!(never.says, "No test of this kind ran on cache yet.");
    }

    #[test]
    fn an_slo_without_experiment_fires_on_an_slo_no_run_measured() {
        let slo = |id: &str, measured| SloOn {
            slo_id: id.into(),
            service: "cache".into(),
            measured,
            environment: None,
        };
        let cases: [(Vec<SloOn>, Option<&str>); 4] = [
            (vec![], None),
            (vec![slo("a", true)], None),
            (vec![slo("a", false)], Some("a")),
            (
                vec![slo("a", false), slo("b", true), slo("c", false)],
                Some("a, c"),
            ),
        ];
        for (slos, fires) in cases {
            let mut f = facts(&[], None);
            f.slos = slos.iter().collect();
            let fired = slo_without_experiment(&f);
            assert_eq!(fired.map(|f| f.inputs["slos"].clone()).as_deref(), fires);
        }
    }

    #[test]
    fn a_dependency_without_fallback_fires_while_no_run_on_the_target_passed() {
        let cases: [(&[&str], bool, Option<&str>); 4] = [
            (&[], false, None),
            (&["api"], false, Some("api")),
            (&["api", "web"], false, Some("api, web")),
            (&["api"], true, None),
        ];
        for (dependents, passed, fires) in cases {
            let mut f = facts(&[], None);
            f.dependents = dependents.to_vec();
            f.passed_on_target = passed;
            let fired = dependency_without_fallback(&f);
            assert_eq!(
                fired.map(|f| f.inputs["dependents"].clone()).as_deref(),
                fires
            );
        }
    }

    #[test]
    fn never_tested_fires_with_no_run_of_the_fault_on_the_target() {
        assert_eq!(never_tested(&facts(&[], None)).unwrap().rule, NEVER_TESTED);
        assert!(never_tested(&facts(&[run("aborted", 1)], None)).is_none());
    }

    #[test]
    fn tested_long_ago_fires_after_thirty_days_from_the_newest_run() {
        let cases: [(i64, Option<i64>, Option<&str>); 5] = [
            (10, None, None),
            (10, Some(40), None),
            (10, Some(41), Some("31")),
            (10, Some(100), Some("90")),
            (10, Some(10), None),
        ];
        for (last, as_of, days) in cases {
            let runs = [run("completed", last)];
            let fired = tested_long_ago(&facts(&runs, as_of));
            assert_eq!(
                fired.map(|f| f.inputs["days"].clone()).as_deref(),
                days,
                "{as_of:?}"
            );
        }
        assert!(tested_long_ago(&facts(&[], Some(100))).is_none());
    }

    #[test]
    fn the_rules_fire_in_the_order_of_urgency() {
        let runs = [run("failed", 1)];
        let mut f = facts(&runs, Some(100));
        f.dependents = vec!["api"];
        let fired: Vec<&str> = fire(&f).iter().map(|f| f.rule).collect();
        assert_eq!(
            fired,
            [
                FINDING_WITHOUT_RETEST,
                DEPENDENCY_WITHOUT_FALLBACK,
                TESTED_LONG_AGO
            ]
        );
        let ranks: Vec<usize> = fire(&f).iter().map(Fired::rank).collect();
        assert_eq!(ranks, [0, 3, 6]);
    }
}
