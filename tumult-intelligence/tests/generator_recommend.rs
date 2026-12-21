//! `recommend` with the generator behind it, over a real lake in a temp
//! dir: a registered definition gives its target to the generator, and the
//! output gains the candidates and keeps every field it had.

use std::path::{Path, PathBuf};

use serde_json::Value;
use tumult_intelligence::generator::{registered_targets, FitTable, Property};
use tumult_intelligence::{recommend, OutputFormat, RecommendOptions};
use tumult_lake::{AnalyticsStore, RegisteredDefinition, Store};

/// The shipped Redis example.
fn redis_chaos() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::read_to_string(root.join("examples/redis-chaos.toon")).unwrap()
}

/// A lake with one run, so `recommend` reads it, and `definitions`
/// registered as `(name, toon, gameday)`.
fn lake(dir: &Path, definitions: &[(&str, &str, bool)]) -> PathBuf {
    let path = dir.join("lake.duckdb");
    let journal = tumult_lake::duckdb_store::sample_journal(
        "run-1",
        tumult_core::types::ExperimentStatus::Completed,
    );
    AnalyticsStore::open(&path)
        .unwrap()
        .ingest_journal(&journal)
        .unwrap();
    let store = Store::open(&path).unwrap();
    let writer = store.writer().unwrap();
    for (at, (name, toon, gameday)) in (1_i64..).zip(definitions) {
        let definition = RegisteredDefinition {
            id: format!("reg-{name}"),
            name: (*name).to_string(),
            definition_toon: (*toon).to_string(),
            content_hash: format!("hash-{name}"),
            registered_at_ns: at,
            registered_by: Some("ops".into()),
        };
        if *gameday {
            writer.register_gameday_definition(&definition).unwrap();
        } else {
            writer.register_definition(&definition).unwrap();
        }
    }
    path
}

fn output(path: &Path) -> Value {
    let mut options = RecommendOptions::new(path);
    options.format = OutputFormat::Json;
    serde_json::from_str(&recommend(&options).unwrap()).unwrap()
}

#[test]
fn a_registered_definition_gives_the_generator_its_target_and_where_each_value_came_from() {
    let dir = tempfile::tempdir().unwrap();
    let path = lake(
        dir.path(),
        &[
            ("redis-chaos", &redis_chaos(), false),
            ("weekly", "{\"gameday\": true}", true),
        ],
    );
    let store = AnalyticsStore::open_read_only(&path).unwrap();

    let registered = registered_targets(
        &store,
        &FitTable::bundled().unwrap(),
        &tumult_plugin::discovery::bundled(),
    )
    .unwrap();

    assert!(
        registered.unreadable.is_empty(),
        "{:?}",
        registered.unreadable
    );
    let [target] = registered.targets.as_slice() else {
        panic!("{:#?}", registered.targets);
    };
    assert_eq!(target.id, "def:redis-chaos");
    assert_eq!(target.label, "redis");
    assert_eq!(target.technology.as_deref(), Some("redis"));
    assert_eq!(target.environment.as_deref(), Some("lab"));
    let container = &target.properties[&Property::Container];
    assert_eq!(container.value, "docker-redis-1");
    assert_eq!(container.source, "the registered definition redis-chaos");
}

#[test]
fn recommend_adds_the_candidates_and_keeps_every_field_it_had() {
    let dir = tempfile::tempdir().unwrap();
    let bare = output(&lake(dir.path(), &[]));
    let dir = tempfile::tempdir().unwrap();
    let path = lake(
        dir.path(),
        &[
            ("redis-chaos", &redis_chaos(), false),
            ("broken", "title: [", false),
        ],
    );

    let with = output(&path);

    assert!(bare.get("candidates").is_none(), "{bare:#}");
    for key in bare.as_object().unwrap().keys() {
        assert!(with.get(key).is_some(), "{key} is gone");
    }
    let functions: Vec<&str> = with["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["function"].as_str().unwrap())
        .collect();
    let reasons: Vec<&str> = with["not_offered"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["function"] == "tumult-db-redis::block-clients")
        .map(|n| n["reason"].as_str().unwrap())
        .collect();
    assert_eq!(
        reasons,
        ["tumult-db-redis::block-clients can not be aimed at redis: the node records no host"]
    );
    assert!(
        functions.contains(&"tumult-containers::pause-container"),
        "{functions:?}"
    );
    let first = &with["candidates"][0];
    assert_eq!(first["target"], "def:redis-chaos");
    assert!(first["why"][0]["rule"].is_string());
    assert!(first["draft"].as_str().unwrap().contains("generated"));
    let notes: Vec<&str> = with["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        notes.iter().any(|n| n.contains("broken")),
        "the unreadable definition is named: {notes:?}"
    );
    let text = {
        let mut options = RecommendOptions::new(&path);
        options.format = OutputFormat::Text;
        recommend(&options).unwrap()
    };
    assert!(text.contains("Suggested experiments"), "{text}");
    assert!(
        text.contains("tumult-containers::pause-container on def:redis-chaos"),
        "{text}"
    );
}
