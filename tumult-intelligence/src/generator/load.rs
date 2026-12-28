//! A load candidate: the busiest minute the telemetry shows of a service,
//! as a load profile that a run can repeat. No model takes part: the number
//! of users comes from the requests of that minute and how long they took.

use std::collections::{BTreeMap, HashMap};

use tumult_core::types::{
    ActivityType, Experiment, Hypothesis, LoadConfig, LoadProfile, LoadTool, NfrCriticality,
    NfrKind, NfrObjective, NfrOperator, Provider, TestKind, MAX_LOAD_RPS,
};
use tumult_plugin::discovery::DiscoveryReport;

use super::draft::{
    activity, declared, guard, names_this_machine, passes_every_check, probe_step, Draft,
    SetArgument, Step, ANOTHER_VALUE, GUARD_BREACHES, SET_BY_THE_CALLER,
};
use super::fit::{FitTable, MaySet, Property};
use super::knowledge::Peak;
use super::refusal::Refusal;
use super::summary;
use super::target::Target;

/// The function a load candidate names: no plugin has it, the runner starts
/// the load tool itself.
pub(crate) const LOAD: &str = "load::oha";

/// The seconds a load lasts when no one sets it, and the range a caller may
/// set.
const DURATION_S: i64 = 120;
const MIN_DURATION_S: i64 = 60;
const MAX_DURATION_S: i64 = 600;

/// The seconds in which the load rises to its users.
const RAMP_UP_S: i64 = 30;

/// The most users of a draft: a load is no attack on the service.
const MAX_USERS: i64 = 200;

/// The requests a second of `peak`.
fn a_second(peak: &Peak) -> f64 {
    #[allow(clippy::cast_precision_loss)] // a count of one minute
    let requests = peak.requests as f64;
    requests / 60.0
}

/// The most requests a second of the load: the rate of `peak`, whatever the
/// address answers. A user asks again as soon as it has its answer, so
/// without it a fast address would get many times the traffic of the minute.
fn rate(peak: &Peak) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped
    let rate = a_second(peak).ceil().clamp(1.0, f64::from(MAX_LOAD_RPS)) as u32;
    rate
}

/// The most errors of the load, as a share of its requests.
const ERRORS: f64 = 0.01;

/// The longest answer of 95 of 100 requests: twice that of the minute.
fn slowest_ms(peak: &Peak) -> f64 {
    (2.0 * peak.p95_ms).ceil().max(1.0)
}

/// How many users give about the requests of `peak`: the requests a second
/// times the seconds of one answer, on average. At least one, at most
/// [`MAX_USERS`].
fn users(peak: &Peak) -> i64 {
    let users = (a_second(peak) * peak.mean_ms / 1_000.0).ceil();
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let users = users.clamp(1.0, MAX_USERS as f64) as i64;
    users
}

/// What a caller may set of a load: how long it lasts.
pub(crate) fn may_set() -> Vec<MaySet> {
    vec![MaySet {
        name: "duration_s".to_string(),
        kind: "whole number",
        default: Some(DURATION_S.to_string()),
        min: Some(MIN_DURATION_S),
        max: Some(MAX_DURATION_S),
        means: "how long the load lasts, in seconds, with its rise".to_string(),
    }]
}

/// The seconds of the load: what a caller set, else the default.
fn duration(values: &BTreeMap<String, String>) -> Result<(i64, &'static str), Refusal> {
    if values.keys().any(|name| name != "duration_s") {
        return Err(Refusal::new(
            format!("values may set only duration_s of {LOAD}"),
            "Leave the others out",
        ));
    }
    let Some(asked) = values.get("duration_s") else {
        return Ok((DURATION_S, "a rule of the generator"));
    };
    asked
        .parse::<i64>()
        .ok()
        .filter(|seconds| (MIN_DURATION_S..=MAX_DURATION_S).contains(seconds))
        .map(|seconds| (seconds, SET_BY_THE_CALLER))
        .ok_or_else(|| {
            Refusal::new(
                format!(
                    "duration_s: it must be a whole number, {MIN_DURATION_S} to {MAX_DURATION_S}"
                ),
                ANOTHER_VALUE,
            )
        })
}

/// The draft of a load on `target` that repeats `peak`, or why there is
/// none.
///
/// # Errors
///
/// Returns the reason when the node names no environment or no address, when
/// a caller set something else than its duration, or when the draft fails a
/// check a run makes before its first step, the check of a load profile
/// among them.
pub(crate) fn draft(
    target: &Target,
    peak: &Peak,
    table: &FitTable,
    plugins: &DiscoveryReport,
    values: &BTreeMap<String, String>,
) -> Result<Draft, Refusal> {
    if let Some(reason) = target.uncarried() {
        return Err(reason);
    }
    let environment = target
        .environment
        .clone()
        .ok_or_else(|| super::draft::names_no_environment(target))?;
    let url = target.properties.get(&Property::Url).ok_or_else(|| {
        let left_out = target.left_out.get(&Property::Url).cloned();
        left_out.unwrap_or_else(|| {
            Refusal::new(
                format!(
                    "Tumult knows no address of {} to send a load to",
                    target.label
                ),
                "Name its url in a step of its experiment",
            )
        })
    })?;
    if names_this_machine(&url.value) {
        return Err(Refusal::new(
            format!(
                "{} is at {}, the machine that runs Tumult, so the load would go to that machine",
                target.label, url.value
            ),
            "Name the url of the target in its experiment",
        ));
    }
    let entry = table
        .entry("tumult-http", "check")
        .ok_or("the fit table has no probe for an address")?;
    let (check, probe) = probe_step(entry, target)?;
    let (seconds, set_by) = duration(values)?;
    let users = users(peak);
    let rate = rate(peak);
    let measured = format!(
        "the busiest minute of the telemetry, {} requests",
        peak.requests
    );
    let set = |name: &str, value: String, source: &str| SetArgument {
        name: name.to_string(),
        value,
        source: source.to_string(),
    };
    let mut arguments = vec![
        set("duration_s", seconds.to_string(), set_by),
        set(
            "ramp_up_s",
            RAMP_UP_S.to_string(),
            "a rule of the generator",
        ),
        set("max_rps", rate.to_string(), &measured),
        set("url", url.value.clone(), &url.source),
        set("vus", users.to_string(), &measured),
    ];
    arguments.sort();
    let hold = Provider::Native {
        plugin: "tumult-hold".to_string(),
        function: "hold".to_string(),
        arguments: HashMap::from([("seconds".to_string(), seconds.into())]),
    };
    let lasts_s = seconds_as_float(seconds);
    let summary = summary::of_a_load(&target.label, lasts_s, ERRORS * 100.0, slowest_ms(peak));
    let experiment = Experiment {
        title: summary.does.clone(),
        description: Some(format!(
            "{} answers its busiest minute again, in time and with few errors.",
            target.label
        )),
        tags: vec!["load".to_string(), "generated".to_string()],
        kind: TestKind::Performance,
        target: Some(declared(target, &environment)),
        nfr: objectives(peak),
        steady_state_hypothesis: Some(Hypothesis {
            title: format!("{} answers", target.label),
            probes: vec![check.clone()],
        }),
        guards: vec![guard(target, check, GUARD_BREACHES)],
        blast_radius: Some(format!(
            "One service, {}, in {environment}: at most {users} users for {} and at most \
             {rate} requests a second, all to {}. In the minute it repeats they went to every \
             address of the service. The load ends by itself.",
            target.label,
            summary::lasts(lasts_s),
            url.value
        )),
        method: vec![activity("hold-for-the-load", ActivityType::Probe, hold)],
        load: Some(LoadConfig {
            tool: LoadTool::Oha,
            script: url.value.clone().into(),
            vus: u32::try_from(users).ok(),
            duration_s: Some(lasts_s),
            thresholds: HashMap::new(),
            profile: Some(LoadProfile::Ramp {
                start_vus: 1,
                ramp_up_s: seconds_as_float(RAMP_UP_S),
            }),
            max_rps: Some(rate),
        }),
        ..Default::default()
    };
    passes_every_check(&experiment, plugins)?;
    Ok(Draft {
        experiment,
        fault: Step {
            function: LOAD.to_string(),
            arguments,
        },
        probe,
        rollback: None,
        summary,
    })
}

/// `seconds` as the definition holds them.
fn seconds_as_float(seconds: i64) -> f64 {
    #[allow(clippy::cast_precision_loss)] // at most some minutes
    let seconds = seconds as f64;
    seconds
}

/// What the load holds the service to: few errors, and answers that take at
/// most twice as long as in the minute it repeats.
fn objectives(peak: &Peak) -> Vec<NfrObjective> {
    let objective = |id: &str, kind, metric: &str, threshold: f64| NfrObjective {
        id: id.to_string(),
        kind,
        metric: metric.to_string(),
        operator: NfrOperator::Lte,
        threshold,
        window_s: None,
        criticality: NfrCriticality::Major,
        description: None,
        slo: None,
    };
    vec![
        objective(
            "few-errors",
            NfrKind::Availability,
            "load.error_rate",
            ERRORS,
        ),
        objective(
            "answers-in-time",
            NfrKind::Latency,
            "load.latency_p95_ms",
            slowest_ms(peak),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minute of `requests` that took `ms`, on average and in the end.
    fn peak(requests: i64, ms: f64) -> Peak {
        Peak {
            service: "cart".into(),
            requests,
            at_ns: 0,
            mean_ms: ms,
            p95_ms: ms,
            environment: Some("staging".into()),
        }
    }

    #[test]
    fn the_users_of_a_load_are_the_requests_a_second_times_the_time_of_an_answer() {
        for (requests, p95_ms, expected) in [
            (6_000, 50.0, 5),
            (6_000, 51.0, 6),
            (60, 1.0, 1),
            (60, 0.0, 1),
            (600_000, 1_000.0, MAX_USERS),
            (12_000, 1_000.0, 200),
            (11_940, 1_000.0, 199),
        ] {
            assert_eq!(
                users(&peak(requests, p95_ms)),
                expected,
                "{requests} {p95_ms}"
            );
        }
    }

    #[test]
    fn a_load_keeps_to_the_requests_a_second_of_the_minute() {
        for (requests, expected) in [(60, 1), (61, 2), (1_200, 20), (59, 1), (0, 1)] {
            assert_eq!(rate(&peak(requests, 1.0)), expected, "{requests}");
        }
        assert_eq!(rate(&peak(i64::MAX, 1.0)), MAX_LOAD_RPS);
    }

    #[test]
    fn a_caller_sets_only_how_long_the_load_lasts() {
        let set = |name: &str, value: &str| {
            duration(&BTreeMap::from([(name.to_string(), value.to_string())]))
        };
        assert_eq!(duration(&BTreeMap::new()).unwrap().0, DURATION_S);
        for value in ["60", "600"] {
            let (seconds, source) = set("duration_s", value).unwrap();
            assert_eq!(
                (seconds.to_string().as_str(), source),
                (value, SET_BY_THE_CALLER)
            );
        }
        for (name, value) in [
            ("duration_s", "59"),
            ("duration_s", "601"),
            ("duration_s", "1e2"),
            ("duration_s", ""),
            ("vus", "100"),
            ("url", "http://other"),
        ] {
            let refused = set(name, value).unwrap_err();
            assert!(refused.why.contains("duration_s"), "{refused}");
        }
    }

    #[test]
    fn a_load_expects_answers_in_twice_the_time_of_the_minute_it_repeats() {
        let limits: Vec<f64> = objectives(&peak(600, 12.2))
            .iter()
            .map(|o| o.threshold)
            .collect();
        assert_eq!(limits, [0.01, 25.0]);
        let least: Vec<f64> = objectives(&peak(600, 0.1))
            .iter()
            .map(|o| o.threshold)
            .collect();
        assert_eq!(least, [0.01, 1.0]);
    }
}
