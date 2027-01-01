//! `DuckDB` embedded analytics store.
//!
//! Provides both in-memory and persistent (file-backed) analytics stores.
//! Persistent stores use WAL mode for crash safety, deduplicate journals
//! by `experiment_id`, and support schema versioning for future migrations.
//!
//! **Thread safety:** `AnalyticsStore` wraps a single `DuckDB` `Connection` and
//! is NOT thread-safe. For shared access, wrap in `Arc<Mutex<AnalyticsStore>>`.
//!
//! # Concurrency: one writer per lake
//!
//! Tumult opens the same `~/.tumult/lake.duckdb` from many places: the
//! daemon, the CLI (`tumult run` ingest, `tumult analyze`, `tumult
//! chaosgraph`, …) and the MCP server. One process writes it at a time:
//!
//! * **Reads open read-only.** [`AnalyticsStore::open_read_only`] opens with
//!   `access_mode = READ_ONLY` and takes no writer lock, so readers work
//!   beside a writer in another process, the daemon too. Use this for every
//!   read path (`query`, `stats`, coverage, and the `tumult-query` domain reads).
//! * **Writes take the writer lock.** [`AnalyticsStore::open`] takes a share
//!   of the writer lock of the lake ([`crate::LakeLock`]) before it opens the
//!   file read-write, and it also initialises/migrates the schema. While
//!   another process holds the lock, it fails at once with
//!   [`AnalyticsError::WriterLock`], which says the lake is in use.
//! * **One database per lake in a process.** Every store that a process
//!   opens on a lake, and every `Store` writer and reader, shares one
//!   `DuckDB` database, so each sees what the others commit.
//! * **`DuckDB`'s own lock is not the guard.** A read-write open takes an
//!   `fcntl` lock on the file, but that lock belongs to the process, and a
//!   process that closes another database on the file drops it. When it
//!   does conflict (a reader in another process holds the file), the opaque
//!   `DuckDB` lock error is mapped to the clear
//!   [`AnalyticsError::StoreLocked`]. A short bounded retry absorbs the
//!   brief window while the other process finishes.
//!
//! **Encryption limitation:** `DuckDB` does not support transparent
//! encryption-at-rest. The database file is stored in plaintext on disk.
//! Protect sensitive experiment data by relying on filesystem-level encryption
//! (e.g. LUKS, `FileVault`, `BitLocker`) and by restricting the store directory
//! permissions to `0o700` (which [`AnalyticsStore::open`] applies automatically).

use std::path::{Path, PathBuf};
use std::time::Duration;

use duckdb::{params, Connection};

use crate::error::AnalyticsError;
use crate::instance;
use crate::lake_lock::{write_deadline, Hold};
use crate::sql;
use crate::write_open::{self, NotOpened};

/// Total attempts an open for reading makes before reporting the store as locked.
/// A single retry window absorbs the brief moment another process holds the
/// store while finishing a write; a persistent holder still fails fast.
const OPEN_ATTEMPTS: u32 = 3;

/// Backoff between open attempts when the store is momentarily locked.
const OPEN_BACKOFF: Duration = Duration::from_millis(50);

/// Whether a `DuckDB` error is the file-lock conflict raised when another
/// process already holds the store open: its kind is
/// [`crate::StoreErrorKind::Lock`], on the read-write and the read-only
/// paths alike.
fn is_lock_conflict(err: &duckdb::Error) -> bool {
    crate::error::duckdb_kind(err) == crate::StoreErrorKind::Lock
}

/// Open a `DuckDB` connection with a short bounded retry, mapping a persistent
/// lock conflict to [`AnalyticsError::StoreLocked`]. `open` supplies the actual
/// open (read-write or read-only); any non-lock error propagates immediately.
fn open_with_retry<T>(
    path: &Path,
    open: impl Fn() -> Result<T, duckdb::Error>,
) -> Result<T, AnalyticsError> {
    let mut attempt = 1;
    loop {
        match open() {
            Ok(conn) => return Ok(conn),
            Err(err) if is_lock_conflict(&err) => {
                if attempt >= OPEN_ATTEMPTS {
                    return Err(AnalyticsError::StoreLocked {
                        path: path.to_path_buf(),
                    });
                }
                std::thread::sleep(OPEN_BACKOFF);
                attempt += 1;
            }
            Err(err) => return Err(AnalyticsError::from(err)),
        }
    }
}

pub mod autopilot;
mod graph;
mod ingest;
mod legacy;
mod maintenance;
mod query;
mod recovery_trend;
mod topology;
mod types;
mod value_text;

pub use recovery_trend::{RecoveryMetric, RecoveryPoint, RecoveryTrend};
pub use types::{
    AgenticContractAnalytics, AgenticFaultAnalytics, AgenticRunAnalytics, RunTally, StoreStats,
};

pub(crate) use ingest::{ingest_journal_with_experiment, store_own_journal};
pub(crate) use topology::{import_topology, read_declarations, remove_topology};

/// Embedded `DuckDB` analytics store for experiment journals.
///
/// **Not thread-safe.** Each instance holds a single `DuckDB` connection.
/// For concurrent access, wrap in `Arc<Mutex<AnalyticsStore>>`.
///
/// # Security
///
/// `DuckDB` does not encrypt data at rest by default. The database file at
/// `~/.tumult/lake.duckdb` is stored in plaintext on disk. For
/// environments where experiment data is sensitive, place the store on an
/// encrypted volume:
///
/// - **Linux**: LUKS full-disk or directory encryption (`fscrypt`, `ecryptfs`)
/// - **macOS**: `FileVault 2` (whole-disk) or an encrypted APFS volume
/// - **Windows**: `BitLocker` or an encrypted home directory
///
/// The store directory is automatically created with mode `0o700` (owner
/// read/write/execute only) by [`AnalyticsStore::open`], limiting access to
/// the process owner. However, directory permissions are not a substitute
/// for encryption — a privileged user or physical attacker can still access
/// the file without encryption.
///
/// Use the `TUMULT_LAKE_PATH` environment variable to redirect the persistent
/// store to a path on an encrypted volume when the default location is not
/// suitable.
pub struct AnalyticsStore {
    conn: Connection,
    /// The share of the database of the lake, for a store on a file.
    /// Declared after the connection, so the connection is closed when
    /// the share goes.
    _share: Option<instance::Share>,
    /// The share of the writer lock of a store opened for writing. Declared
    /// last, so it is dropped after the database has closed the file.
    _lock: Option<crate::LakeLock>,
}

impl AnalyticsStore {
    /// Returns the default persistent store path: `~/.tumult/lake.duckdb`
    ///
    /// Resolution order:
    /// 1. `TUMULT_LAKE_PATH` — the unified store path override.
    /// 2. `TUMULT_ANALYTICS_PATH` — deprecated alias (one release of grace;
    ///    a warning is printed when it takes effect).
    /// 3. `~/.tumult/lake.duckdb`.
    ///
    /// # Errors
    ///
    /// Returns [`AnalyticsError::Internal`] if the home directory cannot be
    /// determined and no override is set.
    pub fn default_path() -> Result<PathBuf, AnalyticsError> {
        // Explicit override first — lets scripts and demos isolate a store
        // without threading a flag through every command.
        if let Ok(path) = std::env::var("TUMULT_LAKE_PATH") {
            if !path.is_empty() {
                return Ok(PathBuf::from(path));
            }
        }
        if let Ok(path) = std::env::var("TUMULT_ANALYTICS_PATH") {
            if !path.is_empty() {
                tracing::warn!(
                    "TUMULT_ANALYTICS_PATH is deprecated; the unified store now \
                     lives at TUMULT_LAKE_PATH (default ~/.tumult/lake.duckdb). Migrate with \
                     `tumult store import-legacy` and unset TUMULT_ANALYTICS_PATH."
                );
                return Ok(PathBuf::from(path));
            }
        }
        tumult_core::store::default_lake_path().ok_or_else(|| {
            AnalyticsError::Internal(
                "cannot determine home directory; set TUMULT_LAKE_PATH to an explicit \
                 store path"
                    .to_string(),
            )
        })
    }

    /// # Errors
    ///
    /// Returns an error if the in-memory `DuckDB` connection or schema initialisation fails.
    #[must_use = "callers must handle connection or schema errors"]
    pub fn in_memory() -> Result<Self, AnalyticsError> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn,
            _share: None,
            _lock: None,
        };
        store.init_schema(None)?;
        Ok(store)
    }

    /// Open the persistent store **read-write** (the writer path).
    ///
    /// This creates the store directory (mode `0o700` on Unix), takes a
    /// share of the writer lock of the lake ([`crate::LakeLock`]), and
    /// initialises/migrates the schema. Use it for ingest and every other
    /// write path. The store holds the share until it is dropped.
    ///
    /// While another process reads the lake, or opened it for one write,
    /// this waits for it to let go: up to 10 seconds, or 40 seconds behind a
    /// reader and a minute behind a writer when this open is for one write
    /// too. While another one holds the lake for longer, it fails at once with
    /// [`AnalyticsError::WriterLock`]. For read-only access that works
    /// beside a writer, use [`AnalyticsStore::open_read_only`].
    ///
    /// # Errors
    ///
    /// Returns [`AnalyticsError::WriterLock`] if another process holds the
    /// writer lock, [`AnalyticsError::StoreLocked`] if `DuckDB` refuses the
    /// file to this process, or another error if the `DuckDB` file cannot be
    /// opened or schema initialisation fails.
    #[must_use = "callers must handle file open or schema errors"]
    pub fn open(path: &Path) -> Result<Self, AnalyticsError> {
        Self::open_for(path, Hold::Long)
    }

    /// [`Self::open`] for one write: a process that stores one thing and
    /// then lets go. Another such process waits for it.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::open`].
    #[must_use = "callers must handle file open or schema errors"]
    pub fn open_for_one_write(path: &Path) -> Result<Self, AnalyticsError> {
        Self::open_for(path, Hold::OneWrite)
    }

    fn open_for(path: &Path, hold: Hold) -> Result<Self, AnalyticsError> {
        // Ensure parent directory exists with restricted permissions
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        let opened = write_open::open_to_write(path, hold, write_deadline());
        let (lock, conn, share) = opened.map_err(|refused| match refused {
            NotOpened::Lock(error) => AnalyticsError::WriterLock(error),
            NotOpened::Held => AnalyticsError::StoreLocked {
                path: path.to_path_buf(),
            },
            NotOpened::DuckDb(error) => AnalyticsError::from(error),
        })?;
        let store = Self {
            conn,
            _share: Some(share),
            _lock: Some(lock),
        };
        store.init_schema(Some(path))?;
        Ok(store)
    }

    /// Open the persistent store **read-only** (the reader path).
    ///
    /// A read-only connection (`access_mode = READ_ONLY`) does not take the
    /// exclusive write lock, so multiple read-only openers coexist across
    /// processes: the CLI can query the store while the MCP server also holds it
    /// open. Use this for every read operation — [`AnalyticsStore::query`],
    /// [`AnalyticsStore::stats`], coverage, the `tumult-query` domain reads
    /// (`graph_query`, `graph_neighbors`, …), and so on.
    ///
    /// Beside a writer of this process it is a connection to the database
    /// of that writer, and it sees each write once it is committed.
    ///
    /// The store must already exist and have been initialised by a writer;
    /// read-only opens neither create nor migrate the schema. If the open fails
    /// because another process holds the store read-write (an exclusive lock
    /// blocks readers too), the error is mapped to
    /// [`AnalyticsError::StoreLocked`].
    ///
    /// # Errors
    ///
    /// Returns [`AnalyticsError::StoreLocked`] if a writer holds the store, or
    /// another error if the `DuckDB` file cannot be opened read-only (e.g. it
    /// does not exist yet).
    #[must_use = "callers must handle file open errors"]
    pub fn open_read_only(path: &Path) -> Result<Self, AnalyticsError> {
        let (conn, share) = open_with_retry(path, || instance::connect_to_read(path))?;
        Ok(Self {
            conn,
            _share: Some(share),
            _lock: None,
        })
    }

    /// Turn off every access of this connection outside the database:
    /// host files, the network, other databases and extensions
    /// (`enable_external_access = false`, the setting
    /// `tumult_intelligence::locked_reader` opens with). Call it before
    /// running SQL that a caller wrote. Tables already loaded stay
    /// readable, so an in-memory store can load journals first. `DuckDB`
    /// refuses a later `SET` that turns the access back on. The setting
    /// holds for the whole database: on a lake, for every store and
    /// `Store` that this process has open on it.
    ///
    /// # Errors
    ///
    /// Returns an error if `DuckDB` refuses the setting.
    pub fn deny_external_access(&self) -> Result<(), AnalyticsError> {
        self.conn
            .execute_batch(sql::analytics::DENY_EXTERNAL_ACCESS)?;
        Ok(())
    }

    /// Refuse SQL that a caller wrote when it would read anything but the
    /// evidence of the lake ([`crate::caller_sql::refuse_private_reads`]).
    /// Call it before the query runs, after
    /// [`AnalyticsStore::deny_external_access`].
    ///
    /// # Errors
    ///
    /// [`AnalyticsError::Refused`] says what the query would read that it
    /// may not. Another error says why `DuckDB` could not plan the query.
    pub fn refuse_private_reads(&self, sql: &str) -> Result<(), AnalyticsError> {
        crate::caller_sql::refuse_private_reads(&self.conn, sql, &[])
    }

    /// Refuse SQL that names the text of the reports to an authority
    /// ([`crate::caller_sql::refuse_text_of_reports`]): for a caller below an
    /// Operator, after [`AnalyticsStore::refuse_private_reads`].
    ///
    /// # Errors
    ///
    /// As [`AnalyticsStore::refuse_private_reads`].
    pub fn refuse_text_of_reports(&self, sql: &str) -> Result<(), AnalyticsError> {
        crate::caller_sql::refuse_text_of_reports(&self.conn, sql, &[])
    }

    /// Initialise or migrate the schema. `lake` is the file of the lake,
    /// `None` for a lake in memory: an open copies the file before it
    /// upgrades the schema.
    fn init_schema(&self, lake: Option<&Path>) -> Result<(), AnalyticsError> {
        // The unified v3 migration (telemetry + manual + analytics families,
        // ChaosGraph tables, experiment_runs view, compliance-article seed,
        // schema_meta version) — identical to what `Store::open` runs, so a
        // database opened through either write path has the same schema.
        // A lake that a later build wrote is refused the same way too.
        if let Some(stored) = crate::store::newer_schema(&self.conn)? {
            return Err(AnalyticsError::SchemaTooNew {
                stored,
                supported: crate::CURRENT_SCHEMA_VERSION,
            });
        }
        crate::migrate::run(&self.conn, lake)?;
        Ok(())
    }

    /// # Errors
    ///
    /// Returns an error if the schema version cannot be read.
    #[must_use = "callers must use the returned schema version"]
    pub fn schema_version(&self) -> Result<i64, AnalyticsError> {
        let mut stmt = self.conn.prepare(sql::store::SCHEMA_VERSION)?;
        // Column is BIGINT — no String parse round-trip needed.
        stmt.query_row(params![], |row| row.get(0))
            .map_err(AnalyticsError::from)
    }

    /// Borrow the underlying connection — crate-crossing escape hatch for
    /// `tumult-query`'s read-only domain queries. Not public API; the stable
    /// surface is the typed accessor methods plus `tumult-query`.
    #[doc(hidden)]
    #[must_use]
    pub fn __connection(&self) -> &Connection {
        &self.conn
    }
}

/// Build a minimal journal fixture — shared by the crate's unit tests and
/// the integration tests in `tests/`. Not stable public API.
#[doc(hidden)]
pub fn sample_journal(
    id: &str,
    status: tumult_core::types::ExperimentStatus,
) -> tumult_core::types::Journal {
    use tumult_core::types::*;
    Journal {
        target_version: None,
        target: None,
        experiment_title: format!("Test {id}"),
        experiment_id: id.into(),
        status,
        started_at_ns: 1_774_980_000_000_000_000,
        ended_at_ns: 1_774_980_300_000_000_000,
        duration_ms: 300_000,
        steady_state_before: None,
        steady_state_after: None,
        method_results: vec![ActivityResult {
            name: "action-1".into(),
            activity_type: ActivityType::Action,
            status: ActivityStatus::Succeeded,
            started_at_ns: 1_774_980_135_000_000_000,
            duration_ms: 500,
            output: Some("done".into()),
            error: None,
            trace_id: "t1".into(),
            span_id: "s1".into(),
        }],
        rollback_results: vec![],
        rollback_failures: 0,
        kind: tumult_core::types::TestKind::default(),
        objectives: None,
        probe_samples: vec![],
        halt: None,
        blast_radius: None,
        estimate: None,
        baseline_result: None,
        during_result: None,
        post_result: None,
        load_result: None,
        analysis: Some(AnalysisResult {
            estimate_accuracy: Some(1.0),
            estimate_recovery_delta_s: None,
            estimate_data_loss_correct: None,
            trend: None,
            resilience_score: Some(0.95),
        }),
        regulatory: None,
        slo_impacts: vec![],
        tool_policy: None,
        people: None,
        planned_outages: vec![],
        looks: None,
    }
}

/// The statements of the analytics store, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    [
        autopilot::sql_corpus(),
        ingest::sql_corpus(),
        legacy::sql_corpus(),
        maintenance::sql_corpus(),
        recovery_trend::sql_corpus(),
    ]
    .concat()
}
