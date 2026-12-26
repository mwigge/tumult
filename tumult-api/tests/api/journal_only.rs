//! A run that is in the lake only as a journal.
//!
//! A plain `tumult run` and a journal import leave no trace: the lake holds
//! the journal of the run and no span. Each test here empties the lake of
//! spans and logs, stores journals, and reads the runs back from the pages
//! that list runs.

use crate::common::*;
use serde_json::{json, Value};
use tumult_core::types::{Experiment, ExperimentStatus, ExperimentTarget, Journal};
use tumult_lake::{MetricSumRow, SpanRow};

const TITLE: &str = "payments-replica-loss";

/// The journal of a 30 second run that started `age_s` seconds ago.
fn journal(id: &str, status: ExperimentStatus, age_s: i64) -> Journal {
    journal_at(id, status, now_ns() - age_s * NS)
}

/// The journal of a 30 second run that started at `started_at_ns`.
fn journal_at(id: &str, status: ExperimentStatus, started_at_ns: i64) -> Journal {
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
    journal.experiment_title = TITLE.into();
    journal.started_at_ns = started_at_ns;
    journal.ended_at_ns = journal.started_at_ns + 30 * NS;
    journal.duration_ms = 30_000;
    journal
}

/// The definition of the run: it tests `payments-api` in `environment`.
fn definition(environment: Option<&str>) -> Experiment {
    Experiment {
        title: TITLE.into(),
        target: Some(ExperimentTarget {
            system: "payments-api".into(),
            technology: Some("postgresql".into()),
            environment: environment.map(Into::into),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    }
}

type StoredRun = (Journal, Option<Experiment>);

/// A run that completed ten minutes ago, with a definition that names
/// `environment`.
fn completed_run(id: &str, environment: Option<&str>) -> StoredRun {
    let stored = journal(id, ExperimentStatus::Completed, 600);
    (stored, Some(definition(environment)))
}

/// The value of the experiments card of an overview, and the runs its
/// sparkline and its chart of runs per day add up to.
fn overview_counts(body: &Value) -> (f64, f64, f64) {
    let card = body["kpis"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kpi| kpi["name"] == "experiments")
        .unwrap_or_else(|| panic!("no experiments card: {body}"));
    let total = |points: &Value| -> f64 {
        let points = points.as_array().unwrap();
        points
            .iter()
            .map(|point| point["v"].as_f64().unwrap())
            .sum()
    };
    (
        card["value"].as_f64().unwrap(),
        total(&card["spark"]),
        total(&body["experiments_per_day"]),
    )
}

async fn store(srv: &TestServer, runs: Vec<StoredRun>) {
    exec_write(srv, move |w| {
        for (journal, experiment) in &runs {
            w.ingest_journal(journal, experiment.as_ref())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
}

/// A server whose lake holds `runs` as journals, and no span and no log.
async fn server_with_only_journals(runs: Vec<StoredRun>) -> TestServer {
    let srv = spawn_server().await;
    exec_write(&srv, |w| {
        for table in ["spans", "logs"] {
            w.execute(&format!("DELETE FROM {table}"), ())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
    store(&srv, runs).await;
    srv
}

/// One deviated run in staging, stored with its definition.
async fn one_deviated_run() -> (TestServer, Journal) {
    let run = journal("cli-1", ExperimentStatus::Deviated, 600);
    let stored = vec![(run.clone(), Some(definition(Some("staging"))))];
    (server_with_only_journals(stored).await, run)
}

fn listed(body: &Value) -> Vec<String> {
    body["experiments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn the_experiments_list_shows_the_run_and_says_journal_only() {
    let (srv, run) = one_deviated_run().await;

    let (status, body) = get(&srv.base, "/api/experiments?range=24h").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(listed(&body), ["cli-1"], "{body}");
    let row = &body["experiments"][0];
    assert_eq!(row["journal_only"], true, "{row}");
    assert_eq!(row["name"], TITLE);
    assert_eq!(row["status"], "deviated");
    assert_eq!(row["origin"], "automated");
    assert_eq!(row["started_ns"], json!(run.started_at_ns));
    assert_eq!(row["duration_ns"], json!(30 * NS));
    assert_eq!(row["target_system"], "payments-api");
    assert_eq!(row["target_technology"], "postgresql");
    assert_eq!(row["target_environment"], "staging");
}

#[tokio::test]
async fn the_filters_of_the_list_find_the_run() {
    let (srv, _) = one_deviated_run().await;

    for (filter, found) in [
        ("outcome=deviated", true),
        ("outcome=completed", false),
        ("target=payments-api", true),
        ("target=ledger", false),
        ("name=payments-replica-loss", true),
        ("q=cli-", true),
        ("origin=automated", true),
        ("origin=manual", false),
    ] {
        let (status, body) = get(&srv.base, &format!("/api/experiments?{filter}")).await;
        assert_eq!(status, 200, "{filter}: {body}");
        assert_eq!(listed(&body).len(), usize::from(found), "{filter}: {body}");
    }
}

#[tokio::test]
async fn the_page_of_the_run_opens_without_a_trace() {
    let (srv, _) = one_deviated_run().await;

    let (status, body) = get(&srv.base, "/api/experiments/cli-1").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["experiment"]["journal_only"], true, "{body}");
    assert_eq!(body["experiment"]["status"], "deviated");
    assert_eq!(body["experiment"]["target_system"], "payments-api");
    assert_eq!(body["spans"], json!([]));
    assert_eq!(body["logs"], json!([]));
}

#[tokio::test]
async fn the_facets_name_the_outcome_the_experiment_and_the_target() {
    let (srv, _) = one_deviated_run().await;

    let (status, body) = get(&srv.base, "/api/dimensions").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["outcomes"], json!(["deviated"]));
    assert_eq!(body["experiments"], json!([TITLE]));
    assert_eq!(body["targets"], json!(["payments-api"]));
}

#[tokio::test]
async fn the_run_marks_its_time_on_the_charts() {
    let (srv, run) = one_deviated_run().await;
    let (from, to) = (run.started_at_ns - NS, run.ended_at_ns + NS);

    let path = format!("/api/experiments/windows?from={from}&to={to}");
    let (status, body) = get(&srv.base, &path).await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["count"], 1, "{body}");
    assert_eq!(body["runs"][0]["id"], "cli-1");
    assert_eq!(body["runs"][0]["outcome"], "deviated");
    assert_eq!(body["runs"][0]["end_ns"], json!(run.ended_at_ns));
}

#[tokio::test]
async fn the_scorecard_scores_the_experiment_by_its_latest_journal() {
    let earlier = journal("cli-0", ExperimentStatus::Completed, 7200);
    let latest = journal("cli-1", ExperimentStatus::Deviated, 600);
    let staging = || Some(definition(Some("staging")));
    let srv = server_with_only_journals(vec![(earlier, staging()), (latest, staging())]).await;

    let (status, body) = get(&srv.base, "/api/scores").await;

    assert_eq!(status, 200, "{body}");
    let scored = body["experiments"].as_array().unwrap();
    assert_eq!(scored.len(), 1, "{body}");
    assert_eq!(scored[0]["name"], TITLE);
    assert_eq!(scored[0]["journal_only"], true, "{body}");
    assert_eq!(scored[0]["evidence_id"], "cli-1");
    assert_eq!(scored[0]["last_outcome"], "deviated");
    assert_eq!(scored[0]["target"], "payments-api");
    assert_eq!(scored[0]["environment"], "staging");
    assert_eq!(scored[0]["runs"], 2);
    assert_eq!(scored[0]["state"], "failed");
    assert_eq!(scored[0]["score"], 50);
    assert_eq!(body["targets"][0]["target"], "payments-api");
}

#[tokio::test]
async fn the_star_map_counts_the_run_as_evidence_on_its_system() {
    let (srv, _) = one_deviated_run().await;

    let (status, body) = get(&srv.base, "/api/starmap").await;

    assert_eq!(status, 200, "{body}");
    let nodes = body["nodes"].as_array().unwrap();
    let system = nodes
        .iter()
        .find(|node| node["id"] == "sys:staging/payments-api")
        .unwrap_or_else(|| panic!("the system is on the map: {body}"));
    assert_eq!(system["evidence"]["runs"], 1, "{system}");
    assert_eq!(system["evidence"]["failed"], 1, "{system}");
    let tested = format!("sys:staging/payments-api|tested_by|def:name/{TITLE}");
    let edges = body["edges"].as_array().unwrap();
    assert!(
        edges.iter().any(|edge| edge["id"] == tested.as_str()),
        "{body}"
    );
}

#[tokio::test]
async fn a_journal_imported_without_its_definition_keeps_the_target_it_records() {
    let srv = server_with_only_journals(vec![]).await;
    let mut run = journal("api-1", ExperimentStatus::Completed, 600);
    run.target = definition(Some("staging")).target;

    let answer = reqwest::Client::new()
        .post(format!("{}/api/import/journal", srv.base))
        .json(&json!({ "journal": run }))
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status().as_u16(), 200);

    let (_, body) = get(&srv.base, "/api/experiments?range=24h").await;
    let row = &body["experiments"][0];
    assert_eq!(row["status"], "completed", "{body}");
    assert_eq!(row["target_system"], "payments-api", "{body}");
    assert_eq!(row["target_environment"], "staging", "{body}");
    let (_, map) = get(&srv.base, "/api/starmap").await;
    let system = map["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == "sys:staging/payments-api")
        .unwrap_or_else(|| panic!("the system is on the map: {map}"));
    assert_eq!(system["evidence"]["runs"], 1, "{system}");
}

#[tokio::test]
async fn the_overview_counts_the_run() {
    let (srv, _) = one_deviated_run().await;

    let (status, body) = get(&srv.base, "/api/overview?range=24h").await;

    assert_eq!(status, 200, "{body}");
    let kpis = body["kpis"].as_array().unwrap();
    let experiments = kpis
        .iter()
        .find(|kpi| kpi["name"] == "experiments")
        .expect("the experiments card");
    assert_eq!(experiments["value"], 1.0, "{experiments}");
    assert_eq!(body["targets"][0]["target"], "payments-api", "{body}");
    assert_eq!(body["targets"][0]["experiments"], 1, "{body}");
}

#[tokio::test]
async fn a_run_that_also_sent_its_trace_is_listed_once_and_not_journal_only() {
    let srv = spawn_server().await;
    let twice = journal("exp-pass", ExperimentStatus::Completed, 1800);
    store(&srv, vec![(twice, Some(definition(Some("staging"))))]).await;

    let (status, body) = get(&srv.base, "/api/experiments").await;

    assert_eq!(status, 200, "{body}");
    let rows = body["experiments"].as_array().unwrap();
    let of_the_run: Vec<&Value> = rows.iter().filter(|row| row["id"] == "exp-pass").collect();
    assert_eq!(of_the_run.len(), 1, "{body}");
    assert_eq!(of_the_run[0]["name"], "pg-failover");
    assert!(
        rows.iter().all(|row| row["journal_only"] == false),
        "{body}"
    );
}

#[tokio::test]
async fn a_scoped_reader_sees_only_the_journals_of_its_environments() {
    let nowhere = (journal("bare", ExperimentStatus::Completed, 600), None);
    let runs = vec![
        completed_run("in-staging", Some("staging")),
        completed_run("in-prod", Some("prod")),
        completed_run("no-environment", None),
        nowhere,
    ];
    let srv = server_with_only_journals(runs).await;
    let token = add_scoped_token(&srv, "staging-viewer", "viewer", &["staging"]).await;

    let (status, body) = get_auth(&srv.base, "/api/experiments", &token).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(listed(&body), ["in-staging"], "{body}");

    let (status, _) = get_auth(&srv.base, "/api/experiments/in-staging", &token).await;
    assert_eq!(status, 200);
    for hidden in ["in-prod", "no-environment", "bare"] {
        let path = format!("/api/experiments/{hidden}");
        let (status, body) = get_auth(&srv.base, &path, &token).await;
        assert_eq!(status, 404, "{hidden}: {body}");
    }

    let (status, body) = get_auth(&srv.base, "/api/dimensions", &token).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["experiments"], json!([TITLE]));
    assert_eq!(body["targets"], json!(["payments-api"]));
}

/// A run of the daemon whose plan names no environment, and whose trace
/// never arrived: a reader of the environment it was asked for in sees it
/// where they see it in the list of runs, and no other reader does.
#[tokio::test]
async fn a_run_of_the_daemon_shows_to_the_readers_of_the_environment_it_was_asked_for_in() {
    let srv = server_with_only_journals(vec![completed_run("killed", None)]).await;
    exec_write(&srv, |w| {
        let run = tumult_lake::NewRun {
            id: "run-killed".into(),
            registry_id: "reg-1".into(),
            params_json: None,
            queued_at_ns: now_ns(),
            actor: None,
        };
        w.insert_run(&run)
            .and_then(|_| {
                w.insert_run_audit(
                    "run-killed",
                    "requested_context",
                    Some(r#"{"env":"staging"}"#),
                    None,
                )
            })
            .and_then(|_| {
                w.execute(
                    "UPDATE runs SET experiment_id = 'killed' WHERE id = 'run-killed'",
                    (),
                )
            })
            .map(drop)
            .map_err(|e| e.to_string())
    })
    .await;
    let here = add_scoped_token(&srv, "stina", "viewer", &["staging"]).await;
    let elsewhere = add_scoped_token(&srv, "petra", "viewer", &["prod"]).await;

    for (token, sees) in [(&here, true), (&elsewhere, false)] {
        let (_, runs) = get_auth(&srv.base, "/api/runs", token).await;
        assert_eq!(runs.to_string().contains("run-killed"), sees, "{runs}");
        let (_, body) = get_auth(&srv.base, "/api/experiments", token).await;
        assert_eq!(listed(&body) == ["killed"], sees, "{body}");
        let (status, body) = get_auth(&srv.base, "/api/experiments/killed", token).await;
        assert_eq!(status, if sees { 200 } else { 404 }, "{body}");
        let (_, overview) = get_auth(&srv.base, "/api/overview?range=24h", token).await;
        let count = if sees { 1.0 } else { 0.0 };
        assert_eq!(overview_counts(&overview).1, count, "{overview}");
        let (_, names) = get_auth(&srv.base, "/api/dimensions", token).await;
        assert_eq!(names.to_string().contains(TITLE), sees, "{names}");
    }
}

#[tokio::test]
async fn the_overview_of_a_scoped_reader_counts_only_its_environments() {
    let runs = vec![
        completed_run("in-staging", Some("staging")),
        completed_run("in-prod", Some("prod")),
        completed_run("no-environment", None),
    ];
    let srv = server_with_only_journals(runs).await;

    let (status, all) = get(&srv.base, "/api/overview?range=24h").await;
    assert_eq!(status, 200, "{all}");
    let token = add_scoped_token(&srv, "staging-viewer", "viewer", &["staging"]).await;
    let (status, scoped) = get_auth(&srv.base, "/api/overview?range=24h", &token).await;
    assert_eq!(status, 200, "{scoped}");

    assert_eq!(overview_counts(&all), (3.0, 3.0, 3.0), "{all}");
    assert_eq!(overview_counts(&scoped), (1.0, 1.0, 1.0), "{scoped}");
}

/// The answer of `/api/ask` to `question`, asked with `token` when there
/// is one.
async fn asked(srv: &TestServer, question: &str, token: Option<&str>) -> (u16, Value) {
    let mut request = reqwest::Client::new()
        .post(format!("{}/api/ask", srv.base))
        .json(&json!({ "question": question }));
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let resp = request.send().await.unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap())
}

#[tokio::test]
async fn asked_how_many_experiments_ran_the_answer_is_the_experiments_card() {
    // The seed holds two runs that sent their trace.
    let srv = spawn_server().await;
    store(&srv, vec![completed_run("cli-1", Some("staging"))]).await;

    let (status, overview) = get(&srv.base, "/api/overview?range=24h").await;
    let (asked_status, answer) = asked(&srv, "How many experiments ran?", None).await;

    assert_eq!((status, asked_status), (200, 200), "{overview}\n{answer}");
    assert_eq!(overview_counts(&overview).0, 3.0, "{overview}");
    assert_eq!(answer["rows"], json!([{"experiments": 3}]), "{answer}");
}

#[tokio::test]
async fn a_scoped_question_counts_only_the_runs_of_its_environments() {
    // The seed holds two runs in `demo` that sent their trace.
    let srv = spawn_server().await;
    let nowhere = (journal("bare", ExperimentStatus::Completed, 600), None);
    let runs = vec![
        completed_run("in-staging", Some("staging")),
        completed_run("in-prod", Some("prod")),
        completed_run("no-environment", None),
        nowhere,
    ];
    store(&srv, runs).await;
    let staging = add_scoped_token(&srv, "staging-viewer", "viewer", &["staging"]).await;
    let demo = add_scoped_token(&srv, "demo-viewer", "viewer", &["demo"]).await;

    let (_, in_staging) = asked(&srv, "How many experiments ran?", Some(&staging)).await;
    let (_, in_demo) = asked(&srv, "How many experiments ran?", Some(&demo)).await;

    assert_eq!(
        in_staging["rows"],
        json!([{"experiments": 1}]),
        "{in_staging}"
    );
    assert_eq!(in_demo["rows"], json!([{"experiments": 2}]), "{in_demo}");
}

#[tokio::test]
async fn a_scoped_question_about_the_pass_rate_is_not_answered_for_every_environment() {
    let srv = spawn_server().await;
    let demo = add_scoped_token(&srv, "demo-viewer", "viewer", &["demo"]).await;

    let (status, answer) = asked(&srv, "What is the pass rate?", Some(&demo)).await;

    // The completion log of a run names no environment, so the question
    // cannot be kept to the environments of the reader: it is refused.
    assert_eq!(status, 422, "{answer}");
    assert_eq!(answer.get("rows"), None, "{answer}");
}

/// The one run of a lake that holds it only as a journal, and the rows of
/// the answer of `/api/ask` to `question` there.
async fn answered_for_a_journal(question: &str) -> (Journal, Value) {
    let (srv, run) = one_deviated_run().await;
    let (status, answer) = asked(&srv, question, None).await;
    assert_eq!(status, 200, "{answer}");
    (run, answer["rows"].clone())
}

#[tokio::test]
async fn asked_which_experiments_failed_the_answer_names_a_run_that_sent_no_trace() {
    let (run, rows) = answered_for_a_journal("Which experiments failed?").await;

    assert_eq!(
        rows,
        json!([{
            "experiment_id": run.experiment_id,
            "experiment_name": TITLE,
            "status": "deviated",
        }])
    );
}

#[tokio::test]
async fn asked_for_the_recent_experiments_the_answer_lists_a_run_that_sent_no_trace() {
    let (run, rows) = answered_for_a_journal("Show recent experiments").await;

    assert_eq!(
        rows,
        json!([{
            "experiment_id": run.experiment_id,
            "experiment_name": TITLE,
            "started_ns": run.started_at_ns,
            "status": "deviated",
        }])
    );
}

#[tokio::test]
async fn asked_for_the_experiments_per_day_the_answer_counts_a_run_that_sent_no_trace() {
    let (run, rows) = answered_for_a_journal("Experiments per day").await;

    let day_ns = 86_400 * NS;
    let day_s = run.started_at_ns / day_ns * day_ns / NS;
    assert_eq!(rows, json!([{"day_s": day_s, "experiments": 1}]));
}

/// The root span of a run in staging that sent its trace and started at
/// `at`. A run with no `status` has not ended.
fn traced_root(id: &str, status: Option<&str>, at: i64) -> SpanRow {
    SpanRow {
        ts_ns: at,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}"),
        span_name: "resilience.experiment".into(),
        span_kind: "Internal".into(),
        service_name: "tumult".into(),
        experiment_id: Some(id.into()),
        experiment_name: Some(TITLE.into()),
        outcome_status: status.map(str::to_string),
        target_system: Some("payments-api".into()),
        target_environment: Some("staging".into()),
        events: "[]".into(),
        ..SpanRow::default()
    }
}

/// A lake with runs of every outcome, and the time today's runs started.
///
/// Ten minutes ago, eleven runs started. Four sent their trace: two
/// completed, one deviated and sent its deviation counter, and one has
/// not ended. Seven are only journals: three completed, two deviated, one
/// aborted and one interrupted. A day before, five runs that are only
/// journals started: one completed, three deviated and one aborted.
async fn runs_of_every_outcome() -> (TestServer, i64) {
    use ExperimentStatus::{Aborted, Completed, Deviated, Interrupted};
    let at = now_ns() - 600 * NS;
    let day_before = at - 25 * 3_600 * NS;
    let today = [
        ("journal-1", Completed),
        ("journal-2", Completed),
        ("journal-3", Completed),
        ("journal-4", Deviated),
        ("journal-5", Deviated),
        ("journal-6", Aborted),
        ("journal-7", Interrupted),
    ];
    let before = [
        ("before-1", Completed),
        ("before-2", Deviated),
        ("before-3", Deviated),
        ("before-4", Deviated),
        ("before-5", Aborted),
    ];
    let staging = || Some(definition(Some("staging")));
    let journals = today
        .map(|(id, status)| (journal_at(id, status, at), staging()))
        .into_iter()
        .chain(before.map(|(id, status)| (journal_at(id, status, day_before), staging())));
    let srv = server_with_only_journals(journals.collect()).await;
    let roots = [
        traced_root("traced-1", Some("completed"), at),
        traced_root("traced-2", Some("completed"), at),
        traced_root("traced-3", Some("deviated"), at),
        traced_root("traced-4", None, at),
    ];
    let deviation = MetricSumRow {
        ts_ns: at,
        metric_name: "tumult.hypothesis.deviations.total".into(),
        value: 1.0,
        experiment_name: Some(TITLE.into()),
        ..MetricSumRow::default()
    };
    exec_write(&srv, move |w| {
        w.execute("DELETE FROM metric_sums", ())
            .map_err(|e| e.to_string())?;
        w.insert_spans(&roots).map_err(|e| e.to_string())?;
        w.insert_metric_sums(&[deviation])
            .map_err(|e| e.to_string())
    })
    .await;
    (srv, at)
}

/// The value, the change against the day before, and the points of the
/// sparkline of the card `name` of an overview.
fn rate_of(body: &Value, name: &str) -> (Value, Value, Vec<Value>) {
    let card = body["kpis"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kpi| kpi["name"] == name)
        .unwrap_or_else(|| panic!("no card {name}: {body}"));
    let points = card["spark"]
        .as_array()
        .unwrap()
        .iter()
        .map(|point| point["v"].clone())
        .collect();
    (card["value"].clone(), card["delta"].clone(), points)
}

#[tokio::test]
async fn the_pass_and_deviation_rates_count_the_same_runs_with_a_trace_or_without_and_add_up() {
    let (srv, _) = runs_of_every_outcome().await;

    let (status, body) = get(&srv.base, "/api/overview?range=24h").await;

    assert_eq!(status, 200, "{body}");
    // Eight runs of today passed or failed: five completed and three
    // deviated. The aborted, the interrupted and the unended run prove
    // nothing. The day before, one of four completed and three deviated.
    let (pass, deviation) = (
        rate_of(&body, "pass_rate"),
        rate_of(&body, "deviation_rate"),
    );
    assert_eq!(
        pass,
        (json!(0.625), json!(0.375), vec![json!(0.625)]),
        "{body}"
    );
    assert_eq!(
        deviation,
        (json!(0.375), json!(-0.375), vec![json!(0.375)]),
        "{body}"
    );
    let sum = pass.0.as_f64().unwrap() + deviation.0.as_f64().unwrap();
    assert!((sum - 1.0).abs() < f64::EPSILON, "{body}");
}

#[tokio::test]
async fn the_runs_per_day_say_how_many_passed_failed_or_prove_nothing() {
    let (srv, at) = runs_of_every_outcome().await;

    let (status, body) = get(&srv.base, "/api/overview?range=24h").await;

    assert_eq!(status, 200, "{body}");
    let day = 86_400;
    assert_eq!(
        body["experiments_per_day"],
        json!([{
            "ts": at / NS / day * day,
            "v": 11,
            "pass": 5,
            "fail": 3,
            "no_evidence": 3,
        }]),
        "{body}"
    );
}
