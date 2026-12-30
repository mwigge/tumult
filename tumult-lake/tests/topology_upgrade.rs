//! The declared topology of a lake that an older release wrote. The open
//! that upgrades the lake gives all of it to the source `file`, and loses
//! nothing. Each shape is one of `tests/shapes`.

use std::path::{Path, PathBuf};

use duckdb::{Config, Connection};
use tumult_lake::{AnalyticsStore, Store};

/// What `tumult topology import` of a release up to 3.1.2 wrote: `shop`
/// depends on `orders-db` and `mail`. A run made `seen`, which no file
/// declares, and `old` was declared before the import marked its services.
const DECLARED: &str = r#"
    INSERT INTO graph_nodes (id, kind, label, attrs) VALUES
        ('svc:shop', 'service', 'shop',
            '{"declared": true, "owner": "team-shop", "tier": "service"}'),
        ('svc:orders-db', 'service', 'orders-db', '{"declared": true, "tier": "data"}'),
        ('svc:mail', 'service', 'mail', '{"declared": true}'),
        ('svc:alone', 'service', 'alone', '{"declared": true}'),
        ('svc:old', 'service', 'old', NULL),
        ('svc:seen', 'service', 'seen', '{}');
    INSERT INTO graph_edges (src, rel, dst, run_id, ts, attrs) VALUES
        ('svc:shop', 'depends_on', 'svc:orders-db', '__topology__', 0, '{}'),
        ('svc:shop', 'depends_on', 'svc:mail', '__topology__', 0, '{}'),
        ('svc:mail', 'depends_on', 'svc:old', '__topology__', 0, '{}'),
        ('run:r', 'targets', 'svc:seen', 'r', 1, '{}');
"#;

/// A lake of the shape `name`, with [`DECLARED`] in it.
fn old_lake(dir: &Path, name: &str) -> PathBuf {
    let shape = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/shapes/{name}.sql"));
    let shape = std::fs::read_to_string(shape).unwrap();
    let storage = shape
        .lines()
        .find_map(|line| line.strip_prefix("-- storage_compatibility_version = "))
        .expect("a shape names its storage version");
    let config = Config::default()
        .with("storage_compatibility_version", storage)
        .unwrap();
    let lake = dir.join(format!("{name}.duckdb"));
    let conn = Connection::open_with_flags(&lake, config).unwrap();
    conn.execute_batch(&shape).unwrap();
    conn.execute_batch(DECLARED).unwrap();
    lake
}

/// Each row of `sql`, its columns joined by `|`, with `-` for NULL.
fn rows(lake: &Path, sql: &str) -> Vec<String> {
    let conn = Connection::open(lake).unwrap();
    let mut stmt = conn.prepare(sql).unwrap();
    let found = stmt
        .query_map([], |row| {
            (0..row.as_ref().column_count())
                .map(|at| {
                    Ok(match row.get::<_, duckdb::types::Value>(at)? {
                        duckdb::types::Value::Null => "-".to_string(),
                        duckdb::types::Value::Text(text) => text,
                        other => format!("{other:?}"),
                    })
                })
                .collect::<duckdb::Result<Vec<String>>>()
        })
        .unwrap();
    found.map(|row| row.unwrap().join("|")).collect()
}

const SERVICES: &str = "SELECT source, service, owner, tier, \
     CAST(imported_at_ns AS VARCHAR) FROM topology_services ORDER BY service";
const DEPENDENCIES: &str = "SELECT source, service, depends_on, \
     CAST(imported_at_ns AS VARCHAR) FROM topology_dependencies ORDER BY position";
const GRAPH: &str = "SELECT id, kind, label, CAST(attrs AS VARCHAR) FROM graph_nodes \
     WHERE kind = 'service' \
     UNION ALL SELECT src, rel, dst, run_id FROM graph_edges ORDER BY ALL";

const SHAPES: [&str; 6] = [
    "v8-2.19.0",
    "v9-2.20.0",
    "v13-2.21.0",
    "v15-2.22.0",
    "v21-3.0.0",
    "v26-3.0.4",
];

#[test]
fn every_shipped_lake_gives_its_declared_topology_to_the_source_file() {
    for shape in SHAPES {
        let dir = tempfile::tempdir().unwrap();
        let lake = old_lake(dir.path(), shape);
        let before = rows(&lake, GRAPH);

        drop(Store::open(&lake).unwrap());

        assert_eq!(
            rows(&lake, SERVICES),
            [
                "file|alone|-|-|-",
                "file|mail|-|-|-",
                "file|old|-|-|-",
                "file|orders-db|-|data|-",
                "file|shop|team-shop|service|-",
            ],
            "{shape}"
        );
        assert_eq!(
            rows(&lake, DEPENDENCIES),
            [
                "file|shop|orders-db|-",
                "file|shop|mail|-",
                "file|mail|old|-"
            ],
            "{shape}"
        );
        assert_eq!(rows(&lake, GRAPH), before, "{shape}: the graph as it was");
        drop(AnalyticsStore::open(&lake).unwrap());
        assert_eq!(rows(&lake, SERVICES).len(), 5, "{shape}: once");
    }
}
