//! The statement cache of the writer's connection.

use std::collections::BTreeSet;
use std::path::Path;

use super::STATEMENT_CACHE;
use crate::{LogRow, Store};

/// Every statement the lake keeps in a statement cache, as its sources
/// name it: the argument of each call of `prepare_cached`.
fn cached_statements() -> BTreeSet<String> {
    let call = format!(".{}(", "prepare_cached");
    let mut found = BTreeSet::new();
    let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (at, _) in text.match_indices(&call) {
                let rest = &text[at + call.len()..];
                let argument = &rest[..rest.find(')').unwrap()];
                found.insert(argument.trim().trim_end_matches(',').trim().to_string());
            }
        }
    }
    found
}

/// A statement past the capacity would push the least recently used one
/// out, and every batch would prepare its statements again.
#[test]
fn the_cache_of_the_writer_holds_every_statement_the_lake_caches() {
    let cached = cached_statements();

    assert!(
        cached.contains("sql::writer::INSERT_SPAN"),
        "the span insert is cached: {cached:?}"
    );
    assert!(
        cached.len() <= STATEMENT_CACHE,
        "{} statements are cached and the writer keeps {STATEMENT_CACHE}: {cached:?}",
        cached.len()
    );
}

fn log(body: &str) -> LogRow {
    LogRow {
        ts_ns: 1,
        severity_text: "INFO".into(),
        body: body.into(),
        service_name: "cache".into(),
        ..Default::default()
    }
}

fn bodies(store: &Store, table: &str) -> Vec<serde_json::Value> {
    store
        .read_only()
        .unwrap()
        .query_json_rows(&format!("SELECT body FROM {table} ORDER BY body"))
        .unwrap()
        .into_iter()
        .map(|row| row["body"].clone())
        .collect()
}

/// A schema step that rebuilds a table puts a new table in the place of
/// the old one, on the connection of the writer. The insert the writer
/// keeps was prepared against the old table. `DuckDB` binds it again when
/// the catalog has changed, so the cache needs no flush.
#[test]
fn a_cached_insert_writes_to_the_table_a_schema_step_rebuilt() {
    let d = tempfile::TempDir::new().unwrap();
    let store = Store::open(&d.path().join("lake.duckdb")).unwrap();
    let writer = store.writer().unwrap();
    writer.insert_logs(&[log("before")]).unwrap();

    for step in [
        "DROP INDEX idx_logs_ts_ns",
        "ALTER TABLE logs RENAME TO logs_before",
        "CREATE TABLE logs AS SELECT * FROM logs_before LIMIT 0",
    ] {
        writer.execute(step, []).unwrap();
    }
    writer.insert_logs(&[log("after")]).unwrap();
    drop(writer);

    assert_eq!(bodies(&store, "logs"), [serde_json::json!("after")]);
    assert_eq!(bodies(&store, "logs_before"), [serde_json::json!("before")]);
}
