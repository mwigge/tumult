// Imported from kronika (Apache-2.0, same author). Pedantic lints are
// scoped to tumult-native crates: this crate predates the pedantic gate and
// carries intentional patterns it flags (timestamp/score casts, f64
// comparisons). CI still applies -D warnings to it.
#![allow(clippy::pedantic)]

//! `tumult-ingest` — telemetry ingestion into the kronika store.
//!
//! * **OTLP/gRPC** ([`grpc`]): what tumult's exporter talks
//!   (`OTEL_EXPORTER_OTLP_ENDPOINT=http://host:4317`, bare host, no path).
//! * **OTLP/HTTP protobuf** ([`http`]): what smedja's exporter talks
//!   (`SMEDJA_OTLP_ENDPOINT=http://host:4318`, `/v1/*` paths).
//! * **OTel-Arrow (OTAP)** ([`otap`]): the Collector's `otelarrow` exporter,
//!   bidirectional Arrow streams on the same gRPC listener as OTLP/gRPC.
//! * **Single-writer channel** (`writer`): both servers funnel batches
//!   through one bounded channel onto the store's single `DuckDB` writer.
//! * **Manual import** ([`manual`]): CSV and tumult journal JSON files.
//! * **Run queue** ([`runs`]): bounded in-process experiment execution for
//!   tumultd, with e-stop tokens and startup orphan reconciliation.

pub mod alone;
pub mod approvals;
pub mod bindings;
pub mod config;
pub mod daemon_metrics;
pub mod daemon_task;
pub mod entity_events;
mod error;
pub mod execution_policy;
pub mod gamedays;
pub mod grpc;
pub mod http;
pub mod listener;
mod log_guard;
pub mod manual;
pub mod otap;
pub mod own_run;
pub mod retention;
pub mod runs;
pub mod schedules;
// `test_effects` is a module of the integration tests too.
#[cfg(test)]
extern crate self as tumult_ingest;
#[cfg(test)]
mod test_effects;
#[cfg(test)]
mod test_logs;
#[cfg(test)]
mod test_store;
pub mod webhooks;
mod writer;

pub use config::Config;
pub use entity_events::{EntityEvents, EntitySettings};
pub use error::IngestError;
pub use manual::{ImportSummary, ManualImporter};
pub use runs::{
    prepare_run, EnqueueError, RetriedRollback, RunQueue, RunQueueConfig, RunRequest, StopError,
};
pub use writer::{Batch, EntityPurgeRequest, IngestWriter};

/// Current time as epoch nanoseconds — the receipt timestamp given to
/// conversions for telemetry that carries no timestamp of its own.
pub(crate) fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64)
}
