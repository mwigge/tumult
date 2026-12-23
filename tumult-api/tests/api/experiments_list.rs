//! The answer of `GET /api/experiments` for a fixed set of requests, on a
//! real lake. Every filter, the order of the rows, the limit and the scope
//! of a user are read over HTTP, and the answers are kept in
//! `tests/golden/experiments-list.json`. A change to how the list builds
//! its statement must keep every answer as it is.

use std::path::Path;

use crate::common::*;
use serde_json::{json, Value};
use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget};
use tumult_lake::{LogRow, SpanRow};

/// The root span of the run `id` named `name`, on `target` in `env`,
/// started `age_s` seconds before `now`.
fn root(id: &str, name: &str, target: &str, env: &str, now: i64, age_s: i64) -> SpanRow {
    SpanRow {
        ts_ns: now - age_s * NS,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}-root"),
        parent_span_id: None,
        span_name: "resilience.experiment".into(),
        span_kind: "Internal".into(),
        duration_ns: 5 * NS,
        status_code: "Unset".into(),
        status_message: String::new(),
        service_name: "tumult".into(),
        service_version: None,
        experiment_id: Some(id.into()),
        experiment_name: Some(name.into()),
        outcome_status: None,
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: Some(target.into()),
        target_technology: Some("postgresql".into()),
        target_environment: Some(env.into()),
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: vec![],
        resource_attrs: vec![],
        events: "[]".into(),
    }
}

/// An action of the run `id` that injected `fault`, one second after its
/// root. It carries no experiment id: it reaches the run by its trace.
fn action(id: &str, fault: &str, now: i64, age_s: i64) -> SpanRow {
    SpanRow {
        ts_ns: now - (age_s - 1) * NS,
        span_id: format!("span-{id}-action"),
        parent_span_id: Some(format!("span-{id}-root")),
        span_name: "resilience.action".into(),
        experiment_id: None,
        experiment_name: None,
        target_system: None,
        target_technology: None,
        target_environment: None,
        fault_type: Some(fault.into()),
        ..root(id, "", "", "", now, age_s)
    }
}

/// The completion log of the run `id`, which ended with `status`.
fn completed(id: &str, status: &str, now: i64, age_s: i64) -> LogRow {
    LogRow {
        ts_ns: now - (age_s - 5) * NS,
        severity_text: "INFO".into(),
        body: "experiment.completed".into(),
        trace_id: Some(format!("trace-{id}")),
        service_name: "tumult".into(),
        log_attrs: vec![
            ("experiment_id".to_string(), id.to_string()),
            ("status".to_string(), status.to_string()),
            ("duration_ms".to_string(), "4200".to_string()),
            ("deviations".to_string(), "0".to_string()),
        ],
        ..LogRow::default()
    }
}

/// A manual record `id`, in the review state `status`.
pub(crate) fn manual_sql(
    id: &str,
    name: &str,
    env: &str,
    status: &str,
    executed_ns: i64,
) -> String {
    format!(
        "INSERT INTO manual_experiments (id, experiment_name, exercise_type, \
         executed_at_ns, hypothesis, method, outcome_status, target_system, \
         target_environment, duration_s, entered_by, entered_at_ns, attestation, \
         status, content_hash) VALUES ('{id}', '{name}', 'drill', {executed_ns}, \
         'h', 'm', 'passed', 'database', '{env}', 90.5, 'alice', {executed_ns}, 'a', \
         '{status}', '')"
    )
}

/// A server whose lake holds only the runs of this file, stored at times
/// counted back from `now`: traced runs in `demo` and `prod`, a run stored
/// only as a journal in `staging`, and manual records.
async fn server(now: i64) -> TestServer {
    let srv = spawn_server().await;
    let spans = vec![
        root("exp-pass", "pg-failover", "database", "demo", now, 1_800),
        action("exp-pass", "injection", now, 1_800),
        root("exp-fail", "cache-stampede", "cache", "demo", now, 600),
        action("exp-fail", "network", now, 600),
        root("exp-prod", "pg-failover", "database", "prod", now, 3_000),
        root("exp-old", "dns-outage", "dns", "prod", now, 3 * 86_400),
        root("exp-odd", "o'neil_50%", "o'hare", "demo", now, 120),
        action("exp-odd", "injection", now, 120),
    ];
    let logs = vec![
        completed("exp-pass", "Completed", now, 1_800),
        completed("exp-fail", "Deviated", now, 600),
        completed("exp-old", "completed", now, 3 * 86_400),
        completed("exp-odd", "failed", now, 120),
    ];
    let mut journal =
        tumult_lake::duckdb_store::sample_journal("cli-1", ExperimentStatus::Deviated);
    journal.experiment_title = "payments-replica-loss".into();
    journal.started_at_ns = now - 900 * NS;
    journal.ended_at_ns = journal.started_at_ns + 30 * NS;
    journal.duration_ms = 30_000;
    let definition = Experiment {
        title: "payments-replica-loss".into(),
        target: Some(ExperimentTarget {
            system: "payments-api".into(),
            technology: Some("postgresql".into()),
            environment: Some("staging".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    };
    let manual = [
        manual_sql(
            "m-1",
            "restore-drill",
            "prod",
            "submitted",
            now - 7_200 * NS,
        ),
        manual_sql(
            "m-2",
            "pg-failover",
            "demo",
            "verified",
            now - 4 * 86_400 * NS,
        ),
        manual_sql("m-draft", "pg-draft", "demo", "draft", now - 60 * NS),
    ];
    exec_write(&srv, move |w| {
        for table in ["spans", "logs"] {
            w.execute(&format!("DELETE FROM {table}"), ())
                .map_err(|e| e.to_string())?;
        }
        w.insert_spans(&spans).map_err(|e| e.to_string())?;
        w.insert_logs(&logs).map_err(|e| e.to_string())?;
        w.ingest_journal(&journal, Some(&definition))
            .map_err(|e| e.to_string())?;
        for sql in &manual {
            w.execute(sql, ()).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
    srv
}

/// The requests every answer is kept for. Each filter alone, in any case
/// where the list reads it so, then together, and the requests it refuses.
const REQUESTS: [&str; 25] = [
    "",
    "range=24h",
    "range=7d",
    "outcome=completed",
    "outcome=DEVIATED",
    "outcome=incomplete",
    "target=database",
    "target=o'hare",
    "fault=injection",
    "q=PG",
    "q=50%25",
    "q=o'neil_",
    "q=EXP-ODD",
    "q=m-1",
    "name=pg-failover",
    "origin=automated",
    "origin=manual",
    "origin=manual&range=24h&target=database",
    "range=24h&target=database&q=fail",
    "range=1y",
    "outcome=bogus",
    "origin=robot",
    "name=",
    "q=pg&origin=manual",
    "origin=manual&outcome=completed",
];

/// The requests a user scoped to `prod` makes.
const SCOPED_REQUESTS: [&str; 4] = ["", "origin=manual", "q=pg", "range=24h&origin=automated"];

/// `body` with the start of each row as its age at `now`, so the kept text
/// does not move with the clock.
fn aged(mut body: Value, now: i64) -> Value {
    let Some(rows) = body["experiments"].as_array_mut() else {
        return body;
    };
    for row in rows {
        let started = row["started_ns"].as_i64().expect("a start");
        row["started_ns"] = json!(format!("now - {} ns", now - started));
    }
    body
}

#[tokio::test]
async fn every_kept_request_of_the_experiments_list_gets_its_kept_answer() {
    let now = now_ns();
    let srv = server(now).await;
    let every_env = add_scoped_token(&srv, "viewer", "viewer", &[]).await;
    let prod = add_scoped_token(&srv, "prod-viewer", "viewer", &["prod"]).await;

    let mut answers = Vec::new();
    for query in REQUESTS {
        let path = format!("/api/experiments?{query}");
        let (status, body) = get_auth(&srv.base, &path, &every_env).await;
        answers.push(json!({"request": query, "status": status, "body": aged(body, now)}));
    }
    for query in SCOPED_REQUESTS {
        let path = format!("/api/experiments?{query}");
        let (status, body) = get_auth(&srv.base, &path, &prod).await;
        answers.push(json!({
            "request": query,
            "scopes": ["prod"],
            "status": status,
            "body": aged(body, now),
        }));
    }

    let text = serde_json::to_string_pretty(&answers).unwrap() + "\n";
    let kept = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/experiments-list.json");
    tumult_test_utils::assert_kept(&kept, &text);
}

#[tokio::test]
async fn the_list_holds_the_newest_500_runs_newest_first() {
    let now = now_ns();
    let srv = spawn_server().await;
    let spans: Vec<SpanRow> = (1..=501)
        .map(|age| root(&format!("run-{age:03}"), "many", "db", "demo", now, age))
        .collect();
    exec_write(&srv, move |w| {
        w.execute("DELETE FROM spans", ())
            .map_err(|e| e.to_string())?;
        w.insert_spans(&spans).map_err(|e| e.to_string())
    })
    .await;

    for query in ["", "origin=automated"] {
        let (status, body) = get(&srv.base, &format!("/api/experiments?{query}")).await;
        assert_eq!(status, 200, "{body}");
        let ids: Vec<&str> = body["experiments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect();
        assert_eq!(body["count"], 500, "{query}");
        assert_eq!(ids.first(), Some(&"run-001"), "{query}");
        assert_eq!(ids.last(), Some(&"run-500"), "{query}");
    }
}

/// The environment is a filter of the statement, so it holds before the
/// limit, and it opens nothing to a user of another one.
#[tokio::test]
async fn the_runs_of_one_environment_are_found_behind_500_newer_ones_of_another() {
    let now = now_ns();
    let srv = spawn_server().await;
    let mut spans: Vec<SpanRow> = (1..=500)
        .map(|age| root(&format!("run-{age:03}"), "many", "db", "prod", now, age))
        .collect();
    spans.push(root("behind", "one", "db", "staging", now, 900));
    exec_write(&srv, move |w| {
        w.execute("DELETE FROM spans", ())
            .map_err(|e| e.to_string())?;
        w.insert_spans(&spans).map_err(|e| e.to_string())
    })
    .await;
    let every = add_scoped_token(&srv, "viewer", "viewer", &[]).await;
    let prod = add_scoped_token(&srv, "prod-viewer", "viewer", &["prod"]).await;
    let list = "/api/experiments?origin=automated";

    let (status, body) = get_auth(&srv.base, &format!("{list}&env=staging"), &every).await;
    assert_eq!((status, &body["count"]), (200, &json!(1)), "{body}");
    assert_eq!(body["experiments"][0]["id"], "behind");
    let (status, body) = get_auth(&srv.base, &format!("{list}&env=prod"), &prod).await;
    assert_eq!((status, &body["count"]), (200, &json!(500)));
    for hidden in ["staging", "never-heard-of"] {
        let path = format!("{list}&env={hidden}");
        let (status, body) = get_auth(&srv.base, &path, &prod).await;
        let said = format!("environment {hidden} is outside the principal's scopes");
        assert_eq!((status, &body["error"]), (403, &json!(said)));
    }
}
