//! The store handle ([`Store`]), connection open helpers, the shared schema
//! migration, and crate-internal query utilities (split out of the crate
//! root).

use std::path::{Path, PathBuf};
use std::time::Duration;

use duckdb::{params, AccessMode, Config, Connection};

use crate::error::StoreError;
use crate::reader::Reader;
use crate::schema;
use crate::sql;
use crate::writer::Writer;

/// Total attempts an open makes before reporting the store as locked.
const OPEN_ATTEMPTS: u32 = 3;
/// Backoff between open attempts while another process finishes a write.
const OPEN_BACKOFF: Duration = Duration::from_millis(50);

/// Whether a `DuckDB` error is the file-lock conflict raised when another
/// process already holds the store open.
fn is_lock_conflict(err: &duckdb::Error) -> bool {
    matches!(
        err,
        duckdb::Error::DuckDBFailure(_, Some(msg))
            if msg.contains("Could not set lock") || msg.contains("Conflicting lock")
    )
}

/// Open a `DuckDB` connection with a short bounded retry, mapping a persistent
/// lock conflict to [`StoreError::StoreLocked`].
fn open_with_retry(
    path: &Path,
    open: impl Fn() -> Result<Connection, duckdb::Error>,
) -> Result<Connection, StoreError> {
    let mut attempt = 1;
    loop {
        match open() {
            Ok(conn) => return Ok(conn),
            Err(err) if is_lock_conflict(&err) => {
                if attempt >= OPEN_ATTEMPTS {
                    return Err(StoreError::StoreLocked {
                        path: path.to_path_buf(),
                    });
                }
                std::thread::sleep(OPEN_BACKOFF);
                attempt += 1;
            }
            Err(err) => return Err(StoreError::from(err)),
        }
    }
}

/// Serialise attribute pairs as a JSON object for binding into a
/// `MAP(VARCHAR, VARCHAR)` column (`CAST(json(?) AS MAP(VARCHAR,VARCHAR))`).
pub(crate) fn attrs_json(attrs: &[(String, String)]) -> Result<String, StoreError> {
    let map: serde_json::Map<String, serde_json::Value> = attrs
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
        .collect();
    Ok(serde_json::Value::Object(map).to_string())
}

/// A handle to the store file. Cheap to construct; connections are opened
/// per role via [`Store::writer`] and [`Store::read_only`].
pub struct Store {
    path: PathBuf,
}

impl Store {
    /// Open (creating if needed) the store at `path`, run schema migrations,
    /// and return a handle. The store directory is created with mode `0o700`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::StoreLocked`] if another process holds the store
    /// read-write, or another error if the file cannot be opened or migrated.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        let store = Self {
            path: path.to_path_buf(),
        };
        // Open once read-write to initialise/migrate the schema.
        let writer = store.writer()?;
        writer.migrate()?;
        log_opened(&writer)?;
        sweep_stale_uploads(path);
        Ok(store)
    }

    /// Path of the underlying database file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A handle to an existing store file WITHOUT opening any connection.
    /// Readers in other processes require the daemon writer to be stopped.
    #[must_use]
    pub fn at(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    /// Open the single-writer read-write connection.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::StoreLocked`] if ANOTHER PROCESS holds a
    /// read-write connection to the same file. (Within one process,
    /// `duckdb-rs` shares a single instance per path, so the daemon keeps
    /// exactly one `Writer` by construction — one channel, one task.)
    /// Returns [`StoreError::SchemaTooNew`] for a lake that a later build
    /// wrote.
    pub fn writer(&self) -> Result<Writer, StoreError> {
        let conn = open_with_retry(&self.path, || Connection::open(&self.path))?;
        // Also for a writer that is opened without a migration, as the
        // ingest task does when it rebuilds its connection.
        if let Some(stored) = newer_schema(&conn)? {
            return Err(StoreError::SchemaTooNew {
                stored,
                supported: schema::CURRENT_SCHEMA_VERSION,
            });
        }
        Ok(Writer {
            conn,
            clock: crate::lake::now_ns,
            entities: crate::entities::EntityBook::default(),
        })
    }

    /// Open a read-only connection (`access_mode = READ_ONLY`). Multiple
    /// read-only connections coexist across processes only when no process
    /// holds a writer. Within one process they share the existing instance.
    /// The store must already exist and be migrated.
    ///
    /// The connection pins its snapshot at open: it does NOT observe writes
    /// committed afterwards — open a fresh reader per unit of work (the API
    /// opens one per request; the lake scheduler one per run).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::StoreLocked`] if the open is blocked, or another
    /// error if the file does not exist yet.
    pub fn read_only(&self) -> Result<Reader, StoreError> {
        let conn = open_with_retry(&self.path, || {
            let config = Config::default().access_mode(AccessMode::ReadOnly)?;
            Connection::open_with_flags(&self.path, config)
        })?;
        Ok(Reader {
            conn,
            path: self.path.clone(),
        })
    }
}

/// The `DuckDB` engine that has a lake open, and the storage format of the
/// lake file. An engine keeps the format of a file it opens, so an old
/// lake can have an older format than a new one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineVersions {
    /// The engine, as `PRAGMA version` names it: `v2.0.0`.
    pub engine: String,
    /// The storage format of the lake file, as `DuckDB` tags the database:
    /// `v2.0.0+` is a file that needs `DuckDB` 2.0.0 or later.
    pub storage: String,
}

/// Read the [`EngineVersions`] of the lake that `conn` has open.
pub(crate) fn engine_versions(conn: &Connection) -> Result<EngineVersions, StoreError> {
    let engine = conn.version()?;
    let storage: Option<String> = conn.query_row(
        "SELECT tags['storage_version'] FROM duckdb_databases() \
         WHERE database_name = current_database()",
        params![],
        |row| row.get(0),
    )?;
    let storage = storage.ok_or_else(|| {
        StoreError::Internal("DuckDB gives no storage version for the lake file".to_string())
    })?;
    Ok(EngineVersions { engine, storage })
}

/// Log the schema version of the lake that `writer` has open, the engine
/// and the storage format of the file.
fn log_opened(writer: &Writer) -> Result<(), StoreError> {
    let schema = writer.schema_version()?;
    let versions = engine_versions(&writer.conn)?;
    tracing::info!(
        name: "lake.store.opened",
        {
            lake.schema.version = schema,
            lake.engine = versions.engine.as_str(),
            lake.storage = versions.storage.as_str(),
        },
        "opened the lake"
    );
    Ok(())
}

/// How long the temporary file of an upload may go unwritten before the
/// store, when it opens, takes it for one cut off by a stop or a crash.
const STALE_UPLOAD: Duration = Duration::from_secs(3600);

/// Remove the stale temporary upload files next to the store at `path`.
/// A failure is logged and does not stop the store from opening.
fn sweep_stale_uploads(path: &Path) {
    let files = crate::attachments_dir(path);
    match crate::manual::files::sweep_uploads(&files, STALE_UPLOAD, std::time::SystemTime::now()) {
        Ok(0) => {}
        Ok(removed) => tracing::info!(
            name: "lake.attachments.swept",
            removed,
            "removed stale upload files from the attachments folder"
        ),
        Err(e) => tracing::warn!(
            name: "lake.attachments.sweep_failed",
            error = %e,
            "could not remove stale upload files from the attachments folder"
        ),
    }
}

/// Run `f` inside a transaction on `conn` (single-writer, so a plain
/// `BEGIN`/`COMMIT` batch is enough).
pub(crate) fn with_tx<T, E: From<StoreError>>(
    conn: &Connection,
    f: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    conn.execute_batch(sql::tx::BEGIN)
        .map_err(StoreError::from)?;
    match f() {
        Ok(v) => {
            conn.execute_batch(sql::tx::COMMIT)
                .map_err(StoreError::from)?;
            Ok(v)
        }
        Err(e) => {
            let _ = conn.execute_batch(sql::tx::ROLLBACK);
            Err(e)
        }
    }
}

/// The schema version the lake records when it is later than the one this
/// build writes, `None` otherwise. A lake without `schema_meta` is a new
/// one and has no version to compare.
///
/// Tables gain columns with a version and most inserts name no columns, so
/// an older build would fail on every write to a newer lake. The callers
/// refuse to open one before [`migrate`] changes anything.
pub(crate) fn newer_schema(conn: &Connection) -> Result<Option<i64>, duckdb::Error> {
    let has_meta: bool =
        conn.query_row(sql::store::SCHEMA_META_EXISTS, params![], |row| row.get(0))?;
    if !has_meta {
        return Ok(None);
    }
    let mut stmt = conn.prepare(sql::store::NEWEST_SCHEMA_VERSION)?;
    let stored: Option<i64> = stmt.query_row(params![], |row| row.get(0))?;
    Ok(stored.filter(|version| *version > schema::CURRENT_SCHEMA_VERSION))
}

/// Shared schema migration: the full v3 DDL (telemetry + manual-evidence +
/// analytics families), the ChaosGraph tables, the `experiment_runs` view,
/// the static compliance-article seed, and the `schema_meta` version.
/// Idempotent — every statement is `IF NOT EXISTS` / `ADD COLUMN IF NOT
/// EXISTS` / upsert, and the version only advances. Used by both write
/// paths ([`Writer::migrate`] and [`crate::duckdb_store::AnalyticsStore`]).
pub(crate) fn migrate(conn: &Connection) -> Result<(), duckdb::Error> {
    for ddl in schema::CREATE_TABLES {
        conn.execute_batch(ddl)?;
    }
    crate::sightings::backfill(conn, crate::lake::now_ns())?;
    // v4 → v5: rebuild the run tables index-free (crash-robustness — see
    // schema.rs). Conditional on the stored version actually being 4: older
    // databases have no run tables to rebuild, and fresh ones got the v5
    // shape from CREATE_TABLES above.
    let stored: Option<i64> = {
        let mut stmt = conn.prepare(sql::store::SCHEMA_VERSION)?;
        stmt.query_row(params![], |row| row.get(0)).ok()
    };
    if stored == Some(4) {
        conn.execute_batch(schema::MIGRATE_V5_RUN_TABLES_INDEX_FREE)?;
    }
    // v2–v7 → v8: rebuild `manual_experiments` index-free (same crash-
    // robustness rule as v5 — see schema.rs). Conditional on the stored
    // version actually being 2..=7: v0/v1 databases have no manual tables to
    // rebuild, and fresh ones got the v8 shape from CREATE_TABLES above.
    if stored.is_some_and(|v| (2..8).contains(&v)) {
        conn.execute_batch(schema::MIGRATE_V8_MANUAL_EXPERIMENTS_INDEX_FREE)?;
    }
    // v22: the DR columns of the manual tables. After the v8 rebuild, which
    // copies the v8 columns of `manual_experiments` by position.
    conn.execute_batch(schema::MANUAL_V22_COLUMNS)?;
    // v26: the plan scenarios of a record, after the v8 rebuild likewise.
    conn.execute_batch(schema::MANUAL_V26_COLUMNS)?;
    // < v6: seed the `legacy` backfill identity so pre-auth free-text
    // `entered_by` / `reviewed_by` values on manual-experiment rows
    // semantically belong to a real (but un-loginable: password_hash '!',
    // disabled) user and the audit hash chain is never rewritten. Guarded
    // strictly on the stored version — idempotent by version, like the v5
    // rebuild; fresh databases (stored = None) have no legacy rows and get
    // no legacy user.
    if stored.is_some_and(|v| v < 6) {
        conn.execute(sql::store::INSERT_LEGACY_USER, [])?;
    }
    // ChaosGraph node/edge tables (part of schema v3): DDL lives in
    // `tumult_graph::sql`. `IF NOT EXISTS` / `ADD COLUMN IF NOT EXISTS`
    // make both the fresh-install DDL and the additive migration for
    // pre-existing databases.
    conn.execute_batch(tumult_graph::sql::CREATE_TABLES)?;
    conn.execute_batch(tumult_graph::sql::MIGRATE_EDGES_ADD_ATTRS)?;
    for amendment in schema::AMEND_TABLES {
        conn.execute_batch(amendment)?;
    }
    for view in schema::create_views() {
        conn.execute_batch(&view)?;
    }
    // Static `ComplianceArticle` nodes from the citation registry:
    // deterministic and run-independent, seeded at migrate time.
    // Idempotent — nodes upsert on their primary key.
    for node in tumult_graph::compliance_article_nodes() {
        conn.execute(
            tumult_graph::sql::UPSERT_NODE,
            params![
                node.id,
                node.kind.as_str(),
                node.label,
                node.attrs.to_string()
            ],
        )?;
    }
    let mut stmt = conn.prepare(sql::store::SCHEMA_VERSION)?;
    let version: Option<i64> = stmt.query_row(params![], |row| row.get(0)).ok();
    match version {
        None => {
            conn.execute(
                sql::store::INSERT_SCHEMA_VERSION,
                params![schema::CURRENT_SCHEMA_VERSION],
            )?;
        }
        Some(stored) if stored < schema::CURRENT_SCHEMA_VERSION => {
            conn.execute(
                sql::store::UPDATE_SCHEMA_VERSION,
                params![schema::CURRENT_SCHEMA_VERSION],
            )?;
        }
        Some(_) => {}
    }
    Ok(())
}

/// Shared JSON-rows query: each row as a JSON object (`{column: value}`)
/// via DuckDB's `row_to_json`. Backs [`Reader::query_json_rows`] (public)
/// and [`Writer::query_json_rows`] (crate-internal retention checks).
pub(crate) fn query_json_rows(
    conn: &Connection,
    sql: &str,
) -> Result<Vec<serde_json::Value>, StoreError> {
    query_json_rows_bound(conn, sql, &[] as &[&str])
}

/// A value bound to a `$n` placeholder of a query: it reaches the engine
/// as data and is never part of the statement's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SqlParam {
    Null,
    Int(i64),
    Text(String),
}

impl SqlParam {
    /// A list of texts as one parameter: a JSON array, read back in the
    /// statement with `from_json(CAST($n AS VARCHAR), '["VARCHAR"]')`.
    #[must_use]
    pub fn text_list(items: &[String]) -> Self {
        Self::Text(serde_json::Value::from(items).to_string())
    }
}

impl duckdb::ToSql for SqlParam {
    fn to_sql(&self) -> duckdb::Result<duckdb::types::ToSqlOutput<'_>> {
        use duckdb::types::{ToSqlOutput, Value};
        Ok(match self {
            Self::Null => ToSqlOutput::Owned(Value::Null),
            Self::Int(n) => ToSqlOutput::Owned(Value::BigInt(*n)),
            Self::Text(text) => ToSqlOutput::from(text.as_str()),
        })
    }
}

/// [`query_json_rows`] with `params` bound to the statement's
/// placeholders, in order: `?`, or `$1`, `$2`, …, every one of which the
/// statement must use. A value from a request or a file goes here, never
/// into the statement text.
pub(crate) fn query_json_rows_bound<P: duckdb::ToSql>(
    conn: &Connection,
    sql: &str,
    params: &[P],
) -> Result<Vec<serde_json::Value>, StoreError> {
    let wrapped = json_rows_sql(sql);
    let mut stmt = conn.prepare(&wrapped)?;
    let rows = stmt.query_map(duckdb::params_from_iter(params.iter()), |r| {
        r.get::<usize, String>(0)
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row?)?);
    }
    Ok(out)
}

/// The rows of the query `sql`, each as one JSON object in the column `j`.
fn json_rows_sql(sql: &str) -> String {
    format!("SELECT row_to_json(t) AS j FROM ({sql}) AS t")
}

/// The statements of the store itself, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![json_rows_sql("SELECT id, state FROM runs")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attrs_json_serializes_pairs_as_a_json_object() {
        let json = attrs_json(&[
            ("k".to_string(), "v".to_string()),
            ("nested".to_string(), "va\"l".to_string()),
        ])
        .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["k"], serde_json::json!("v"));
        assert_eq!(parsed["nested"], serde_json::json!("va\"l"));
        assert_eq!(attrs_json(&[]).unwrap(), "{}");
    }

    #[test]
    fn with_tx_rolls_back_when_the_closure_fails() {
        let conn = Connection::open_in_memory().unwrap();
        let result: Result<(), StoreError> = with_tx(&conn, || {
            conn.execute_batch("CREATE TABLE rolled_back (v INTEGER)")
                .map_err(StoreError::from)?;
            // A failure mid-transaction must unwind everything above.
            conn.execute_batch("INSERT INTO nonexistent VALUES (1)")
                .map_err(StoreError::from)?;
            Ok(())
        });
        assert!(result.is_err());
        // The DDL went away with the transaction.
        assert!(conn.prepare("SELECT v FROM rolled_back").is_err());
    }

    #[test]
    fn with_tx_commits_on_success() {
        let conn = Connection::open_in_memory().unwrap();
        with_tx(&conn, || {
            conn.execute_batch("CREATE TABLE committed (v INTEGER)")
                .map_err(StoreError::from)?;
            Ok::<_, StoreError>(())
        })
        .unwrap();
        assert!(conn.prepare("SELECT v FROM committed").is_ok());
    }

    #[test]
    fn query_json_rows_maps_rows_and_surfaces_sql_errors() {
        let conn = Connection::open_in_memory().unwrap();
        let rows = query_json_rows(&conn, "SELECT 1 AS v, 'x' AS s").unwrap();
        assert_eq!(rows, vec![serde_json::json!({"v": 1, "s": "x"})]);
        assert!(query_json_rows(&conn, "SELECT FROM nonsense").is_err());
    }

    /// A bound value is data whatever it holds: a quote or a statement
    /// in it is compared, not run.
    #[test]
    fn a_bound_value_is_compared_as_text_and_never_parsed() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE t (name VARCHAR); INSERT INTO t VALUES ('a'), ('o''b')")
            .unwrap();
        let named = |name: &str| {
            query_json_rows_bound(&conn, "SELECT name FROM t WHERE name = ?", &[name]).unwrap()
        };
        assert_eq!(named("o'b"), vec![serde_json::json!({"name": "o'b"})]);
        assert_eq!(named("x' OR '1'='1"), Vec::<serde_json::Value>::new());
        let both = query_json_rows_bound(
            &conn,
            "SELECT name FROM t WHERE name IN (?, ?) ORDER BY 1",
            &["o'b", "a"],
        )
        .unwrap();
        assert_eq!(both.len(), 2);
    }

    #[test]
    fn a_bound_parameter_is_a_value_and_never_part_of_the_statement() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE t (name VARCHAR, n BIGINT);
             INSERT INTO t VALUES ('a', 1), ('b', 2), ('it''s', 3);",
        )
        .unwrap();
        let hostile = "a' OR '1'='1";
        let rows = query_json_rows_bound(
            &conn,
            "SELECT name, n FROM t WHERE name = $1 OR n = $2 ORDER BY n",
            &[SqlParam::Text(hostile.into()), SqlParam::Int(2)],
        )
        .unwrap();
        assert_eq!(rows, vec![serde_json::json!({"name": "b", "n": 2})]);
        // The text comes back as it went in, quote and all.
        let rows = query_json_rows_bound(
            &conn,
            "SELECT $1 AS s, $1 = 'it''s' AS same",
            &[SqlParam::Text("it's".into())],
        )
        .unwrap();
        assert_eq!(rows, vec![serde_json::json!({"s": "it's", "same": true})]);
        // A null parameter switches a filter off; a JSON list of texts is
        // a list to match against.
        let listed = "SELECT name FROM t WHERE $1 IS NULL \
                      OR list_contains(from_json(CAST($1 AS VARCHAR), '[\"VARCHAR\"]'), name) \
                      ORDER BY n";
        let all = query_json_rows_bound(&conn, listed, &[SqlParam::Null]).unwrap();
        assert_eq!(all.len(), 3);
        let some =
            query_json_rows_bound(&conn, listed, &[SqlParam::text_list(&["it's".into()])]).unwrap();
        assert_eq!(some, vec![serde_json::json!({"name": "it's"})]);
    }

    #[test]
    fn store_handle_reports_its_path() {
        let d = tempfile::TempDir::new().unwrap();
        let path = d.path().join("k.duckdb");
        let store = Store::open(&path).unwrap();
        assert_eq!(store.path(), path);
        // `at` is a pure handle: same path, no connection opened.
        assert_eq!(Store::at(&path).path(), path);
        // A second writer within the process succeeds (shared instance) —
        // the cross-process lock is what open_with_retry guards.
        assert!(store.writer().is_ok());
        // A read-only connection opens alongside the writer.
        assert!(store.read_only().is_ok());
    }

    #[test]
    fn read_only_rejects_a_missing_store_file() {
        let d = tempfile::TempDir::new().unwrap();
        let missing = d.path().join("never-created.duckdb");
        // Not a lock conflict: a plain open error. (`Reader` is not Debug,
        // so no unwrap_err.)
        match Store::at(&missing).read_only() {
            Ok(_) => panic!("a missing store file must not open read-only"),
            Err(err) => assert!(!matches!(err, StoreError::StoreLocked { .. }), "{err:?}"),
        }
    }
}
