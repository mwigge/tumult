//! The recovery plan of a run, written again by a recovery of it.

#![cfg(feature = "duckdb")]

use tumult_lake::{NewRun, Store};

/// A recovery adds to the plan of its run. A run of an early version has
/// none: it gets one. No other run is touched.
#[test]
fn a_plan_is_written_in_place_of_the_one_the_run_has() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("lake.duckdb");
    drop(Store::open(&path).expect("a new lake"));
    let writer = Store::at(&path).writer().expect("a writer");
    for id in ["planned", "early", "other"] {
        writer
            .insert_run(&NewRun {
                id: id.into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 1,
                actor: None,
            })
            .and_then(|()| writer.claim_run(id))
            .expect("a run");
    }
    for id in ["planned", "other"] {
        writer
            .begin_run_execution(id, r#"{"n":1}"#, None, None)
            .expect("a run with a plan");
    }

    for plan in [r#"{"n":2}"#, r#"{"n":3}"#] {
        for id in ["planned", "early"] {
            writer.store_recovery_plan(id, plan).expect("a plan");
        }
    }
    drop(writer);

    let plans = Store::at(&path)
        .read_only()
        .and_then(|reader| {
            reader.query_json_rows(
                "SELECT run_id, CAST(plan_json->'n' AS INTEGER) AS n \
                 FROM run_recovery_plans ORDER BY run_id",
            )
        })
        .expect("the plans");
    let want = serde_json::json!([
        {"run_id": "early", "n": 3},
        {"run_id": "other", "n": 1},
        {"run_id": "planned", "n": 3},
    ]);
    assert_eq!(serde_json::json!(plans), want);
}

/// The mark goes into the traces of the run and changes nothing else.
#[test]
fn the_claims_of_a_run_are_marked_in_its_plan_only() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("lake.duckdb");
    drop(Store::open(&path).expect("a new lake"));
    let writer = Store::at(&path).writer().expect("a writer");
    let plan = r#"{"traces":{"folder":"/f","open_claims":null},"vars":{"a":"b"}}"#;
    for id in ["marked", "other"] {
        writer.store_recovery_plan(id, plan).expect("a plan");
    }

    writer.mark_claims_open("marked", 3).expect("a mark");
    drop(writer);

    let plans = Store::at(&path)
        .read_only()
        .and_then(|reader| {
            reader.query_json_rows(
                "SELECT run_id, CAST(plan_json->>'$.traces.open_claims' AS INTEGER) AS claims, \
                 plan_json->>'$.traces.folder' AS folder, plan_json->>'$.vars.a' AS a \
                 FROM run_recovery_plans ORDER BY run_id",
            )
        })
        .expect("the plans");
    let want = serde_json::json!([
        {"run_id": "marked", "claims": 3, "folder": "/f", "a": "b"},
        {"run_id": "other", "claims": null, "folder": "/f", "a": "b"},
    ]);
    assert_eq!(serde_json::json!(plans), want);
}
