//! The copy of the lake that an open makes before it upgrades the schema,
//! and the schema version that a restore checks.
//!
//! An open that will run a schema step on a lake that has a version first
//! copies the lake file next to it, named with the old and the new version.
//! A new lake, and a lake that has every step, get no copy. The tests make
//! old lakes from the shipped shapes in `tests/shapes`.

#![cfg(feature = "duckdb")]

use std::path::{Path, PathBuf};
use std::process::Command;

use duckdb::{AccessMode, Config, Connection};
use tumult_lake::{
    backup, AnalyticsError, AnalyticsStore, LockError, MigrationError, Store, StoreError,
    CURRENT_SCHEMA_VERSION,
};
use tumult_otel::logging::testing::capture_json;

/// The event of a copy before an upgrade.
const COPIED: &str = "lake.upgrade_copy.made";
/// Env var carrying the lake that the child process opens.
const CHILD_LAKE: &str = "TUMULT_UPGRADE_COPY_LAKE";
/// Prefix the child prints its outcome under, for the parent to read.
const MARK: &str = "UPGRADE_COPY_CHILD::";

/// The text of the file at `path`.
fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The SQL of the shape `name` in `tests/shapes`, or of its seed rows.
fn shape_sql(name: &str) -> String {
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/shapes/{name}.sql")))
}

/// A lake at `dir/lake.duckdb` as the release of the shape `name` made it,
/// with the seed rows: a lake the open of this build upgrades. The file has
/// the storage version of that release.
fn old_lake(dir: &Path, name: &str) -> PathBuf {
    let lake = dir.join("lake.duckdb");
    let shape = shape_sql(name);
    let storage = shape
        .lines()
        .find_map(|line| line.strip_prefix("-- storage_compatibility_version = "))
        .expect("a shape names its storage version");
    let config = Config::default()
        .with("storage_compatibility_version", storage)
        .unwrap();
    let conn = Connection::open_with_flags(&lake, config).unwrap();
    conn.execute_batch(&shape).unwrap();
    conn.execute_batch(&shape_sql("seed")).unwrap();
    lake
}

/// The copy that an open makes of the lake at `lake` before it upgrades
/// it from the version `from`: the lake path with `.v<from>-to-v<to>.bak`
/// added.
fn copy_of(lake: &Path, from: i64) -> PathBuf {
    let mut path = lake.as_os_str().to_owned();
    path.push(format!(".v{from}-to-v{CURRENT_SCHEMA_VERSION}.bak"));
    PathBuf::from(path)
}

/// The names of the files in `dir`, sorted.
fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// The names of the files in `dir` with the extension `extension`.
fn files_with(dir: &Path, extension: &str) -> Vec<String> {
    files(dir)
        .into_iter()
        .filter(|name| Path::new(name).extension().is_some_and(|e| e == extension))
        .collect()
}

/// The names of the copies in `dir`: the files that end in `.bak`.
fn copies(dir: &Path) -> Vec<String> {
    files_with(dir, "bak")
}

/// The name of the file at `path`.
fn name_of(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

/// A read-only connection to the lake file at `path`, so that reading it
/// does not change it.
fn open_read_only(path: &Path) -> Connection {
    let config = Config::default().access_mode(AccessMode::ReadOnly).unwrap();
    Connection::open_with_flags(path, config).unwrap()
}

/// The first column of each row of `sql`, as text.
fn texts<P: duckdb::Params>(conn: &Connection, sql: &str, params: P) -> Vec<String> {
    let mut stmt = conn.prepare(sql).unwrap();
    let rows = stmt
        .query_map(params, |row| row.get::<_, Option<String>>(0))
        .unwrap();
    rows.map(|row| row.unwrap().unwrap_or_default()).collect()
}

/// What the lake file at `path` holds, as text: each table by name, its
/// columns in their order, and its rows as sorted JSON texts.
fn contents(path: &Path) -> String {
    let conn = open_read_only(path);
    let tables = texts(
        &conn,
        "SELECT table_name FROM duckdb_tables() \
         WHERE NOT internal AND schema_name = 'main' ORDER BY table_name",
        [],
    );
    let mut lines = Vec::new();
    for table in tables {
        let columns = texts(
            &conn,
            "SELECT column_name FROM duckdb_columns() \
             WHERE schema_name = 'main' AND table_name = ? ORDER BY column_index",
            [&table],
        );
        lines.push(format!("table {table} ({})", columns.join(", ")));
        let mut rows = texts(
            &conn,
            &format!("SELECT CAST(row_to_json(t) AS VARCHAR) FROM \"{table}\" AS t"),
            [],
        );
        rows.sort();
        lines.extend(rows);
    }
    lines.join("\n")
}

/// The version in `schema_meta` of the lake file at `path`.
fn version(path: &Path) -> i64 {
    open_read_only(path)
        .query_row(
            "SELECT value FROM schema_meta WHERE key = 'version'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// Whether the lake file at `path` has a ledger of schema steps.
fn has_ledger(path: &Path) -> bool {
    open_read_only(path)
        .query_row(
            "SELECT count(*) > 0 FROM duckdb_tables() WHERE table_name = 'schema_ledger'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// The storage version of the lake file at `path`, as `DuckDB` tags it.
fn storage_of(path: &Path) -> String {
    texts(
        &open_read_only(path),
        "SELECT tags['storage_version'] FROM duckdb_databases() \
         WHERE database_name = current_database()",
        [],
    )
    .concat()
}

#[test]
fn an_open_of_an_old_lake_copies_it_once_before_the_first_step() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    let before = contents(&lake);

    let logs = capture_json(tracing::Level::INFO, || {
        Store::open(&lake).unwrap();
    });

    let copy = copy_of(&lake, 26);
    assert_eq!(copies(dir.path()), [name_of(&copy)]);
    assert_eq!(
        contents(&copy),
        before,
        "the copy holds the lake as it was before the steps"
    );
    assert_eq!(version(&lake), CURRENT_SCHEMA_VERSION);
    let copied = logs.named(COPIED);
    assert_eq!(copied.len(), 1, "{}", logs.raw);
    assert_eq!(copied[0]["lake.schema.from"], 26, "{}", logs.raw);
    assert_eq!(
        copied[0]["lake.schema.to"], CURRENT_SCHEMA_VERSION,
        "{}",
        logs.raw
    );
    assert_eq!(
        copied[0]["file.path"],
        copy.display().to_string(),
        "{}",
        logs.raw
    );
    assert!(
        logs.events.iter().all(|event| event["level"] != "WARN"),
        "an upgrade that goes well warns of nothing: {}",
        logs.raw
    );
    assert_eq!(
        files_with(dir.path(), "tmp"),
        Vec::<String>::new(),
        "no temporary file is left"
    );
}

#[test]
fn an_open_by_the_analytics_store_copies_an_old_lake_too() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    let before = contents(&lake);

    drop(AnalyticsStore::open(&lake).unwrap());

    let copy = copy_of(&lake, 26);
    assert_eq!(copies(dir.path()), [name_of(&copy)]);
    assert_eq!(contents(&copy), before);
}

/// The copy is the lake file as the older release left it: that release
/// opens it, so it is the way back.
#[test]
fn the_copy_opens_as_the_old_version_in_the_storage_format_of_its_release() {
    for (shape, from) in [("v8-2.19.0", 8), ("v26-3.0.4", 26)] {
        let dir = tempfile::tempdir().unwrap();
        let lake = old_lake(dir.path(), shape);
        let storage = storage_of(&lake);

        Store::open(&lake).unwrap();

        let copy = copy_of(&lake, from);
        assert_eq!(version(&copy), from, "{shape}");
        assert!(!has_ledger(&copy), "{shape}: the copy has no ledger");
        assert_eq!(storage_of(&copy), storage, "{shape}");
        assert_eq!(version(&lake), CURRENT_SCHEMA_VERSION, "{shape}");
    }
}

/// A change that the lake has in its write-ahead log only, as a stop
/// without a checkpoint leaves it, is in the copy too.
#[test]
fn the_copy_holds_the_changes_that_were_still_in_the_write_ahead_log() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    {
        let conn = Connection::open(&lake).unwrap();
        conn.execute_batch(
            "SET checkpoint_threshold = '1GB';
             PRAGMA disable_checkpoint_on_shutdown;
             INSERT INTO users (id, username, password_hash, role, must_change, disabled,
                 created_at_ns)
             VALUES ('user-wal', 'carol', 'hash-wal', 'viewer', FALSE, FALSE, 1);",
        )
        .unwrap();
    }
    let mut wal = lake.as_os_str().to_owned();
    wal.push(".wal");
    assert!(
        Path::new(&wal).is_file(),
        "the change is in the write-ahead log"
    );

    Store::open(&lake).unwrap();

    let copy = copy_of(&lake, 26);
    let users = texts(
        &open_read_only(&copy),
        "SELECT username FROM users WHERE id = 'user-wal'",
        [],
    );
    assert_eq!(users, ["carol"]);
}

#[test]
fn a_second_open_makes_no_new_copy() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    Store::open(&lake).unwrap();
    let copy = copy_of(&lake, 26);
    let first = std::fs::read(&copy).unwrap();

    let logs = capture_json(tracing::Level::INFO, || {
        Store::open(&lake).unwrap();
        drop(AnalyticsStore::open(&lake).unwrap());
    });

    assert!(logs.named(COPIED).is_empty(), "{}", logs.raw);
    assert_eq!(copies(dir.path()), [name_of(&copy)]);
    assert_eq!(std::fs::read(&copy).unwrap(), first, "the copy is kept");
}

#[test]
fn a_new_lake_gets_no_copy() {
    let dir = tempfile::tempdir().unwrap();

    let logs = capture_json(tracing::Level::INFO, || {
        Store::open(&dir.path().join("lake.duckdb")).unwrap();
        drop(AnalyticsStore::open(&dir.path().join("other.duckdb")).unwrap());
        Store::open(&dir.path().join("lake.duckdb")).unwrap();
    });

    assert!(logs.named(COPIED).is_empty(), "{}", logs.raw);
    assert_eq!(copies(dir.path()), Vec::<String>::new());
}

/// The lake folder is the owner's own (the open makes it so), so a folder
/// that is in the way of the copy stands in for any copy that cannot be
/// written, such as one on a full disk.
#[test]
fn a_failed_copy_fails_the_open_and_leaves_the_lake_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    let before = contents(&lake);
    let copy = copy_of(&lake, 26);
    std::fs::create_dir(&copy).unwrap();
    std::fs::write(copy.join("in the way"), b"").unwrap();

    let error = Store::open(&lake).err().expect("the open fails");
    assert!(
        matches!(
            &error,
            StoreError::Migration(MigrationError::Copy { from: 26, to, path, .. })
                if *to == CURRENT_SCHEMA_VERSION && *path == copy
        ),
        "{error}"
    );
    assert!(
        error.to_string().contains("the lake stays as it was"),
        "{error}"
    );
    let error = AnalyticsStore::open(&lake).err().expect("the open fails");
    assert!(
        matches!(
            &error,
            AnalyticsError::Migration(MigrationError::Copy { from: 26, .. })
        ),
        "{error}"
    );

    assert_eq!(contents(&lake), before, "no step ran");
    assert_eq!(
        files_with(dir.path(), "tmp"),
        Vec::<String>::new(),
        "no temporary file is left"
    );

    // Once the copy can be written, the next open makes it and upgrades.
    std::fs::remove_dir_all(&copy).unwrap();
    Store::open(&lake).unwrap();
    assert_eq!(contents(&copy), before);
    assert_eq!(version(&lake), CURRENT_SCHEMA_VERSION);
}

/// Child entrypoint. During a normal `cargo test` run [`CHILD_LAKE`] is
/// unset, so this returns at once. A test runs this binary again with it
/// set: the child opens the lake for writing and prints the outcome.
#[test]
fn upgrade_copy_child() {
    let Some(lake) = std::env::var_os(CHILD_LAKE) else {
        return;
    };
    let outcome = match Store::open(Path::new(&lake)) {
        Ok(_) => "WRITE_OK".to_string(),
        Err(StoreError::WriterLock(LockError::InUse(_))) => "LAKE_IN_USE".to_string(),
        Err(error) => format!("WRITE_ERR {error}"),
    };
    println!("{MARK}{outcome}");
    assert!(!outcome.is_empty(), "the child names its outcome");
}

/// The copy reads the lake file and closes it, which drops the lock that
/// `DuckDB` keeps on the file. The writer lock is on its own file, so it
/// still keeps every other process from writing the lake.
#[test]
fn the_writer_lock_still_holds_after_the_copy_and_the_steps() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    let store = AnalyticsStore::open(&lake).unwrap();
    assert!(copy_of(&lake, 26).is_file(), "the open made the copy");

    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "upgrade_copy_child", "--nocapture"])
        .env(CHILD_LAKE, &lake)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(&format!("{MARK}LAKE_IN_USE")),
        "a second process is refused: {stdout}"
    );
    drop(store);
}

/// A copy cut off by a crash leaves its temporary file. The writer lock
/// keeps every other process from copying the lake, so the next open
/// takes the file for a left-over and makes the copy again.
#[test]
fn a_temporary_file_left_by_a_copy_that_was_cut_off_does_not_stop_the_open() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    let before = contents(&lake);
    let copy = copy_of(&lake, 26);
    let mut temp = copy.as_os_str().to_owned();
    temp.push(".tmp");
    std::fs::write(&temp, b"a part of a copy").unwrap();

    Store::open(&lake).unwrap();

    assert_eq!(contents(&copy), before);
    assert!(!Path::new(&temp).exists(), "the left-over is gone");
}

/// A left-over that cannot be removed, such as a folder, is logged. The
/// copy cannot be made then, so the open fails before any step.
#[test]
fn a_left_over_that_cannot_be_removed_is_logged_and_fails_the_open() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    let before = contents(&lake);
    let mut temp = copy_of(&lake, 26).into_os_string();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::create_dir(&temp).unwrap();
    std::fs::write(temp.join("in the way"), b"").unwrap();

    let logs = capture_json(tracing::Level::INFO, || {
        let error = Store::open(&lake).err().expect("the open fails");
        assert!(
            matches!(
                &error,
                StoreError::Migration(MigrationError::Copy { from: 26, .. })
            ),
            "{error}"
        );
    });

    let failed = logs.named("lake.upgrade_copy.remove_failed");
    assert_eq!(failed.len(), 1, "{}", logs.raw);
    assert_eq!(
        failed[0]["file.path"],
        temp.display().to_string(),
        "{}",
        logs.raw
    );
    assert_eq!(contents(&lake), before, "no step ran");
}

/// Tumult keeps one copy of a lake: the one before its last upgrade.
#[test]
fn a_new_copy_replaces_the_copy_of_an_earlier_upgrade_and_no_other_file() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    let earlier = dir.path().join("lake.duckdb.v25-to-v26.bak");
    std::fs::write(&earlier, b"the copy of an earlier upgrade").unwrap();
    let others = [
        "other.duckdb.v25-to-v26.bak",
        "lake.duckdb.vX-to-v26.bak",
        "lake.duckdb.v25-to-vX.bak",
        "lake.duckdb.v-to-v26.bak",
        "lake.duckdb.v25.bak",
        "lake.duckdb.v25-to-v26.old",
    ];
    for other in others {
        std::fs::write(dir.path().join(other), b"not a copy of this lake").unwrap();
    }

    let logs = capture_json(tracing::Level::INFO, || {
        Store::open(&lake).unwrap();
    });

    assert!(!earlier.exists(), "the earlier copy is removed");
    let copy = copy_of(&lake, 26);
    assert!(copy.is_file(), "the new copy is kept");
    for other in others {
        assert!(dir.path().join(other).is_file(), "{other} is kept");
    }
    let removed = logs.named("lake.upgrade_copy.removed");
    assert_eq!(removed.len(), 1, "{}", logs.raw);
    assert_eq!(
        removed[0]["file.path"],
        earlier.display().to_string(),
        "{}",
        logs.raw
    );
}

#[test]
fn the_manifest_of_a_backup_names_the_schema_version_of_the_lake() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    let bundle = dir.path().join("backup");

    backup::create(&lake, &bundle).unwrap();

    let manifest: serde_json::Value =
        serde_json::from_str(&read(&bundle.join("manifest.json"))).unwrap();
    assert_eq!(manifest["schema_version"], 26);
}

#[test]
fn an_older_backup_restores_and_the_next_open_upgrades_it() {
    let dir = tempfile::tempdir().unwrap();
    let lake = old_lake(dir.path(), "v26-3.0.4");
    let before = contents(&lake);
    let bundle = dir.path().join("backup");
    backup::create(&lake, &bundle).unwrap();
    let folder = dir.path().join("restored");
    std::fs::create_dir(&folder).unwrap();
    let restored = folder.join("lake.duckdb");

    backup::restore(&bundle, &restored).unwrap();

    assert_eq!(version(&restored), 26);
    assert_eq!(contents(&restored), before);
    Store::open(&restored).unwrap();
    assert_eq!(version(&restored), CURRENT_SCHEMA_VERSION);
    assert!(has_ledger(&restored));
    let copy = copy_of(&restored, 26);
    assert_eq!(copies(&folder), [name_of(&copy)]);
    assert_eq!(contents(&copy), before);
}

#[test]
fn a_backup_of_a_newer_schema_is_refused_with_a_typed_error() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    Store::open(&lake).unwrap();
    let newer = CURRENT_SCHEMA_VERSION + 1;
    Connection::open(&lake)
        .unwrap()
        .execute(
            "UPDATE schema_meta SET value = ? WHERE key = 'version'",
            [newer],
        )
        .unwrap();
    let bundle = dir.path().join("backup");
    backup::create(&lake, &bundle).unwrap();
    let restored = dir.path().join("restored.duckdb");

    let error = backup::restore(&bundle, &restored).unwrap_err();

    assert!(
        matches!(
            error,
            StoreError::BackupTooNew { backup, supported }
                if backup == newer && supported == CURRENT_SCHEMA_VERSION
        ),
        "{error}"
    );
    let message = error.to_string();
    assert!(
        message.contains(&format!("schema v{newer}"))
            && message.contains(&format!("(v{CURRENT_SCHEMA_VERSION})")),
        "{message}"
    );
    assert!(
        !files(dir.path())
            .iter()
            .any(|name| name.starts_with("restored")),
        "nothing is restored: {:?}",
        files(dir.path())
    );
}
