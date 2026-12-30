// Imported from kronika (Apache-2.0, same author). Pedantic lints are
// scoped to tumult-native crates: this crate predates the pedantic gate and
// carries intentional patterns it flags (timestamp/score casts, f64
// comparisons). CI still applies -D warnings to it.
#![allow(clippy::pedantic)]

//! `tumult-lake` — the unified embedded `DuckDB` store: chaos/resilience
//! telemetry (spans, logs, metrics), manual evidence, the daemon-run tables,
//! auth identities (users, sessions, tokens), and the journal
//! analytics family (experiments, activities, ChaosGraph, autopilot) in one
//! database file, behind one writer.
//!
//! # Concurrency: one writer per lake
//!
//! One process writes a lake at a time:
//!
//! * **Writes** go through [`Store::writer`] (one per process; the ingest
//!   daemon funnels all writes through a single channel onto it) or
//!   [`AnalyticsStore::open`] for the journal-analytics family. Each takes
//!   a share of the writer lock of the lake ([`LakeLock`], on
//!   `<lake>.lock`) before it opens the file, and holds it while it lives.
//!   The writers of one process share the lock; a writer in another
//!   process fails at once with [`StoreError::WriterLock`] /
//!   [`AnalyticsError::WriterLock`]. The daemon holds the lock as long as
//!   it runs.
//! * **Reads** go through [`Store::read_only`] /
//!   [`AnalyticsStore::open_read_only`], opened with
//!   `access_mode = READ_ONLY`. They take no share of the writer lock, so
//!   they work beside the daemon.
//! * Every writer and reader that a process opens on a lake shares one
//!   `DuckDB` database, so each sees what the others commit, and the
//!   process holds the file lock of `DuckDB` while any of them is open.
//!   Beside a writer that lock is shared: readers of other processes get
//!   in, and `DuckDB` refuses them a read-write open.
//! * `DuckDB`'s own file lock is not the guard: it belongs to the process,
//!   and a process that closes another database on the file drops it (see
//!   [`LakeLock`]). When it does conflict, the opaque `DuckDB` error is
//!   mapped to [`StoreError::StoreLocked`] / [`AnalyticsError::StoreLocked`].
//!
//! **Encryption limitation:** `DuckDB` does not encrypt at rest. The store
//! directory is created with mode `0o700` (owner-only); place it on an
//! encrypted volume for sensitive data.
//!
//! # Features
//!
//! * `duckdb` (default) — the embedded store. Disable default features to
//!   get only the lightweight backend trait and shared types
//!   ([`AnalyticsBackend`], [`AnalyticsError`], [`QueryRow`], [`StoreStats`],
//!   [`telemetry`]) without compiling the bundled `DuckDB` C++ library —
//!   this is what `tumult-clickhouse` does.

#[cfg(feature = "duckdb")]
mod alerts;
#[cfg(feature = "duckdb")]
pub mod approvals;
#[cfg(feature = "duckdb")]
pub mod arrow_convert;
#[cfg(feature = "duckdb")]
pub mod auth;
pub mod backend;
pub mod bind;
#[cfg(feature = "duckdb")]
pub mod caller_sql;
#[cfg(feature = "duckdb")]
pub mod calls;
#[cfg(feature = "duckdb")]
mod causes;
#[cfg(feature = "duckdb")]
mod changes;
#[cfg(feature = "duckdb")]
mod dr;
#[cfg(feature = "duckdb")]
mod drafts;
#[cfg(feature = "duckdb")]
pub mod duckdb_store;
#[cfg(feature = "duckdb")]
mod entities;
pub mod error;
#[cfg(feature = "duckdb")]
pub mod export;
#[cfg(feature = "duckdb")]
mod file_integrity;
#[cfg(feature = "duckdb")]
mod forecast;
#[cfg(feature = "duckdb")]
mod gameday_import;
#[cfg(feature = "duckdb")]
mod ict;
#[cfg(feature = "duckdb")]
mod incidents;
#[cfg(feature = "duckdb")]
mod instance;
#[cfg(feature = "duckdb")]
pub mod lake;
#[cfg(feature = "duckdb")]
mod lake_lock;
#[cfg(feature = "duckdb")]
mod manual;
#[cfg(feature = "duckdb")]
mod migrate;
#[cfg(feature = "duckdb")]
mod outside;
#[cfg(feature = "duckdb")]
mod perf;
#[cfg(feature = "duckdb")]
pub mod query;
pub mod query_row;
#[cfg(feature = "duckdb")]
mod reader;
#[cfg(feature = "duckdb")]
mod risk;
#[cfg(feature = "duckdb")]
mod roi;
#[cfg(feature = "duckdb")]
mod rows;
#[cfg(feature = "duckdb")]
mod runs;
#[cfg(feature = "duckdb")]
mod schedules;
#[cfg(feature = "duckdb")]
mod schema;
pub mod scope;
#[cfg(feature = "duckdb")]
mod sightings;
#[cfg(feature = "duckdb")]
mod slo;
#[cfg(feature = "duckdb")]
mod slo_daily;
#[cfg(feature = "duckdb")]
mod slo_suggest;
#[cfg(feature = "duckdb")]
mod sql;
#[cfg(feature = "duckdb")]
mod store;
#[cfg(feature = "duckdb")]
mod suggest;
pub mod telemetry;
#[cfg(feature = "duckdb")]
mod tool_incidents;
#[cfg(feature = "duckdb")]
mod version_order;
#[cfg(feature = "duckdb")]
mod webhooks;
#[cfg(feature = "duckdb")]
mod write_open;
#[cfg(feature = "duckdb")]
mod writer;

#[cfg(feature = "duckdb")]
pub use alerts::{
    AlertFilter, AlertNotice, AlertReader, AlertRun, AlertSource, AlertState, AlertsKept,
    AlertsOfAName, StoredAlert, ALERTS_BY_NAME_WINDOW, ALERT_AFTER_RUN, ALERT_NAMES_OF_A_SERVICE,
};
#[cfg(feature = "duckdb")]
pub use approvals::{
    approval_pin, ApprovalDecision, ApprovalRequest, BoundTo, CanonicalPin, NewBinding, Release,
};
#[cfg(feature = "duckdb")]
pub use auth::{SessionRow, TokenRow, UserRow, TOKEN_FOR_ALERTS, TOKEN_FOR_API, TOKEN_FOR_MCP};
pub use backend::{AnalyticsBackend, StoreStats};
#[cfg(feature = "duckdb")]
pub use causes::{CauseChange, IncidentCause};
#[cfg(feature = "duckdb")]
pub use changes::{ChangeFilter, ChangeSource, ServiceChange};
#[cfg(feature = "duckdb")]
pub use dr::{DrScope, DrTestFilter, DrTestPosition, DEFAULT_DR_EXERCISE_TYPES};
#[cfg(feature = "duckdb")]
pub use drafts::{
    asked_last, draft_definition_id, DraftOf, KeptDraft, NewDraft, StoredDraft, DRAFT_WINDOW_NS,
    MAX_DRAFTS, MAX_DRAFT_BYTES,
};
#[cfg(feature = "duckdb")]
pub use entities::{
    entity_key, EntityApplied, EntityEventKind, EntityEventRow, EntityEvictions, EntityLimits,
    EntityOutcome, EntityPurge, EvictionReason, WireForm, ENTITIES_PER_ENVIRONMENT,
    ENTITY_INTERVAL_MAX_S, ENTITY_UNREPORTED_AFTER_S, ENTITY_VERSIONS_PER_ENTITY,
};
pub use error::AnalyticsError;
#[cfg(feature = "duckdb")]
pub use error::{Refusal, StoreError, StoreErrorKind};
#[cfg(feature = "duckdb")]
pub use forecast::{
    ForecastLookup, ForecastRow, ModelFilter, FORECAST_PRUNE_BATCH, FORECAST_RETENTION_NS,
    FORECAST_ROWS_PER_SERIES,
};
#[cfg(feature = "duckdb")]
pub use gameday_import::{
    definition_hash, definition_id, gameday_envelope, CampaignRecord, CampaignRun, GameDayImport,
    ImportStep, ImportedGameDay, CLI_SOURCE,
};
#[cfg(feature = "duckdb")]
pub use ict::{
    input_hash, is_critical_or_important, IctFunction, IctFunctionService, IctLegalEntity,
    IctRegister, MaturityDailyRow, PlannedTest, RequirementStatusRow, ScoreInputs,
};
#[cfg(feature = "duckdb")]
pub use incidents::{
    ImportedIncident, IncidentImport, IncidentLink, IncidentOutcome, IncidentVersion,
    LatestIncident, LinkChange, StoredImport,
};
#[cfg(feature = "duckdb")]
pub use lake_lock::{lock_path, write_deadline, Hold, LakeInUse, LakeLock, LockError};
#[cfg(feature = "duckdb")]
pub use manual::{
    attachments_dir, stored_file, ActionItem, AttachmentKind, AuditProblem, AuditVerdict,
    ExerciseDetail, ExerciseLink, ExerciseStep, ExerciseType, FileError, FileUpload, LinkKind,
    ManualDetail, ManualError, ManualOutcome, NewExercisePlan, NewManualExperiment, Participant,
    PlanDetail, PlanEdit, PlanError, PlanFilter, PlanStatus, Retest, RetestKind, Severity, SignOff,
    SignOffDecision, StagedFile, StepResult, Tester, TesterKind, TlptDetail, MAX_FILE_BYTES,
    MEDIA_TYPES,
};
#[cfg(feature = "duckdb")]
pub use migrate::MigrationError;
#[cfg(feature = "duckdb")]
pub use outside::{
    ConnectorFeed, OutsideCall, OutsideFacts, OutsideHour, OutsideRead, OutsideService, RunTime,
    RunToSend, SeriesHour, ServerKind, OUTSIDE_CALLS, OUTSIDE_HOURS_A_DAY, OUTSIDE_SERVICES,
};
#[cfg(feature = "duckdb")]
pub use perf::PerfVerdictRow;
pub use query_row::QueryRow;
#[cfg(feature = "duckdb")]
pub use reader::Reader;
#[cfg(feature = "duckdb")]
pub use risk::RiskSuppressionRow;
#[cfg(feature = "duckdb")]
pub use roi::{
    RoiAssessment, RoiCounts, RoiFunction, RoiImport, RoiImportOutcome, RoiPackage, RoiProvider,
    RoiServiceLink, StoredRoiImport,
};
#[cfg(feature = "duckdb")]
pub use rows::{
    ExperimentRun, ImportBatch, LogRow, MetricGaugeRow, MetricHistogramRow, MetricSumRow, SpanRow,
};
#[cfg(feature = "duckdb")]
pub use runs::{rollback_status, run_state, NewRun, RegisteredDefinition};
#[cfg(feature = "duckdb")]
pub use schedules::ScheduleRow;
#[cfg(feature = "duckdb")]
pub use schema::{
    hypothesis_met_sql, mean_recovery_time_sql, measured_recovery_sql, measured_verdict_sql,
    run_completion_join_sql, run_completion_on_sql, run_completions_since_sql, run_completions_sql,
    run_environment_sql, run_outcome_sql, run_pass_rate_sql, run_root_sql, run_telemetry_join_sql,
    run_telemetry_on_sql, run_verdict, run_verdict_sql, RunVerdict, CURRENT_SCHEMA_VERSION,
    RUN_COMPLETIONS, RUN_TELEMETRY_SQL,
};
#[cfg(feature = "duckdb")]
pub use sightings::{StoredVersions, VersionSighting, CLOCK_SKEW, EARLIEST_SIGHT_NS, REDEPLOY_GAP};
#[cfg(feature = "duckdb")]
pub use slo::{Approval, SloSaved, SloStatus, StoredSlo};
#[cfg(feature = "duckdb")]
pub use slo_daily::{last_complete_day, AdviceAtStart, SloDay, SloDayKey, SloNow, DAY_SETTLE};
#[cfg(feature = "duckdb")]
pub(crate) use store::{query_json_rows_bound, with_tx};
#[cfg(feature = "duckdb")]
pub use store::{EngineVersions, SqlParam, Store};
#[cfg(feature = "duckdb")]
pub use tool_incidents::{
    connector_of, tool_owner, EveryIncident, IncidentOnService, IncidentSource, IncidentStatus,
    PostMortem, StoredToolIncident, ToolIncident, INCIDENTS_BY_SERVICE_WINDOW,
    INCIDENTS_OF_A_SERVICE,
};
#[cfg(feature = "duckdb")]
pub use version_order::version_cmp;
#[cfg(feature = "duckdb")]
pub use webhooks::{WebhookDeadLetter, WebhookRow};
#[cfg(feature = "duckdb")]
pub use writer::Writer;

#[cfg(feature = "duckdb")]
pub use arrow_convert::journal_to_record_batch;
#[cfg(feature = "duckdb")]
pub use duckdb_store::autopilot::{
    ChangeEventRecord, ClassHistory, DecisionRecord, DecisionStatus,
};
#[cfg(feature = "duckdb")]
pub use duckdb_store::{
    AgenticContractAnalytics, AgenticFaultAnalytics, AgenticRunAnalytics, AnalyticsStore,
    RecoveryMetric, RecoveryPoint, RecoveryTrend, RunTally,
};
#[cfg(feature = "duckdb")]
pub use export::{export_arrow_ipc, export_csv, export_parquet, import_parquet};

#[cfg(all(test, feature = "duckdb"))]
mod tests;

#[cfg(feature = "duckdb")]
pub mod backup;
