//! The write side of the store (split out of the crate root).

use duckdb::{params, Connection};

use crate::error::StoreError;
use crate::rows::{ImportBatch, LogRow, MetricGaugeRow, MetricHistogramRow, MetricSumRow, SpanRow};
use crate::sql;
use crate::store::{attrs_json, newer_schema, query_json_rows_bound, with_tx};

/// How many prepared statements the connection of a writer keeps for
/// reuse. The statements the writer runs for every batch are prepared
/// once and then taken from this cache, which drops the least recently
/// used one when it is full. A test counts the statements the lake
/// caches and holds them to this number; 32 leaves room for about half
/// as many again as it caches.
pub(crate) const STATEMENT_CACHE: usize = 32;

/// The write side of the store. Hold at most one per process (the ingest
/// daemon funnels every write through a channel onto a single `Writer`).
pub struct Writer {
    pub(crate) conn: Connection,
    /// The wall clock in nanoseconds since the epoch; a test sets its own.
    pub(crate) clock: fn() -> i64,
    /// What is remembered about the entity table between batches.
    pub(crate) entities: crate::entities::EntityBook,
    /// The share of the database of the lake. Declared after the
    /// connection, so the connection is closed when the share goes.
    pub(crate) _share: crate::instance::Share,
    /// The share of the writer lock of the lake. Declared last, so it is
    /// dropped after the database has closed the file.
    pub(crate) _lock: crate::LakeLock,
}

impl Writer {
    /// Bring the schema up to this build's version, or refuse a lake that
    /// a later build wrote. `lake` is the file of the lake: it is copied
    /// before the first schema step.
    pub(crate) fn migrate(&self, lake: &std::path::Path) -> Result<(), StoreError> {
        if let Some(stored) = newer_schema(&self.conn)? {
            return Err(StoreError::SchemaTooNew {
                stored,
                supported: crate::CURRENT_SCHEMA_VERSION,
            });
        }
        Ok(crate::migrate::run(&self.conn, Some(lake))?)
    }

    /// Have the writer read the time from `clock`: for a test of what it
    /// does as time passes. The daemon never sets one.
    #[doc(hidden)]
    pub fn set_clock(&mut self, clock: fn() -> i64) {
        self.clock = clock;
    }

    /// Recorded schema version.
    ///
    /// # Errors
    /// Returns an error if the metadata table cannot be read.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        let mut stmt = self.conn.prepare(sql::store::SCHEMA_VERSION)?;
        stmt.query_row(params![], |row| row.get(0))
            .map_err(StoreError::from)
    }

    /// Insert a batch of span rows in one transaction.
    ///
    /// # Errors
    /// Returns an error if the batch fails to insert (the transaction is rolled back).
    pub fn insert_spans(&self, rows: &[SpanRow]) -> Result<(), StoreError> {
        with_tx(&self.conn, || {
            let mut stmt = self.conn.prepare_cached(sql::writer::INSERT_SPAN)?;
            for r in rows {
                // An empty events string is not valid JSON; normalize to `[]`.
                let events = if r.events.is_empty() {
                    "[]"
                } else {
                    r.events.as_str()
                };
                stmt.execute(params![
                    r.ts_ns,
                    r.trace_id,
                    r.span_id,
                    r.parent_span_id,
                    r.span_name,
                    r.span_kind,
                    r.duration_ns,
                    r.status_code,
                    r.status_message,
                    r.service_name,
                    crate::sightings::stored_version(r).map(|(version, _)| version),
                    r.experiment_id,
                    r.experiment_name,
                    r.outcome_status,
                    r.fault_type,
                    r.fault_subtype,
                    r.fault_severity,
                    r.blast_radius,
                    r.target_system,
                    r.target_technology,
                    r.target_environment,
                    r.plugin_name,
                    r.hypothesis_met,
                    r.recovery_time_s,
                    attrs_json(&r.span_attrs)?,
                    attrs_json(&r.resource_attrs)?,
                    events,
                ])?;
            }
            crate::sightings::note_sightings(&self.conn, rows, (self.clock)())?;
            Ok(())
        })
    }

    /// Insert a batch of log rows in one transaction.
    ///
    /// # Errors
    /// Returns an error if the batch fails to insert (the transaction is rolled back).
    pub fn insert_logs(&self, rows: &[LogRow]) -> Result<(), StoreError> {
        with_tx(&self.conn, || self.put_logs(rows))
    }

    /// The body of [`Writer::insert_logs`], inside the caller's transaction.
    pub(crate) fn put_logs(&self, rows: &[LogRow]) -> Result<(), StoreError> {
        let mut stmt = self.conn.prepare_cached(sql::writer::INSERT_LOG)?;
        for r in rows {
            stmt.execute(params![
                r.ts_ns,
                r.severity_text,
                r.body,
                r.trace_id,
                r.span_id,
                r.service_name,
                attrs_json(&r.log_attrs)?,
                attrs_json(&r.resource_attrs)?,
                r.event_name,
                attrs_json(&r.scope_attrs)?,
            ])?;
        }
        Ok(())
    }

    /// Insert the sum, gauge and histogram data points of one metrics batch
    /// in a single transaction: a sender that retries a failed batch must
    /// not find part of it already stored.
    ///
    /// # Errors
    /// Returns an error if any row fails to insert (nothing is stored).
    pub fn insert_metrics(
        &self,
        sums: &[MetricSumRow],
        gauges: &[MetricGaugeRow],
        histograms: &[MetricHistogramRow],
    ) -> Result<(), StoreError> {
        with_tx(&self.conn, || {
            self.put_metric_sums(sums)?;
            self.put_metric_gauges(gauges)?;
            self.put_metric_histograms(histograms)
        })
    }

    /// Insert a batch of sum data points in one transaction.
    ///
    /// # Errors
    /// Returns an error if the batch fails to insert (the transaction is rolled back).
    pub fn insert_metric_sums(&self, rows: &[MetricSumRow]) -> Result<(), StoreError> {
        with_tx(&self.conn, || self.put_metric_sums(rows))
    }

    /// [`Self::insert_metric_sums`] inside the caller's transaction.
    fn put_metric_sums(&self, rows: &[MetricSumRow]) -> Result<(), StoreError> {
        let mut stmt = self.conn.prepare_cached(sql::writer::INSERT_METRIC_SUM)?;
        for r in rows {
            stmt.execute(params![
                r.ts_ns,
                r.metric_name,
                r.value,
                r.experiment_name,
                r.outcome_status,
                r.plugin_name,
                attrs_json(&r.attrs)?,
                attrs_json(&r.resource_attrs)?,
            ])?;
        }
        Ok(())
    }

    /// Insert a batch of gauge data points in one transaction.
    ///
    /// # Errors
    /// Returns an error if the batch fails to insert (the transaction is rolled back).
    pub fn insert_metric_gauges(&self, rows: &[MetricGaugeRow]) -> Result<(), StoreError> {
        with_tx(&self.conn, || self.put_metric_gauges(rows))
    }

    /// [`Self::insert_metric_gauges`] inside the caller's transaction.
    fn put_metric_gauges(&self, rows: &[MetricGaugeRow]) -> Result<(), StoreError> {
        let mut stmt = self.conn.prepare_cached(sql::writer::INSERT_METRIC_GAUGE)?;
        for r in rows {
            stmt.execute(params![
                r.ts_ns,
                r.metric_name,
                r.value,
                r.experiment_name,
                r.outcome_status,
                r.plugin_name,
                attrs_json(&r.attrs)?,
                attrs_json(&r.resource_attrs)?,
            ])?;
        }
        Ok(())
    }

    /// Insert a batch of histogram data points in one transaction.
    ///
    /// # Errors
    /// Returns an error if the batch fails to insert (the transaction is rolled back).
    pub fn insert_metric_histograms(&self, rows: &[MetricHistogramRow]) -> Result<(), StoreError> {
        with_tx(&self.conn, || self.put_metric_histograms(rows))
    }

    /// [`Self::insert_metric_histograms`] inside the caller's transaction.
    fn put_metric_histograms(&self, rows: &[MetricHistogramRow]) -> Result<(), StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(sql::writer::INSERT_METRIC_HISTOGRAM)?;
        for r in rows {
            stmt.execute(params![
                r.ts_ns,
                r.metric_name,
                r.count,
                r.sum,
                r.min,
                r.max,
                serde_json::to_string(&r.bucket_counts)?,
                serde_json::to_string(&r.explicit_bounds)?,
                attrs_json(&r.attrs)?,
                attrs_json(&r.resource_attrs)?,
                r.experiment_name,
                r.outcome_status,
                r.plugin_name,
            ])?;
        }
        Ok(())
    }

    /// Record a manual import batch in `import_batches`.
    ///
    /// # Errors
    /// Returns an error if the row fails to insert.
    pub fn record_import_batch(&self, batch: &ImportBatch) -> Result<(), StoreError> {
        self.conn.execute(
            sql::writer::INSERT_IMPORT_BATCH,
            params![
                batch.id,
                batch.source,
                batch.imported_at_ns,
                batch.rows,
                batch.label
            ],
        )?;
        Ok(())
    }

    /// Ingest an experiment journal into the analytics tables
    /// (`experiments` / `activity_results` / `load_results` plus the
    /// `ChaosGraph` nodes/edges), on this single-writer connection.
    ///
    /// Same semantics as
    /// [`AnalyticsStore::ingest_journal_with_experiment`](crate::duckdb_store::AnalyticsStore::ingest_journal_with_experiment):
    /// the whole journal commits atomically and an already-known
    /// `experiment_id` is skipped as a duplicate. Pass `Some(experiment)` to
    /// enrich the graph with the full fault/service model.
    ///
    /// # Errors
    /// Returns an error if the insert or Arrow conversion fails.
    pub fn ingest_journal(
        &self,
        journal: &tumult_core::types::Journal,
        experiment: Option<&tumult_core::types::Experiment>,
    ) -> Result<bool, StoreError> {
        crate::duckdb_store::ingest_journal_with_experiment(&self.conn, journal, experiment)
            .map_err(|e| StoreError::Internal(e.to_string()))
    }

    /// Store a journal that someone sent, as [`Self::ingest_journal`] does,
    /// unless its id is the one of a run of this daemon, in any state: the
    /// daemon stores the journal of its own run.
    ///
    /// # Errors
    /// Returns [`StoreError::Refused`] for a journal of a run of the daemon,
    /// and an error if the insert or Arrow conversion fails.
    pub fn import_journal(
        &self,
        journal: &tumult_core::types::Journal,
        experiment: Option<&tumult_core::types::Experiment>,
    ) -> Result<bool, StoreError> {
        self.refuse_a_run_of_the_daemon(&journal.experiment_id)?;
        self.ingest_journal(journal, experiment)
    }

    /// Refuse to take evidence with the id `experiment_id` from outside when
    /// a run of this daemon has it.
    pub(crate) fn refuse_a_run_of_the_daemon(&self, experiment_id: &str) -> Result<(), StoreError> {
        let own: i64 = self.conn.query_row(
            crate::sql::runs::COUNT_OWN_EVIDENCE,
            duckdb::params![experiment_id],
            |row| row.get(0),
        )?;
        if own == 0 {
            return Ok(());
        }
        Err(StoreError::Refused {
            reason: crate::error::Refusal::RunOfTheDaemon {
                experiment_id: experiment_id.to_string(),
            },
        })
    }

    /// Store the journal of a run of this daemon. A journal with its id that
    /// the daemon did not write gives way to it. Returns whether one did.
    ///
    /// # Errors
    /// Returns an error if a statement or the Arrow conversion fails. The
    /// lake is as it was then.
    pub fn store_own_journal(
        &self,
        journal: &tumult_core::types::Journal,
        experiment: Option<&tumult_core::types::Experiment>,
    ) -> Result<bool, StoreError> {
        crate::duckdb_store::store_own_journal(&self.conn, journal, experiment)
            .map_err(|e| StoreError::Internal(e.to_string()))
    }

    /// Put `doc`, a topology file, in place of what `source` declared, in
    /// one transaction, as `tumult topology import` stores it. What the other
    /// sources declared stays. A second import of the same file changes only
    /// the time of the import.
    ///
    /// # Errors
    /// Returns an error if a statement fails. Nothing is changed then.
    pub fn import_topology(
        &self,
        source: &tumult_graph::topology::TopologySource,
        doc: &tumult_graph::TopologyDoc,
    ) -> Result<(), StoreError> {
        crate::duckdb_store::import_topology(&self.conn, source, doc, (self.clock)())
            .map_err(|e| StoreError::Internal(e.to_string()))
    }

    /// Take away what `source` declared, in one transaction. Gives what that
    /// was, or `None` when the source declares nothing.
    ///
    /// # Errors
    /// Returns an error if a statement fails. Nothing is changed then.
    pub fn remove_topology(
        &self,
        source: &tumult_graph::topology::TopologySource,
    ) -> Result<Option<tumult_graph::topology::SourceSummary>, StoreError> {
        crate::duckdb_store::remove_topology(&self.conn, source)
            .map_err(|e| StoreError::Internal(e.to_string()))
    }

    /// What each source of the declared topology declares.
    ///
    /// # Errors
    /// Returns an error if a table cannot be read.
    pub fn topology_declarations(
        &self,
    ) -> Result<tumult_graph::topology::Declarations, StoreError> {
        Ok(crate::duckdb_store::read_declarations(&self.conn)?)
    }

    /// Raw parameterized statement returning affected-row count — internal
    /// escape hatch (lake retention deletes, lake tests). Not stable public
    /// API.
    #[doc(hidden)]
    pub fn execute(&self, sql: &str, p: impl duckdb::Params) -> Result<usize, StoreError> {
        Ok(self.conn.execute(sql, p)?)
    }

    /// JSON-rows query on the write connection, with `params` bound to the
    /// placeholders of the statement, in order. Crate-internal.
    pub(crate) fn query_json_rows_bound<P: duckdb::ToSql>(
        &self,
        sql: &str,
        params: &[P],
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        query_json_rows_bound(&self.conn, sql, params)
    }
}

#[cfg(test)]
mod tests;
