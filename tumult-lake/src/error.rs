//! Error types for the unified store: [`StoreError`] for the telemetry /
//! manual-evidence family ([`crate::Store`], [`crate::Writer`],
//! [`crate::Reader`]) and [`AnalyticsError`] for the journal-analytics
//! family ([`crate::duckdb_store::AnalyticsStore`], the
//! [`crate::backend::AnalyticsBackend`] trait and its ClickHouse
//! implementation).

#[cfg(feature = "duckdb")]
use std::path::PathBuf;

/// Errors raised by [`crate::Store`], [`crate::Writer`] and [`crate::Reader`].
#[cfg(feature = "duckdb")]
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// Another process holds the store open read-write (or a writer blocks
    /// readers). DuckDB is single-writer per file; see the crate docs.
    #[error(
        "store at {} is locked by another process holding it open read-write; \
         stop the other process or use a different TUMULT_LAKE_PATH path",
        path.display()
    )]
    StoreLocked { path: PathBuf },

    /// Another process holds the writer lock of the lake, or the lock file
    /// could not be taken. A lake has one writer; see [`crate::LakeLock`].
    #[error(transparent)]
    WriterLock(#[from] crate::LockError),

    #[error("duckdb error: {0}")]
    DuckDb(#[from] duckdb::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    /// The lake was written by a build with a later schema. This build
    /// would fail on its tables, so it does not open it for writing.
    #[error(
        "lake schema v{stored} is newer than this build supports (v{supported}); \
         start the build that wrote it, or restore a backup taken before the upgrade"
    )]
    SchemaTooNew { stored: i64, supported: i64 },

    /// The backup holds a lake of a later schema than this build knows.
    /// This build would not open it, so a restore refuses it.
    #[error(
        "the backup holds a lake at schema v{backup}, newer than this build supports \
         (v{supported}); restore it with the build that made it, or a later one"
    )]
    BackupTooNew { backup: i64, supported: i64 },

    /// A schema step of the open failed, or the ledger of steps does not
    /// fit this build. The error names the step.
    #[error(transparent)]
    Migration(#[from] crate::MigrationError),

    /// A run did not change state: it is no longer in the state the change
    /// needs. Another change came first, for example a stop.
    #[error("run {run_id}: state changed or approval unavailable; refusing execution")]
    TransitionRefused { run_id: String },

    /// The lake refused the request by one of its rules.
    #[error("{reason}")]
    Refused { reason: Refusal },

    /// The row that the request names does not exist.
    #[error("{0}")]
    NotFound(String),

    #[error("internal store error: {0}")]
    Internal(String),
}

/// Why the lake refused an approval decision or an override.
#[cfg(feature = "duckdb")]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The approver asked for the run, and it is in production or may be.
    #[error(
        "You asked for this run, and it is for production, so another person has to approve it."
    )]
    SelfApproval { approver: String },
    /// The approver saved the draft of the SLO: segregation of duties.
    #[error(
        "{approver} saved this draft of the SLO {slo_id}, so another person has to activate it. Ask \
         a user with the approver or the admin role."
    )]
    SloSavedBy { approver: String, slo_id: String },
    /// The approver already decided on the run.
    #[error("approver {approver} already decided on run {run_id}")]
    AlreadyDecided { approver: String, run_id: String },
    /// The run was asked for already, under the same key.
    #[error("run {run_id} was asked for already")]
    AlreadyAsked { run_id: String },
    /// The run does not wait for an approval.
    #[error("run not awaiting approval")]
    NotAwaitingApproval,
    /// The request binds something else than what the one who releases the
    /// run read.
    #[error("the request changed since it was read")]
    BoundAgain,
    /// An approval of the run stands, so it needs no break-glass.
    #[error(
        "run {run_id} has an approval that stands, so it can start already and needs no \
         break-glass: an admin who may approve it approves it once more to start it"
    )]
    ApprovalStands { run_id: String },
    /// The journal names a run of the daemon, which stores its own.
    #[error(
        "the journal of {experiment_id} is one of a run of the daemon, which stores it itself"
    )]
    RunOfTheDaemon { experiment_id: String },
    /// The text of a draft is over the limit.
    #[error("the draft is over {most} bytes")]
    DraftTooLong { most: usize },
    /// The user made as many drafts today as one may.
    #[error("you made {most} drafts in the last 24 hours, and that is the most: ask again later")]
    TooManyDrafts { most: i64 },
    /// A retired SLO is saved again as a draft before it is activated.
    #[error("the SLO {slo_id} is retired: save it again as a draft before it is activated")]
    SloRetired { slo_id: String },
}

/// What kind of failure a [`StoreError`] is, so that a caller can act on
/// it without reading its message.
#[cfg(feature = "duckdb")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StoreErrorKind {
    /// A key of the schema does not hold, for example a duplicate key.
    Constraint,
    /// The statement names a table or another object the lake does not have.
    Catalog,
    /// Another transaction changed the same row first.
    Conflict,
    /// Reading or writing a file failed.
    Io,
    /// Another process holds the lake.
    Lock,
    /// `DuckDB` stopped the database. Every later statement on it fails
    /// too, until the lake is opened again.
    Fatal,
    /// The row asked for does not exist.
    NotFound,
    /// The lake refused the change by one of its rules.
    Refused,
    /// Anything else.
    Other,
}

#[cfg(feature = "duckdb")]
impl StoreError {
    /// The kind of this error. For an error of `DuckDB` it comes from the
    /// start of the message (see `duckdb_kind`).
    #[must_use]
    pub fn kind(&self) -> StoreErrorKind {
        match self {
            Self::DuckDb(error) => duckdb_kind(error),
            Self::StoreLocked { .. } | Self::WriterLock(_) => StoreErrorKind::Lock,
            Self::Io(_) => StoreErrorKind::Io,
            Self::TransitionRefused { .. } | Self::Refused { .. } => StoreErrorKind::Refused,
            Self::NotFound(_) => StoreErrorKind::NotFound,
            _ => StoreErrorKind::Other,
        }
    }

    /// Whether `DuckDB` stopped the database: the connection is of no use
    /// any more and must be opened again.
    #[must_use]
    pub fn is_fatal(&self) -> bool {
        self.kind() == StoreErrorKind::Fatal
    }
}

/// The start of the messages of `DuckDB` 2.0 and the kind each one names,
/// the longer of two that share a start first. `tests/store_errors.rs`
/// makes each of these errors happen on a real lake.
#[cfg(feature = "duckdb")]
const DUCKDB_PREFIXES: &[(&str, StoreErrorKind)] = &[
    ("Constraint Error: ", StoreErrorKind::Constraint),
    (
        "TransactionContext Error: Failed to commit: PRIMARY KEY or UNIQUE constraint violation",
        StoreErrorKind::Constraint,
    ),
    (
        "TransactionContext Error: Conflict on ",
        StoreErrorKind::Conflict,
    ),
    ("Catalog Error: ", StoreErrorKind::Catalog),
    (
        "IO Error: Could not set lock on file ",
        StoreErrorKind::Lock,
    ),
    ("IO Error: ", StoreErrorKind::Io),
    ("FATAL Error: ", StoreErrorKind::Fatal),
];

/// The kind of an error of `DuckDB`, for a caller that opens `DuckDB`
/// itself: the kind that [`StoreError::kind`] gives it.
#[cfg(feature = "duckdb")]
impl From<&duckdb::Error> for StoreErrorKind {
    fn from(error: &duckdb::Error) -> Self {
        duckdb_kind(error)
    }
}

/// The kind of a `DuckDB` error. The driver gives the type of an error
/// only as the start of its message, so the kind is read from there.
#[cfg(feature = "duckdb")]
pub(crate) fn duckdb_kind(error: &duckdb::Error) -> StoreErrorKind {
    match error {
        duckdb::Error::QueryReturnedNoRows => StoreErrorKind::NotFound,
        duckdb::Error::DuckDBFailure(_, Some(message)) => DUCKDB_PREFIXES
            .iter()
            .find(|(prefix, _)| message.starts_with(prefix))
            .map_or(StoreErrorKind::Other, |&(_, kind)| kind),
        _ => StoreErrorKind::Other,
    }
}

/// Errors raised by the analytics family: the embedded
/// [`crate::duckdb_store::AnalyticsStore`], the export/import helpers, and
/// external backends behind [`crate::backend::AnalyticsBackend`].
#[derive(Debug, thiserror::Error)]
pub enum AnalyticsError {
    #[cfg(feature = "duckdb")]
    #[error("arrow error: {0}")]
    Arrow(#[from] arrow::error::ArrowError),

    /// A write/read open failed because another process already holds the
    /// `DuckDB` store's lock. `DuckDB` is single-writer per file: a read-write
    /// holder is exclusive and blocks every other opener. This is typically the
    /// running Tumult MCP server or the tumultd daemon holding the same store.
    #[cfg(feature = "duckdb")]
    #[error(
        "analytics store at {} is held by another process (likely the running Tumult MCP \
         server or tumultd): DuckDB allows only one writer per store. Stop the other process, \
         or point this command at a separate store path (e.g. --store <path>), then retry.",
        .path.display()
    )]
    StoreLocked { path: PathBuf },

    /// Another process holds the writer lock of the lake, or the lock file
    /// could not be taken. A lake has one writer; see [`crate::LakeLock`].
    #[cfg(feature = "duckdb")]
    #[error(transparent)]
    WriterLock(#[from] crate::LockError),

    #[cfg(feature = "duckdb")]
    #[error("parquet error: {0}")]
    Parquet(#[from] parquet::errors::ParquetError),

    #[cfg(feature = "duckdb")]
    #[error("duckdb error: {0}")]
    DuckDb(#[from] duckdb::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("clickhouse error: {0}")]
    ClickHouse(String),

    /// The lake was written by a build with a later schema. This build
    /// would fail on its tables, so it does not open it for writing.
    #[error(
        "lake schema v{stored} is newer than this build supports (v{supported}); \
         start the build that wrote it, or restore a backup taken before the upgrade"
    )]
    SchemaTooNew { stored: i64, supported: i64 },

    /// A schema step of the open failed, or the ledger of steps does not
    /// fit this build. The error names the step.
    #[cfg(feature = "duckdb")]
    #[error(transparent)]
    Migration(#[from] crate::MigrationError),

    #[error("internal analytics error: {0}")]
    Internal(String),

    /// The store refused a write that the state of the data does not
    /// allow, such as a second response to an autopilot decision, or SQL
    /// a caller wrote that would read more than the evidence of the lake
    /// (`crate::caller_sql`). The text says why.
    #[error("{0}")]
    Refused(String),
}
