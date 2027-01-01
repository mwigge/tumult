//! Schema v44: a run keeps where its checks looked from. The runs stored
//! before do not say it, and a backup brings back what the lake holds.

#![cfg(feature = "duckdb")]

use std::path::Path;

use serde_json::{json, Value};
use tumult_core::types::{ExperimentStatus, Journal, Layer, Look, SaidBy};
use tumult_lake::duckdb_store::sample_journal;
use tumult_lake::Store;

fn run_with(id: &str, looks: Option<Vec<Look>>) -> Journal {
    Journal {
        looks,
        ..sample_journal(id, ExperimentStatus::Completed)
    }
}

/// The runs of the lake at `path` and where they looked from, by their id.
fn stored(path: &Path) -> Vec<Value> {
    let store = Store::open(path).unwrap();
    let reader = store.read_only().unwrap();
    reader
        .query_json_rows(
            "SELECT experiment_id AS id, CAST(looks AS JSON) AS looks FROM experiments ORDER BY id",
        )
        .unwrap()
}

/// A lake with a run that looked, one whose checks did not run, and one of an
/// older Tumult.
fn lake_with_three_runs(path: &Path) {
    let look = |step: &str, layer, by| Look {
        step: step.into(),
        layer,
        by,
    };
    let looked = vec![
        look("page", Some(Layer::Black), None),
        look("script", None, None),
        look("query", Some(Layer::White), Some(SaidBy::Step)),
    ];
    let store = Store::open(path).unwrap();
    let writer = store.writer().unwrap();
    for journal in [
        run_with("1-looked", Some(looked)),
        run_with("2-none-ran", Some(vec![])),
        run_with("3-older", None),
    ] {
        assert!(writer.ingest_journal(&journal, None).unwrap());
    }
}

fn the_three_runs() -> Vec<Value> {
    vec![
        json!({"id": "1-looked", "looks": [
            {"step": "page", "layer": "black"},
            {"step": "script"},
            {"step": "query", "layer": "white", "by": "step"},
        ]}),
        json!({"id": "2-none-ran", "looks": []}),
        json!({"id": "3-older", "looks": null}),
    ]
}

#[test]
fn a_run_keeps_where_its_checks_looked_from() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("lake.duckdb");
    lake_with_three_runs(&path);

    assert_eq!(stored(&path), the_three_runs());
}

#[test]
fn a_backup_brings_back_where_the_checks_looked_from() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("lake.duckdb");
    lake_with_three_runs(&path);
    let bundle = dir.path().join("bundle");
    let back = dir.path().join("back.duckdb");

    tumult_lake::backup::create(&path, &bundle).unwrap();
    tumult_lake::backup::restore(&bundle, &back).unwrap();

    assert_eq!(stored(&back), the_three_runs());
}
