//! The schema steps of the lake, and the ledger that records them.
//!
//! An open runs each step of [`STEPS`] that the ledger table
//! `schema_ledger` does not list, in the order of their numbers. A step
//! runs in one transaction with its ledger row and the version it writes
//! to `schema_meta`. `DuckDB` aborts a transaction on any error, so a step
//! that fails leaves nothing behind: the lake stays at the version of the
//! step before it. Older builds read only `schema_meta`, so they still
//! refuse a lake that a later build upgraded.
//!
//! Step 26, "converge to v26", is the open of 3.0.5, frozen. It brings a
//! lake at any version up to v26 to the shape of v26. A lake made before
//! the ledger has none, so its first open runs step 26 and then each later
//! step. A new lake runs the same steps from step 26 on: a new lake and an
//! upgraded one go through one path, so they cannot differ. A later step is
//! a SQL file under `migrations/`, named `V<n>__<name>.sql`, or a Rust
//! function for a step that rewrites data.
//!
//! Before the first step it runs on a lake that has a version, an open
//! copies the lake file next to it, named with the old and the new version
//! (see `backup::copy_before_upgrade`). A new lake gets no copy.
//!
//! The ledger keeps a checksum of the SQL of each step. An open refuses a
//! lake whose ledger names a step this build does not know, which a later
//! build applied, or a step whose SQL has changed since it ran. A step
//! never changes once it shipped: a change goes into a new step.
//!
//! Some parts of the lake are not steps. Every open makes them again after
//! the steps, as every open did before the ledger:
//!
//! - the backfill of the sightings rollup gets its time budget, until it
//!   is done;
//! - the views are made again with `CREATE OR REPLACE`;
//! - the article nodes of the citation register are upserted.

use std::path::{Path, PathBuf};

use duckdb::{params, Connection, OptionalExt};
use sha2::{Digest, Sha256};

mod converge;

/// The steps, in the order of their numbers. The number of the last one
/// is the schema version of this build.
pub(crate) const STEPS: &[Step] = &[
    Step {
        number: 26,
        name: "converge to v26",
        action: Action::Rust {
            run: converge::run,
            sql: converge::statements,
        },
    },
    Step {
        number: 27,
        name: "break glass default",
        action: Action::Sql(include_str!(
            "../../migrations/V27__break_glass_default.sql"
        )),
    },
    Step {
        number: 28,
        name: "score input history",
        action: Action::Sql(include_str!(
            "../../migrations/V28__score_input_history.sql"
        )),
    },
    Step {
        number: 29,
        name: "service level objectives",
        action: Action::Sql(include_str!(
            "../../migrations/V29__service_level_objectives.sql"
        )),
    },
    Step {
        number: 30,
        name: "incidents",
        action: Action::Sql(include_str!("../../migrations/V30__incidents.sql")),
    },
    Step {
        number: 31,
        name: "service changes",
        action: Action::Sql(include_str!("../../migrations/V31__service_changes.sql")),
    },
    Step {
        number: 32,
        name: "roi imports",
        action: Action::Sql(include_str!("../../migrations/V32__roi_imports.sql")),
    },
    Step {
        number: 33,
        name: "incident submission time",
        action: Action::Sql(include_str!(
            "../../migrations/V33__incident_submission_time.sql"
        )),
    },
    Step {
        number: 34,
        name: "slo band at start",
        action: Action::Sql(include_str!("../../migrations/V34__slo_band_at_start.sql")),
    },
    Step {
        number: 35,
        name: "token kind",
        action: Action::Sql(include_str!("../../migrations/V35__token_kind.sql")),
    },
    Step {
        number: 36,
        name: "approval binding",
        action: Action::Sql(include_str!("../../migrations/V36__approval_binding.sql")),
    },
    Step {
        number: 37,
        name: "experiment drafts",
        action: Action::Sql(include_str!("../../migrations/V37__experiment_drafts.sql")),
    },
    Step {
        number: 38,
        name: "alert events",
        action: Action::Sql(include_str!("../../migrations/V38__alert_events.sql")),
    },
    Step {
        number: 39,
        name: "topology by source",
        action: Action::Sql(include_str!("../../migrations/V39__topology_by_source.sql")),
    },
    Step {
        number: 40,
        name: "outside facts",
        action: Action::Sql(include_str!("../../migrations/V40__outside_facts.sql")),
    },
    Step {
        number: 41,
        name: "incident causes",
        action: Action::Sql(include_str!("../../migrations/V41__incident_causes.sql")),
    },
    Step {
        number: 42,
        name: "tool incidents",
        action: Action::Sql(include_str!("../../migrations/V42__tool_incidents.sql")),
    },
    Step {
        number: 43,
        name: "planned outages",
        action: Action::Sql(include_str!("../../migrations/V43__planned_outages.sql")),
    },
    Step {
        number: 44,
        name: "looks",
        action: Action::Sql(include_str!("../../migrations/V44__looks.sql")),
    },
];

/// One schema step.
pub(crate) struct Step {
    /// The number of the step: the schema version it brings a lake to.
    pub(crate) number: i64,
    /// What the step does, in a few words. A SQL step is in the file
    /// named by its number and this name.
    pub(crate) name: &'static str,
    /// What the step runs.
    pub(crate) action: Action,
}

/// What a step runs.
pub(crate) enum Action {
    /// SQL text, from a file under `migrations/`.
    Sql(&'static str),
    /// A Rust function, for a step that reads the lake to choose what to
    /// do, or rewrites data. `sql` gives every SQL text it may run to
    /// change the lake, in order, for the checksum.
    Rust {
        run: fn(&Connection) -> duckdb::Result<()>,
        sql: fn() -> Vec<&'static str>,
    },
}

impl Step {
    /// The SQL texts of the step, in order.
    fn sql(&self) -> Vec<&'static str> {
        match self.action {
            Action::Sql(sql) => vec![sql],
            Action::Rust { sql, .. } => sql(),
        }
    }

    /// The SHA-256 of the SQL of the step, in lower-case hex. A NUL byte
    /// ends each text, so two lists that join to one text differ.
    pub(crate) fn checksum(&self) -> String {
        let mut hasher = Sha256::new();
        for text in self.sql() {
            hasher.update(text.as_bytes());
            hasher.update([0]);
        }
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// Run the step on `conn`, inside the caller's transaction.
    fn run(&self, conn: &Connection) -> duckdb::Result<()> {
        match self.action {
            Action::Sql(sql) => conn.execute_batch(sql),
            Action::Rust { run, .. } => run(conn),
        }
    }
}

/// The ledger: one row for each step that ran on the lake. No key and no
/// index, like the other tables that receive writes (see `schema`).
const LEDGER_DDL: &str = "
CREATE TABLE IF NOT EXISTS schema_ledger (
    step BIGINT NOT NULL,
    name VARCHAR NOT NULL,
    checksum VARCHAR NOT NULL,
    applied_at_ns BIGINT NOT NULL,
    tumult_version VARCHAR NOT NULL
);
";

/// Whether the lake has a ledger. A lake made before the ledger has none.
const HAS_LEDGER: &str = "
SELECT count(*) > 0
FROM duckdb_tables()
WHERE
    database_name = current_database()
    AND schema_name = 'main'
    AND table_name = 'schema_ledger'
";

/// The steps the ledger lists.
const LEDGER_ROWS: &str = "
SELECT
    step,
    name,
    checksum
FROM schema_ledger
ORDER BY step
";

/// The ledger row of a step that ran.
const LEDGER_INSERT: &str = "
INSERT INTO schema_ledger (step, name, checksum, applied_at_ns, tumult_version)
VALUES (?, ?, ?, ?, ?)
";

/// The version in `schema_meta`. A new lake has none until its first
/// step writes it.
const STORED_VERSION: &str = "
SELECT value FROM schema_meta
WHERE key = 'version'
";

/// Move the version in `schema_meta` up to the number of a step. It never
/// moves down.
const VERSION_RAISE: &str = "
UPDATE schema_meta SET value = ?
WHERE key = 'version' AND value < ?
";

/// Write the version of a lake that has none yet: a new lake.
const VERSION_INSERT: &str = "
INSERT INTO schema_meta (key, value) VALUES ('version', ?)
";

/// Write every committed change of the lake into its file, so that a copy
/// of the file holds the whole lake.
const CHECKPOINT: &str = "CHECKPOINT";

/// Why the schema steps of an open did not all run.
#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    /// A step failed. Its transaction rolled back, so the lake stays at
    /// the version of the step before it, with no ledger row for it.
    #[error(
        "lake schema step {step} ({name}) failed, and the lake stays as it was \
         before the step: {cause}"
    )]
    Step {
        step: i64,
        name: &'static str,
        cause: duckdb::Error,
    },
    /// The ledger holds a step that ran other SQL than this build has.
    #[error(
        "lake schema step {step} ({name}) was applied from other SQL than this build \
         holds (checksum {applied} in the lake, {expected} in this build); a step \
         that shipped must never change"
    )]
    Checksum {
        step: i64,
        name: &'static str,
        applied: String,
        expected: String,
    },
    /// The ledger holds a step this build does not know: a later build
    /// upgraded the lake.
    #[error(
        "lake schema step {step} ({name}) is in the ledger, but this build does not \
         know it; start the build that upgraded the lake, or restore a backup taken \
         before the upgrade"
    )]
    Unknown { step: i64, name: String },
    /// The ledger, or the version beside it, could not be read.
    #[error("could not read the lake schema ledger: {cause}")]
    Ledger { cause: duckdb::Error },
    /// The copy of the lake that an open makes before its first step could
    /// not be made. No step ran, so the lake stays as it was.
    #[error(
        "could not copy the lake to {} before the upgrade from schema v{from} to v{to}, \
         so no schema step ran and the lake stays as it was: {cause}",
        path.display()
    )]
    Copy {
        from: i64,
        to: i64,
        path: PathBuf,
        cause: std::io::Error,
    },
    /// A part of the lake that every open makes again could not be made.
    #[error("could not refresh {what} of the lake: {cause}")]
    Refresh {
        what: &'static str,
        cause: duckdb::Error,
    },
}

/// A row of the ledger.
struct Applied {
    step: i64,
    name: String,
    checksum: String,
}

/// Bring the lake behind `conn` to the schema of this build: run the steps
/// the ledger lacks, then make again what every open makes. The caller
/// refuses a lake of a later version first. `lake` is the file of the
/// lake, whose writer lock the caller holds, or `None` for a lake in
/// memory.
pub(crate) fn run(conn: &Connection, lake: Option<&Path>) -> Result<(), MigrationError> {
    run_steps(conn, STEPS, lake)?;
    refresh(conn)
}

/// Check the ledger against `steps`, then run, in order, each step it
/// does not list. Before the first of them, copy the lake file at `lake`.
fn run_steps(
    conn: &Connection,
    steps: &'static [Step],
    lake: Option<&Path>,
) -> Result<(), MigrationError> {
    let applied = applied(conn).map_err(|cause| MigrationError::Ledger { cause })?;
    check(&applied, steps)?;
    let pending: Vec<&'static Step> = steps
        .iter()
        .filter(|step| !applied.iter().any(|row| row.step == step.number))
        .collect();
    if let (Some(lake), Some(last)) = (lake, pending.last()) {
        copy_lake(conn, lake, last.number)?;
    }
    for step in pending {
        apply(conn, step)?;
    }
    Ok(())
}

/// Copy the lake file at `lake` next to it, before the steps bring the
/// lake to the version `to`. A new lake has no version yet and gets no
/// copy. Then remove the copies of earlier upgrades, so that the lake
/// keeps one copy: an older one also misses every write since, and a lake
/// can be large. A copy that is left is logged and does not stop the open.
fn copy_lake(conn: &Connection, lake: &Path, to: i64) -> Result<(), MigrationError> {
    let from = stored_version(conn).map_err(|cause| MigrationError::Ledger { cause })?;
    let Some(from) = from else {
        return Ok(());
    };
    let path = crate::backup::upgrade_copy_path(lake, from, to);
    let failed = |cause| MigrationError::Copy {
        from,
        to,
        path: path.clone(),
        cause,
    };
    conn.execute_batch(CHECKPOINT)
        .map_err(|cause| failed(std::io::Error::other(cause)))?;
    crate::backup::copy_before_upgrade(lake, &path).map_err(failed)?;
    tracing::info!(
        name: "lake.upgrade_copy.made",
        {
            lake.schema.from = from,
            lake.schema.to = to,
            file.path = %path.display(),
        },
        "copied the lake before the upgrade of its schema"
    );
    if let Err(error) = crate::backup::remove_older_upgrade_copies(lake, &path) {
        tracing::warn!(
            name: "lake.upgrade_copy.remove_failed",
            { file.path = %lake.display(), error.message = %error },
            "could not remove the copies of earlier upgrades of the lake"
        );
    }
    Ok(())
}

/// The version in `schema_meta`, or `None` for a lake that has none yet: a
/// new lake.
fn stored_version(conn: &Connection) -> duckdb::Result<Option<i64>> {
    let has_meta: bool =
        conn.query_row(crate::sql::store::SCHEMA_META_EXISTS, [], |row| row.get(0))?;
    if !has_meta {
        return Ok(None);
    }
    conn.query_row(STORED_VERSION, [], |row| row.get(0))
        .optional()
}

/// The rows of the ledger, in the order of the steps; none on a lake
/// without a ledger.
fn applied(conn: &Connection) -> duckdb::Result<Vec<Applied>> {
    let has_ledger: bool = conn.query_row(HAS_LEDGER, [], |row| row.get(0))?;
    if !has_ledger {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(LEDGER_ROWS)?;
    let rows = stmt.query_map([], |row| {
        Ok(Applied {
            step: row.get(0)?,
            name: row.get(1)?,
            checksum: row.get(2)?,
        })
    })?;
    rows.collect()
}

/// Refuse a ledger that names a step `steps` lacks, or a step whose SQL
/// has another checksum now.
fn check(applied: &[Applied], steps: &'static [Step]) -> Result<(), MigrationError> {
    for row in applied {
        let Some(step) = steps.iter().find(|step| step.number == row.step) else {
            return Err(MigrationError::Unknown {
                step: row.step,
                name: row.name.clone(),
            });
        };
        let expected = step.checksum();
        if row.checksum != expected {
            return Err(MigrationError::Checksum {
                step: step.number,
                name: step.name,
                applied: row.checksum.clone(),
                expected,
            });
        }
    }
    Ok(())
}

/// Run `step` in one transaction with its ledger row and the version.
fn apply(conn: &Connection, step: &'static Step) -> Result<(), MigrationError> {
    let failed = |cause| MigrationError::Step {
        step: step.number,
        name: step.name,
        cause,
    };
    conn.execute_batch(crate::sql::tx::BEGIN).map_err(failed)?;
    if let Err(cause) = apply_in_tx(conn, step) {
        crate::store::rollback(conn);
        return Err(failed(cause));
    }
    conn.execute_batch(crate::sql::tx::COMMIT).map_err(failed)
}

/// The body of the transaction of [`apply`].
fn apply_in_tx(conn: &Connection, step: &Step) -> duckdb::Result<()> {
    step.run(conn)?;
    conn.execute_batch(LEDGER_DDL)?;
    conn.execute(
        LEDGER_INSERT,
        params![
            step.number,
            step.name,
            step.checksum(),
            crate::lake::now_ns(),
            env!("CARGO_PKG_VERSION")
        ],
    )?;
    record_version(conn, step.number)
}

/// Write `number` as the version in `schema_meta`, inside the transaction
/// of its step: the first version of a new lake, or a move up.
fn record_version(conn: &Connection, number: i64) -> duckdb::Result<()> {
    let stored: Option<i64> = conn
        .query_row(STORED_VERSION, [], |row| row.get(0))
        .optional()?;
    if stored.is_none() {
        conn.execute(VERSION_INSERT, params![number])?;
        return Ok(());
    }
    conn.execute(VERSION_RAISE, params![number, number])?;
    Ok(())
}

/// Make again, after the steps, what every open makes: give the sightings
/// backfill its budget, make the views and upsert the article nodes of the
/// citation register. Each statement stands alone, as before the ledger.
fn refresh(conn: &Connection) -> Result<(), MigrationError> {
    let failed = |what| move |cause| MigrationError::Refresh { what, cause };
    crate::sightings::backfill(conn, crate::lake::now_ns())
        .map_err(failed("the sightings backfill"))?;
    for view in crate::schema::create_views() {
        conn.execute_batch(&view).map_err(failed("the views"))?;
    }
    // Static `ComplianceArticle` nodes from the citation registry:
    // deterministic and run-independent. Idempotent: nodes upsert on
    // their primary key.
    for node in tumult_graph::compliance_article_nodes() {
        conn.execute(
            tumult_graph::sql::UPSERT_NODE,
            params![
                node.id,
                node.kind.as_str(),
                node.label,
                node.attrs.to_string()
            ],
        )
        .map_err(failed("the compliance article nodes"))?;
    }
    Ok(())
}

/// The statements of the ledger and of each SQL step, for the SQL corpus.
/// Step 26 runs the SQL of `schema`, which this corpus holds, the SQL of
/// `tumult_graph::sql`, which the corpus of tumult-graph holds, and its
/// own statement.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let mut corpus = tumult_test_utils::sql_statements![
        LEDGER_DDL,
        HAS_LEDGER,
        LEDGER_ROWS,
        LEDGER_INSERT,
        STORED_VERSION,
        VERSION_RAISE,
        VERSION_INSERT
    ];
    corpus.push(
        tumult_test_utils::sql_statement!(CHECKPOINT)
            .unlinted("sqlfluff has no grammar for CHECKPOINT"),
    );
    corpus.extend(converge::sql_corpus());
    for step in STEPS {
        let Action::Sql(sql) = step.action else {
            continue;
        };
        let file = format!("V{}__{}.sql", step.number, step.name.replace(' ', "_"));
        corpus.push(tumult_test_utils::sql_corpus::Statement::new(
            format!("tumult-lake/migrations/{file}"),
            sql,
        ));
    }
    corpus
}

#[cfg(test)]
mod tests;
