//! The statements that plan SQL a caller wrote, before it runs
//! (`caller_sql.rs`). Each setting holds for its own connection only: a
//! plain `SET enable_optimizer` would turn the optimizer off for every
//! connection to the database.

/// `EXPLAIN` gives the logical plan alone.
pub(crate) const EXPLAIN_LOGICAL_PLAN: &str = "SET SESSION explain_output = 'optimized_only'";

/// The optimizer does not run, so the logical plan is the plan as `DuckDB`
/// bound it: no table is left out of it and no value of a table is folded
/// into it.
pub(crate) const NO_OPTIMIZER: &str = "SET SESSION enable_optimizer = false";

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
        NO_OPTIMIZER,
        SERIALIZE,
        explain("SELECT experiment_id FROM experiments")
    ]
}
