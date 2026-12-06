//! What `tumult analyze` prints over a lake, and which queries it refuses.
//!
//! Each test runs the binary on a lake in a temp dir, with a home of its
//! own. The lake holds two runs. The first has two probe samples named
//! `load.latency_p95_ms` and one named `steady`.

use std::path::PathBuf;
use std::process::{Command, Output};

use tumult_core::types::{ExperimentStatus, ProbeSample, SamplePhase};
use tumult_lake::AnalyticsStore;

/// A lake in a temp dir with the two runs.
struct Lake {
    dir: tempfile::TempDir,
}

impl Lake {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let store = AnalyticsStore::open(&dir.path().join("lake.duckdb")).expect("a new lake");
        let mut load =
            tumult_lake::duckdb_store::sample_journal("run-load", ExperimentStatus::Completed);
        load.probe_samples = vec![
            sample("load.latency_p95_ms", 1),
            sample("load.latency_p95_ms", 2),
            sample("steady", 3),
        ];
        store.ingest_journal(&load).expect("a stored run");
        let plain =
            tumult_lake::duckdb_store::sample_journal("run-plain", ExperimentStatus::Deviated);
        store.ingest_journal(&plain).expect("a stored run");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// `tumult <args>` over the lake.
    fn tumult(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_tumult"))
            .args(args)
            .current_dir(self.dir.path())
            .env("HOME", self.dir.path())
            .env("TUMULT_LAKE_PATH", self.path("lake.duckdb"))
            .env_remove("TUMULT_ANALYTICS_PATH")
            .env_remove("TUMULT_DAEMON_URL")
            .env_remove("RUST_LOG")
            .env_remove("TUMULT_LOG_FORMAT")
            .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
            .output()
            .expect("run tumult")
    }

    /// `tumult analyze --query=<sql>`: with `=`, a query that starts with
    /// `--` is the value of the flag.
    fn analyze(&self, sql: &str) -> Output {
        self.tumult(&["analyze", &format!("--query={sql}")])
    }

    /// What `tumult analyze --query <sql>` prints; the run must pass.
    fn printed(&self, sql: &str) -> String {
        let output = self.analyze(sql);
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            output.status.success(),
            "{sql}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        stdout
    }

    /// The rows `tumult analyze --query <sql>` prints, each a list of cells.
    fn rows(&self, sql: &str) -> Vec<Vec<String>> {
        let out = self.printed(sql);
        let table = out
            .split_once("\n\n")
            .map_or("", |(_, rest)| rest)
            .rsplit_once("\n\n")
            .map_or("", |(rows, _)| rows);
        table
            .lines()
            .skip(2)
            .map(|line| line.split('\t').map(String::from).collect())
            .collect()
    }

    /// Why `tumult analyze --query <sql>` refused the query: what it
    /// printed to stderr. The run must end with exit code 1.
    fn refused(&self, sql: &str) -> String {
        let output = self.analyze(sql);
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(
            output.status.code(),
            Some(1),
            "{sql}\nstdout: {}\nstderr: {stderr}",
            String::from_utf8_lossy(&output.stdout)
        );
        stderr
    }
}

/// A sample of the probe `probe`, `n` seconds into the run.
fn sample(probe: &str, n: i64) -> ProbeSample {
    ProbeSample {
        probe: probe.into(),
        phase: SamplePhase::During,
        ts_ns: 1_774_980_000_000_000_000 + n * 1_000_000_000,
        duration_ms: 5,
        ok: true,
        reading: Some(0.5),
    }
}

/// One cell, as a row of the printed table.
fn one(cell: &str) -> Vec<Vec<String>> {
    vec![vec![cell.to_string()]]
}

#[test]
fn a_query_prints_a_sum_a_decimal_a_list_a_date_and_a_time_as_a_person_reads_them() {
    let lake = Lake::new();

    let out = lake.printed(
        "SELECT sum(duration_ms) s, CAST(1.5 AS DECIMAL(5,2)) dec, [1,2] l, \
         DATE '2026-01-02' d, TIMESTAMP '2026-01-01 10:00:00' ts FROM experiments",
    );

    assert_eq!(
        out,
        "Reading the store: 2 run(s)\n\
         \n\
         s\tdec\tl\td\tts\n\
         --------\t--------\t--------\t--------\t--------\n\
         600000\t1.50\t[1, 2]\t2026-01-02\t2026-01-01 10:00:00\n\
         \n\
         1 row(s)\n"
    );
}

#[test]
fn the_summary_of_the_store_says_it_reads_the_store() {
    let lake = Lake::new();

    for args in [
        &["analyze"][..],
        &["analyze", "--all"],
        &["analyze", "--last", "2"],
    ] {
        let output = lake.tumult(args);

        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{args:?}: {stdout}");
        assert!(
            stdout.starts_with("Reading the store: 2 run(s)\n\n"),
            "{args:?}: {stdout}"
        );
    }
}

#[test]
fn a_query_over_journal_files_says_how_many_it_loaded() {
    let lake = Lake::new();
    let journals = lake.path("journals");
    std::fs::create_dir_all(&journals).expect("a journals dir");
    let journal =
        tumult_lake::duckdb_store::sample_journal("run-file", ExperimentStatus::Completed);
    tumult_core::journal::write_journal(&journal, &journals.join("run-file.toon"))
        .expect("a journal");

    let output = lake.tumult(&[
        "analyze",
        "journals",
        "--query",
        "SELECT title FROM experiments WHERE title = 'Test run-file'",
    ]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert_eq!(
        stdout,
        "Loaded 1 journal(s) into analytics store\n\ntitle\n--------\nTest run-file\n\n1 row(s)\n"
    );
}

#[test]
fn a_guard_word_inside_a_string_does_not_refuse_the_query() {
    let lake = Lake::new();

    let rows =
        lake.rows("SELECT count(*) n FROM probe_samples WHERE probe_name = 'load.latency_p95_ms'");

    assert_eq!(rows, one("2"));
    for word in [
        "copy",
        "install",
        "attach",
        "set",
        "pragma",
        "insert",
        "read_text",
    ] {
        let rows = lake.rows(&format!("SELECT '{word} it' AS x"));
        assert_eq!(rows, one(&format!("{word} it")), "{word}");
    }
}

#[test]
fn a_guard_word_as_a_quoted_name_or_in_a_comment_does_not_refuse_the_query() {
    let lake = Lake::new();

    for (sql, cell) in [
        ("SELECT n AS \"load\" FROM (SELECT 1 AS n)", "1"),
        ("SELECT n AS `install` FROM (SELECT 2 AS n)", "2"),
        ("SELECT \"copy\"\"x\" FROM (SELECT 3 AS \"copy\"\"x\")", "3"),
        ("SELECT 4 AS n -- then load it", "4"),
        ("SELECT 5 /* copy */ AS n", "5"),
        ("/* a note */ SELECT 6 AS n", "6"),
        ("-- a note\nSELECT 7 AS n", "7"),
        ("SELECT 8 /* a /* nested install */ comment */ AS n", "8"),
    ] {
        assert_eq!(lake.rows(sql), one(cell), "{sql}");
    }
}

#[test]
fn a_string_with_escaped_quotes_or_dollar_quotes_is_read_as_duckdb_reads_it() {
    let lake = Lake::new();

    for (sql, cell) in [
        ("SELECT 'it''s a copy' AS x", "it's a copy"),
        ("SELECT E'it\\'s a copy' AS x", "it's a copy"),
        ("SELECT e'a \\\\ load' AS x", "a \\ load"),
        ("SELECT 'a\\' AS x", "a\\"),
        ("SELECT $$set and load$$ AS x", "set and load"),
        (
            "SELECT $tag$it's $$ an install$tag$ AS x",
            "it's $$ an install",
        ),
        ("SELECT 'a' || $$b$$ || 'c' AS x", "abc"),
    ] {
        assert_eq!(lake.rows(sql), one(cell), "{sql}");
    }
}

#[test]
fn a_write_a_schema_change_or_a_setting_is_still_refused() {
    let lake = Lake::new();

    for sql in [
        "DELETE FROM experiments",
        "CREATE TABLE t (x INTEGER)",
        "WITH x AS (SELECT 1) INSERT INTO experiments SELECT * FROM experiments",
        "WITH x AS (SELECT 1) UPDATE experiments SET title = 'x'",
        "ATTACH 'other.duckdb' AS other",
        "COPY experiments TO 'out.csv'",
        "SELECT 1 FROM experiments COPY TO 'out.csv'",
        "PRAGMA database_list",
        "INSTALL httpfs",
        "LOAD httpfs",
        "SET threads = 1",
        "CALL pragma_version()",
    ] {
        let why = lake.refused(sql);
        assert!(why.contains("invalid input: "), "{sql}: {why}");
    }
    assert!(!lake.path("other.duckdb").exists());
    assert!(!lake.path("out.csv").exists());
    assert_eq!(lake.rows("SELECT count(*) FROM experiments"), one("2"));
}

#[test]
fn more_than_one_statement_is_refused_even_with_the_semicolon_in_a_string() {
    let lake = Lake::new();

    for sql in [
        "SELECT 1; SELECT 2",
        "SELECT 1 AS n; DELETE FROM experiments",
        "SELECT 'a;b' AS x",
    ] {
        let why = lake.refused(sql);
        assert!(why.contains("only a single statement"), "{sql}: {why}");
    }
    assert_eq!(lake.rows("SELECT 1 AS n;"), one("1"));
    assert_eq!(lake.rows("SELECT 1 AS n; -- the end"), one("1"));
}

#[test]
fn a_guard_word_after_a_closed_string_is_still_refused() {
    let lake = Lake::new();

    for (sql, word) in [
        (
            "WITH x AS (SELECT 'it''s') DELETE FROM experiments",
            "DELETE",
        ),
        // A backslash does not end a plain string early: the string is `a\`.
        ("SELECT 'a\\' AS x, 1 AS load", "LOAD"),
        // In an E string, two backslashes are one, and the quote ends it.
        ("SELECT E'a\\\\' AS x, 1 AS load", "LOAD"),
        ("SELECT $$a$$ AS x, 1 AS install", "INSTALL"),
        ("SELECT $t$a$t$ AS x, 1 AS install", "INSTALL"),
        ("SELECT 1 /* a */ AS copy", "COPY"),
        ("SELECT 1 AS n -- a note\n, 2 AS copy", "COPY"),
        ("SELECT \"a\"\"b\" AS x, 1 AS attach FROM t", "ATTACH"),
        // `$$` right after a name is part of the name, not a quote.
        ("SELECT 1 AS a$$, 2 AS pragma, 3 AS b$$", "PRAGMA"),
    ] {
        let why = lake.refused(sql);
        assert!(
            why.contains(&format!("query contains a forbidden keyword: {word}")),
            "{sql}: {why}"
        );
    }
}

#[test]
fn a_string_a_name_or_a_comment_that_is_not_closed_is_refused() {
    let lake = Lake::new();

    for sql in [
        "SELECT 'load",
        "SELECT \"load",
        "SELECT `load",
        "SELECT 1 /* load",
        "SELECT 1 /* a /* load */",
        "SELECT $$load",
        "SELECT $t$load$x$",
    ] {
        let why = lake.refused(sql);
        assert!(why.contains("is not closed"), "{sql}: {why}");
    }
}

#[test]
fn a_query_with_a_unicode_space_is_refused() {
    let lake = Lake::new();

    for sql in [
        "SELECT\u{a0}1",
        "SELECT 1 AS\u{3000}n",
        "SELECT '\u{2007}' AS x",
    ] {
        let why = lake.refused(sql);
        assert!(why.contains("Unicode space"), "{sql}: {why}");
    }
}

#[test]
fn a_query_reads_the_lake_and_no_file_of_the_host() {
    let lake = Lake::new();
    let file = lake.path("host-file.csv");
    std::fs::write(&file, "secret\nnot for the query\n").expect("a host file");
    let file = file.display().to_string();

    for sql in [
        format!("SELECT * FROM \"read_text\"('{file}')"),
        format!("SELECT * FROM '{file}'"),
        format!("SELECT * FROM read_csv_auto('{file}')"),
    ] {
        let output = lake.analyze(&sql);

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{sql}: {stdout}{stderr}");
        assert!(!stdout.contains("not for the query"), "{sql}: {stdout}");
        assert!(!stderr.contains("not for the query"), "{sql}: {stderr}");
    }
}
