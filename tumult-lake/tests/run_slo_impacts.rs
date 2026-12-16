//! What a run did to each SLO its objectives name, kept with the run
//! (schema v29): one row of `run_slo_impacts` for each SLO, and the SLO on
//! the verdict of each objective that names it. A purge of the run removes
//! them with it.

#![cfg(feature = "duckdb")]

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tumult_core::slo::{read_rts, test_advice, Outage, SloImpact, TestPolicy, TIME_TO_ACT_S};
use tumult_core::types::{
    ExperimentStatus, Journal, NfrCriticality, NfrKind, NfrOperator, NfrState, NfrVerdict,
    ObjectiveOutcome,
};
use tumult_lake::duckdb_store::sample_journal;
use tumult_lake::{AnalyticsStore, Store};

/// 2020-01-01: a run this old is purged by a purge of 30 days.
const LONG_AGO_NS: i64 = 1_577_836_800_000_000_000;

/// A lake file in a new temp dir, and its path.
fn lake() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("lake.duckdb");
    (dir, path)
}

/// Store each journal in the lake at `path`, as a run does.
fn store(path: &Path, journals: &[Journal]) -> AnalyticsStore {
    let lake = AnalyticsStore::open(path).unwrap();
    for journal in journals {
        assert!(
            lake.ingest_journal(journal).unwrap(),
            "{}",
            journal.experiment_id
        );
    }
    lake
}

/// The rows `sql` reads from the lake at `path`, on a read-only connection.
fn rows(path: &Path, sql: &str) -> Vec<Value> {
    Store::at(path)
        .read_only()
        .unwrap()
        .query_json_rows(sql)
        .unwrap()
}

fn verdict(nfr_id: &str, kind: NfrKind, metric: &str) -> NfrVerdict {
    NfrVerdict {
        nfr_id: nfr_id.into(),
        kind,
        metric: metric.into(),
        operator: NfrOperator::Lte,
        threshold: 0.001,
        observed: Some(0.8),
        state: NfrState::Breached,
        margin: Some(-0.799),
        criticality: NfrCriticality::Major,
        recovered: None,
        reason: None,
    }
}

/// What a run did to the orders SLO: 11 bad events of 14, and an outage of
/// 6,600 s that the page alert detects after 51.84 s.
fn orders_impact() -> SloImpact {
    SloImpact {
        slo_id: "orders-availability".into(),
        objectives: vec!["orders-up".into()],
        target: 0.999,
        window_days: 28,
        probes: vec!["orders".into()],
        valid_events: 14,
        bad_events: 11,
        burn_rate: Some(785.714),
        budget_burned: Some(2.358),
        downtime_seen_s: Some(6_600.0),
        recovered: Some(true),
        rts: Some(read_rts(&Outage {
            critical_service: Some(true),
            detected: Some((51.84, "page".into())),
            time_to_act_s: TIME_TO_ACT_S,
            time_to_recover_s: 6_600.0,
        })),
        advice_at_start: None,
    }
}

/// A run `id` that started at `started_at_ns`, with an objective on the
/// orders SLO and an RTO that names none.
fn run(id: &str, started_at_ns: i64) -> Journal {
    let mut journal = sample_journal(id, ExperimentStatus::Deviated);
    journal.started_at_ns = started_at_ns;
    journal.ended_at_ns = started_at_ns + 7_260_000_000_000;
    journal.objectives = Some(ObjectiveOutcome {
        verdicts: vec![
            verdict("orders-up", NfrKind::ErrorRate, "probe.orders.error_rate"),
            verdict("rto", NfrKind::Rto, "recovery.mttr_s"),
        ],
        ..ObjectiveOutcome::default()
    });
    journal.slo_impacts = vec![orders_impact()];
    journal
}

#[test]
fn a_stored_run_keeps_what_it_did_to_each_slo_it_names() {
    let (_dir, path) = lake();

    drop(store(&path, &[run("run-1", LONG_AGO_NS)]));

    let impacts = rows(
        &path,
        "SELECT experiment_id, slo_id, bad_events, budget_burned, downtime_seen_s, \
         projected_downtime_s, rts_json FROM run_slo_impacts",
    );
    assert_eq!(impacts.len(), 1, "{impacts:?}");
    let row = &impacts[0];
    assert_eq!(row["experiment_id"], json!("run-1"));
    assert_eq!(row["slo_id"], json!("orders-availability"));
    assert_eq!(row["bad_events"], json!(11));
    assert_eq!(row["budget_burned"], json!(2.358));
    assert_eq!(row["downtime_seen_s"], json!(6_600.0));
    assert_eq!(row["projected_downtime_s"], json!(51.84 + 900.0 + 6_600.0));
    let rts: Value = serde_json::from_str(row["rts_json"].as_str().unwrap()).unwrap();
    assert_eq!(rts, serde_json::to_value(orders_impact().rts).unwrap());
}

#[test]
fn a_stored_verdict_names_the_slo_its_objective_named() {
    let (_dir, path) = lake();

    drop(store(&path, &[run("run-1", LONG_AGO_NS)]));

    assert_eq!(
        rows(
            &path,
            "SELECT nfr_id, slo_id FROM nfr_verdicts ORDER BY nfr_id"
        ),
        [
            json!({"nfr_id": "orders-up", "slo_id": "orders-availability"}),
            json!({"nfr_id": "rto", "slo_id": null}),
        ]
    );
}

#[test]
fn a_run_without_an_outage_keeps_its_budget_and_no_projection() {
    let (_dir, path) = lake();
    let mut journal = run("run-1", LONG_AGO_NS);
    journal.slo_impacts[0] = SloImpact {
        bad_events: 0,
        burn_rate: Some(0.0),
        budget_burned: Some(0.0),
        downtime_seen_s: Some(0.0),
        recovered: None,
        rts: None,
        ..orders_impact()
    };

    drop(store(&path, &[journal]));

    assert_eq!(
        rows(
            &path,
            "SELECT bad_events, budget_burned, projected_downtime_s, rts_json \
             FROM run_slo_impacts"
        ),
        [json!({
            "bad_events": 0,
            "budget_burned": 0.0,
            "projected_downtime_s": null,
            "rts_json": null
        })]
    );
}

#[test]
fn a_stored_run_keeps_the_band_each_slo_had_at_its_start() {
    let (_dir, path) = lake();
    let mut frozen = run("run-1", LONG_AGO_NS);
    frozen.slo_impacts[0].advice_at_start = Some(test_advice(0.0, 2.0, &TestPolicy::default()));
    let unread = run("run-2", LONG_AGO_NS);

    drop(store(&path, &[frozen, unread]));

    assert_eq!(
        rows(
            &path,
            "SELECT experiment_id, band_at_start FROM run_slo_impacts ORDER BY ALL"
        ),
        [
            json!({"experiment_id": "run-1", "band_at_start": "freeze"}),
            json!({"experiment_id": "run-2", "band_at_start": null}),
        ]
    );
}

#[test]
fn a_purge_removes_the_slo_impacts_of_the_runs_it_removes() {
    let (_dir, path) = lake();
    let now = chrono::Utc::now().timestamp_nanos_opt().unwrap();
    let lake = store(&path, &[run("old-1", LONG_AGO_NS), run("new-1", now)]);

    assert_eq!(lake.purge_older_than_days(30).unwrap(), 1);
    drop(lake);

    assert_eq!(
        rows(
            &path,
            "SELECT experiment_id, slo_id FROM run_slo_impacts ORDER BY ALL"
        ),
        [json!({"experiment_id": "new-1", "slo_id": "orders-availability"})]
    );
}
