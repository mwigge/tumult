//! Schema v43: a run keeps what its guard measured of the outage it waited
//! for. The runs stored before know of none.

#![cfg(feature = "duckdb")]

use serde_json::{json, Value};
use tumult_core::types::{ExperimentStatus, Journal, PlannedOutage};
use tumult_lake::duckdb_store::sample_journal;
use tumult_lake::Store;

fn outage(back_after_s: Option<f64>) -> PlannedOutage {
    PlannedOutage {
        guard: "orders-db-guard".into(),
        allowed_s: 10.0,
        down_after_s: 1.1,
        back_after_s,
    }
}

fn run_with(id: &str, planned_outages: Vec<PlannedOutage>) -> Journal {
    Journal {
        planned_outages,
        ..sample_journal(id, ExperimentStatus::Completed)
    }
}

/// The planned outages of the run `id`, as the lake holds them.
fn stored(store: &Store, id: &str) -> Value {
    let rows = store
        .read_only()
        .unwrap()
        .query_json_rows_bound(
            "SELECT planned_outages FROM experiments WHERE experiment_id = $1",
            &[id],
        )
        .unwrap();
    assert_eq!(rows.len(), 1, "{id}: {rows:?}");
    rows[0]["planned_outages"]
        .as_str()
        .map_or(Value::Null, |text| {
            serde_json::from_str(text).expect("a JSON list")
        })
}

#[test]
fn a_run_keeps_what_its_guard_measured_of_the_planned_outage() {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
    let writer = store.writer().unwrap();
    for journal in [
        run_with("back", vec![outage(Some(5.2))]),
        run_with("not-back", vec![outage(None)]),
        run_with("no-guard", vec![]),
    ] {
        assert!(writer.ingest_journal(&journal, None).unwrap());
    }

    let seen = |back: Value| {
        let mut seen = json!({"guard": "orders-db-guard", "allowed_s": 10.0, "down_after_s": 1.1});
        if !back.is_null() {
            seen["back_after_s"] = back;
        }
        json!([seen])
    };
    assert_eq!(stored(&store, "back"), seen(json!(5.2)));
    assert_eq!(stored(&store, "not-back"), seen(Value::Null));
    assert_eq!(stored(&store, "no-guard"), Value::Null);
}
