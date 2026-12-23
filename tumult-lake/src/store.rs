//! The store handle ([`Store`]), connection open helpers, the shared schema
//! migration, and crate-internal query utilities (split out of the crate
//! root).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use duckdb::{params, Connection};

use crate::error::StoreError;
use crate::instance::{self, Access};
use crate::lake_lock::{write_deadline, Hold};
use crate::reader::Reader;
use crate::schema;
use crate::sql;
use crate::write_open::{self, NotOpened};
use crate::writer::Writer;

/// Total attempts an open for reading makes before reporting the store as
/// locked. An open for writing waits longer (`crate::write_open`).
const OPEN_ATTEMPTS: u32 = 3;
/// Backoff between open attempts while another process finishes a write.
const OPEN_BACKOFF: Duration = Duration::from_millis(50);

/// Whether a `DuckDB` error is the file-lock conflict raised when another
/// process already holds the store open.
fn is_lock_conflict(err: &duckdb::Error) -> bool {
    crate::error::duckdb_kind(err) == crate::StoreErrorKind::Lock
}

/// Open a `DuckDB` connection with a short bounded retry, mapping a persistent
/// lock conflict to [`StoreError::StoreLocked`].
fn open_with_retry<T>(
    path: &Path,
    open: impl Fn() -> Result<T, duckdb::Error>,
) -> Result<T, StoreError> {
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
    /// Open (creating if needed) the store at `path`, run the schema steps
    /// it lacks, let go of it, and return a handle. The store directory is created with
    /// mode `0o700`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::WriterLock`] if another process holds the
    /// writer lock of the lake, [`StoreError::StoreLocked`] if another
    /// process holds the store read-write, [`StoreError::SchemaTooNew`] for
    /// a lake that a later build wrote, [`StoreError::Migration`] when a
    /// schema step fails or the ledger of steps does not fit this build, or
    /// another error if the file cannot be opened.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::open_to_write(path, Hold::OneWrite).map(|(store, _)| store)
    }

    /// [`Self::open`], and the writer that ran the schema steps. The lake is
    /// opened once, so the wait for other processes ends within its 10
    /// seconds, and none can come between. `hold` tells the other writers
    /// how long this one keeps the lake.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::open`].
    pub fn open_to_write(path: &Path, hold: Hold) -> Result<(Self, Writer), StoreError> {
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
        let writer = store.writer_for(hold, write_deadline())?;
        writer.migrate(path)?;
        log_opened(&writer)?;
        sweep_stale_uploads(path);
        Ok((store, writer))
    }

    /// Path of the underlying database file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A handle to an existing store file WITHOUT opening any connection.
    #[must_use]
    pub fn at(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    /// Open the single-writer read-write connection. While another process
    /// reads the lake, or opened it for one write, it waits up to 10
    /// seconds for it to let go. It takes a share of the writer lock of the lake ([`crate::LakeLock`]) first, and holds
    /// it as long as the writer lives. The writers of one process share
    /// the lock; the daemon keeps one `Writer` by construction (one
    /// channel, one task). Every writer and reader that this process has
    /// open on the lake works on one `DuckDB` database, so each sees what
    /// the others commit.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::WriterLock`] if ANOTHER PROCESS holds the
    /// writer lock, [`StoreError::StoreLocked`] if another process holds
    /// the file in a way `DuckDB` refuses, and
    /// [`StoreError::SchemaTooNew`] for a lake that a later build wrote.
    pub fn writer(&self) -> Result<Writer, StoreError> {
        self.writer_by(write_deadline())
    }

    /// [`Self::writer`], which waits for other processes until `end`: the
    /// tries of one task share one end.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::writer`].
    pub fn writer_by(&self, end: Instant) -> Result<Writer, StoreError> {
        self.writer_for(Hold::Long, end)
    }

    fn writer_for(&self, hold: Hold, end: Instant) -> Result<Writer, StoreError> {
        let opened = write_open::open_to_write(&self.path, hold, end);
        let (lock, conn, share) = opened.map_err(|refused| match refused {
            NotOpened::Lock(error) => StoreError::WriterLock(error),
            NotOpened::Held => StoreError::StoreLocked {
                path: self.path.clone(),
            },
            NotOpened::DuckDb(error) => StoreError::from(error),
        })?;
        let writer = Writer {
            conn,
            clock: crate::lake::now_ns,
            entities: crate::entities::EntityBook::default(),
            _share: share,
            _lock: lock,
        };
        // Also for a writer that is opened without a migration, as the
        // ingest task does when it rebuilds its connection.
        if let Some(stored) = newer_schema(&writer.conn)? {
            return Err(StoreError::SchemaTooNew {
                stored,
                supported: schema::CURRENT_SCHEMA_VERSION,
            });
        }
        writer
            .conn
            .set_prepared_statement_cache_capacity(crate::writer::STATEMENT_CACHE);
        Ok(writer)
    }

    /// Open a reader. Beside a writer of this process it is a connection
    /// to the database of that writer, so it keeps the file lock of the
    /// writer and sees each write once it is committed. Without one, the
    /// lake opens read-only (`access_mode = READ_ONLY`), and the reader
    /// sees the lake as it was when it opened. Readers of several
    /// processes coexist, also beside a writer of Tumult in another
    /// process, which holds its lock shared on Unix. The store must
    /// already exist and be migrated. Open a fresh reader per unit of work
    /// (the API opens one per request; the lake scheduler one per run).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::StoreLocked`] if the open is blocked, or another
    /// error if the file does not exist yet.
    pub fn read_only(&self) -> Result<Reader, StoreError> {
        let (conn, share) = open_with_retry(&self.path, || {
            instance::connect(&self.path, Access::ReadOnly)
        })?;
        Ok(Reader {
            conn,
            _share: share,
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
    let storage: Option<String> =
        conn.query_row(sql::store::STORAGE_VERSION, params![], |row| row.get(0))?;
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
            rollback(conn);
            Err(e)
        }
    }
}

/// Roll back the open transaction on `conn` after a failure. A ROLLBACK
/// that fails as well is logged, and the caller returns the first error.
pub(crate) fn rollback(conn: &Connection) {
    if let Err(e) = conn.execute_batch(sql::tx::ROLLBACK) {
        tracing::warn!(
            name: "lake.transaction.rollback_failed",
            { error.message = %e },
            "could not roll back a failed transaction"
        );
    }
}

/// The schema version the lake records when it is later than the one this
/// build writes, `None` otherwise. A lake without `schema_meta` is a new
/// one and has no version to compare.
///
/// Tables gain columns with a version and most inserts name no columns, so
/// an older build would fail on every write to a newer lake. The callers
/// refuse to open one before the schema steps (`crate::migrate`) change
/// anything.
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

    /// A ROLLBACK that fails is logged, and the error of the closure is
    /// the one returned.
    #[test]
    fn with_tx_logs_a_rollback_that_fails() {
        let conn = Connection::open_in_memory().unwrap();
        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::WARN, || {
            let result: Result<(), StoreError> = with_tx(&conn, || {
                // The closure ends the transaction itself, so the ROLLBACK
                // of `with_tx` finds none to roll back.
                conn.execute_batch("ROLLBACK").map_err(StoreError::from)?;
                Err(StoreError::Internal("the closure failed".into()))
            });
            assert!(
                matches!(&result, Err(StoreError::Internal(m)) if m == "the closure failed"),
                "{result:?}"
            );
        });
        let failed = logs.named("lake.transaction.rollback_failed");
        assert_eq!(failed.len(), 1, "{}", logs.raw);
        let message = failed[0]["error.message"].as_str().unwrap_or_default();
        assert!(message.contains("no transaction"), "{}", logs.raw);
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
        // A second writer within the process succeeds: it shares the
        // database of the lake (`instance`).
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
