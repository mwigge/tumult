//! Step 26, "converge to v26": the open of 3.0.5, frozen as a step.
//!
//! Before the ledger, every open ran this code. Each statement is
//! `IF NOT EXISTS`, `ADD COLUMN IF NOT EXISTS` or gated on the stored
//! version, so it brings a lake at any version up to v26 to the shape of
//! v26, and makes a new lake in that shape. Do not change it: a lake keeps
//! the checksum of [`statements`] in its ledger, and the open of that lake
//! fails when they change. A change to the schema is a new step.

use duckdb::{Connection, OptionalExt};

use super::STORED_VERSION;
use crate::schema;

/// Below v6: the `legacy` backfill identity. The free-text `entered_by`
/// and `reviewed_by` of manual records from before auth then belong to a
/// real user that cannot log in (password hash '!', disabled), and the
/// audit hash chain is never rewritten.
const LEGACY_USER: &str = "
INSERT INTO users VALUES ('legacy', 'legacy', '!', 'viewer', FALSE, TRUE, 0)
";

/// Every SQL text the step may run to change the lake, in the order
/// [`run`] runs them: what its checksum covers.
pub(super) fn statements() -> Vec<&'static str> {
    let mut sql = schema::CREATE_TABLES.to_vec();
    sql.extend([
        schema::MIGRATE_V5_RUN_TABLES_INDEX_FREE,
        schema::TABLE_STAKES_DDL,
        schema::MIGRATE_V8_MANUAL_EXPERIMENTS_INDEX_FREE,
        schema::MANUAL_V22_COLUMNS,
        schema::MANUAL_V26_COLUMNS,
        LEGACY_USER,
        tumult_graph::sql::CREATE_TABLES,
        tumult_graph::sql::MIGRATE_EDGES_ADD_ATTRS,
    ]);
    sql.extend(schema::AMEND_TABLES);
    sql
}

/// Bring the lake to the shape of v26, inside the transaction of the step.
pub(super) fn run(conn: &Connection) -> duckdb::Result<()> {
    for ddl in schema::CREATE_TABLES {
        conn.execute_batch(ddl)?;
    }
    // The stored version, read once the tables exist. A new lake has none.
    let stored: Option<i64> = conn
        .query_row(STORED_VERSION, [], |row| row.get(0))
        .optional()?;
    // v4 to v5: rebuild the run tables index-free, for crash robustness
    // (see `schema`). Only when the stored version is 4: older databases
    // have no run tables to rebuild, and new ones got the v5 shape from
    // CREATE_TABLES above.
    if stored == Some(4) {
        conn.execute_batch(schema::MIGRATE_V5_RUN_TABLES_INDEX_FREE)?;
        // The rebuild copies the columns of v5 by name, so it drops the
        // GameDay columns of v12 that CREATE_TABLES added just before. Add
        // them again, in the place a new lake has them.
        conn.execute_batch(schema::TABLE_STAKES_DDL)?;
    }
    // v2 to v7, to v8: rebuild `manual_experiments` index-free, by the
    // rule of v5. Only when the stored version is 2 to 7: v0 and v1
    // databases have no manual tables to rebuild, and new ones got the v8
    // shape from CREATE_TABLES above.
    if stored.is_some_and(|v| (2..8).contains(&v)) {
        conn.execute_batch(schema::MIGRATE_V8_MANUAL_EXPERIMENTS_INDEX_FREE)?;
    }
    // v22: the DR columns of the manual tables. After the v8 rebuild, which
    // copies the v8 columns of `manual_experiments` by position.
    conn.execute_batch(schema::MANUAL_V22_COLUMNS)?;
    // v26: the plan scenarios of a record, after the v8 rebuild likewise.
    conn.execute_batch(schema::MANUAL_V26_COLUMNS)?;
    // Only for a stored version below 6, like the v5 rebuild: a new
    // database (stored = None) has no legacy rows and gets no legacy user.
    if stored.is_some_and(|v| v < 6) {
        conn.execute(LEGACY_USER, [])?;
    }
    // The ChaosGraph node and edge tables (schema v3), from
    // `tumult_graph::sql`. `IF NOT EXISTS` and `ADD COLUMN IF NOT EXISTS`
    // make them on a new lake and add what an older one lacks.
    conn.execute_batch(tumult_graph::sql::CREATE_TABLES)?;
    conn.execute_batch(tumult_graph::sql::MIGRATE_EDGES_ADD_ATTRS)?;
    for amendment in schema::AMEND_TABLES {
        conn.execute_batch(amendment)?;
    }
    Ok(())
}

/// The statement of this step outside the schema, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![LEGACY_USER]
}
