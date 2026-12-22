//! What a run found and what it cost, and what changed between two runs.

use serde_json::{json, Value};

use super::answer::Answer;
use super::places::Place;
use super::{field, fields, rows, text, Facts, Refused};

/// The most runs the list of the latest runs holds.
const MAX_LATEST: usize = 20;

/// The fields of a run that say which one it is and how it ended.
const OF_A_RUN: [&str; 9] = [
    "id",
    "name",
    "status",
    "started_ns",
    "duration_ns",
    "target_system",
    "target_technology",
    "target_environment",
    "deviations",
];

/// Which of the latest runs a caller asks for.
#[derive(Default)]
pub(crate) struct LatestRuns<'a> {
    pub(crate) outcome: Option<&'a str>,
    pub(crate) target: Option<&'a str>,
    pub(crate) environment: Option<&'a str>,
}

/// The latest runs, newest first, each with how it ended.
///
/// # Errors
///
/// Returns [`Refused`] when the outcome is not one of a run, or the source
/// gives no answer.
pub(crate) async fn latest_runs(
    facts: &Facts<'_>,
    asked: &LatestRuns<'_>,
) -> Result<Answer, Refused> {
    let query = [
        ("origin", Some("automated")),
        ("outcome", asked.outcome),
        ("target", asked.target),
    ];
    let body = facts.get(&["experiments"], &query).await?;
    let found: Vec<&Value> = rows(&body, "experiments")
        .iter()
        .filter(|run| {
            asked
                .environment
                .is_none_or(|env| text(run, "target_environment") == Some(env))
        })
        .collect();
    let cut = (found.len() > MAX_LATEST)
        .then(|| format!("runs: the newest {MAX_LATEST} of {}", found.len()));
    let latest: Vec<Value> = found
        .into_iter()
        .take(MAX_LATEST)
        .map(|run| {
            let mut row = fields(run, &OF_A_RUN);
            row["faults"] = field(run, "faults");
            row
        })
        .collect();
    let links: Vec<Place> = latest.iter().filter_map(link_to).collect();
    Ok(Answer::new(json!({ "runs": latest }))
        .with_links(links)
        .with_cut(cut))
}

/// A link to `run`.
fn link_to(run: &Value) -> Option<Place> {
    text(run, "id").map(|id| Place::Run(id.to_string()))
}

/// The run `id` with its evidence, as the source holds it.
async fn stored_run(facts: &Facts<'_>, id: &str) -> Result<Value, Refused> {
    facts
        .get(&["experiments", id], &[])
        .await
        .map_err(|refused| match refused {
            Refused::Request(said) if said == "experiment not found" => Refused::Request(
                "no run with this id that you may see; tumult_manual_get reads a manual record"
                    .to_string(),
            ),
            other => other,
        })
}

/// What `stored`, a run with its evidence, found: how it ended, its steady
/// state, its recovery, its objectives, what it cost each SLO, its load and
/// the steps that did not succeed.
fn findings(stored: &Value) -> Value {
    let evidence = &stored["evidence"];
    let steps = rows(evidence, "steps");
    let failed: Vec<Value> = steps
        .iter()
        .filter(|step| text(step, "status") != Some("succeeded"))
        .map(|step| {
            fields(
                step,
                &[
                    "phase",
                    "name",
                    "activity_type",
                    "status",
                    "error",
                    "output",
                ],
            )
        })
        .collect();
    let mut load = field(evidence, "load");
    if let Some(load) = load.as_object_mut() {
        load.remove("windows");
    }
    json!({
        "run": fields(&stored["experiment"], &OF_A_RUN),
        "kind": field(evidence, "kind"),
        "has_a_journal": !evidence.is_null(),
        "hypothesis": field(evidence, "hypothesis"),
        "recovery": field(evidence, "recovery"),
        "objectives": rows(evidence, "objectives"),
        "slo_costs": rows(evidence, "slos"),
        "load": load,
        "steps": steps.len(),
        "steps_not_succeeded": failed,
    })
}

/// What the run `id` found and what it cost.
///
/// # Errors
///
/// Returns [`Refused`] when the caller sees no such run, or the source
/// gives no answer.
pub(crate) async fn run_findings(facts: &Facts<'_>, id: &str) -> Result<Answer, Refused> {
    let stored = stored_run(facts, id).await?;
    Ok(Answer::new(findings(&stored)).with_links([Place::Run(id.to_string())]))
}

/// What changed from the run `before` to the run `after`.
///
/// # Errors
///
/// Returns [`Refused`] when the caller does not see both runs, or the
/// source gives no answer.
pub(crate) async fn compare(
    facts: &Facts<'_>,
    before: &str,
    after: &str,
) -> Result<Answer, Refused> {
    let first = stored_run(facts, before).await?;
    let second = stored_run(facts, after).await?;
    Ok(Answer::new(comparison(&first, &second))
        .with_links([before, after].map(|id| Place::Run(id.to_string()))))
}

/// The two runs, whether they are of one experiment on one target, and each
/// value that differs.
fn comparison(before: &Value, after: &Value) -> Value {
    let of = |key: &str| {
        let value = |run: &Value| field(&run["experiment"], key);
        value(before) == value(after)
    };
    json!({
        "before": fields(&before["experiment"], &OF_A_RUN),
        "after": fields(&after["experiment"], &OF_A_RUN),
        "same_experiment": of("name"),
        "same_target": of("target_system") && of("target_environment"),
        "changes": changes(before, after),
    })
}

/// Each value that differs between two runs.
fn changes(before: &Value, after: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    differ(
        "run",
        &before["experiment"],
        &after["experiment"],
        &["status", "duration_ns", "deviations"],
        &mut out,
    );
    let (first, second) = (&before["evidence"], &after["evidence"]);
    differ(
        "hypothesis",
        &first["hypothesis"],
        &second["hypothesis"],
        &["before_met", "after_met"],
        &mut out,
    );
    differ(
        "recovery",
        &first["recovery"],
        &second["recovery"],
        &[
            "impact_observed",
            "rto_target_s",
            "rto_measured_s",
            "rpo_target_s",
            "rpo_measured_s",
        ],
        &mut out,
    );
    differ(
        "load",
        &first["load"],
        &second["load"],
        &[
            "throughput_rps",
            "latency_p50_ms",
            "latency_p95_ms",
            "latency_p99_ms",
            "error_rate",
            "thresholds_met",
        ],
        &mut out,
    );
    let lists: [(&str, &str, &[&str], &[&str]); 3] = [
        (
            "objective",
            "objectives",
            &["nfr_id"],
            &["state", "threshold", "observed", "margin", "recovered"],
        ),
        (
            "slo",
            "slos",
            &["slo_id"],
            &[
                "bad_events",
                "budget_burned",
                "downtime_seen_s",
                "band_at_start",
            ],
        ),
        ("step", "steps", &["phase", "name"], &["status"]),
    ];
    for (what, list, names, keys) in lists {
        differ_by_name(
            what,
            [rows(first, list), rows(second, list)],
            names,
            keys,
            &mut out,
        );
    }
    out
}

/// Add each of `keys` whose value differs from `before` to `after`.
fn differ(what: &str, before: &Value, after: &Value, keys: &[&str], out: &mut Vec<Value>) {
    for key in keys {
        let (first, second) = (field(before, key), field(after, key));
        if first != second {
            out.push(json!({
                "what": format!("{what}.{key}"), "before": first, "after": second,
            }));
        }
    }
}

/// [`differ`] for the rows of two lists that have the same names. A row
/// that only one list has differs from `null`.
fn differ_by_name(
    what: &str,
    [before, after]: [&[Value]; 2],
    name_keys: &[&str],
    keys: &[&str],
    out: &mut Vec<Value>,
) {
    let name_of = |row: &Value| -> String {
        let names: Vec<&str> = name_keys
            .iter()
            .filter_map(|name| text(row, name))
            .collect();
        names.join("/")
    };
    let find = |list: &[Value], name: &str| -> Value {
        list.iter()
            .find(|row| name_of(row) == name)
            .cloned()
            .unwrap_or(Value::Null)
    };
    let mut seen = std::collections::BTreeSet::new();
    for row in before.iter().chain(after) {
        let name = name_of(row);
        if !seen.insert(name.clone()) {
            continue;
        }
        let what = format!("{what} {name}");
        differ(&what, &find(before, &name), &find(after, &name), keys, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_run(status: &str, rto_s: f64, burned: Option<f64>, step: &str) -> Value {
        let slos: Vec<Value> = burned
            .map(|burned| json!({ "slo_id": "orders", "budget_burned": burned }))
            .into_iter()
            .collect();
        json!({
            "experiment": {
                "id": "x", "name": "Restart the database", "status": status,
                "target_system": "db", "target_environment": "prod",
            },
            "evidence": {
                "recovery": { "rto_measured_s": rto_s },
                "objectives": [{ "nfr_id": "rto", "state": "met", "observed": rto_s }],
                "slos": slos,
                "steps": [
                    { "phase": "method", "name": "restart", "status": step, "error": "gone" },
                    { "phase": "rollbacks", "name": "restart", "status": "succeeded" },
                ],
                "load": { "tool": "k6", "error_rate": 0.0, "windows": [1, 2] },
            },
        })
    }

    #[test]
    fn only_what_differs_between_two_runs_is_told() {
        let before = a_run("completed", 4.0, None, "succeeded");
        let after = a_run("deviated", 9.0, Some(0.25), "failed");

        let compared = comparison(&before, &after);

        assert_eq!(
            compared["changes"],
            json!([
                { "what": "run.status", "before": "completed", "after": "deviated" },
                { "what": "recovery.rto_measured_s", "before": 4.0, "after": 9.0 },
                { "what": "objective rto.observed", "before": 4.0, "after": 9.0 },
                { "what": "slo orders.budget_burned", "before": null, "after": 0.25 },
                { "what": "step method/restart.status", "before": "succeeded", "after": "failed" },
            ])
        );
        assert_eq!(compared["same_experiment"], true);
        assert_eq!(compared["same_target"], true);
        assert_eq!(changes(&before, &before), Vec::<Value>::new());
    }

    #[test]
    fn two_runs_on_other_targets_say_so() {
        let before = a_run("completed", 4.0, None, "succeeded");
        for (key, other) in [("target_system", "cache"), ("target_environment", "qa")] {
            let mut after = before.clone();
            after["experiment"][key] = json!(other);
            assert_eq!(comparison(&before, &after)["same_target"], false, "{key}");
        }
    }

    #[test]
    fn the_findings_name_the_steps_that_did_not_succeed_and_leave_the_windows_out() {
        let found = findings(&a_run("deviated", 9.0, Some(0.25), "failed"));
        assert_eq!(found["steps"], 2);
        assert_eq!(found["steps_not_succeeded"].as_array().unwrap().len(), 1);
        assert_eq!(found["steps_not_succeeded"][0]["error"], "gone");
        assert_eq!(found["load"], json!({ "tool": "k6", "error_rate": 0.0 }));
        assert_eq!(found["slo_costs"][0]["budget_burned"], 0.25);
        assert_eq!(found["has_a_journal"], true);
        let bare = findings(&json!({ "experiment": { "id": "x" }, "evidence": null }));
        assert_eq!(bare["has_a_journal"], false);
        assert_eq!(bare["steps"], 0);
    }
}
