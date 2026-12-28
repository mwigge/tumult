//! The statements that plan SQL a caller wrote, before it runs
//! (`caller_sql.rs`). Each setting holds for its own connection only: a
//! plain `SET enable_optimizer` would turn the optimizer off for every
//! connection to the database.

/// `EXPLAIN` gives the logical plan alone.
pub(crate) const EXPLAIN_LOGICAL_PLAN: &str = "SET SESSION explain_output = 'optimized_only'";

/// `EXPLAIN` gives the physical plan alone, which names the columns that each
/// scan of a table reads.
pub(crate) const EXPLAIN_PHYSICAL_PLAN: &str = "SET SESSION explain_output = 'physical_only'";

/// The optimizer does not run, so the logical plan is the plan as `DuckDB`
/// bound it: no table is left out of it and no value of a table is folded
/// into it.
pub(crate) const NO_OPTIMIZER: &str = "SET SESSION enable_optimizer = false";

/// The names of every step of the optimizer but the one that leaves out the
/// columns that a query does not use, with commas between them.
pub(crate) const OTHER_OPTIMIZERS: &str = "
SELECT string_agg(name, ',') AS other_steps
FROM duckdb_optimizers()
WHERE name <> 'unused_columns'
";

/// Turn off the steps `names` of the optimizer, from [`OTHER_OPTIMIZERS`].
/// The setting holds for every connection to its database.
pub(crate) fn turn_off(names: &str) -> String {
    format!("SET GLOBAL disabled_optimizers = '{names}'")
}

/// The statement that makes each table and then each view of the database.
pub(crate) const SCHEMA: &str = "
SELECT made.sql AS made_by
FROM (
    SELECT
        t.sql,
        t.table_name AS made_name,
        1 AS turn
    FROM duckdb_tables() AS t
    WHERE t.database_name = current_database() AND NOT t.internal
    UNION ALL
    SELECT
        v.sql,
        v.view_name AS made_name,
        2 AS turn
    FROM duckdb_views() AS v
    WHERE v.database_name = current_database() AND NOT v.internal
) AS made
ORDER BY made.turn ASC, made.made_name ASC
";

/// The parse tree of the SQL bound to the placeholder, as JSON: the
/// statements it holds, or the error that stopped the parse.
pub(crate) const SERIALIZE: &str = "SELECT json_serialize_sql(CAST(? AS VARCHAR))";

/// The plan of `sql`, as one row whose second column is JSON.
pub(crate) fn explain(sql: &str) -> String {
    format!("EXPLAIN (FORMAT JSON) {sql}")
}

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        EXPLAIN_LOGICAL_PLAN,
        EXPLAIN_PHYSICAL_PLAN,
        NO_OPTIMIZER,
        OTHER_OPTIMIZERS,
        turn_off("filter_pushdown,top_n"),
        SCHEMA,
        SERIALIZE,
        explain("SELECT experiment_id FROM experiments")
    ]
}
