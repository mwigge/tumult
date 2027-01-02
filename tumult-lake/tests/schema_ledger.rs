//! The ledger of schema steps: which step ran, with what SQL, when and by
//! which build. An open runs each step that the ledger lacks, in order,
//! each in one transaction with its ledger row and the version in
//! `schema_meta`.

use std::path::{Path, PathBuf};

use duckdb::Connection;
use tumult_lake::duckdb_store::AnalyticsStore;
use tumult_lake::{AnalyticsError, MigrationError, Store, StoreError, CURRENT_SCHEMA_VERSION};

/// The steps of this build, by number and name.
const STEPS: [(i64, &str); 19] = [
    (26, "converge to v26"),
    (27, "break glass default"),
    (28, "score input history"),
    (29, "service level objectives"),
    (30, "incidents"),
    (31, "service changes"),
    (32, "roi imports"),
    (33, "incident submission time"),
    (34, "slo band at start"),
    (35, "token kind"),
    (36, "approval binding"),
    (37, "experiment drafts"),
    (38, "alert events"),
    (39, "topology by source"),
    (40, "outside facts"),
    (41, "incident causes"),
    (42, "tool incidents"),
    (43, "planned outages"),
    (44, "looks"),
];

fn steps(upto: usize) -> Vec<(i64, String)> {
    STEPS[..upto]
        .iter()
        .map(|(step, name)| (*step, (*name).to_string()))
        .collect()
}

/// A new file for a lake, not opened yet.
fn new_file() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("lake.duckdb");
    (dir, path)
}

/// A lake made by this build.
fn fresh_lake() -> (tempfile::TempDir, PathBuf) {
    let (dir, path) = new_file();
    Store::open(&path).unwrap();
    (dir, path)
}

/// Run `sql` on the lake at `path`, past the store.
fn run(path: &Path, sql: &str) {
    Connection::open(path).unwrap().execute_batch(sql).unwrap();
}

/// The first column of each row of `sql`, as text.
fn texts(path: &Path, sql: &str) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn.prepare(sql).unwrap();
    let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// The step and the name of each row of the ledger, in the order of the
/// steps.
fn ledger(path: &Path) -> Vec<(i64, String)> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT step, name FROM schema_ledger ORDER BY step")
        .unwrap();
    let rows = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    rows.map(Result::unwrap).collect()
}

/// Every row of the ledger as text, the time it was applied included.
fn ledger_rows(path: &Path) -> Vec<String> {
    texts(
        path,
        "SELECT CAST(row_to_json(l) AS VARCHAR) FROM schema_ledger l ORDER BY step",
    )
}

/// The version in `schema_meta`.
fn version(path: &Path) -> i64 {
    Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT value FROM schema_meta WHERE key = 'version'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// The tables of the lake, by name.
fn tables(path: &Path) -> Vec<String> {
    texts(
        path,
        "SELECT table_name FROM duckdb_tables() WHERE NOT internal ORDER BY table_name",
    )
}

#[test]
fn a_fresh_lake_lists_every_step_in_its_ledger() {
    let (_dir, path) = fresh_lake();

    assert_eq!(ledger(&path), steps(19));
    assert_eq!(version(&path), 44);
    assert_eq!(CURRENT_SCHEMA_VERSION, 44);
    let checksums = texts(&path, "SELECT checksum FROM schema_ledger ORDER BY step");
    for checksum in &checksums {
        assert_eq!(checksum.len(), 64, "{checksum}");
        assert!(
            checksum
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "{checksum}"
        );
    }
    assert_ne!(checksums[0], checksums[1]);
    assert_ne!(checksums[1], checksums[2]);
    assert_ne!(checksums[2], checksums[3]);
    assert_ne!(checksums[3], checksums[4]);
    assert_ne!(checksums[4], checksums[5]);
    let builds = texts(
        &path,
        "SELECT DISTINCT tumult_version FROM schema_ledger WHERE applied_at_ns > 0",
    );
    assert_eq!(builds, [env!("CARGO_PKG_VERSION")]);
}

#[test]
fn a_second_open_runs_no_step_again() {
    let (_dir, path) = fresh_lake();
    let before = ledger_rows(&path);

    Store::open(&path).unwrap();
    drop(AnalyticsStore::open(&path).unwrap());

    assert_eq!(ledger_rows(&path), before);
}

/// Step 26 makes every table of a new lake. Once the ledger holds it, an
/// open does not run it again: it runs only the steps the ledger lacks.
#[test]
fn an_open_runs_only_the_steps_the_ledger_lacks() {
    let (_dir, path) = fresh_lake();
    let step_26 = ledger_rows(&path)[0].clone();
    run(
        &path,
        "DELETE FROM schema_ledger WHERE step >= 27;
         UPDATE schema_meta SET value = 26 WHERE key = 'version';
         DROP TABLE risk_suppressions;",
    );

    Store::open(&path).unwrap();

    assert_eq!(ledger(&path), steps(19));
    assert_eq!(ledger_rows(&path)[0], step_26);
    assert_eq!(version(&path), 44);
    assert!(!tables(&path).contains(&"risk_suppressions".to_string()));
}

#[test]
fn a_changed_checksum_fails_the_open_with_a_migration_error() {
    let (_dir, path) = fresh_lake();
    run(
        &path,
        "UPDATE schema_ledger SET checksum = 'edited' WHERE step = 27",
    );

    let refused = Store::open(&path).err().expect("the open is refused");

    assert!(
        matches!(
            &refused,
            StoreError::Migration(MigrationError::Checksum { step: 27, applied, .. })
                if applied == "edited"
        ),
        "{refused:?}"
    );
    let message = refused.to_string();
    assert!(
        message.starts_with("lake schema step 27 (break glass default) was applied from other SQL"),
        "{message}"
    );
    let refused = AnalyticsStore::open(&path).err().expect("refused");
    assert!(
        matches!(
            &refused,
            AnalyticsError::Migration(MigrationError::Checksum { step: 27, .. })
        ),
        "{refused:?}"
    );
    assert_eq!(version(&path), 44);
    assert_eq!(
        texts(&path, "SELECT checksum FROM schema_ledger WHERE step = 27"),
        ["edited"]
    );
}

#[test]
fn a_step_unknown_to_this_build_fails_the_open() {
    let (_dir, path) = fresh_lake();
    run(
        &path,
        "INSERT INTO schema_ledger (step, name, checksum, applied_at_ns, tumult_version)
         VALUES (45, 'from a later build', 'abc', 1, '9.9.9')",
    );

    let refused = Store::open(&path).err().expect("the open is refused");

    assert!(
        matches!(
            &refused,
            StoreError::Migration(MigrationError::Unknown { step: 45, name })
                if name == "from a later build"
        ),
        "{refused:?}"
    );
    let message = refused.to_string();
    assert!(
        message.starts_with(
            "lake schema step 45 (from a later build) is in the ledger, but this build does not know it"
        ),
        "{message}"
    );
    assert_eq!(ledger(&path).len(), 20);
}

/// A later build moves the version too: the refusal by `schema_meta`
/// comes first, as an older build gives it.
#[test]
fn the_refusal_of_a_newer_version_comes_before_the_ledger() {
    let (_dir, path) = fresh_lake();
    run(
        &path,
        "INSERT INTO schema_ledger (step, name, checksum, applied_at_ns, tumult_version)
         VALUES (45, 'from a later build', 'abc', 1, '9.9.9');
         UPDATE schema_meta SET value = 45 WHERE key = 'version';",
    );

    let refused = Store::open(&path).err().expect("the open is refused");

    assert!(
        matches!(
            refused,
            StoreError::SchemaTooNew {
                stored: 45,
                supported: 44
            }
        ),
        "{refused:?}"
    );
}

/// Step 26 ends with the legacy user of a lake older than v6. A `users`
/// table with a column more makes that insert fail, after the step made
/// every other table. The step's transaction takes all of it back.
#[test]
fn a_step_that_fails_leaves_the_lake_as_it_was() {
    let (_dir, path) = new_file();
    run(
        &path,
        "CREATE TABLE schema_meta (key VARCHAR PRIMARY KEY, value BIGINT NOT NULL);
         INSERT INTO schema_meta (key, value) VALUES ('version', 5);
         CREATE TABLE users (
             id VARCHAR NOT NULL,
             username VARCHAR NOT NULL,
             password_hash VARCHAR NOT NULL,
             role VARCHAR NOT NULL,
             must_change BOOLEAN NOT NULL,
             disabled BOOLEAN NOT NULL,
             created_at_ns BIGINT NOT NULL,
             note VARCHAR
         );",
    );

    let refused = Store::open(&path).err().expect("the step fails");

    assert!(
        matches!(
            &refused,
            StoreError::Migration(MigrationError::Step {
                step: 26,
                name: "converge to v26",
                ..
            })
        ),
        "{refused:?}"
    );
    let message = refused.to_string();
    assert!(
        message.starts_with("lake schema step 26 (converge to v26) failed"),
        "{message}"
    );
    assert!(message.contains("users"), "the cause is named: {message}");
    assert_eq!(tables(&path), ["schema_meta", "users"]);
    assert_eq!(version(&path), 5);
}

/// Each step has a transaction of its own: a later step that fails keeps
/// the steps before it, and the lake stays at the version of the last
/// step that ran.
#[test]
fn a_failed_step_keeps_the_steps_before_it() {
    let (_dir, path) = fresh_lake();
    run(
        &path,
        "DROP TABLE schema_ledger;
         UPDATE schema_meta SET value = 26 WHERE key = 'version';
         ALTER TABLE approval_requests DROP COLUMN break_glass;",
    );

    let refused = Store::open(&path).err().expect("step 27 fails");

    assert!(
        matches!(
            &refused,
            StoreError::Migration(MigrationError::Step { step: 27, .. })
        ),
        "{refused:?}"
    );
    let message = refused.to_string();
    assert!(
        message.starts_with("lake schema step 27 (break glass default) failed"),
        "{message}"
    );
    assert!(
        message.contains("break_glass"),
        "the cause is named: {message}"
    );
    assert_eq!(ledger(&path), steps(1));
    assert_eq!(version(&path), 26);
}

/// A lake of 3.0.4 or 3.0.5 has no ledger. Its first open runs every step.
#[test]
fn a_v26_lake_without_a_ledger_runs_every_step() {
    let (_dir, path) = fresh_lake();
    run(
        &path,
        "DROP TABLE schema_ledger;
         UPDATE schema_meta SET value = 26 WHERE key = 'version';",
    );

    Store::open(&path).unwrap();

    assert_eq!(ledger(&path), steps(19));
    assert_eq!(version(&path), 44);
}
