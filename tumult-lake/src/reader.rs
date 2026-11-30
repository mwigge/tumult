//! The read side of the store (split out of the crate root).

use std::path::PathBuf;

use duckdb::Connection;

use crate::error::StoreError;
use crate::rows::ExperimentRun;
use crate::sql;
use crate::store::{engine_versions, query_json_rows, query_json_rows_bound, EngineVersions};

/// The read side of the store: a connection to the database of the lake
/// (see [`crate::Store::read_only`]).
pub struct Reader {
    pub(crate) conn: Connection,
    /// The share of the database of the lake. Declared after the
    /// connection, so the connection is closed when the share goes.
    pub(crate) _share: crate::instance::Share,
    /// The database file, next to which the lake keeps its files.
    pub(crate) path: PathBuf,
}

impl Reader {
    /// The experiment rollup view: one row per `resilience.experiment` span.
    ///
    /// # Errors
    /// Returns an error if the view cannot be queried.
    pub fn experiment_runs(&self) -> Result<Vec<ExperimentRun>, StoreError> {
        let mut stmt = self.conn.prepare(sql::reader::EXPERIMENT_RUNS)?;
        let rows = stmt.query_map([], |r| {
            Ok(ExperimentRun {
                experiment_id: r.get(0)?,
                experiment_name: r.get(1)?,
                started_at_ns: r.get(2)?,
                ended_at_ns: r.get(3)?,
                duration_ns: r.get(4)?,
                outcome_status: r.get(5)?,
                hypothesis_met: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Run a read-only SQL query and return each row as a JSON object
    /// (`{column: value}`). Values keep their JSON types (numbers, booleans,
    /// strings, null). Intended for the semantic-metrics layer and reports.
    ///
    /// # Errors
    /// Returns an error if the query fails to prepare or execute.
    pub fn query_json_rows(&self, sql: &str) -> Result<Vec<serde_json::Value>, StoreError> {
        query_json_rows(&self.conn, sql)
    }

    /// [`Reader::query_json_rows`] with `params` bound to the statement's
    /// placeholders, in order (`?`, or `$1`, `$2`, …): texts, or
    /// [`crate::SqlParam`]s. Whatever a request or a file supplied goes
    /// here, never into the statement's text.
    ///
    /// # Errors
    /// Returns an error if the query fails to prepare or execute, or does
    /// not use exactly the parameters given.
    pub fn query_json_rows_bound<P: duckdb::ToSql>(
        &self,
        sql: &str,
        params: &[P],
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        query_json_rows_bound(&self.conn, sql, params)
    }

    /// The `DuckDB` engine that has the lake open, and the storage format
    /// of the lake file.
    ///
    /// # Errors
    /// Returns an error if `DuckDB` cannot report them.
    pub fn engine_versions(&self) -> Result<EngineVersions, StoreError> {
        engine_versions(&self.conn)
    }

    /// Raw batch execution on the read connection — crate-internal, used by
    /// the lake exporter for `COPY … TO … (FORMAT PARQUET)` (reads the store,
    /// writes only parquet files, so it is valid on a read-only connection).
    pub(crate) fn execute_batch(&self, sql: &str) -> Result<(), StoreError> {
        Ok(self.conn.execute_batch(sql)?)
    }

    /// One statement on the read connection with `params` bound to its
    /// placeholders, in order. Crate-internal: the lake exporter runs
    /// `COPY ... TO ? (FORMAT PARQUET)` with the path of the file bound.
    pub(crate) fn execute_bound(&self, sql: &str, params: &[&str]) -> Result<usize, StoreError> {
        Ok(self.conn.execute(sql, duckdb::params_from_iter(params))?)
    }
}
