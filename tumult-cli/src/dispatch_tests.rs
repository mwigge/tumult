//! Tests for the dispatch wiring in `main.rs`: each test parses an argv
//! through the real clap definitions (so flag/value mapping is exercised) and
//! runs the resulting command through `dispatch`, asserting the observable
//! behavior the command handlers guarantee — files written, stores populated,
//! and clean errors for bad input. Commands that need a live service (MCP
//! server, TUI) are not exercised here.

use std::path::{Path, PathBuf};

use clap::{CommandFactory, Parser};
use tempfile::TempDir;
use tumult_test_utils::EnvGuard;

use crate::cli::Cli;
use crate::dispatch;

/// Parse argv through the real clap definitions and dispatch the command.
///
/// Uses `try_parse_from` so a malformed argv surfaces as a normal `Err` —
/// `parse_from` would exit the whole test process on a parse failure.
async fn run_argv(args: &[&str]) -> anyhow::Result<()> {
    let cli = Cli::try_parse_from(args).map_err(|e| anyhow::anyhow!(e.to_string()))?;
    dispatch(cli.command).await
}

// ── Fixtures ─────────────────────────────────────────────────

const EXPERIMENT_TOON: &str = r#"title: dispatch test experiment
description: exercises the CLI dispatch

tags[1]: test

method[1]:
  - name: echo-action
    activity_type: action
    provider:
      type: process
      path: echo
      arguments[1]: "hello"
      timeout_s: 5.0
"#;

fn write_experiment(dir: &Path) -> PathBuf {
    let path = dir.join("exp.toon");
    std::fs::write(&path, EXPERIMENT_TOON).unwrap();
    path
}

/// The admin of the test allows the `process` steps of the experiment at
/// `path`: `HOME` is `dir`, and `dir/.tumult/tools.toon` holds an exact
/// entry for each step.
fn admin_allows(env: &mut EnvGuard, dir: &Path, path: &Path) {
    env.set("HOME", dir);
    tumult_test_utils::allow_steps_named_by(dir, dir, &[path.to_str().unwrap()]);
}

/// [`admin_allows`] under a lock of its own, kept by the guard it returns.
fn as_admin_of(dir: &Path, path: &Path) -> EnvGuard {
    let mut env = EnvGuard::lock();
    admin_allows(&mut env, dir, path);
    env
}

fn test_journal(id: &str) -> tumult_core::types::Journal {
    use tumult_core::types::*;
    Journal {
        target_version: None,
        target: None,
        experiment_title: format!("dispatch {id}"),
        experiment_id: id.into(),
        status: ExperimentStatus::Completed,
        started_at_ns: 1_774_980_000_000_000_000,
        ended_at_ns: 1_774_980_060_000_000_000,
        duration_ms: 60_000,
        steady_state_before: None,
        steady_state_after: None,
        method_results: vec![ActivityResult {
            name: "step".into(),
            activity_type: ActivityType::Action,
            status: ActivityStatus::Succeeded,
            started_at_ns: 1_774_980_000_000_000_000,
            duration_ms: 500,
            output: Some("ok".into()),
            error: None,
            trace_id: TraceId::empty(),
            span_id: SpanId::empty(),
        }],
        rollback_results: vec![],
        rollback_failures: 0,
        kind: tumult_core::types::TestKind::default(),
        objectives: None,
        probe_samples: vec![],
        estimate: None,
        baseline_result: None,
        during_result: None,
        post_result: None,
        load_result: None,
        analysis: None,
        regulatory: None,
        halt: None,
        blast_radius: None,
        slo_impacts: vec![],
        tool_policy: None,
        people: None,
        planned_outages: vec![],
        looks: None,
    }
}

fn write_journal(dir: &Path, id: &str) -> PathBuf {
    let path = dir.join(format!("{id}.toon"));
    tumult_core::journal::write_journal(&test_journal(id), &path).unwrap();
    path
}

/// Create a populated analytics store at `db` and close it, so command
/// handlers can reopen it.
fn populate_store(db: &Path, ids: &[&str]) {
    let store = tumult_lake::AnalyticsStore::open(db).unwrap();
    for id in ids {
        store.ingest_journal(&test_journal(id)).unwrap();
    }
}

/// Point the persistent analytics store at a temp file for as long as `env`
/// lives.
fn use_temp_store(env: &mut EnvGuard, dir: &Path) -> PathBuf {
    let db = dir.join("lake.duckdb");
    env.set("TUMULT_LAKE_PATH", &db);
    db
}

/// RAII guard that switches the process cwd and restores it on drop. The
/// working directory is as process-global as the environment: a test that
/// enters one holds an [`EnvGuard`] for its whole body.
struct CwdGuard {
    prev: PathBuf,
}

impl CwdGuard {
    fn enter(dir: &Path) -> Self {
        let prev = std::env::current_dir().unwrap();
        std::env::set_current_dir(dir).unwrap();
        Self { prev }
    }
}

impl Drop for CwdGuard {
    fn drop(&mut self) {
        std::env::set_current_dir(&self.prev).unwrap();
    }
}

// ── Parser-level sanity ──────────────────────────────────────

#[test]
fn cli_definition_passes_clap_debug_assert() {
    // Validates every derive invariant (unique names, valid defaults,
    // required-unless relations, …) across all subcommand modules.
    Cli::command().debug_assert();
}

// ── validate / discover / init / new / templates ─────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_validate_ok_and_missing_file_errors() {
    let dir = TempDir::new().unwrap();
    let exp = write_experiment(dir.path());
    let exp_arg = exp.to_str().unwrap();
    let _admin = as_admin_of(dir.path(), &exp);

    run_argv(&["tumult", "validate", exp_arg]).await.unwrap();

    let missing = dir.path().join("missing.toon");
    let err = run_argv(&["tumult", "validate", missing.to_str().unwrap()])
        .await
        .unwrap_err();
    assert!(err.to_string().contains("there is no file '"), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_discover_lists_and_unknown_filter_errors() {
    run_argv(&["tumult", "discover"]).await.unwrap();

    let err = run_argv(&["tumult", "discover", "--plugin", "no-such-plugin"])
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not found"), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_init_scaffolds_template_in_cwd() {
    let _env = EnvGuard::lock();
    let dir = TempDir::new().unwrap();
    let _cwd = CwdGuard::enter(dir.path());

    run_argv(&["tumult", "init"]).await.unwrap();

    let content = std::fs::read_to_string(dir.path().join("experiment.toon")).unwrap();
    let experiment = tumult_core::engine::parse_experiment(&content).unwrap();
    assert_eq!(experiment, tumult_authoring::starter().unwrap());

    // A second init refuses to clobber the scaffold.
    let err = run_argv(&["tumult", "init"]).await.unwrap_err();
    assert!(
        err.to_string()
            .contains("is here already, and Tumult does not write over it"),
        "{err}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_templates_and_new() {
    let dir = TempDir::new().unwrap();
    run_argv(&["tumult", "templates"]).await.unwrap();

    let out = dir.path().join("cpu.toon");
    run_argv(&[
        "tumult",
        "new",
        "--from",
        "cpu-stress",
        "--set",
        "target=staging-host",
        "--out",
        out.to_str().unwrap(),
    ])
    .await
    .unwrap();

    let content = std::fs::read_to_string(&out).unwrap();
    assert!(content.contains("staging-host"), "{content}");
    tumult_core::engine::parse_experiment(&content).unwrap();
}

// ── run ──────────────────────────────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_run_dry_run_covers_every_rollback_strategy() {
    let dir = TempDir::new().unwrap();
    let exp = write_experiment(dir.path());
    let _admin = as_admin_of(dir.path(), &exp);
    let exp_arg = exp.to_str().unwrap();
    let journal = dir.path().join("journal.toon");
    let journal_arg = journal.to_str().unwrap();

    for strategy in ["always", "on-deviation", "never"] {
        let outcome = run_argv(&[
            "tumult",
            "run",
            exp_arg,
            "--dry-run",
            "--journal-path",
            journal_arg,
            "--rollback-strategy",
            strategy,
            "--var",
            "target=localhost",
        ])
        .await;

        assert!(outcome.is_ok(), "{strategy}: {outcome:?}");
        // A dry run executes nothing, so it has no evidence to record.
        assert!(!journal.exists(), "{strategy}: a dry run wrote a journal");
    }

    let err = run_argv(&[
        "tumult",
        "run",
        exp_arg,
        "--dry-run",
        "--rollback-strategy",
        "sometimes",
    ])
    .await
    .unwrap_err();
    assert!(err.to_string().contains("sometimes"), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_run_hands_the_recovery_window_flag_to_the_run() {
    let dir = TempDir::new().unwrap();
    let exp = write_experiment(dir.path());
    let _admin = as_admin_of(dir.path(), &exp);
    let exp_arg = exp.to_str().unwrap();
    let dry_run = |window: &'static str| {
        [
            "tumult",
            "run",
            exp_arg,
            "--dry-run",
            "--var",
            "target=localhost",
            "--recovery-window",
            window,
        ]
    };

    let outcome = run_argv(&dry_run("60")).await;
    assert!(outcome.is_ok(), "{outcome:?}");

    // The run checks the window of the flag: above an hour is refused.
    let err = run_argv(&dry_run("4000")).await.unwrap_err();
    assert!(format!("{err:#}").contains("3600"), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_run_executes_and_prints_json_journal() {
    let mut env = EnvGuard::lock();
    let dir = TempDir::new().unwrap();
    use_temp_store(&mut env, dir.path());
    env.remove("TUMULT_CLICKHOUSE_URL")
        .remove("TUMULT_DAEMON_URL");
    let exp = write_experiment(dir.path());
    admin_allows(&mut env, dir.path(), &exp);
    let journal = dir.path().join("journal.toon");

    run_argv(&[
        "tumult",
        "run",
        exp.to_str().unwrap(),
        "--journal-path",
        journal.to_str().unwrap(),
        "--output-format",
        "json",
    ])
    .await
    .unwrap();

    // The journal exists and is a completed experiment record.
    let journal: tumult_core::types::Journal =
        toon_format::decode_default(&std::fs::read_to_string(&journal).unwrap()).unwrap();
    assert_eq!(
        journal.status,
        tumult_core::types::ExperimentStatus::Completed
    );
}

// ── analyze / trend / report / export / compliance ───────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_analyze_summary_and_raw_query() {
    let dir = TempDir::new().unwrap();
    write_journal(dir.path(), "a-1");
    write_journal(dir.path(), "a-2");
    let dir_arg = dir.path().to_str().unwrap();

    run_argv(&["tumult", "analyze", dir_arg, "--last", "5"])
        .await
        .unwrap();

    run_argv(&[
        "tumult",
        "analyze",
        dir_arg,
        "--query",
        "SELECT status, count(*) FROM experiments GROUP BY status",
    ])
    .await
    .unwrap();

    let err = run_argv(&[
        "tumult",
        "analyze",
        dir_arg,
        "--query",
        "DROP TABLE experiments",
    ])
    .await
    .unwrap_err();
    assert!(
        err.to_string()
            .contains("only SELECT/WITH queries are allowed"),
        "{err}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_trend_ok_and_unknown_metric_errors() {
    let dir = TempDir::new().unwrap();
    write_journal(dir.path(), "t-1");
    let dir_arg = dir.path().to_str().unwrap();

    run_argv(&["tumult", "trend", dir_arg, "--metric", "duration_ms"])
        .await
        .unwrap();

    let err = run_argv(&["tumult", "trend", dir_arg, "--metric", "nonsense"])
        .await
        .unwrap_err();
    assert!(err.to_string().contains("unknown metric"), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_report_writes_html() {
    let dir = TempDir::new().unwrap();
    let journal = write_journal(dir.path(), "r-1");
    let out = dir.path().join("report.html");

    run_argv(&[
        "tumult",
        "report",
        journal.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
    ])
    .await
    .unwrap();

    let html = std::fs::read_to_string(&out).unwrap();
    assert!(html.contains("<title>Tumult report: "), "{html}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_export_json_and_csv_into_cwd() {
    let _env = EnvGuard::lock();
    let dir = TempDir::new().unwrap();
    let journal = write_journal(dir.path(), "exp");
    let _cwd = CwdGuard::enter(dir.path());

    run_argv(&[
        "tumult",
        "export",
        journal.to_str().unwrap(),
        "--format",
        "json",
    ])
    .await
    .unwrap();
    // JSON export round-trips back into the same journal.
    let json: tumult_core::types::Journal =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("exp.json")).unwrap())
            .unwrap();
    assert_eq!(json, test_journal("exp"));

    run_argv(&[
        "tumult",
        "export",
        journal.to_str().unwrap(),
        "--format",
        "csv",
    ])
    .await
    .unwrap();
    let csv = std::fs::read_to_string(dir.path().join("exp.csv")).unwrap();
    assert!(csv.contains("exp"), "{csv}");
}

// ── store / import ───────────────────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_store_lifecycle() {
    let mut env = EnvGuard::lock();
    let dir = TempDir::new().unwrap();
    let db = use_temp_store(&mut env, dir.path());

    // Missing store: stats/path report absence, backup errors.
    run_argv(&["tumult", "store", "stats"]).await.unwrap();
    run_argv(&["tumult", "store", "path"]).await.unwrap();
    let backup = dir.path().join("backup");
    let err = run_argv(&[
        "tumult",
        "store",
        "backup",
        "--output",
        backup.to_str().unwrap(),
    ])
    .await
    .unwrap_err();
    assert!(err.to_string().contains("there are no runs yet. "), "{err}");

    // Populated store: stats, path, backup, purge all succeed.
    populate_store(&db, &["s-1", "s-2"]);
    run_argv(&["tumult", "store", "stats"]).await.unwrap();
    run_argv(&["tumult", "store", "path"]).await.unwrap();
    run_argv(&[
        "tumult",
        "store",
        "backup",
        "--output",
        backup.to_str().unwrap(),
    ])
    .await
    .unwrap();
    assert!(backup.join("store.duckdb").exists());
    assert!(backup.join("manifest.json").exists());

    // The fixture journals are dated months in the past, so a 30-day purge
    // removes them all.
    run_argv(&["tumult", "store", "purge", "--older-than-days", "30"])
        .await
        .unwrap();
    {
        let store = tumult_lake::AnalyticsStore::open_read_only(&db).unwrap();
        assert_eq!(store.experiment_count().unwrap(), 0);
    }

    // A complete backup restores to a fresh path, leaving the old store intact.
    let restored = dir.path().join("restored.duckdb");
    run_argv(&[
        "tumult",
        "store",
        "restore",
        "--input",
        backup.to_str().unwrap(),
        "--output",
        restored.to_str().unwrap(),
    ])
    .await
    .unwrap();

    let store = tumult_lake::AnalyticsStore::open_read_only(&db).unwrap();
    assert_eq!(store.experiment_count().unwrap(), 0);
    let store = tumult_lake::AnalyticsStore::open_read_only(&restored).unwrap();
    assert_eq!(store.experiment_count().unwrap(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_store_migrate_requires_clickhouse_url() {
    let mut env = EnvGuard::lock();
    env.remove("TUMULT_CLICKHOUSE_URL");

    let err = run_argv(&["tumult", "store", "migrate"]).await.unwrap_err();
    assert!(
        err.to_string().contains("TUMULT_CLICKHOUSE_URL not set"),
        "{err}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_store_import_legacy_without_sources_errors() {
    let mut env = EnvGuard::lock();
    let dir = TempDir::new().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    env.remove("TUMULT_ANALYTICS_PATH")
        .remove("KRONIKA_DB")
        .set("HOME", &home);

    let err = run_argv(&["tumult", "store", "import-legacy"])
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no legacy stores found"), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_import_rejects_incomplete_backup() {
    let dir = TempDir::new().unwrap();
    let err = run_argv(&["tumult", "import", dir.path().to_str().unwrap()])
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("experiments.parquet not found"),
        "{err}"
    );
}

// ── agentic ──────────────────────────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_agentic_deterministic_paths() {
    let mut env = EnvGuard::lock();
    let dir = TempDir::new().unwrap();
    let db = use_temp_store(&mut env, dir.path());

    run_argv(&["tumult", "agentic", "list-packs"])
        .await
        .unwrap();

    let smoke_journal = dir.path().join("smoke.json");
    run_argv(&[
        "tumult",
        "agentic",
        "smoke",
        "--journal",
        smoke_journal.to_str().unwrap(),
    ])
    .await
    .unwrap();
    assert!(smoke_journal.exists());

    let run_journal = dir.path().join("run.json");
    run_argv(&[
        "tumult",
        "agentic",
        "run",
        "--scenario",
        "malformed-json-recovery",
        "--journal",
        run_journal.to_str().unwrap(),
    ])
    .await
    .unwrap();
    assert!(run_journal.exists());

    let trajectory_journal = dir.path().join("trajectory.json");
    run_argv(&[
        "tumult",
        "agentic",
        "trajectory",
        "--pack",
        "rag-grounding-failure",
        "--journal",
        trajectory_journal.to_str().unwrap(),
    ])
    .await
    .unwrap();
    assert!(trajectory_journal.exists());

    let fixture_path = dir.path().join("fixture.json");
    let fixture = tumult_agentic::replay::complete_replay_fixture();
    std::fs::write(
        &fixture_path,
        serde_json::to_string_pretty(&fixture).unwrap(),
    )
    .unwrap();
    let replay_journal = dir.path().join("replay.json");
    run_argv(&[
        "tumult",
        "agentic",
        "replay",
        "--fixture",
        fixture_path.to_str().unwrap(),
        "--journal",
        replay_journal.to_str().unwrap(),
    ])
    .await
    .unwrap();

    // The deterministic runs were ingested into the store (runs sharing a
    // scenario dedupe on the natural key, so only a lower bound is stable;
    // the lib tests pin the exact ingest semantics).
    let store = tumult_lake::AnalyticsStore::open_read_only(&db).unwrap();
    let rows = store.query("SELECT count(*) FROM agentic_runs").unwrap();
    let count: i64 = rows[0][0].parse().unwrap();
    assert!(count >= 1, "agentic runs must be ingested, got {count}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_agentic_live_paths_validate_scenario_names() {
    let err = run_argv(&[
        "tumult",
        "agentic",
        "proxy",
        "--listen",
        "127.0.0.1:0",
        "--upstream",
        "http://upstream.invalid",
        "--scenario",
        "no-such-pack",
    ])
    .await
    .unwrap_err();
    assert!(err.to_string().contains("unknown scenario pack"), "{err}");

    let err = run_argv(&[
        "tumult",
        "agentic",
        "run-live",
        "--prompt",
        "say hi",
        "--scenario",
        "no-such-pack",
    ])
    .await
    .unwrap_err();
    assert!(err.to_string().contains("unknown scenario pack"), "{err}");
}

// ── gameday ──────────────────────────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_gameday_create_run_analyze() {
    let mut env = EnvGuard::lock();
    let dir = TempDir::new().unwrap();
    // A GameDay run stores its runs, so it must write a temp lake.
    let db = use_temp_store(&mut env, dir.path());
    write_experiment(dir.path());
    admin_allows(&mut env, dir.path(), &dir.path().join("exp.toon"));
    let _cwd = CwdGuard::enter(dir.path());

    // Create scaffolds <name>.gameday.toon in the working directory.
    run_argv(&[
        "tumult",
        "gameday",
        "create",
        "dispatch-gd",
        "--experiments",
        "exp.toon",
    ])
    .await
    .unwrap();
    let gameday = dir.path().join("dispatch-gd.gameday.toon");
    assert!(gameday.exists());

    // Run executes the experiment and writes <name>.journal.toon.
    run_argv(&["tumult", "gameday", "run", gameday.to_str().unwrap()])
        .await
        .unwrap();
    let journal = gameday.with_extension("journal.toon");
    assert!(journal.exists());
    assert!(db.exists(), "the run went to the temp lake");

    // Analyze renders the completed journal.
    run_argv(&["tumult", "gameday", "analyze", gameday.to_str().unwrap()])
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_gameday_create_rejects_traversal_name() {
    let err = run_argv(&["tumult", "gameday", "create", "../escape"])
        .await
        .unwrap_err();
    assert!(err.to_string().contains("invalid gameday name"), "{err}");
}

// ── chaosgraph / topology / autopilot (error boundaries) ─────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_chaosgraph_query_missing_store_errors() {
    let missing = Path::new("/nonexistent/dispatch-test.duckdb");
    let err = run_argv(&[
        "tumult",
        "chaosgraph",
        "query",
        "--kind",
        "experiment",
        "--store",
        missing.to_str().unwrap(),
    ])
    .await
    .unwrap_err();
    assert!(err.to_string().contains("store not found"), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_topology_import_missing_file_errors() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("lake.duckdb");
    populate_store(&db, &["topo-1"]);
    let err = run_argv(&[
        "tumult",
        "topology",
        "import",
        dir.path().join("missing.toml").to_str().unwrap(),
        "--store",
        db.to_str().unwrap(),
    ])
    .await
    .unwrap_err();
    // The missing topology file surfaces as a clean NotFound error.
    assert!(
        err.to_string().contains("cannot read topology file"),
        "{err}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dispatch_autopilot_status_missing_store_errors() {
    let missing = Path::new("/nonexistent/dispatch-test.duckdb");
    let err = run_argv(&[
        "tumult",
        "autopilot",
        "status",
        "--store",
        missing.to_str().unwrap(),
    ])
    .await
    .unwrap_err();
    assert!(err.to_string().contains("store not found"), "{err}");
}

#[test]
fn printing_a_missing_journal_as_json_is_an_error_not_silence() {
    let dir = TempDir::new().unwrap();
    let missing = dir.path().join("journal.toon");

    let err = crate::print_journal_json(&missing).unwrap_err();
    assert!(format!("{err:#}").contains("journal.toon"), "{err:#}");
}

#[test]
fn printing_an_undecodable_journal_as_json_is_an_error_not_silence() {
    let dir = TempDir::new().unwrap();
    let corrupt = dir.path().join("journal.toon");
    std::fs::write(&corrupt, "{{{{ not a journal").unwrap();

    let err = crate::print_journal_json(&corrupt).unwrap_err();
    assert!(format!("{err:#}").contains("journal.toon"), "{err:#}");
}

/// The output of an SLO check that did not pass says so already: a
/// terminal gets no second line for it, and the exit code is its own.
#[test]
fn an_slo_check_that_did_not_pass_is_shown_by_its_output_and_exits_with_its_code() {
    let missed: anyhow::Error = tumult_cli::commands::SloCheckFailed {
        slo_id: "orders-availability".into(),
        reason: "the run missed the target",
        code: 4,
    }
    .into();
    let unreadable = anyhow::anyhow!("cannot read the SLO file slo.yaml");

    assert!(crate::already_shown(&missed));
    assert!(!crate::already_shown(&unreadable));
    assert_eq!(tumult_cli::commands::exit_code_of(&missed), Some(4));
}

/// The summary of a run that did not complete, and of a game day that did
/// not pass, says so already: a terminal gets no second line for either.
#[test]
fn a_run_that_did_not_complete_and_a_game_day_that_did_not_pass_are_shown_by_their_summary() {
    let deviated: anyhow::Error =
        tumult_cli::commands::NotCompleted(tumult_core::types::ExperimentStatus::Deviated).into();
    let stopped: anyhow::Error = tumult_cli::commands::NotPassed(
        "failed, stopped at experiment 2 (b.toon): the load did not start".into(),
    )
    .into();

    assert!(crate::already_shown(&deviated));
    assert!(crate::already_shown(&stopped));
}
