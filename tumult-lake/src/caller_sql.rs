//! What SQL that a caller wrote may read of the lake.
//!
//! Two tools run SQL that their caller wrote on the lake:
//! `tumult_analyze_store` of the MCP server and `POST /api/ask` of the
//! daemon. The lake also keeps what must never reach a caller, such as the
//! password hashes of `users`, the token hashes of `tokens` and the signing
//! keys of `webhooks`. `DuckDB` has no grants, so [`refuse_private_reads`]
//! asks `DuckDB` for the plan of the query before it runs, and refuses the
//! query when the plan reads anything but the tables of [`EVIDENCE_TABLES`].
//! The plan is the one `DuckDB` bound: a view, a CTE and a subquery are read
//! through to the tables they read. A table on neither list is refused too,
//! so a new table stays out of reach until it is put on the list of
//! evidence. The query must be one statement, and it may call only the
//! table functions of `TABLE_FUNCTIONS`: `query`, `query_table` and the
//! table macros over them pick their table while the query binds, so the
//! plan of the check may differ from the plan of the run.
//!
//! One part of the evidence is not for everybody: the text of the reports of
//! incidents to an authority. [`refuse_text_of_reports`] refuses it to a
//! caller below an Operator.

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
    "experiment_drafts",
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
    "incident_causes",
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
    "topology_dependencies",
    "topology_services",
];

/// The tables of the lake that SQL a caller wrote never reads: who may
/// sign in and how (`users`, `sessions`, `tokens`), which environments a
/// user sees, where events go and with which key (`webhooks`, its cursors
/// and its dead letters), the credential fingerprints and the cleanup
/// bindings of runs, the alerts of other tools and what the connectors read
/// there, whose text comes from outside, the titles and the post-mortems of
/// the incidents of other tools, and the state the lake keeps for itself.
pub const PRIVATE_TABLES: &[&str] = &[
    "alert_events",
    "connector_feeds",
    "connector_runs",
    "incident_texts",
    "outside_calls",
    "outside_series_hourly",
    "outside_services",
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

/// The table of evidence with the reports to an authority, and its columns
/// that hold their text. The pages give the text to an Operator and up, so
/// SQL of a Viewer may not use them ([`refuse_text_of_reports`]).
const REPORTS: &str = "incident_versions";
const TEXT_OF_REPORTS: &[&str] = &["fields_json", "records_json"];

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

/// The table functions SQL a caller wrote may call: each makes its rows
/// of its arguments alone. Every other table function and table macro is
/// refused: `query`, `query_table` and the macros over them, such as
/// `histogram_values`, pick the table they read while the query binds,
/// from any value, and a value such as a setting, the text of the
/// statement or `random()` differs between the check and the run.
const TABLE_FUNCTIONS: &[&str] = &["generate_series", "range", "unnest"];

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
    let planner = conn.try_clone()?;
    let statement = one_select(&planner, sql)?;
    let plan = bound_plan(&planner, sql, params)?;
    if let Some(source) = plan.iter().find_map(private_read) {
        return Err(AnalyticsError::Refused(format!(
            "the query reads {source}, which is not evidence; a query may read only the \
             evidence tables of the lake"
        )));
    }
    match unlisted_table_function(&statement) {
        Some(name) => Err(AnalyticsError::Refused(format!(
            "the query calls {name}, which picks what it reads while the query binds; \
             a query may call only the table functions {}",
            TABLE_FUNCTIONS.join(", ")
        ))),
        None => Ok(()),
    }
}

/// Refuse `sql` when it uses a column with the text of the reports to an
/// authority, by itself or through a view. Call it for a caller below an
/// Operator, after [`refuse_private_reads`] let the query through.
///
/// The plan of a scan says which columns it reads only when the optimizer
/// left out the others, and that setting holds for a whole database. So the
/// query is planned on an empty copy of the lake, and no other query of this
/// process is touched.
///
/// # Errors
///
/// As [`refuse_private_reads`].
pub fn refuse_text_of_reports(
    conn: &Connection,
    sql: &str,
    params: &[String],
) -> Result<(), AnalyticsError> {
    let planner = conn.try_clone()?;
    let bound = bound_plan(&planner, sql, params)?;
    let reads = scans_of(&bound, REPORTS).len();
    if reads == 0 {
        return Ok(());
    }
    if picks_columns(&one_select(&planner, sql)?) {
        return Err(AnalyticsError::Refused(format!(
            "the query uses COLUMNS or a pattern after *, which picks the columns while the query \
             binds. Name the columns that you need from {REPORTS}"
        )));
    }
    let copy = empty_copy(&planner)?;
    let plan = physical_plan(&copy, sql, params)?;
    let scans = scans_of(&plan, REPORTS);
    let columns = scans.iter().flat_map(|scan| columns_of(scan));
    let reads_text = columns.into_iter().any(|c| TEXT_OF_REPORTS.contains(&c));
    // A scan that this plan does not show could read anything.
    if !reads_text && scans.len() >= reads {
        return Ok(());
    }
    Err(AnalyticsError::Refused(format!(
        "the query reads the text of the reports to an authority ({} of {REPORTS}). Only an \
         Operator may read it, and the roles above. Name the other columns that you need from \
         {REPORTS}, and not from the view incident_latest",
        TEXT_OF_REPORTS.join(" and ")
    )))
}

/// Whether `node` of a parse tree, or a node below it, picks columns by a
/// value, as `COLUMNS(...)` and `* LIKE 'a%'` do. `DuckDB` finds that value
/// while it binds, and it can differ between the check and the run. Only a
/// plain `*` that stands alone in a list picks nothing: it is every column,
/// but those that it names.
fn picks_columns(node: &Value) -> bool {
    match node {
        Value::Array(items) => items.iter().any(|item| {
            let is_plain = item["class"] == "STAR" && item["columns"] != true;
            match item {
                Value::Object(fields) if is_plain => fields.values().any(picks_columns),
                _ => picks_columns(item),
            }
        }),
        Value::Object(fields) => node["class"] == "STAR" || fields.values().any(picks_columns),
        _ => false,
    }
}

/// A database in memory with the tables and the views of the one of `conn`,
/// and with no row. A view that can not be made there is left out, and then
/// no query of it can be planned.
fn empty_copy(conn: &Connection) -> Result<Connection, AnalyticsError> {
    let mut statement = conn.prepare(sql::SCHEMA)?;
    let made = statement.query_map([], |row| row.get(0))?;
    let mut to_make: Vec<String> = made.collect::<Result<_, _>>()?;
    let copy = Connection::open_in_memory()?;
    // A view can read one that comes after it, so there are more rounds.
    loop {
        let before = to_make.len();
        to_make.retain(|statement| copy.execute_batch(statement).is_err());
        if to_make.len() == before {
            return Ok(copy);
        }
    }
}

/// The physical plan of `sql` on `copy`, a database that nothing else uses.
/// The one step of the optimizer that runs leaves out the columns that the
/// query does not use.
fn physical_plan(
    copy: &Connection,
    sql: &str,
    params: &[String],
) -> Result<Vec<Value>, AnalyticsError> {
    let others: String = copy.query_row(sql::OTHER_OPTIMIZERS, [], |row| row.get(0))?;
    copy.execute_batch(&sql::turn_off(&others))?;
    copy.execute_batch(crate::sql::analytics::DENY_EXTERNAL_ACCESS)?;
    copy.execute_batch(sql::EXPLAIN_PHYSICAL_PLAN)?;
    explained(copy, sql, params)
}

/// The parse tree of `sql`, made by `DuckDB` on `planner`, when it is one
/// `SELECT`. `sql` is bound as a value, so no statement of it runs: the
/// plan of a query of two statements would be the plan of the first, and
/// the run would return the rows of the last.
fn one_select(planner: &Connection, sql: &str) -> Result<Value, AnalyticsError> {
    let tree: String = planner.query_row(sql::SERIALIZE, [sql], |row| row.get(0))?;
    let mut tree: Value = serde_json::from_str(&tree).map_err(|e| {
        AnalyticsError::Internal(format!("the parse of the query is not JSON: {e}"))
    })?;
    if tree["error"].as_bool() != Some(false) {
        return Err(AnalyticsError::Refused(format!(
            "the query is not one SELECT: {}",
            tree["error_message"].as_str().unwrap_or_default()
        )));
    }
    let mut statements = match tree["statements"].take() {
        Value::Array(statements) => statements,
        _ => Vec::new(),
    };
    if statements.len() != 1 {
        return Err(AnalyticsError::Refused(format!(
            "the query holds {} statements; a query may hold one",
            statements.len()
        )));
    }
    Ok(statements.remove(0))
}

/// The first table function or table macro that `node` of a parse tree,
/// or a node below it, calls and that is not on [`TABLE_FUNCTIONS`].
fn unlisted_table_function(node: &Value) -> Option<String> {
    match node {
        Value::Array(items) => items.iter().find_map(unlisted_table_function),
        Value::Object(fields) => {
            if fields.get("type").and_then(Value::as_str) == Some("TABLE_FUNCTION") {
                let name = node["function"]["function_name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if !TABLE_FUNCTIONS.contains(&name.as_str()) {
                    return Some(name);
                }
            }
            fields.values().find_map(unlisted_table_function)
        }
        _ => None,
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

/// The logical plan of `sql`, as `DuckDB` bound it, made on `planner`, a
/// second connection to the database of the caller.
fn bound_plan(
    planner: &Connection,
    sql: &str,
    params: &[String],
) -> Result<Vec<Value>, AnalyticsError> {
    planner.execute_batch(sql::EXPLAIN_LOGICAL_PLAN)?;
    planner.execute_batch(sql::NO_OPTIMIZER)?;
    explained(planner, sql, params)
}

/// The plan of `sql` that `planner` is set to show.
fn explained(
    planner: &Connection,
    sql: &str,
    params: &[String],
) -> Result<Vec<Value>, AnalyticsError> {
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

/// The name of the table that `node` of a plan scans.
fn table_of(node: &Value) -> Option<&str> {
    let table = node["extra_info"].get("Table")?.as_str()?;
    table.rsplit('.').next()
}

/// Each scan of `table` in the nodes `plan` and below them.
fn scans_of<'p>(plan: &'p [Value], table: &str) -> Vec<&'p Value> {
    let below = |node: &'p Value| {
        let children = node["children"].as_array().map_or(&[][..], Vec::as_slice);
        let own = (table_of(node) == Some(table)).then_some(node);
        own.into_iter().chain(scans_of(children, table))
    };
    plan.iter().flat_map(below).collect()
}

/// The columns that `scan` of a physical plan reads.
fn columns_of(scan: &Value) -> Vec<&str> {
    match &scan["extra_info"]["Projections"] {
        Value::Array(names) => names.iter().filter_map(Value::as_str).collect(),
        Value::String(name) => vec![name],
        _ => Vec::new(),
    }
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

    /// Why SQL of a Viewer is refused, or `None` when it may run.
    fn refused_to_a_viewer(store: &AnalyticsStore, sql: &str) -> Option<String> {
        store.refuse_private_reads(sql).unwrap();
        match store.refuse_text_of_reports(sql) {
            Ok(()) => None,
            Err(AnalyticsError::Refused(reason)) => Some(reason),
            Err(other) => panic!("{sql}: {other:?}"),
        }
    }

    #[test]
    fn a_viewer_may_use_no_column_with_the_text_of_a_report() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        for sql in [
            "SELECT fields_json FROM incident_versions",
            "SELECT * FROM incident_versions",
            "SELECT * EXCLUDE (records_json) FROM incident_versions",
            "SELECT g FROM incident_versions AS t (a, b, c, d, e, f, g)",
            "SELECT v FROM incident_versions AS v",
            "SELECT count(records_json) FROM incident_versions",
            "SELECT lei FROM incident_versions WHERE fields_json LIKE '%a%'",
            "SELECT lei FROM incident_versions WHERE fields_json = 'a' AND false",
            "SELECT lei FROM incident_versions ORDER BY fields_json",
            "SELECT DISTINCT ON (fields_json) lei FROM incident_versions",
            "SELECT row_number() OVER (ORDER BY fields_json) FROM incident_versions",
            "SELECT i.lei FROM incident_links AS i SEMI JOIN incident_versions AS v \
             ON i.lei = v.fields_json",
            "SELECT (SELECT max(v.fields_json) FROM incident_versions AS v WHERE v.lei = i.lei) \
             FROM incident_links AS i",
            "WITH RECURSIVE r AS (SELECT lei FROM incident_versions UNION ALL SELECT r.lei \
             FROM r JOIN incident_versions AS i ON i.records_json = r.lei) SELECT * FROM r",
            "SELECT stats(fields_json) FROM incident_versions",
            "SELECT * FROM (SUMMARIZE incident_versions)",
            "SELECT lei FROM incident_versions UNION ALL SELECT fields_json FROM incident_versions",
            "SELECT fields_json FROM incident_latest",
        ] {
            let reason = refused_to_a_viewer(&store, sql);
            let reason = reason.unwrap_or_else(|| panic!("{sql} was not refused"));
            assert!(reason.contains("Only an Operator may read it"), "{reason}");
        }
    }

    #[test]
    fn a_viewer_may_use_the_other_columns_and_tables() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        for sql in [
            "SELECT 1",
            "SELECT * FROM experiments",
            "SELECT COLUMNS('.*_id') FROM experiments",
            "SELECT count(*) FROM incident_versions",
            "SELECT lei, incident_ref, stage, tool_json FROM incident_versions WHERE stage = 'final'",
            "SELECT * EXCLUDE (records_json, fields_json) FROM incident_versions",
            "SELECT lei FROM (SELECT * FROM incident_versions)",
            "SELECT v.* EXCLUDE (records_json, fields_json) FROM incident_versions AS v",
            "SELECT v.stage, l.target FROM incident_versions AS v JOIN incident_links AS l \
             ON v.lei = l.lei AND v.incident_ref = l.incident_ref",
        ] {
            assert_eq!(refused_to_a_viewer(&store, sql), None, "{sql}");
        }
    }

    /// A person can add views to the lake: one that reads another, and one
    /// whose table is gone.
    #[test]
    fn a_viewer_may_use_the_views_that_a_person_added_and_reads_no_text_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lake.duckdb");
        AnalyticsStore::open(&path)
            .unwrap()
            .__connection()
            .execute_batch(
                "CREATE VIEW stages AS SELECT stage FROM incident_versions;
                 CREATE VIEW a_list AS SELECT stage FROM stages;
                 CREATE VIEW texts AS SELECT fields_json AS stage FROM incident_versions;
                 CREATE TABLE notes (body VARCHAR);
                 CREATE VIEW broken AS SELECT body FROM notes;
                 DROP TABLE notes;",
            )
            .unwrap();
        let store = AnalyticsStore::open_read_only(&path).unwrap();

        assert_eq!(refused_to_a_viewer(&store, "SELECT * FROM a_list"), None);
        assert!(refused_to_a_viewer(&store, "SELECT stage FROM texts").is_some());
    }

    /// `DuckDB` finds which columns these are while it binds, so the check and
    /// the run could find others.
    #[test]
    fn a_viewer_may_not_pick_columns_of_the_reports_by_a_value() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        for sql in [
            "SELECT COLUMNS('lei') FROM incident_versions",
            "SELECT max(COLUMNS(lambda c: c = IF(current_setting('disabled_optimizers') = '', \
             'fields_json', 'lei'))) FROM incident_versions",
            "SELECT * LIKE 'lei%' FROM incident_versions",
            "SELECT * NOT GLOB 'fields*' FROM incident_versions",
            "SELECT 1 FROM (SELECT COLUMNS('lei') FROM incident_versions)",
            "SELECT COLUMNS(*) FROM incident_versions",
            "SELECT * REPLACE (IF(lei IN (SELECT COLUMNS('lei') FROM incident_versions), 'a', 'b') \
             AS lei) FROM incident_versions",
        ] {
            let reason = refused_to_a_viewer(&store, sql);
            let reason = reason.unwrap_or_else(|| panic!("{sql} was not refused"));
            assert!(
                reason.contains("Name the columns that you need"),
                "{reason}"
            );
        }
    }

    #[test]
    fn the_check_for_a_viewer_leaves_the_optimizer_of_the_lake_on() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake(&dir);

        store
            .refuse_text_of_reports("SELECT lei FROM incident_versions")
            .unwrap();

        let settings = names(
            store.__connection(),
            "SELECT current_setting('disabled_optimizers') || ' ' \
             || CAST(current_setting('enable_optimizer') AS VARCHAR)",
        );
        assert_eq!(settings, [" true"]);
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

    /// A lake with a secret in `users` and `webhooks`, opened as the
    /// tools open it.
    fn lake_with_a_secret(dir: &tempfile::TempDir) -> AnalyticsStore {
        let path = dir.path().join("lake.duckdb");
        let writer = crate::Store::open(&path).unwrap();
        let writer = writer.writer().unwrap();
        writer
            .create_user(&crate::UserRow {
                id: "u-1".into(),
                username: "alice".into(),
                password_hash: "LEAKED-password-hash".into(),
                role: "admin".into(),
                must_change: false,
                disabled: false,
                created_at_ns: 1,
            })
            .unwrap();
        writer
            .create_webhook(&crate::WebhookRow {
                id: "w-1".into(),
                name: "chat".into(),
                url: "https://hooks.example.org/x".into(),
                secret: "LEAKED-signing-key".into(),
                events: vec![],
                enabled: true,
                created_by: None,
                created_at_ns: 1,
            })
            .unwrap();
        drop(writer);
        let store = AnalyticsStore::open_read_only(&path).unwrap();
        store.deny_external_access().unwrap();
        store
    }

    /// `None` when `store` refuses `sql`, or runs it and returns no secret;
    /// otherwise the rows that hold one.
    fn secret_through(store: &AnalyticsStore, sql: &str) -> Option<String> {
        store.refuse_private_reads(sql).ok()?;
        let rows = format!("{:?}", store.query(sql));
        rows.contains("LEAKED")
            .then(|| format!("{sql} returned {rows}"))
    }

    #[test]
    fn a_query_that_picks_its_table_while_it_binds_reads_no_secret() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake_with_a_secret(&dir);

        let leaks: Vec<String> = [
            "SELECT * FROM query_table(IF(current_setting('enable_optimizer'), 'users', 'experiments'))",
            "SELECT * FROM query(IF(starts_with(current_query(), 'EXPLAIN'), \
             'SELECT experiment_id AS v FROM experiments', 'SELECT secret AS v FROM webhooks'))",
            "SELECT * FROM query(CASE current_setting('explain_output') \
             WHEN 'optimized_only' THEN 'SELECT experiment_id AS v FROM experiments' \
             ELSE 'SELECT password_hash AS v FROM users' END)",
            "SELECT * FROM histogram_values(IF(current_setting('enable_optimizer'), 'users', 'experiments'), \
             COLUMNS('^(password_hash|title)$'))",
        ]
        .iter()
        .filter_map(|sql| secret_through(&store, sql))
        .collect();

        assert!(leaks.is_empty(), "{leaks:#?}");
    }

    #[test]
    fn a_table_picked_while_binding_in_a_select_list_reads_no_secret() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake_with_a_secret(&dir);
        let sql = "SELECT (SELECT max(v) FROM query(IF(current_setting('enable_optimizer'), \
                   'SELECT password_hash AS v FROM users', \
                   'SELECT experiment_id AS v FROM experiments'))) AS v";

        assert_eq!(secret_through(&store, sql), None);
    }

    #[test]
    fn a_query_that_picks_its_table_by_chance_never_reads_a_secret() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake_with_a_secret(&dir);
        let sql = "SELECT * FROM query(IF(random() < 0.5, \
                   'SELECT password_hash AS v FROM users', 'SELECT experiment_id AS v FROM experiments'))";

        // With the bug, a try leaks with a chance of one in four.
        let leak = (0..64).find_map(|_| secret_through(&store, sql));

        assert!(leak.is_none(), "{leak:?}");
    }

    #[test]
    fn sql_of_two_statements_reads_no_secret_whatever_its_last_statement_returns() {
        let dir = tempfile::tempdir().unwrap();
        let store = lake_with_a_secret(&dir);
        let forged_plan = r#"[{"name":"DUMMY_SCAN","children":[],"extra_info":{}}]"#;
        let sql =
            format!("SELECT 1 AS a; SELECT password_hash, '{forged_plan}' AS plan FROM users");

        assert_eq!(secret_through(&store, &sql), None);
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
