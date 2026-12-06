//! A journal of Tumult 3.0.3 or older beside the runs of this version.
//!
//! A journal of 3.0.3 or older wrote a recovery time of 0 s for a run
//! whose probes saw no outage, and judged an RTO met on it. The lake keeps
//! the journal as it is and reads that 0 as no measure. Each test stores
//! such a journal from `examples/recorded`, a DR run that recovered and a
//! DR run that did not, and reads one page of them.

use std::path::PathBuf;

use serde_json::{json, Value};
use tumult_core::types::{
    Experiment, ExperimentStatus, ExperimentTarget, Journal, NfrCriticality, NfrKind, NfrOperator,
    NfrState, NfrVerdict, ObjectiveOutcome, PostResult, TestKind,
};

use crate::common::*;

const HOUR: i64 = 3_600 * NS;

/// The id of the run of 3.0.3 in `examples/recorded`.
const OLD_RUN: &str = "07869393-6435-451a-8686-2684fbe031de";

/// The definition of an experiment named `title` on `ledger` in `prod`.
fn on_ledger(title: &str) -> Experiment {
    Experiment {
        title: title.into(),
        target: Some(ExperimentTarget {
            system: "ledger".into(),
            technology: None,
            environment: Some("prod".into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        ..Experiment::default()
    }
}

/// The DR run of 3.0.3 in `examples/recorded`, moved to start at
/// `started_at_ns`. Its probes saw no outage. It wrote a time to recovery
/// of 0 s and judged its RTO of 30 s met on it.
fn run_of_3_0_3(started_at_ns: i64) -> (Journal, Experiment) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../examples/recorded/postgres-failover.journal.toon");
    let mut journal = tumult_core::journal::read_journal(&path).expect("recorded journal");
    assert_eq!(journal.experiment_id, OLD_RUN);
    let length = journal.ended_at_ns - journal.started_at_ns;
    journal.started_at_ns = started_at_ns;
    journal.ended_at_ns = started_at_ns + length;
    let definition = on_ledger(&journal.experiment_title);
    (journal, definition)
}

/// A DR run `id` of this version with an RTO of 5 s, that started at
/// `started_at_ns`. Its probes saw an outage half a second before the
/// method ended. With `recovered` the target was back 1 s after the method,
/// a time to recovery of 1.5 s. Without it the target was not back when the
/// watch of 3 s ended, 3.5 s after the outage.
fn dr_run(id: &str, started_at_ns: i64, recovered: bool) -> (Journal, Experiment) {
    let method_end = started_at_ns + 20 * NS;
    let outage = method_end - NS / 2;
    let back = recovered.then_some(method_end + NS);
    let post = PostResult {
        started_at_ns: method_end,
        ended_at_ns: method_end + 3 * NS,
        duration_s: 3.0,
        samples: 3,
        probes: vec![],
        recovery_time_s: if recovered { 1.0 } else { 3.0 },
        full_recovery: recovered,
        mttr_s: back.map(|at| (at - outage) as f64 / 1e9),
        impact_observed: Some(true),
        outage_started_at_ns: Some(outage),
        recovered_at_ns: back,
    };
    let verdict = NfrVerdict {
        nfr_id: "rto".into(),
        kind: NfrKind::Rto,
        metric: "recovery.mttr_s".into(),
        operator: NfrOperator::Lte,
        threshold: 5.0,
        observed: Some(if recovered { 1.5 } else { 3.5 }),
        state: if recovered {
            NfrState::Met
        } else {
            NfrState::Breached
        },
        margin: recovered.then_some(3.5),
        criticality: NfrCriticality::Blocking,
        recovered: Some(recovered),
        reason: None,
    };
    let status = if recovered {
        ExperimentStatus::Completed
    } else {
        ExperimentStatus::Deviated
    };
    let mut journal = tumult_lake::duckdb_store::sample_journal(id, status);
    journal.kind = TestKind::Dr;
    journal.experiment_title = format!("ledger fails over, {id}");
    journal.started_at_ns = started_at_ns;
    journal.ended_at_ns = started_at_ns + 30 * NS;
    journal.duration_ms = 30_000;
    journal.objectives = Some(ObjectiveOutcome {
        rto_target_s: Some(5.0),
        rto_measured_s: post.mttr_s,
        verdicts: vec![verdict],
        ..ObjectiveOutcome::default()
    });
    journal.post_result = Some(post);
    let definition = on_ledger(&journal.experiment_title);
    (journal, definition)
}

/// A lake with the run of 3.0.3, a run that recovered and a run that did
/// not, all on `ledger` in `prod` in the clock hour two hours ago.
async fn seed(srv: &TestServer) {
    let hour = (now_ns() - 2 * HOUR) / HOUR * HOUR;
    let runs = vec![
        run_of_3_0_3(hour + 60 * NS),
        dr_run("recovered", hour + 600 * NS, true),
        dr_run("not-recovered", hour + 1_200 * NS, false),
    ];
    exec_write(srv, move |w| {
        for (journal, definition) in &runs {
            w.ingest_journal(journal, Some(definition))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await;
}

/// The DR test of the run `id` on the DR page.
fn dr_test<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["tests"]
        .as_array()
        .unwrap_or_else(|| panic!("no tests: {view}"))
        .iter()
        .find(|t| t["test_id"] == format!("automated:{id}"))
        .unwrap_or_else(|| panic!("no DR test of {id}: {view}"))
}

/// The objective verdicts on `ledger` the Star Map drawer reads, by
/// experiment and objective.
fn ledger_cells(posture: &Value) -> Vec<Value> {
    posture["nfrs"]
        .as_array()
        .unwrap_or_else(|| panic!("no nfrs: {posture}"))
        .iter()
        .filter(|cell| cell["target"] == "ledger")
        .cloned()
        .collect()
}

#[tokio::test]
async fn the_mean_time_to_recover_of_the_overview_leaves_out_the_0_s_of_a_journal_of_3_0_3() {
    // The seed holds two traced runs that report no recovery time.
    let srv = spawn_server().await;
    seed(&srv).await;

    let (status, body) = get(&srv.base, "/api/overview?range=24h").await;

    assert_eq!(status, 200, "{body}");
    let card = body["kpis"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kpi| kpi["name"] == "mttr_s")
        .unwrap_or_else(|| panic!("no mean time to recover card: {body}"));
    assert_eq!(
        card["value"],
        json!(1.5),
        "the one run that measured a recovery: {card}"
    );
}

#[tokio::test]
async fn the_dr_page_lists_the_dr_run_of_3_0_3_as_a_test_that_measured_nothing() {
    let srv = spawn_server().await;
    seed(&srv).await;

    let (status, view) = get(&srv.base, "/api/dr").await;

    assert_eq!(status, 200, "{view}");
    let facts = |id: &str| {
        let test = dr_test(&view, id);
        (
            test["verdict"].clone(),
            test["rto_measured_s"].clone(),
            test["recovered"].clone(),
            test["rto_at_least_s"].clone(),
        )
    };
    assert_eq!(
        facts(OLD_RUN),
        (json!("not_measured"), Value::Null, Value::Null, Value::Null)
    );
    assert_eq!(
        facts("recovered"),
        (json!("met"), json!(1.5), json!(true), Value::Null)
    );
    assert_eq!(
        facts("not-recovered"),
        (
            json!("not_recovered"),
            Value::Null,
            json!(false),
            json!(3.5)
        )
    );
}

#[tokio::test]
async fn the_page_of_the_run_of_3_0_3_says_it_measured_no_recovery() {
    let srv = spawn_server().await;
    seed(&srv).await;

    let (status, page) = get(&srv.base, &format!("/api/experiments/{OLD_RUN}")).await;

    assert_eq!(status, 200, "{page}");
    let evidence = &page["evidence"];
    assert_eq!(evidence["recovery"]["rto_target_s"], json!(30.0));
    assert_eq!(evidence["recovery"]["rto_measured_s"], Value::Null);
    let verdicts: Vec<Value> = evidence["objectives"]
        .as_array()
        .unwrap_or_else(|| panic!("no objectives: {evidence}"))
        .iter()
        .map(|v| {
            json!([
                v["nfr_id"],
                v["state"],
                v["observed"],
                v["margin"].is_null()
            ])
        })
        .collect();
    assert_eq!(
        verdicts,
        [
            json!(["post-availability", "met", 1.0, false]),
            json!(["rto", "inconclusive", null, true]),
        ],
        "the verdict on the RTO measured nothing; the other one keeps its numbers"
    );
}

#[tokio::test]
async fn the_star_map_drawer_is_told_whether_each_run_recovered() {
    let srv = spawn_server().await;
    seed(&srv).await;

    let (status, posture) = get(&srv.base, "/api/posture").await;

    assert_eq!(status, 200, "{posture}");
    let cells: Vec<Value> = ledger_cells(&posture)
        .iter()
        .map(|cell| {
            json!([
                cell["experiment"],
                cell["nfr_id"],
                cell["state"],
                cell["observed"],
                cell.get("recovered"),
            ])
        })
        .collect();
    let old = run_of_3_0_3(0).0.experiment_title;
    let mut want = vec![
        json!([
            "ledger fails over, not-recovered",
            "rto",
            "breached",
            3.5,
            false
        ]),
        json!(["ledger fails over, recovered", "rto", "met", 1.5, true]),
        json!([&old, "post-availability", "met", 1.0, null]),
        json!([&old, "rto", "inconclusive", null, null]),
    ];
    let mut cells = cells;
    let order = |a: &Value, b: &Value| a.to_string().cmp(&b.to_string());
    cells.sort_by(order);
    want.sort_by(order);
    assert_eq!(cells, want, "{posture}");
    let unmeasured = ledger_cells(&posture)
        .into_iter()
        .filter(|cell| cell["experiment"] == old.as_str())
        .all(|cell| cell.get("recovered").is_none());
    assert!(
        unmeasured,
        "a verdict that measured no recovery sends no field: {posture}"
    );
}
