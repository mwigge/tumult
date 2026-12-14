//! A locked-down `DuckDB` reader for executing guard-validated LLM SQL.
//!
//! [`sql_guard`](crate::sql_guard) is the first gate for generated queries;
//! this module is the wall behind it: the connection opens
//! `access_mode = READ_ONLY` **and** `enable_external_access = false`, so
//! even a query that slipped past the guard cannot touch the server file
//! system (`read_text`, `read_csv`, `glob`, …) or the network (`httpfs`).
//! Nor can it read a table of the lake that is not evidence, such as
//! `users`: the plan of each query is checked before it runs
//! (`tumult_lake::caller_sql`). `/api/ask` executes exclusively through
//! this reader.
//!
//! It opens a `DuckDB` database of its own, not a connection to the one
//! that the lake shares in the process (`tumult_lake::Store::read_only`):
//! `enable_external_access` holds for a whole database, and the writer of
//! the daemon needs that access. Closing this database drops the file lock
//! of `DuckDB` that the process holds; the writer lock of Tumult
//! (`tumult_lake::LakeLock`) stays.

use std::path::Path;
use std::time::Duration;

use duckdb::types::Value as DuckValue;
use duckdb::{AccessMode, Config, Connection};
use serde_json::{Map as JsonMap, Number, Value as JsonValue};

/// Total attempts an open makes before reporting the store as locked —
/// mirrors `tumult_lake`'s reader open (`open_with_retry`).
const OPEN_ATTEMPTS: u32 = 3;
/// Backoff between open attempts while another process finishes a write.
const OPEN_BACKOFF: Duration = Duration::from_millis(50);

/// Why opening or querying through the locked reader failed.
#[derive(Debug, thiserror::Error)]
pub enum LockedReaderError {
    #[error("could not open the store read-only: {0}")]
    Open(String),
    #[error("query failed: {0}")]
    Query(String),
}

/// Whether a `DuckDB` error is the file-lock conflict raised when another
/// process transiently blocks the open: its kind is
/// [`tumult_lake::StoreErrorKind::Lock`], as in `tumult_lake`.
fn is_lock_conflict(err: &duckdb::Error) -> bool {
    tumult_lake::StoreErrorKind::from(err) == tumult_lake::StoreErrorKind::Lock
}

/// A read-only `DuckDB` connection with external access disabled.
pub struct LockedReader {
    conn: Connection,
}

impl LockedReader {
    /// Open the store at `path` read-only with `enable_external_access =
    /// false`. The store must already exist and be migrated.
    ///
    /// # Errors
    /// Returns [`LockedReaderError::Open`] if the store cannot be opened
    /// (missing file, persistent lock conflict, or the lock-down settings
    /// are rejected).
    pub fn open(path: &Path) -> Result<Self, LockedReaderError> {
        Self::open_pausing(path, || std::thread::sleep(OPEN_BACKOFF))
    }

    /// [`Self::open`], with `pause` run before each new attempt. A test
    /// counts the pauses through it; [`Self::open`] sleeps. The attempts
    /// are counted by the loop itself, so the open always ends.
    fn open_pausing(path: &Path, mut pause: impl FnMut()) -> Result<Self, LockedReaderError> {
        for attempt in 1..=OPEN_ATTEMPTS {
            let config = Config::default()
                .access_mode(AccessMode::ReadOnly)
                .and_then(|c| c.enable_external_access(false))
                .map_err(|e| LockedReaderError::Open(e.to_string()))?;
            match Connection::open_with_flags(path, config) {
                Ok(conn) => return Ok(Self { conn }),
                Err(err) if is_lock_conflict(&err) && attempt < OPEN_ATTEMPTS => pause(),
                Err(err) => return Err(LockedReaderError::Open(err.to_string())),
            }
        }
        unreachable!("the last attempt returns")
    }

    /// Run a read-only query and return each row as a JSON object
    /// (`{column: value}`).
    ///
    /// Values are converted from typed `DuckDB` values rather than
    /// `row_to_json` (which `tumult_lake::Reader::query_json_rows` uses):
    /// this conversion does not depend on extension SQL functions. The
    /// connection still disables external access even with bundled extensions.
    ///
    /// A query that would read more than the evidence tables of the lake,
    /// such as the password hashes of `users`, is refused before it runs
    /// (`tumult_lake::caller_sql`).
    ///
    /// # Errors
    /// Returns [`LockedReaderError::Query`] if the query is refused, or if it
    /// fails to prepare or execute. Any external-access attempt
    /// (`read_text`, `read_csv`, …) fails with a permission error on this
    /// connection.
    pub fn query_json_rows(&self, sql: &str) -> Result<Vec<JsonValue>, LockedReaderError> {
        self.query_json_rows_bound(sql, &[])
    }

    /// [`Self::query_json_rows`] with `params` bound to the placeholders
    /// of `sql`, `$1`, `$2` and so on: a value is never part of the text.
    ///
    /// # Errors
    /// As [`Self::query_json_rows`], and when the statement does not use
    /// exactly the values given.
    pub fn query_json_rows_bound(
        &self,
        sql: &str,
        params: &[String],
    ) -> Result<Vec<JsonValue>, LockedReaderError> {
        tumult_lake::caller_sql::refuse_private_reads(&self.conn, sql, params)
            .map_err(|e| LockedReaderError::Query(e.to_string()))?;
        let fail = |e: duckdb::Error| LockedReaderError::Query(e.to_string());
        let mut stmt = self.conn.prepare(sql).map_err(fail)?;
        let mut rows = stmt
            .query(duckdb::params_from_iter(params.iter()))
            .map_err(fail)?;
        // Column names are only available once the statement has executed.
        let names = rows
            .as_ref()
            .map_or_else(Vec::new, duckdb::Statement::column_names);
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(fail)? {
            let mut obj = JsonMap::with_capacity(names.len());
            for (i, name) in names.iter().enumerate() {
                let value: DuckValue = row.get(i).map_err(fail)?;
                obj.insert(name.clone(), value_to_json(&value));
            }
            out.push(JsonValue::Object(obj));
        }
        Ok(out)
    }
}

/// `f64` → JSON number; NaN/infinity (unrepresentable) become null.
fn json_f64(f: f64) -> JsonValue {
    Number::from_f64(f).map_or(JsonValue::Null, JsonValue::Number)
}

/// Render a `DuckDB` map key as a JSON object key (maps over the telemetry
/// store are `MAP(VARCHAR, VARCHAR)`).
fn map_key_string(key: &DuckValue) -> String {
    match key {
        DuckValue::Text(s) => s.clone(),
        other => format!("{other:?}"),
    }
}

/// Convert a typed `DuckDB` value to JSON. Scalars keep their JSON types;
/// lists/structs/maps convert recursively; temporal and other exotic types
/// (unused by the telemetry schema) fall back to their debug rendering.
fn value_to_json(value: &DuckValue) -> JsonValue {
    match value {
        DuckValue::Null => JsonValue::Null,
        DuckValue::Boolean(b) => JsonValue::Bool(*b),
        DuckValue::TinyInt(i) => JsonValue::from(*i),
        DuckValue::SmallInt(i) => JsonValue::from(*i),
        DuckValue::Int(i) => JsonValue::from(*i),
        DuckValue::BigInt(i) => JsonValue::from(*i),
        DuckValue::HugeInt(i) => {
            i64::try_from(*i).map_or_else(|_| JsonValue::from(i.to_string()), JsonValue::from)
        }
        DuckValue::UTinyInt(u) => JsonValue::from(*u),
        DuckValue::USmallInt(u) => JsonValue::from(*u),
        DuckValue::UInt(u) => JsonValue::from(*u),
        DuckValue::UBigInt(u) => JsonValue::from(*u),
        DuckValue::Float(f) => json_f64(f64::from(*f)),
        DuckValue::Double(f) => json_f64(*f),
        DuckValue::Decimal(d) => d.to_string().parse::<f64>().map_or_else(
            |_| JsonValue::from(d.to_string()),
            |f| Number::from_f64(f).map_or(JsonValue::Null, JsonValue::Number),
        ),
        DuckValue::Text(s) | DuckValue::Enum(s) => JsonValue::from(s.clone()),
        DuckValue::Blob(b) => JsonValue::from(String::from_utf8_lossy(b).into_owned()),
        DuckValue::List(items) | DuckValue::Array(items) => {
            JsonValue::Array(items.iter().map(value_to_json).collect())
        }
        DuckValue::Struct(fields) => JsonValue::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), value_to_json(v)))
                .collect(),
        ),
        DuckValue::Map(entries) => JsonValue::Object(
            entries
                .iter()
                .map(|(k, v)| (map_key_string(k), value_to_json(v)))
                .collect(),
        ),
        DuckValue::Union(inner) => value_to_json(inner),
        other => JsonValue::from(format!("{other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A migrated, then released store in a temp dir.
    fn store_path(dir: &tempfile::TempDir) -> std::path::PathBuf {
        let path = dir.path().join("lake.duckdb");
        drop(tumult_lake::Store::open(&path).unwrap());
        path
    }

    /// Env var carrying the lake that [`locked_reader_child`] opens.
    const CHILD_LAKE: &str = "TUMULT_LOCKED_READER_LAKE";
    /// Prefix the child prints its outcome under, for the parent to parse.
    const MARK: &str = "LOCKED_READER_CHILD::";

    /// Not a test of its own: a second process that opens a lake the
    /// parent holds. Run without [`CHILD_LAKE`] it does nothing. With it,
    /// it prints how the open ended and how long it took.
    #[test]
    fn locked_reader_child() {
        let Some(lake) = std::env::var_os(CHILD_LAKE) else {
            return;
        };
        let started = std::time::Instant::now();
        let outcome = match LockedReader::open(Path::new(&lake)) {
            Ok(_) => "OPENED".to_string(),
            Err(e) => format!("REFUSED::{}::{e}", started.elapsed().as_millis()),
        };
        println!("{MARK}{outcome}");
        assert!(!outcome.is_empty(), "the child names its outcome");
    }

    /// A lake that another process holds read-write is a lock error of
    /// `DuckDB`. The reader knows it by its kind and tries again after a
    /// pause, twice, before it gives up.
    #[test]
    fn a_lake_another_process_writes_is_tried_again_before_the_open_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = store_path(&dir);
        // `DuckDB` itself, read-write: an exclusive lock on the file.
        let _held = duckdb::Connection::open(&path).unwrap();

        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "locked_reader::tests::locked_reader_child",
                "--nocapture",
            ])
            .env(CHILD_LAKE, &path)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let outcome = stdout
            .lines()
            .find_map(|line| line.split_once(MARK).map(|(_, outcome)| outcome))
            .unwrap_or_else(|| panic!("the child printed no outcome: {stdout}"));
        let (millis, error) = outcome
            .strip_prefix("REFUSED::")
            .and_then(|refused| refused.split_once("::"))
            .unwrap_or_else(|| panic!("the open must fail: {outcome}"));
        assert!(error.contains("Could not set lock"), "{error}");
        let waited = OPEN_BACKOFF * (OPEN_ATTEMPTS - 1);
        assert!(
            millis.parse::<u128>().unwrap() >= waited.as_millis(),
            "the open tried again for at least {waited:?}: {outcome}"
        );
    }

    /// Only a lock is worth a second try: an open that fails for another
    /// reason, such as a missing file, fails at once. The test counts the
    /// pauses before a retry, not the time, so a slow machine cannot fail it.
    #[test]
    fn a_missing_store_is_not_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut pauses = 0;
        let opened = LockedReader::open_pausing(&dir.path().join("missing.duckdb"), || pauses += 1);
        assert!(opened.is_err(), "a missing store does not open");
        assert_eq!(pauses, 0, "a missing store is opened once, with no pause");
    }

    #[test]
    fn opens_with_external_access_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        let rows = reader
            .query_json_rows("SELECT current_setting('enable_external_access') AS v")
            .unwrap();
        assert_eq!(rows, vec![serde_json::json!({"v": false})]);
    }

    #[test]
    fn file_reading_functions_are_blocked() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        for sql in [
            "SELECT read_text('/proc/self/environ') AS v",
            "SELECT * FROM read_csv('/etc/passwd')",
            "SELECT * FROM glob('/etc/*')",
        ] {
            assert!(
                reader.query_json_rows(sql).is_err(),
                "{sql} must fail with external access disabled"
            );
        }
    }

    #[test]
    fn ordinary_selects_still_work() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        let rows = reader.query_json_rows("SELECT 42 AS n").unwrap();
        assert_eq!(rows, vec![serde_json::json!({"n": 42})]);
    }

    #[test]
    fn a_bound_value_is_data_and_never_part_of_the_text() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        let rows = reader
            .query_json_rows_bound("SELECT $1 AS v", &["it's'; DROP TABLE spans".to_string()])
            .unwrap();
        assert_eq!(
            rows,
            vec![serde_json::json!({"v": "it's'; DROP TABLE spans"})]
        );
    }

    /// Even SQL that the guard of `/api/ask` would refuse reads no private
    /// table through the reader: the password hash of a user comes back
    /// neither in the rows nor in the error. The evidence stays readable.
    #[test]
    fn a_private_table_is_refused_even_when_the_guard_is_bypassed() {
        let dir = tempfile::tempdir().unwrap();
        let path = store_path(&dir);
        tumult_lake::Store::at(&path)
            .writer()
            .unwrap()
            .create_user(&tumult_lake::UserRow {
                id: "u-1".into(),
                username: "alice".into(),
                password_hash: "LEAKED-password-hash".into(),
                role: "admin".into(),
                must_change: false,
                disabled: false,
                created_at_ns: 1,
            })
            .unwrap();
        let reader = LockedReader::open(&path).unwrap();

        for sql in [
            "SELECT password_hash FROM users",
            "SELECT CAST(password_hash AS INTEGER) FROM users",
        ] {
            match reader.query_json_rows(sql) {
                Ok(rows) => panic!("{sql} was answered: {rows:?}"),
                Err(error) => assert!(!error.to_string().contains("LEAKED"), "{sql}: {error}"),
            }
        }
        let rows = reader
            .query_json_rows("SELECT count(*) AS n FROM run_roots")
            .unwrap();
        assert_eq!(rows, vec![serde_json::json!({"n": 0})]);
    }

    /// The reader reads no private table with SQL that picks its table
    /// while it binds, from a value that differs between the check and the
    /// run.
    #[test]
    fn a_table_picked_while_binding_is_no_way_past_the_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = store_path(&dir);
        tumult_lake::Store::at(&path)
            .writer()
            .unwrap()
            .create_user(&tumult_lake::UserRow {
                id: "u-1".into(),
                username: "alice".into(),
                password_hash: "LEAKED-password-hash".into(),
                role: "admin".into(),
                must_change: false,
                disabled: false,
                created_at_ns: 1,
            })
            .unwrap();
        let reader = LockedReader::open(&path).unwrap();

        for sql in [
            "SELECT * FROM query_table(IF(current_setting('enable_optimizer'), 'users', 'spans'))",
            "SELECT * FROM query(IF(starts_with(current_query(), 'EXPLAIN'), \
             'SELECT 1 AS v', 'SELECT password_hash AS v FROM users'))",
        ] {
            match reader.query_json_rows(sql) {
                Ok(rows) => assert!(!format!("{rows:?}").contains("LEAKED"), "{sql}: {rows:?}"),
                Err(error) => assert!(!error.to_string().contains("LEAKED"), "{sql}: {error}"),
            }
        }
    }

    #[test]
    fn connection_is_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        assert!(reader.query_json_rows("CREATE TABLE t (a INT)").is_err());
    }

    #[test]
    fn open_fails_when_store_file_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-such-store.duckdb");
        match LockedReader::open(&missing) {
            Ok(_) => panic!("opening a nonexistent store must fail"),
            Err(err) => assert!(
                matches!(err, LockedReaderError::Open(_)),
                "expected Open error, got: {err:?}"
            ),
        }
    }

    #[test]
    fn query_referencing_missing_table_fails() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        match reader.query_json_rows("SELECT * FROM no_such_table") {
            Ok(rows) => panic!("query on a missing table must fail, got: {rows:?}"),
            Err(LockedReaderError::Query(msg)) => {
                assert!(
                    msg.contains("no_such_table"),
                    "the error must name the missing table: {msg}"
                );
            }
            Err(other) => panic!("expected Query error, got: {other:?}"),
        }
    }

    #[test]
    fn signed_and_unsigned_integer_widths_become_json_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        let rows = reader
            .query_json_rows(
                "SELECT 127::TINYINT AS ti, 32767::SMALLINT AS si, \
                 2147483647::INTEGER AS i32v, 9223372036854775807::BIGINT AS i64v, \
                 255::UTINYINT AS uti, 65535::USMALLINT AS usi, \
                 4294967295::UINTEGER AS ui32, 18446744073709551615::UBIGINT AS ui64",
            )
            .unwrap();
        assert_eq!(
            rows,
            vec![serde_json::json!({
                "ti": 127,
                "si": 32767,
                "i32v": 2_147_483_647,
                "i64v": 9_223_372_036_854_775_807_i64,
                "uti": 255,
                "usi": 65535,
                "ui32": 4_294_967_295_u32,
                "ui64": 18_446_744_073_709_551_615_u64,
            })]
        );
    }

    #[test]
    fn hugeint_within_i64_is_a_number_beyond_i64_is_a_string() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        let rows = reader
            .query_json_rows(
                "SELECT 42::HUGEINT AS small, \
                 170141183460469231731687303715884105727::HUGEINT AS big",
            )
            .unwrap();
        assert_eq!(
            rows,
            vec![serde_json::json!({
                "small": 42,
                "big": "170141183460469231731687303715884105727",
            })]
        );
    }

    #[test]
    fn float_decimal_and_special_values_convert() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        let rows = reader
            .query_json_rows(
                "SELECT 1.5::REAL AS r, 2.5::DOUBLE AS d, 'NaN'::DOUBLE AS nan, \
                 12.34::DECIMAL(10, 2) AS dec, NULL::VARCHAR AS nul, true AS b",
            )
            .unwrap();
        assert_eq!(
            rows,
            vec![serde_json::json!({
                "r": 1.5,
                "d": 2.5,
                // JSON has no NaN — it must degrade to null, not an error.
                "nan": null,
                "dec": 12.34,
                "nul": null,
                "b": true,
            })]
        );
    }

    #[test]
    fn text_and_blob_become_json_strings() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        let rows = reader
            .query_json_rows("SELECT 'hello'::VARCHAR AS s, 'hi'::BLOB AS bin")
            .unwrap();
        assert_eq!(rows, vec![serde_json::json!({"s": "hello", "bin": "hi"})]);
    }

    #[test]
    fn lists_structs_and_maps_become_nested_json() {
        let dir = tempfile::tempdir().unwrap();
        let reader = LockedReader::open(&store_path(&dir)).unwrap();
        let rows = reader
            .query_json_rows("SELECT [1, 2, 3] AS lst, {'k': 1} AS st, map(['a'], ['b']) AS m")
            .unwrap();
        assert_eq!(
            rows,
            vec![serde_json::json!({
                "lst": [1, 2, 3],
                "st": {"k": 1},
                "m": {"a": "b"},
            })]
        );
    }
}
