//! What SQL that a caller wrote may read of the lake.
//!
//! Two tools run SQL that their caller wrote on the lake:
//! `tumult_analyze_store` of the MCP server and `POST /api/ask` of the
//! daemon. The lake also keeps what must never reach a caller, such as the
//! password hashes of `users`, the token hashes of `tokens` and the signing
//! keys of `webhooks`. `DuckDB` has no grants, so [`refuse_private_reads`]
//! asks `DuckDB` for the plan of the query before it runs, and refuses the
//! query when the plan reads anything but the tables of [`EVIDENCE_TABLES`].
//! The plan is the one `DuckDB` bound: a view, a CTE, a subquery and a table
//! function that runs SQL, such as `query_table`, are read through to the
//! tables they read. A table on neither list is refused too, so a new table
//! stays out of reach until it is put on the list of evidence.

use duckdb::Connection;
use serde_json::Value;

use crate::error::AnalyticsError;
use crate::sql::caller as sql;

/// The tables of the lake that hold evidence: runs and their telemetry,
/// the results of experiments, the manual records, the registers and
/// scores of DORA, SLOs, incidents and changes. SQL that a caller wrote
/// may read them, and the views over them.
pub const EVIDENCE_TABLES: &[&str] = &[
    "activity_results",
    "agentic_contract_outcomes",
    "agentic_fault_applications",
    "agentic_replay_outcomes",
    "agentic_runs",
    "approval_decisions",
    "approval_requests",
    "autopilot_change_events",
    "autopilot_decisions",
    "autopilot_events",
    "entity_versions",
    "evidence_attachments",
    "experiments",
    "forecasts",
    "graph_edges",
    "graph_nodes",
    "house_params_history",
    "ict_function_services",
    "ict_functions",
    "ict_legal_entities",
    "ict_register_history",
    "import_batches",
    "incident_imports",
    "incident_links",
    "incident_versions",
    "load_results",
    "logs",
    "manual_action_items",
    "manual_exercise_plans",
    "manual_exercise_steps",
    "manual_experiment_audit",
    "manual_experiment_links",
    "manual_experiments",
    "manual_plan_audit",
    "manual_signoffs",
    "maturity_daily",
    "metric_gauges",
    "metric_histograms",
    "metric_sums",
    "nfr_verdicts",
    "perf_verdicts",
    "probe_samples",
    "requirement_status_daily",
    "risk_suppressions",
    "roi_assessments",
    "roi_functions",
    "roi_imports",
    "roi_providers",
    "roi_service_links",
    "run_audit",
    "run_registry",
    "run_schedules",
    "run_slo_impacts",
    "runs",
    "service_changes",
    "service_version_sightings",
    "slo_daily",
    "slo_definitions",
    "spans",
];

/// The tables of the lake that SQL a caller wrote never reads: who may
/// sign in and how (`users`, `sessions`, `tokens`), which environments a
/// user sees, where events go and with which key (`webhooks`, its cursors
/// and its dead letters), the credential fingerprints and the cleanup
/// bindings of runs, and the state the lake keeps for itself.
pub const PRIVATE_TABLES: &[&str] = &[
    "run_execution_pins",
    "run_recovery_plans",
    "schema_ledger",
    "schema_meta",
    "sessions",
    "sightings_backfill",
    "tokens",
    "user_env_scopes",
    "users",
    "webhook_cursors",
    "webhook_dead_letters",
    "webhooks",
];

/// The sources of a plan that read no table: the one row of a `SELECT`
/// with no `FROM`, the rows of a CTE of the query itself, and the rows a
/// function makes of its arguments.
const TABLELESS_SOURCES: &[&str] = &[
    "DUMMY_SCAN",
    "CTE_SCAN",
    "RANGE",
    "GENERATE_SERIES",
    "UNNEST",
];

/// The words of a `PIVOT`. `DuckDB` reads the values of `PIVOT t ON col`
/// from the table while it parses the query, before there is a plan to
/// check, and an error of the query can then name them.
const PIVOT_WORDS: &[&str] = &["PIVOT", "PIVOT_WIDER"];

/// Refuse `sql`, with `params` bound to its placeholders, when it would
/// read anything but the evidence of the lake. Call it on the connection
/// that then runs the query, after its external access is off.
///
/// The plan is made on a second connection to the same database, with the
/// optimizer off, so the settings of `conn` stay as they are.
///
/// # Errors
///
/// [`AnalyticsError::Refused`] says what the query would read that it may
/// not. Another error says why `DuckDB` could not plan the query.
pub fn refuse_private_reads(
    conn: &Connection,
    sql: &str,
    params: &[String],
) -> Result<(), AnalyticsError> {
    if let Some(word) = pivot_word(sql) {
        return Err(AnalyticsError::Refused(format!(
            "the query uses {word}, which reads its table before the query can be checked; \
             count with FILTER (WHERE ...) instead"
        )));
    }
    let plan = bound_plan(conn, sql, params)?;
    match plan.iter().find_map(private_read) {
        Some(source) => Err(AnalyticsError::Refused(format!(
            "the query reads {source}, which is not evidence; a query may read only the \
             evidence tables of the lake"
        ))),
        None => Ok(()),
    }
}

/// The first word of `sql` that starts a `PIVOT`, in any case. A word in
/// a string or a quoted name counts too: the scan does not parse.
fn pivot_word(sql: &str) -> Option<&'static str> {
    sql.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .find_map(|word| {
            PIVOT_WORDS
                .iter()
                .find(|pivot| pivot.eq_ignore_ascii_case(word))
                .copied()
        })
}

/// The logical plan of `sql`, as `DuckDB` bound it, made on a second
/// connection to the database of `conn`.
fn bound_plan(
    conn: &Connection,
    sql: &str,
    params: &[String],
) -> Result<Vec<Value>, AnalyticsError> {
    let planner = conn.try_clone()?;
    planner.execute_batch(sql::EXPLAIN_LOGICAL_PLAN)?;
    planner.execute_batch(sql::NO_OPTIMIZER)?;
    let mut stmt = planner.prepare(&sql::explain(sql))?;
    let mut rows = stmt.query(duckdb::params_from_iter(params))?;
    let Some(row) = rows.next()? else {
        return Err(AnalyticsError::Internal(
            "DuckDB gave no plan of the query".into(),
        ));
    };
    let plan: String = row.get(1)?;
    serde_json::from_str(&plan)
        .map_err(|e| AnalyticsError::Internal(format!("the plan of the query is not JSON: {e}")))
}

/// What `node` of a plan, or a node below it, reads that SQL a caller
/// wrote may not: a table that is not evidence, or a source that is no
/// table and makes rows of its own, such as `duckdb_tables()`.
fn private_read(node: &Value) -> Option<String> {
    let name = node["name"].as_str().unwrap_or_default();
    let children = node["children"].as_array().map_or(&[][..], Vec::as_slice);
    match node["extra_info"].get("Table") {
        Some(table) => {
            let table = table.as_str().unwrap_or_default();
            let table = table.rsplit('.').next().unwrap_or_default();
            if !EVIDENCE_TABLES.contains(&table) {
                return Some(table.to_string());
            }
        }
        None if children.is_empty() && !TABLELESS_SOURCES.contains(&name) => {
            return Some(name.to_ascii_lowercase());
        }
        None => {}
    }
    children.iter().find_map(private_read)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AnalyticsStore;

    /// A fresh lake in `dir`, migrated, then opened read-only with its
    /// external access off, as the tools open it.
    fn lake(dir: &tempfile::TempDir) -> AnalyticsStore {
        let path = dir.path().join("lake.duckdb");
        drop(crate::Store::open(&path).unwrap());
        let store = AnalyticsStore::open_read_only(&path).unwrap();
        store.deny_external_access().unwrap();
        store
    }

    /// The first column of each row of `sql` on `conn`.
    fn names(conn: &Connection, sql: &str) -> Vec<String> {
        let mut stmt = conn.prepare(sql).unwrap();
        stmt.query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// What `sql` reads that it may not, or the error when it fails for
    /// another reason.
    fn refused(store: &AnalyticsStore, sql: &str) -> String {
        match store.refuse_private_reads(sql) {
            Err(AnalyticsError::Refused(reason)) => reason,
            other => panic!("{sql} was not refused: {other:?}"),
        }
    }

    #[test]
    fn every_table_of_a_fresh_lake_is_evidence_or_private_and_never_both() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);
        let tables = names(
            store.__connection(),
            "SELECT table_name FROM duckdb_tables() \
             WHERE database_name = current_database() ORDER BY 1",
        );

        let listed = |table: &str| {
            [EVIDENCE_TABLES, PRIVATE_TABLES]
                .iter()
                .filter(|list| list.contains(&table))
                .count()
        };
        let unlisted: Vec<&String> = tables.iter().filter(|t| listed(t) == 0).collect();
        let twice: Vec<&String> = tables.iter().filter(|t| listed(t) == 2).collect();
        let gone: Vec<&&str> = EVIDENCE_TABLES
            .iter()
            .chain(PRIVATE_TABLES)
            .filter(|t| !tables.iter().any(|table| table == **t))
            .collect();
        assert!(unlisted.is_empty(), "put each on one list: {unlisted:?}");
        assert!(twice.is_empty(), "on both lists: {twice:?}");
        assert!(gone.is_empty(), "no such table in the lake: {gone:?}");
    }

    #[test]
    fn every_view_of_the_lake_reads_only_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);
        let views = names(
            store.__connection(),
            "SELECT view_name FROM duckdb_views() \
             WHERE database_name = current_database() AND NOT internal ORDER BY 1",
        );

        assert!(views.contains(&"run_roots".to_string()), "{views:?}");
        for view in views {
            let sql = format!("SELECT * FROM {view}");
            assert!(store.refuse_private_reads(&sql).is_ok(), "{sql}");
        }
    }

    #[test]
    fn a_query_that_reads_a_private_table_is_refused_however_it_names_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        for table in PRIVATE_TABLES {
            let reason = refused(&store, &format!("SELECT * FROM {table}"));
            assert!(reason.contains(&format!("reads {table},")), "{reason}");
        }
        for sql in [
            "SELECT * FROM main.users",
            "SELECT * FROM \"users\"",
            "WITH experiments AS (SELECT * FROM users) SELECT * FROM experiments",
            "SELECT * FROM experiments LIMIT (SELECT count(*) FROM users)",
            "SELECT * FROM experiments WHERE experiment_id IN (SELECT id FROM users)",
            "SELECT * FROM range((SELECT max(created_at_ns) FROM users))",
            "SELECT * FROM query_table('users')",
            "SELECT * FROM query('SELECT * FROM users')",
            "SELECT * FROM users WHERE false",
        ] {
            let reason = refused(&store, sql);
            assert!(reason.contains("reads users,"), "{sql}: {reason}");
        }
    }

    #[test]
    fn a_table_on_neither_list_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lake.duckdb");
        AnalyticsStore::open(&path)
            .unwrap()
            .__connection()
            .execute_batch("CREATE TABLE notes (body VARCHAR)")
            .unwrap();
        let store = AnalyticsStore::open_read_only(&path).unwrap();

        let reason = refused(&store, "SELECT body FROM notes");

        assert!(reason.contains("reads notes,"), "{reason}");
    }

    #[test]
    fn a_source_that_is_no_table_of_evidence_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        for (sql, source) in [
            ("SELECT * FROM duckdb_tables()", "duckdb_tables"),
            ("SELECT * FROM information_schema.columns", "duckdb_columns"),
            (
                "SELECT * FROM pragma_storage_info('users')",
                "pragma_storage_info",
            ),
        ] {
            let reason = refused(&store, sql);
            assert!(
                reason.contains(&format!("reads {source},")),
                "{sql}: {reason}"
            );
        }
    }

    #[test]
    fn sql_that_reads_evidence_or_no_table_passes() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        for sql in [
            "SELECT 1",
            "SELECT * FROM range(3)",
            "SELECT * FROM generate_series(1, 3)",
            "SELECT * FROM unnest([1, 2])",
            "SELECT * FROM (VALUES (1), (2)) AS t (a)",
            "WITH x AS (SELECT * FROM experiments) SELECT * FROM x",
            "WITH RECURSIVE r (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM r WHERE n < 3) \
             SELECT * FROM r",
            "SELECT * FROM experiments WHERE experiment_id IN \
             (SELECT experiment_id FROM activity_results)",
            "SELECT status, count(*) FROM experiments GROUP BY ALL ORDER BY 2 DESC LIMIT 5",
        ] {
            assert!(store.refuse_private_reads(sql).is_ok(), "{sql}");
        }
    }

    #[test]
    fn a_pivot_is_refused_before_duckdb_reads_its_table() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        for (sql, word) in [
            (
                "SELECT * FROM (PIVOT users ON password_hash USING count(*))",
                "PIVOT",
            ),
            (
                "SELECT * FROM (pivot_wider experiments ON status)",
                "PIVOT_WIDER",
            ),
        ] {
            let reason = refused(&store, sql);
            assert!(
                reason.starts_with(&format!("the query uses {word},")),
                "{reason}"
            );
        }
    }

    #[test]
    fn bound_values_are_planned_with_the_query() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);
        let conn = store.__connection();
        let dev = ["dev".to_string()];

        let scoped = "SELECT * FROM spans WHERE target_environment IN ($1)";
        assert!(refuse_private_reads(conn, scoped, &dev).is_ok());
        let private = refuse_private_reads(conn, "SELECT * FROM users WHERE role = $1", &dev);
        assert!(
            matches!(private, Err(AnalyticsError::Refused(_))),
            "{private:?}"
        );
    }

    #[test]
    fn sql_that_does_not_plan_is_an_error_of_duckdb() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        let error = store
            .refuse_private_reads("SELECT no_such_column FROM experiments")
            .unwrap_err();

        assert!(matches!(error, AnalyticsError::DuckDb(_)), "{error:?}");
        assert!(error.to_string().contains("no_such_column"), "{error}");
    }

    #[test]
    fn the_check_leaves_the_settings_of_the_connection_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        store
            .refuse_private_reads("SELECT * FROM experiments")
            .unwrap();

        let settings = names(
            store.__connection(),
            "SELECT current_setting('explain_output') || ' ' \
             || CAST(current_setting('enable_optimizer') AS VARCHAR)",
        );
        assert_eq!(settings, ["PHYSICAL_ONLY true"]);
    }
}
