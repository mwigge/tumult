//! The tests of an SLO: `GET /api/slos/{id}/runs` lists the runs that named
//! it, newest first, with what each cost it and the band of its test advice
//! at the start of the run. `GET /api/experiments?slo=` keeps the runs that
//! named it. A caller with environment scopes sees only the runs of its
//! environments, and only the SLOs of its environments.

use serde_json::{json, Value};
use tumult_core::slo::{SloImpact, TestAdvice, TestBand};
use tumult_core::types::{ExperimentStatus, ExperimentTarget, Journal};

use crate::common::*;
use crate::experiments_list::manual_sql;

/// An availability SLO of the orders service, of `id` in `environment`.
fn slo(id: &str, environment: &str) -> Value {
    json!({
        "id": id,
        "name": "Orders answer",
        "service": "orders-api",
        "environment": environment,
        "sli": {"kind": "availability", "source": "spans"},
        "objective": {"target": 0.99, "window_days": 28},
    })
}

/// What a run cost the SLO `slo`: `bad` bad events of 100, the share
/// `burned` of its budget, and the band of its advice at the start.
fn cost(slo: &str, bad: u64, burned: Option<f64>, band: Option<TestBand>) -> SloImpact {
    SloImpact {
        slo_id: slo.into(),
        objectives: vec!["orders-up".into()],
        target: 0.99,
        window_days: 28,
        probes: vec!["orders".into()],
        valid_events: 100,
        bad_events: bad,
        burn_rate: Some(1.0),
        budget_burned: burned,
        downtime_seen_s: Some(0.0),
        recovered: None,
        rts: None,
        advice_at_start: band.map(|band| TestAdvice {
            band,
            reason: "the reason of the band".into(),
            budget_left: 0.6,
            burn_rate: 0.5,
        }),
    }
}

/// A run `id` of the experiment `title` in `environment`, that started
/// `age_s` seconds ago, ended with `status` and did `impacts`.
fn run(
    id: &str,
    title: &str,
    environment: &str,
    status: ExperimentStatus,
    age_s: i64,
    impacts: Vec<SloImpact>,
) -> Journal {
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
    journal.experiment_title = title.into();
    journal.started_at_ns = now_ns() - age_s * NS;
    journal.ended_at_ns = journal.started_at_ns + 30 * NS;
    journal.target = Some(ExperimentTarget {
        system: "orders-api".into(),
        technology: None,
        environment: Some(environment.into()),
        criticality: None,
        namespace: None,
        version: None,
    });
    journal.slo_impacts = impacts;
    journal
}

async fn store(srv: &TestServer, journals: Vec<Journal>) {
    exec_write(srv, move |w| {
        for journal in &journals {
            w.ingest_journal(journal, None).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
}

async fn save(srv: &TestServer, token: &str, body: Value) {
    let (status, saved) = post_auth(&srv.base, "/api/slos", token, body).await;
    assert_eq!(status, 201, "{saved}");
}

/// The tests of the SLO `id` that `token` reads, with the query `query`.
async fn tests_of(srv: &TestServer, id: &str, query: &str, token: &str) -> Vec<Value> {
    let (status, body) = get_auth(&srv.base, &format!("/api/slos/{id}/runs{query}"), token).await;
    assert_eq!(status, 200, "{body}");
    body["runs"].as_array().unwrap().clone()
}

/// The value of `key` of each row of `rows`.
fn column(rows: &[Value], key: &str) -> Vec<Value> {
    rows.iter().map(|row| row[key].clone()).collect()
}

/// Three runs that named `orders-availability`, a run that named another
/// SLO and a run that named none, all in `prod`.
fn orders_runs() -> Vec<Journal> {
    let orders = "orders-availability";
    vec![
        run(
            "run-old",
            "Orders survive a restart",
            "prod",
            ExperimentStatus::Completed,
            3_600,
            vec![cost(orders, 1, Some(0.01), Some(TestBand::Room))],
        ),
        run(
            "run-mid",
            "Orders go down",
            "prod",
            ExperimentStatus::Deviated,
            1_800,
            vec![
                cost("payments-availability", 9, Some(0.5), None),
                cost(orders, 12, Some(0.25), Some(TestBand::Care)),
            ],
        ),
        run(
            "run-new",
            "Orders go down",
            "prod",
            ExperimentStatus::Aborted,
            600,
            vec![cost(orders, 0, None, None)],
        ),
        run(
            "run-other",
            "Payments go down",
            "prod",
            ExperimentStatus::Completed,
            300,
            vec![cost("payments-availability", 3, Some(0.1), None)],
        ),
        run(
            "run-none",
            "Orders go down",
            "prod",
            ExperimentStatus::Completed,
            60,
            vec![],
        ),
    ]
}

#[tokio::test]
async fn the_tests_of_an_slo_are_the_runs_that_named_it_newest_first_with_what_each_cost() {
    let srv = spawn_server().await;
    let viewer = add_scoped_token(&srv, "vic", "viewer", &[]).await;
    let admin = add_scoped_token(&srv, "root", "admin", &[]).await;
    save(&srv, &admin, slo("orders-availability", "prod")).await;
    let journals = orders_runs();
    let started: Vec<i64> = journals.iter().map(|j| j.started_at_ns).collect();
    store(&srv, journals).await;

    let runs = tests_of(&srv, "orders-availability", "", &viewer).await;

    assert_eq!(
        runs,
        vec![
            json!({
                "run_id": "run-new",
                "experiment": "Orders go down",
                "started_at_ns": started[2],
                "status": "aborted",
                "verdict": "no_evidence",
                "band_at_start": null,
                "budget_burned": null,
                "bad_events": 0,
            }),
            json!({
                "run_id": "run-mid",
                "experiment": "Orders go down",
                "started_at_ns": started[1],
                "status": "deviated",
                "verdict": "fail",
                "band_at_start": "care",
                "budget_burned": 0.25,
                "bad_events": 12,
            }),
            json!({
                "run_id": "run-old",
                "experiment": "Orders survive a restart",
                "started_at_ns": started[0],
                "status": "completed",
                "verdict": "pass",
                "band_at_start": "room",
                "budget_burned": 0.01,
                "bad_events": 1,
            }),
        ]
    );
}

#[tokio::test]
async fn the_limit_keeps_the_newest_tests_of_an_slo() {
    let srv = spawn_server().await;
    let admin = add_scoped_token(&srv, "root", "admin", &[]).await;
    save(&srv, &admin, slo("orders-availability", "prod")).await;
    store(&srv, orders_runs()).await;

    let runs = tests_of(&srv, "orders-availability", "?limit=2", &admin).await;

    assert_eq!(
        column(&runs, "run_id"),
        [json!("run-new"), json!("run-mid")]
    );
}

#[tokio::test]
async fn a_learner_in_the_lab_sees_only_the_lab_runs_of_a_lab_slo() {
    let srv = spawn_server().await;
    let admin = add_scoped_token(&srv, "root", "admin", &[]).await;
    let learner = add_scoped_token(&srv, "learner", "operator", &["lab"]).await;
    save(&srv, &admin, slo("lab-orders", "lab")).await;
    save(&srv, &admin, slo("orders-availability", "prod")).await;
    let named = |slo: &str| vec![cost(slo, 2, Some(0.02), Some(TestBand::Room))];
    store(
        &srv,
        vec![
            run(
                "lab-run",
                "Lab orders go down",
                "lab",
                ExperimentStatus::Completed,
                900,
                named("lab-orders"),
            ),
            run(
                "prod-run",
                "Orders go down",
                "prod",
                ExperimentStatus::Completed,
                600,
                named("lab-orders"),
            ),
            run(
                "prod-orders",
                "Orders go down",
                "prod",
                ExperimentStatus::Completed,
                300,
                named("orders-availability"),
            ),
        ],
    )
    .await;

    let seen = tests_of(&srv, "lab-orders", "", &learner).await;
    let every = tests_of(&srv, "lab-orders", "", &admin).await;
    let (status, outside) =
        get_auth(&srv.base, "/api/slos/orders-availability/runs", &learner).await;

    assert_eq!(column(&seen, "run_id"), [json!("lab-run")]);
    assert_eq!(
        column(&every, "run_id"),
        [json!("prod-run"), json!("lab-run")]
    );
    assert_eq!(
        status, 404,
        "an SLO outside the scopes does not exist: {outside}"
    );
    assert_eq!(outside["error"], "no SLO orders-availability");
}

#[tokio::test]
async fn an_slo_the_lake_does_not_keep_has_no_tests() {
    let srv = spawn_server().await;
    let viewer = add_scoped_token(&srv, "vic", "viewer", &[]).await;
    store(&srv, orders_runs()).await;

    let (status, body) = get_auth(&srv.base, "/api/slos/orders-availability/runs", &viewer).await;

    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"], "no SLO orders-availability");
}

#[tokio::test]
async fn the_experiments_list_keeps_the_runs_that_named_an_slo() {
    let srv = spawn_server().await;
    let viewer = add_scoped_token(&srv, "vic", "viewer", &[]).await;
    let prod = add_scoped_token(&srv, "pat", "viewer", &["prod"]).await;
    let mut journals = orders_runs();
    journals.push(run(
        "run-staging",
        "Orders go down",
        "staging",
        ExperimentStatus::Completed,
        120,
        vec![cost("orders-availability", 0, Some(0.0), None)],
    ));
    store(&srv, journals).await;
    // A manual record names no SLO.
    let record = manual_sql("m-orders", "Orders go down", "prod", "verified", now_ns());
    exec_write(&srv, move |w| {
        w.execute(&record, ()).map(drop).map_err(|e| e.to_string())
    })
    .await;
    let path = "/api/experiments?slo=orders-availability&range=30d";

    let (status, every) = get_auth(&srv.base, path, &viewer).await;
    let (_, scoped) = get_auth(&srv.base, path, &prod).await;

    assert_eq!(status, 200, "{every}");
    let ids = |body: &Value| column(body["experiments"].as_array().unwrap(), "id");
    assert_eq!(
        ids(&every),
        [
            json!("run-staging"),
            json!("run-new"),
            json!("run-mid"),
            json!("run-old"),
        ]
    );
    assert_eq!(
        ids(&scoped),
        [json!("run-new"), json!("run-mid"), json!("run-old")]
    );
}
