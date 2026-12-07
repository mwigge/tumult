//! The service level objectives a team defines, kept in the lake with every
//! version (schema v29). A save that changes an SLO or its status adds a
//! version and keeps the versions before it. A definition read back is
//! checked again as an SLO, so a stored row that breaks a rule is refused.
//! A verdict on an objective can name the SLO it came from.

#![cfg(feature = "duckdb")]

use serde_json::json;
use tumult_core::slo::SloDefinition;
use tumult_core::types::{
    ExperimentStatus, NfrCriticality, NfrKind, NfrOperator, NfrState, NfrVerdict, ObjectiveOutcome,
};
use tumult_lake::duckdb_store::sample_journal;
use tumult_lake::lake::{committed_file, export, LakeConfig};
use tumult_lake::{backup, SloStatus, Store, StoredSlo};

/// An availability SLO with burn-rate alerts.
const ORDERS: &str = "\
id: orders-availability
name: Orders answer
service: demo-app
environment: demo
function: cif-0042
sli:
  kind: availability
  source: spans
  operations: [GET /orders, POST /orders]
  good:
    http_status_below: 500
objective:
  target: 0.995
  window_days: 28
criticality: blocking
alerting:
  - name: page
    long: 1h
    short: 5m
    burn_rate: 14.4
";

/// A latency SLO over a histogram metric.
const LATENCY: &str = "\
id: orders-latency
name: Orders are fast
service: demo-app
sli:
  kind: latency
  source: metric
  metric: http.server.request.duration
  good:
    threshold_ms: 300
objective:
  target: 0.99
  window_days: 28
";

fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    (dir, store)
}

fn slo(yaml: &str) -> SloDefinition {
    SloDefinition::from_yaml(yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"))
}

/// The orders SLO with the target `target`.
fn orders(target: f64) -> SloDefinition {
    slo(&ORDERS.replace("target: 0.995", &format!("target: {target}")))
}

/// Save `slo` with `status` by `author` at `at_ns`, and return its version.
fn save(store: &Store, slo: &SloDefinition, status: SloStatus, author: &str, at_ns: i64) -> i64 {
    store
        .writer()
        .unwrap()
        .save_slo(slo, status, author, at_ns)
        .unwrap()
}

/// Every version of the SLO `id` the lake keeps, read on a fresh reader.
fn versions(store: &Store, id: &str) -> Vec<StoredSlo> {
    store.read_only().unwrap().slo_versions(id).unwrap()
}

/// The error of reading the versions of the SLO `id`.
fn read_error(store: &Store, id: &str) -> String {
    match store.read_only().unwrap().slo_versions(id) {
        Ok(found) => panic!("read {} versions of {id}", found.len()),
        Err(error) => error.to_string(),
    }
}

fn stored(slo: SloDefinition, version: i64, status: SloStatus, by: &str, at_ns: i64) -> StoredSlo {
    StoredSlo {
        definition: slo,
        version,
        status,
        created_by: by.to_string(),
        created_at_ns: at_ns,
    }
}

#[test]
fn a_saved_slo_reads_back_as_the_same_definition() {
    let (_dir, store) = fixture();

    let version = save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);

    assert_eq!(version, 1);
    assert_eq!(
        versions(&store, "orders-availability"),
        [stored(orders(0.995), 1, SloStatus::Draft, "alice", 1_000)]
    );
}

#[test]
fn a_second_version_of_an_slo_keeps_the_first() {
    let (_dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);

    let version = save(&store, &orders(0.999), SloStatus::Draft, "bob", 2_000);

    assert_eq!(version, 2);
    assert_eq!(
        versions(&store, "orders-availability"),
        [
            stored(orders(0.995), 1, SloStatus::Draft, "alice", 1_000),
            stored(orders(0.999), 2, SloStatus::Draft, "bob", 2_000),
        ]
    );
}

#[test]
fn saving_the_same_slo_with_the_same_status_again_adds_no_version() {
    let (_dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);

    let version = save(&store, &orders(0.995), SloStatus::Draft, "bob", 2_000);

    assert_eq!(version, 1);
    assert_eq!(
        versions(&store, "orders-availability"),
        [stored(orders(0.995), 1, SloStatus::Draft, "alice", 1_000)]
    );
}

#[test]
fn a_new_status_of_the_same_slo_is_a_new_version() {
    let (_dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);

    let active = save(&store, &orders(0.995), SloStatus::Active, "approver", 2_000);
    let retired = save(
        &store,
        &orders(0.995),
        SloStatus::Retired,
        "approver",
        3_000,
    );

    assert_eq!((active, retired), (2, 3));
    assert_eq!(
        versions(&store, "orders-availability"),
        [
            stored(orders(0.995), 1, SloStatus::Draft, "alice", 1_000),
            stored(orders(0.995), 2, SloStatus::Active, "approver", 2_000),
            stored(orders(0.995), 3, SloStatus::Retired, "approver", 3_000),
        ]
    );
}

/// Only the newest version is compared: content that an earlier version
/// held is a new version again.
#[test]
fn an_slo_that_goes_back_to_earlier_content_is_a_new_version() {
    let (_dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);
    save(&store, &orders(0.999), SloStatus::Draft, "alice", 2_000);

    let version = save(&store, &orders(0.995), SloStatus::Draft, "alice", 3_000);

    assert_eq!(version, 3);
    let targets: Vec<(i64, f64)> = versions(&store, "orders-availability")
        .iter()
        .map(|kept| (kept.version, kept.definition.target()))
        .collect();
    assert_eq!(targets, [(1, 0.995), (2, 0.999), (3, 0.995)]);
}

#[test]
fn each_slo_numbers_its_own_versions() {
    let (_dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);
    save(&store, &orders(0.999), SloStatus::Draft, "alice", 2_000);

    let version = save(&store, &slo(LATENCY), SloStatus::Draft, "alice", 3_000);

    assert_eq!(version, 1);
    assert_eq!(
        versions(&store, "orders-latency"),
        [stored(slo(LATENCY), 1, SloStatus::Draft, "alice", 3_000)]
    );
    assert_eq!(versions(&store, "orders-availability").len(), 2);
}

#[test]
fn an_slo_the_lake_does_not_keep_has_no_versions() {
    let (_dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);

    assert_eq!(versions(&store, "checkout-availability"), []);
}

#[test]
fn a_stored_definition_that_breaks_a_rule_is_refused_when_read() {
    let (_dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);
    store
        .writer()
        .unwrap()
        .execute(
            "UPDATE slo_definitions SET spec_json = replace(spec_json, '0.995', '1.5')",
            [],
        )
        .unwrap();

    let message = read_error(&store, "orders-availability");

    assert!(
        message.contains("SLO orders-availability version 1")
            && message.contains("objective.target must be above 0 and below 1, got 1.5"),
        "{message}"
    );
}

#[test]
fn a_stored_definition_that_is_no_json_is_refused_when_read() {
    let (_dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);
    store
        .writer()
        .unwrap()
        .execute("UPDATE slo_definitions SET spec_json = 'id: orders'", [])
        .unwrap();

    let message = read_error(&store, "orders-availability");

    assert!(
        message.contains("SLO orders-availability version 1"),
        "{message}"
    );
}

#[test]
fn a_stored_status_the_lake_does_not_know_is_refused_when_read() {
    let (_dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);
    store
        .writer()
        .unwrap()
        .execute("UPDATE slo_definitions SET status = 'paused'", [])
        .unwrap();

    let message = read_error(&store, "orders-availability");

    assert!(
        message.contains("SLO orders-availability version 1")
            && message.contains("unknown status paused"),
        "{message}"
    );
}

#[test]
fn a_backup_and_the_portable_export_hold_the_slo_tables() {
    let (dir, store) = fixture();
    save(&store, &orders(0.995), SloStatus::Draft, "alice", 1_000);
    save(&store, &orders(0.995), SloStatus::Active, "approver", 2_000);
    let kept = versions(&store, "orders-availability");

    let bundle = dir.path().join("backup");
    backup::create(store.path(), &bundle).unwrap();
    let restored = dir.path().join("restored.duckdb");
    backup::restore(&bundle, &restored).unwrap();
    assert_eq!(versions(&Store::at(&restored), "orders-availability"), kept);

    let cfg = LakeConfig::new(dir.path().join("lake"), 0);
    let report = export(&store.read_only().unwrap(), &cfg).unwrap();
    let exported: Vec<(&str, u64)> = report
        .tables
        .iter()
        .filter(|table| table.name.contains("slo"))
        .map(|table| (table.name.as_str(), table.rows))
        .collect();
    assert_eq!(
        exported,
        [
            ("slo_definitions", 2),
            ("slo_daily", 0),
            ("run_slo_impacts", 0)
        ]
    );
    let (_other_dir, other) = fixture();
    let file = committed_file(&cfg, "slo_definitions").unwrap();
    other
        .writer()
        .unwrap()
        .execute(
            "INSERT INTO slo_definitions BY NAME SELECT * FROM read_parquet(?)",
            [file.to_string_lossy().as_ref()],
        )
        .unwrap();
    assert_eq!(versions(&other, "orders-availability"), kept);
}

/// No objective of a run names an SLO yet, so a verdict this build stores
/// names none.
#[test]
fn a_verdict_stored_by_this_build_names_no_slo() {
    let (_dir, store) = fixture();
    let mut journal = sample_journal("dr-1", ExperimentStatus::Completed);
    journal.objectives = Some(ObjectiveOutcome {
        rto_target_s: Some(900.0),
        rpo_target_s: None,
        rto_measured_s: Some(42.5),
        rpo_measured_s: None,
        verdicts: vec![NfrVerdict {
            nfr_id: "rto".into(),
            kind: NfrKind::Rto,
            metric: "recovery.mttr_s".into(),
            operator: NfrOperator::Lte,
            threshold: 900.0,
            observed: Some(42.5),
            state: NfrState::Met,
            margin: Some(857.5),
            criticality: NfrCriticality::Blocking,
            recovered: Some(true),
            reason: None,
        }],
    });

    store
        .writer()
        .unwrap()
        .ingest_journal(&journal, None)
        .unwrap();

    let verdicts = store
        .read_only()
        .unwrap()
        .query_json_rows("SELECT nfr_id, state, slo_id FROM nfr_verdicts")
        .unwrap();
    assert_eq!(
        verdicts,
        [json!({"nfr_id": "rto", "state": "met", "slo_id": null})]
    );
}
