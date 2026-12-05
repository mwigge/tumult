//! Read-side operations: SQL queries, counts, and statistics.

use arrow::record_batch::RecordBatch;
use duckdb::params;

use crate::error::AnalyticsError;
use crate::query_row::QueryRow;
use crate::sql;
use crate::telemetry;

use super::value_text::cell;
use super::{AnalyticsStore, RunTally, StoreStats};

impl AnalyticsStore {
    /// # Errors
    ///
    /// Returns an error if the SQL query fails to execute.
    #[must_use = "callers must use the returned query rows"]
    pub fn query(&self, sql: &str) -> Result<Vec<QueryRow>, AnalyticsError> {
        let _span = telemetry::begin_query(sql);

        let mut stmt = self.conn.prepare(sql)?;
        let mut rows_iter = stmt.query(params![])?;
        let column_count = rows_iter
            .as_ref()
            .map_or(0, duckdb::Statement::column_count);
        let mut result = Vec::new();
        while let Some(row) = rows_iter.next()? {
            let mut values = Vec::with_capacity(column_count);
            for i in 0..column_count {
                let val: String = row
                    .get::<_, duckdb::types::Value>(i)
                    .map_or_else(|_| "NULL".to_string(), |v| cell(&v));
                values.push(val);
            }
            result.push(QueryRow::from(values));
        }
        telemetry::event_query_executed(result.len(), column_count);
        Ok(result)
    }

    /// Execute a SQL query with a single bound string parameter (e.g. a `LIKE`
    /// pattern). The SQL must contain exactly one `?` placeholder.
    ///
    /// Use this instead of [`Self::query`] when the query includes a value
    /// derived from user input — binding via a parameter prevents SQL injection.
    ///
    /// # Errors
    ///
    /// Returns an error if the SQL query fails to execute.
    #[must_use = "callers must use the returned query rows"]
    pub fn query_with_param(
        &self,
        sql: &str,
        param: &str,
    ) -> Result<Vec<QueryRow>, AnalyticsError> {
        let _span = telemetry::begin_query(sql);

        let mut stmt = self.conn.prepare(sql)?;
        let mut rows_iter = stmt.query(params![param])?;
        let column_count = rows_iter
            .as_ref()
            .map_or(0, duckdb::Statement::column_count);
        let mut result = Vec::new();
        while let Some(row) = rows_iter.next()? {
            let mut values = Vec::with_capacity(column_count);
            for i in 0..column_count {
                let val: String = row
                    .get::<_, duckdb::types::Value>(i)
                    .map_or_else(|_| "NULL".to_string(), |v| cell(&v));
                values.push(val);
            }
            result.push(QueryRow::from(values));
        }
        telemetry::event_query_executed(result.len(), column_count);
        Ok(result)
    }

    /// # Errors
    ///
    /// Returns an error if the SQL query fails to execute.
    #[must_use = "callers must use the returned column names"]
    pub fn query_columns(&self, sql: &str) -> Result<Vec<String>, AnalyticsError> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query(params![])?;
        let names = rows
            .as_ref()
            .map(duckdb::Statement::column_names)
            .unwrap_or_default();
        Ok(names)
    }

    /// # Errors
    ///
    /// Returns an error if the count query fails.
    #[must_use = "callers must use the returned experiment count"]
    pub fn experiment_count(&self) -> Result<usize, AnalyticsError> {
        let mut stmt = self.conn.prepare(sql::analytics::COUNT_EXPERIMENTS)?;
        let count: i64 = stmt.query_row(params![], |row| row.get(0))?;
        // DuckDB count(*) is never negative; i64 → usize is safe on 64-bit targets.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Ok(count as usize)
    }

    /// # Errors
    ///
    /// Returns an error if either count query fails.
    #[must_use = "callers must use the returned store statistics"]
    pub fn stats(&self) -> Result<StoreStats, AnalyticsError> {
        let exp_count = self.experiment_count()?;
        let mut stmt = self.conn.prepare(sql::analytics::COUNT_ACTIVITIES)?;
        let act_count: i64 = stmt.query_row(params![], |row| row.get(0))?;
        Ok(StoreStats {
            experiment_count: exp_count,
            // DuckDB count(*) is never negative; i64 → usize is safe on 64-bit targets.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            activity_count: act_count as usize,
        })
    }

    /// How the runs of the store ended, counted by their verdict, and their
    /// pass rate: the rule the web reads too. An aborted or interrupted run
    /// proves nothing and is neither a pass nor a failure.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    #[must_use = "callers must use the returned run tally"]
    pub fn run_tally(&self) -> Result<RunTally, AnalyticsError> {
        let mut stmt = self.conn.prepare(&sql::analytics::run_tally())?;
        let (passed, failed, no_evidence, pass_rate): (i64, i64, i64, Option<f64>) = stmt
            .query_row(params![], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
        // DuckDB count(*) is never negative; i64 → usize is safe on 64-bit targets.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Ok(RunTally {
            passed: passed as usize,
            failed: failed as usize,
            no_evidence: no_evidence as usize,
            pass_rate,
        })
    }

    pub(crate) fn query_to_batch(&self, sql: &str) -> Result<RecordBatch, AnalyticsError> {
        let mut stmt = self.conn.prepare(sql)?;
        let arrow = stmt.query_arrow(params![])?;
        // Capture the schema before consuming the iterator so that an empty
        // result set uses the schema of the actual query, not the hardcoded
        // experiments schema (ANA-MED-8).
        let schema = arrow.get_schema();
        let batches: Vec<RecordBatch> = arrow.collect();
        if batches.is_empty() {
            Ok(RecordBatch::new_empty(schema))
        } else if batches.len() == 1 {
            batches.into_iter().next().ok_or_else(|| {
                AnalyticsError::Internal("query returned one batch but iterator was empty".into())
            })
        } else {
            let schema = batches[0].schema();
            Ok(arrow::compute::concat_batches(&schema, &batches)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sample_journal;
    use super::super::AnalyticsStore;
    use tumult_core::types::*;

    #[test]
    fn query_by_status() {
        let s = AnalyticsStore::in_memory().unwrap();
        s.ingest_journal(&sample_journal("e1", ExperimentStatus::Completed))
            .unwrap();
        s.ingest_journal(&sample_journal("e2", ExperimentStatus::Deviated))
            .unwrap();
        s.ingest_journal(&sample_journal("e3", ExperimentStatus::Completed))
            .unwrap();
        let rows = s
            .query("SELECT experiment_id FROM experiments WHERE status = 'completed'")
            .unwrap();
        assert_eq!(rows.len(), 2);
    }
    #[test]
    fn query_avg() {
        let s = AnalyticsStore::in_memory().unwrap();
        s.ingest_journal(&sample_journal("e1", ExperimentStatus::Completed))
            .unwrap();
        let rows = s.query("SELECT avg(duration_ms) FROM experiments").unwrap();
        assert_eq!(rows.len(), 1);
    }
    #[test]
    fn query_activities() {
        let s = AnalyticsStore::in_memory().unwrap();
        s.ingest_journal(&sample_journal("e1", ExperimentStatus::Completed))
            .unwrap();
        let rows = s
            .query("SELECT name, phase FROM activity_results WHERE phase = 'method'")
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0][0], "action-1");
    }
    #[test]
    fn query_columns() {
        let s = AnalyticsStore::in_memory().unwrap();
        s.ingest_journal(&sample_journal("e1", ExperimentStatus::Completed))
            .unwrap();
        let cols = s
            .query_columns("SELECT experiment_id, status FROM experiments")
            .unwrap();
        assert_eq!(cols, vec!["experiment_id", "status"]);
    }

    /// Regression test for ANA-MED-8: an empty query on `activity_results` must
    /// return a batch with the activity schema, not the experiments schema.
    #[test]
    fn empty_query_returns_correct_schema() {
        let s = AnalyticsStore::in_memory().unwrap();
        // No data ingested — both tables are empty.
        let batch = s
            .query_to_batch(
                "SELECT experiment_id, name, activity_type, status, started_at_ns, \
                 duration_ms, output, error, phase FROM activity_results",
            )
            .unwrap();
        assert_eq!(batch.num_rows(), 0);
        // The schema must contain 'activity_type' (an activity column),
        // not columns exclusive to the experiments table.
        let schema = batch.schema();
        let col_names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
        assert!(
            col_names.contains(&"activity_type"),
            "expected activity schema but got: {col_names:?}"
        );
        assert!(
            !col_names.contains(&"resilience_score"),
            "got experiments schema instead of activity schema: {col_names:?}"
        );
    }

    #[test]
    fn store_stats_empty() {
        let s = AnalyticsStore::in_memory().unwrap();
        let stats = s.stats().unwrap();
        assert_eq!(stats.experiment_count, 0);
        assert_eq!(stats.activity_count, 0);
    }

    #[test]
    fn store_stats_after_ingestion() {
        let s = AnalyticsStore::in_memory().unwrap();
        s.ingest_journal(&sample_journal("e1", ExperimentStatus::Completed))
            .unwrap();
        s.ingest_journal(&sample_journal("e2", ExperimentStatus::Deviated))
            .unwrap();
        let stats = s.stats().unwrap();
        assert_eq!(stats.experiment_count, 2);
        assert_eq!(stats.activity_count, 2); // 1 activity per journal
    }

    #[test]
    fn query_with_param_binds_like_pattern() {
        use tumult_core::types::ExperimentStatus;

        let s = AnalyticsStore::in_memory().unwrap();
        s.ingest_journal(&sample_journal("alpha-1", ExperimentStatus::Completed))
            .unwrap();
        s.ingest_journal(&sample_journal("beta-2", ExperimentStatus::Completed))
            .unwrap();

        // Pattern matches only the first journal's title (which equals its ID).
        let rows = s
            .query_with_param(
                "SELECT experiment_id FROM experiments WHERE lower(title) LIKE ?",
                "%alpha%",
            )
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0][0], "alpha-1");
    }

    #[test]
    fn query_with_param_single_quote_in_pattern_does_not_cause_error() {
        use tumult_core::types::ExperimentStatus;

        let s = AnalyticsStore::in_memory().unwrap();
        s.ingest_journal(&sample_journal("no-match", ExperimentStatus::Completed))
            .unwrap();

        // A single quote in the bind value must not trigger a SQL error.
        let rows = s
            .query_with_param(
                "SELECT experiment_id FROM experiments WHERE lower(title) LIKE ?",
                "%o'clock%",
            )
            .unwrap();
        assert!(rows.is_empty());
    }

    /// A store with one run of each of `endings`.
    fn store_of(endings: &[ExperimentStatus]) -> AnalyticsStore {
        let s = AnalyticsStore::in_memory().unwrap();
        for (n, ending) in endings.iter().enumerate() {
            s.ingest_journal(&sample_journal(&format!("run-{n}"), ending.clone()))
                .unwrap();
        }
        s
    }

    #[test]
    fn the_runs_count_by_their_verdict_and_a_run_that_proves_nothing_is_no_failure() {
        let s = store_of(&[
            ExperimentStatus::Completed,
            ExperimentStatus::Deviated,
            ExperimentStatus::Failed,
            ExperimentStatus::Halted,
            ExperimentStatus::Aborted,
            ExperimentStatus::Interrupted,
        ]);

        let tally = s.run_tally().unwrap();

        assert_eq!(
            tally,
            crate::RunTally {
                passed: 1,
                failed: 3,
                no_evidence: 2,
                pass_rate: Some(0.25),
            }
        );
        assert_eq!(
            tally.to_string(),
            "25% (1 passed, 3 failed, 2 with no evidence)"
        );
    }

    #[test]
    fn a_store_where_no_run_passed_or_failed_has_no_pass_rate() {
        let s = store_of(&[ExperimentStatus::Aborted, ExperimentStatus::Interrupted]);

        let tally = s.run_tally().unwrap();

        assert_eq!(tally.pass_rate, None);
        assert_eq!(
            tally.to_string(),
            "none (0 passed, 0 failed, 2 with no evidence)"
        );
    }

    #[test]
    fn the_pass_rate_shows_as_a_whole_percent_rounded_to_the_nearest() {
        let s = store_of(&[
            ExperimentStatus::Completed,
            ExperimentStatus::Completed,
            ExperimentStatus::Deviated,
        ]);

        let tally = s.run_tally().unwrap();

        assert_eq!(
            tally.to_string(),
            "67% (2 passed, 1 failed, 0 with no evidence)"
        );
    }

    /// The cells of the one row that `sql` gives on a new store.
    fn cells(sql: &str) -> Vec<String> {
        let s = AnalyticsStore::in_memory().unwrap();
        let mut rows = s.query(sql).unwrap();
        assert_eq!(rows.len(), 1, "{sql}");
        rows.remove(0).into()
    }

    #[test]
    fn a_sum_a_decimal_a_list_a_date_and_a_time_print_as_a_person_reads_them() {
        let row = cells(
            "SELECT sum(x) AS s, CAST(1.5 AS DECIMAL(5,2)) AS dec, [1, 2] AS l, \
             DATE '2026-01-02' AS d, TIMESTAMP '2026-01-01 10:00:00' AS ts \
             FROM (VALUES (34000), (142)) AS t(x)",
        );

        assert_eq!(
            row,
            [
                "34142",
                "1.50",
                "[1, 2]",
                "2026-01-02",
                "2026-01-01 10:00:00"
            ]
        );
    }

    #[test]
    fn every_whole_number_type_prints_its_digits() {
        let row = cells(
            "SELECT -1::TINYINT, -2::SMALLINT, -3::INTEGER, -4::BIGINT, \
             -170141183460469231731687303715884105727::HUGEINT, 255::UTINYINT, \
             65535::USMALLINT, 4294967295::UINTEGER, 18446744073709551615::UBIGINT, \
             340282366920938463463374607431768211455::UHUGEINT",
        );

        assert_eq!(
            row,
            [
                "-1",
                "-2",
                "-3",
                "-4",
                "-170141183460469231731687303715884105727",
                "255",
                "65535",
                "4294967295",
                "18446744073709551615",
                "340282366920938463463374607431768211455",
            ]
        );
    }

    #[test]
    fn a_decimal_keeps_its_scale_and_its_sign() {
        let row = cells(
            "SELECT CAST(-0.05 AS DECIMAL(4,3)), CAST(12.5 AS DECIMAL(18,4)), \
             CAST(123 AS DECIMAL(38,0))",
        );

        assert_eq!(row, ["-0.050", "12.5000", "123"]);
    }

    #[test]
    fn a_point_in_time_prints_as_an_iso_date_and_time() {
        let row = cells(
            "SELECT TIMESTAMP '2026-01-01 10:00:00.25', \
             TIMESTAMP '1969-12-31 23:59:59.5', \
             CAST(TIMESTAMP '2026-01-01 10:00:07' AS TIMESTAMP_S), \
             CAST(TIMESTAMP '2026-01-01 10:00:00.125' AS TIMESTAMP_MS), \
             CAST('2026-01-01 10:00:00.123456789' AS TIMESTAMP_NS), \
             TIMESTAMPTZ '2026-01-01 10:00:00+00', \
             DATE '1969-07-20'",
        );

        assert_eq!(
            row,
            [
                "2026-01-01 10:00:00.25",
                "1969-12-31 23:59:59.5",
                "2026-01-01 10:00:07",
                "2026-01-01 10:00:00.125",
                "2026-01-01 10:00:00.123456789",
                "2026-01-01 10:00:00",
                "1969-07-20",
            ]
        );
    }

    #[test]
    fn an_endless_or_far_date_or_time_prints_as_a_word_or_a_count() {
        let row = cells(
            "SELECT DATE 'infinity', DATE '-infinity', TIMESTAMP 'infinity', \
             TIMESTAMP '-infinity', DATE '5000000-01-01', TIMESTAMP '290000-01-01 00:00:00'",
        );

        assert_eq!(
            row,
            [
                "infinity",
                "-infinity",
                "infinity",
                "-infinity",
                "1825492972 days from 1970-01-01",
                "9089348860800000000 microseconds from 1970-01-01",
            ]
        );
    }

    #[test]
    fn a_time_of_day_and_an_interval_print_as_a_clock_and_parts() {
        let row = cells(
            "SELECT TIME '10:20:30.25', TIME '00:00:00', \
             INTERVAL '1 year 2 months 3 days 4 hours 5 minutes 6 seconds', \
             INTERVAL '1 month', INTERVAL '0 seconds', INTERVAL '-90 minutes', \
             INTERVAL '25 months 1 day', INTERVAL '1 day 0.5 seconds'",
        );

        assert_eq!(
            row,
            [
                "10:20:30.25",
                "00:00:00",
                "1 year 2 months 3 days 04:05:06",
                "1 month",
                "00:00:00",
                "-01:30:00",
                "2 years 1 month 1 day",
                "1 day 00:00:00.5",
            ]
        );
    }

    #[test]
    fn a_list_a_struct_and_a_map_print_their_items() {
        let row = cells(
            "SELECT [1, NULL, 3], ['a', 'it''s'], {'a': 1, 'b': 'x'}, MAP {'k': 2}, \
             [[1.5::DOUBLE, 2.0::DOUBLE]], array_value(1, 2), []::INTEGER[]",
        );

        assert_eq!(
            row,
            [
                "[1, NULL, 3]",
                "['a', 'it''s']",
                "{'a': 1, 'b': 'x'}",
                "{'k'=2}",
                "[[1.5000, 2.0000]]",
                "[1, 2]",
                "[]",
            ]
        );
    }

    #[test]
    fn a_text_a_blob_an_enum_a_boolean_and_a_union_print_plainly() {
        let row = cells(
            "SELECT 'plain', '\\xAAA\\x5C'::BLOB, CAST('b' AS ENUM('a', 'b')), true, NULL, \
             union_value(n := 3), union_value(t := 'x'), [union_value(t := 'y')], \
             '00000000-0000-0000-0000-000000000001'::UUID, 1.25::FLOAT, 2.5::DOUBLE",
        );

        assert_eq!(
            row,
            [
                "plain",
                "\\xAAA\\x5C",
                "b",
                "true",
                "NULL",
                "3",
                "x",
                "['y']",
                "00000000-0000-0000-0000-000000000001",
                "1.25",
                "2.5000",
            ]
        );
    }
}
