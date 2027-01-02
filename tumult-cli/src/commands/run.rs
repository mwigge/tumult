use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use tumult_core::controls::{ControlHandler, ControlRegistry, LifecycleEvent, ProviderControl};
use tumult_core::engine::{
    build_config_env, build_secret_env, fill_in, flatten_secrets, resolve_config, resolve_secrets,
};
use tumult_core::execution::RollbackStrategy;
use tumult_core::journal::{encode_journal, ExistingJournal, JournalError, JournalOutput};
use tumult_core::runner::{run_experiment, RunConfig};
use tumult_core::slo::{check_named, note_advice_at_start, SloDefinition};
use tumult_core::tool_policy::PackageRecord;
use tumult_core::types::{Experiment, ExperimentStatus, Journal, RecoveryConfig};

use tumult_exec::ProviderExecutor;

use tumult_otel::logging::{err, sanitize_url};

use super::events::{self, EnvKey};
use super::LoadOverride;
use super::{check_experiment, print_dry_run, read_experiment};

/// The error of a run that wrote its journal and did not complete.
#[derive(Debug, thiserror::Error)]
#[error("experiment finished with status: {0:?}")]
pub struct NotCompleted(pub ExperimentStatus);

/// The error of a run, or of a game day, that may have left a process of a
/// step, so its fault may still be active.
#[derive(Debug, thiserror::Error)]
#[error("a fault may still be active: {0}")]
pub struct LeftBehind(pub String);

/// Say on stderr what the run of `journal` left; the error to return.
pub(super) fn left_behind(journal: &Journal) -> Option<LeftBehind> {
    let left = tumult_core::runner::left_of(&journal.rollback_results)?;
    let left = LeftBehind(left.to_string());
    crate::errln!("error: {}: {left}", journal.experiment_title);
    Some(left)
}

/// The error of a run, or of a game day, that was meant to be stored and
/// was not. Its journal was written all the same.
#[derive(Debug, thiserror::Error)]
#[error("the {what} was not stored: {reason}. Its journal is at {}", .journal.display())]
pub struct NotStored {
    /// What was not stored: `run` or `GameDay`.
    what: &'static str,
    /// Why no store took it, with the causes.
    reason: String,
    /// Where its journal is.
    journal: PathBuf,
}

/// Say on stderr that the `what` of the journal at `journal_path` was not
/// stored, for `error`, and log it; the error to return.
pub(super) fn not_stored(
    what: &'static str,
    error: &anyhow::Error,
    journal_path: &Path,
) -> NotStored {
    events::auto_ingest_failed(error);
    let not_stored = NotStored {
        what,
        reason: err(error).to_string(),
        journal: journal_path.to_path_buf(),
    };
    crate::errln!("{not_stored}");
    not_stored
}

/// What `tumult run` of `experiment_path` can do about a journal that is
/// already there: the two command lines.
fn run_ways_out(experiment_path: &Path) -> String {
    let run = format!("tumult run {}", experiment_path.display());
    format!(
        "To replace it: {run} --force\nTo keep it: {run} --journal-path runs/<name>.journal.toon"
    )
}

/// The error of a journal that could not be reserved or published. One
/// that is already there says `ways_out`, the options of the command.
pub(super) fn existing_journal_error(error: JournalError, ways_out: &str) -> anyhow::Error {
    let JournalError::Exists(path) = &error else {
        return error.into();
    };
    anyhow::anyhow!(
        "'{}' holds the result of an earlier run, and Tumult does not write over it.\n{ways_out}",
        path.display()
    )
}

// ── Run command ───────────────────────────────────────────────

/// # Errors
///
/// Returns an error if the experiment cannot be read, parsed, validated,
/// executed, or the journal cannot be written.
#[allow(clippy::too_many_arguments)]
#[must_use = "callers must handle experiment run errors"]
pub async fn cmd_run<S: ::std::hash::BuildHasher>(
    experiment_path: &Path,
    journal_path: &Path,
    force: bool,
    dry_run: bool,
    rollback_strategy: RollbackStrategy,
    auto_ingest: bool,
    vars: std::collections::HashMap<String, String, S>,
    load_override: Option<tumult_core::types::LoadConfig>,
) -> Result<()> {
    cmd_run_with_baseline_mode(
        experiment_path,
        journal_path,
        force,
        dry_run,
        rollback_strategy,
        auto_ingest,
        vars,
        load_override.map_or(LoadOverride::Keep, LoadOverride::Replace),
        tumult_core::runner::BaselineMode::Full,
        None,
        None,
        &[],
    )
    .await
}

/// Runs an experiment with an explicitly enforced measurement mode.
/// `target_version` declares the version of the target the run measures,
/// over one the file declares. `recovery_window_s` is how many seconds the
/// run watches for recovery, over the `recovery.window_s` of the file.
/// `slo_files` hold the SLOs the objectives may name.
///
/// # Errors
/// Returns an error when validation, measurement, execution or journal
/// writing fails, and when an SLO file cannot be read or an objective names
/// an SLO that none of `slo_files` holds.
#[allow(clippy::too_many_arguments)]
pub async fn cmd_run_with_baseline_mode<S: ::std::hash::BuildHasher>(
    experiment_path: &Path,
    journal_path: &Path,
    force: bool,
    dry_run: bool,
    rollback_strategy: RollbackStrategy,
    auto_ingest: bool,
    vars: std::collections::HashMap<String, String, S>,
    load_override: LoadOverride,
    baseline_mode: tumult_core::runner::BaselineMode,
    target_version: Option<&str>,
    recovery_window_s: Option<f64>,
    slo_files: &[PathBuf],
) -> Result<()> {
    let mut experiment = read_experiment(experiment_path)?;

    super::target_version::declare(&mut experiment, target_version)?;
    // Apply load override from CLI flags, or use experiment's load config.
    // Before validation, so the load that is checked is the one that runs.
    match load_override {
        LoadOverride::Keep => {}
        LoadOverride::Remove => experiment.load = None,
        LoadOverride::Replace(load) => experiment.load = Some(load),
    }
    // The window of --recovery-window replaces the one of the file. Before
    // validation, so the window that is checked is the one the run watches.
    if let Some(window_s) = recovery_window_s {
        experiment
            .recovery
            .get_or_insert_with(RecoveryConfig::default)
            .window_s = window_s;
    }
    // Every check of `tumult validate`, with its words, before any step.
    let policy = super::tool_policy()?;
    check_experiment(&experiment, &vars, &policy)?;

    // Resolve configuration and secrets: the resolved values feed both
    // template substitution (${config.*} / ${secrets.*}) and the subprocess
    // env injection below. A missing env var or secret file is fatal here,
    // before anything executes.
    let config = resolve_config(&experiment.configuration)?;
    let secrets = resolve_secrets(&experiment.secrets)?;
    let secrets_flat = flatten_secrets(&secrets);

    let written = experiment.clone();

    // Apply template substitution when any placeholder source exists: --var
    // values plus the ${config.<name>} / ${secrets.<group>.<key>} namespaces.
    // $${...} escapes to a literal ${...} for shell-style text.
    // The user of the CLI owns its values: an error keeps its full text.
    let experiment = fill_in(experiment, &vars, &config, &secrets_flat)
        .map_err(|error| anyhow::anyhow!(error.with_values()))
        .with_context(|| "failed to apply template variables to experiment")?;
    // The values filled in must hold as well.
    validate_filled_in(&experiment)?;
    // The tool policy judges the plan as it runs: every step, the rollbacks
    // among them, before the first one. A missing program refuses it too.
    let admin = super::clear_to_start(&experiment, &policy)?;
    // Each SLO an objective names must be in a file of --slo.
    let slos = read_slo_files(slo_files)?;
    check_slos_named(&experiment, &slos)?;
    notice_unnamed_slos(&slos, std::slice::from_ref(&experiment));

    if dry_run {
        print_dry_run(&experiment, &admin);
        for line in tumult_exec::check::packages_to_install(&experiment, &policy) {
            crate::outln!("Programs: {line}");
        }
        return Ok(());
    }

    // One writer per lake: a run whose journal would go into a lake that
    // has a writer stops here, before it reserves a journal or touches the
    // target. So does one whose journal the daemon would not take.
    let stores = auto_ingest && baseline_mode != tumult_core::runner::BaselineMode::Only;
    refuse_what_can_not_be_stored(stores).await?;

    // A journal holds the evidence of exactly one run: the rule of the core
    // refuses one that is already there unless --force was given. Reserved
    // before anything runs, so a doomed run executes no fault; a dry run
    // writes no journal and reserves none.
    make_the_journal_folder(journal_path)?;
    let output = JournalOutput::prepare(journal_path, ExistingJournal::replace_if(force))
        .map_err(|error| existing_journal_error(error, &run_ways_out(experiment_path)))?;

    // Build the TUMULT_CONFIG_* / TUMULT_SECRET_* environment injected into
    // process and script provider subprocesses. Keys that cannot form valid
    // env var names are skipped with a warning — the warnings name keys
    // only, never values: these maps carry resolved secrets, and journals,
    // logs, and analytics must never see a secret value.
    let (config_env, skipped_config) = build_config_env(&config);
    let (secret_env, skipped_secrets) = build_secret_env(&secrets_flat);
    events::env_keys_skipped(EnvKey::Config, &skipped_config);
    events::env_keys_skipped(EnvKey::Secret, &skipped_secrets);
    let mut injected_env = config_env;
    injected_env.extend(secret_env);

    let executor = ProviderExecutor::new(policy.clone(), injected_env);
    let executor_arc: std::sync::Arc<dyn tumult_core::runner::ActivityExecutor> =
        std::sync::Arc::new(executor);

    // Wire experiment-declared controls into the registry so they actually
    // execute at lifecycle events (an empty registry would silently drop
    // them). Declared controls share the run's provider executor.
    let mut controls = ControlRegistry::new();
    for control in &experiment.controls {
        controls.register(Box::new(ProviderControl::new(
            control.clone(),
            executor_arc.clone(),
        )));
    }
    if has_steady_state_probes(&experiment) {
        controls.register(Box::new(RecoveryWatch {
            window_s: experiment.recovery.unwrap_or_default().window_s,
        }));
    }
    let controls_arc = std::sync::Arc::new(controls);

    // Spawn a task that cancels the experiment if SIGINT (Ctrl-C) is received.
    let cancel_token = tokio_util::sync::CancellationToken::new();
    let cancel_token_for_signal = cancel_token.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::warn!(
                name: "cli.run.cancelled",
                { signal = "SIGINT" },
                "cancelling experiment"
            );
            cancel_token_for_signal.cancel();
        }
    });

    // The version that served the run is asked of the daemon, or of the
    // local store the run reports to; a run nobody observes says so. The
    // first run makes the store, and is observed by it.
    let version_resolver = super::target_version::resolver(auto_ingest);
    let observed =
        version_resolver.is_some() || super::target_version::reports_to_a_store(auto_ingest);
    if let Some(notice) = super::target_version::unobserved_notice(&experiment, observed) {
        crate::errln!("{notice}");
    }
    let run_config = RunConfig {
        experiment_id: None,
        version_resolver,
        baseline_mode,
        rollback_strategy,
        cancellation_token: Some(cancel_token),
        parent_context: None,
        // The runner runs a declared load with the adapter of its tool.
        load_executor: None,
        slos,
        tool_policy: policy,
        asked_environment: None,
    };

    // The band of each SLO the run names, read before its first step from
    // the daemon of TUMULT_DAEMON_URL, else from the lake: the journal says
    // why the test ran then. In freeze it warns; a run you start is never
    // held.
    let advice = super::slo::advice_at_start(&experiment).await;

    crate::outln!("Running experiment: {}", experiment.title);
    if baseline_mode == tumult_core::runner::BaselineMode::Full {
        say_that_a_baseline_comes(&experiment);
    }

    // The user of the CLI owns the values: a refusal names the steps as
    // the filled plan does.
    let mut journal = run_experiment(&experiment, &executor_arc, &controls_arc, &run_config)
        .map_err(|error| {
            // A run that ends here has no journal to name them.
            if let Some(named) = PackageRecord::all_in_words(&executor_arc.installed()) {
                crate::errln!("Installed for this run: {named}");
            }
            match &error {
                tumult_core::runner::RunnerError::ToolPolicy(refusal) => {
                    anyhow::anyhow!(refusal.named_in(&experiment))
                }
                _ => error.into(),
            }
        })?;
    note_advice_at_start(&mut journal.slo_impacts, &advice);

    let encoded = encode_journal(&journal)?;
    output
        .write(&encoded)
        .map_err(|error| existing_journal_error(error, &run_ways_out(experiment_path)))?;

    crate::outln!("Status: {:?}", journal.status);
    say_what_the_baseline_found(&journal);
    if let Some(measured) = &journal.target_version {
        crate::outln!(
            "Target version: {} ({})",
            measured.version,
            measured.version_source
        );
    }
    crate::outln!("Duration: {}ms", journal.duration_ms);
    crate::outln!("Method steps: {} executed", journal.method_results.len());
    let rollbacks = journal
        .rollback_results
        .iter()
        .filter(|result| result.name != tumult_core::runner::LEFT_BEHIND)
        .count();
    if rollbacks > 0 {
        crate::outln!("Rollbacks: {rollbacks} executed");
    }
    crate::out!("{}", super::summary::of_run(&journal));
    crate::outln!("Journal written to: {}", journal_path.display());
    crate::outln!(
        "Journal SHA-256: {}",
        super::report::journal_sha256(encoded.as_bytes())
    );

    let left = left_behind(&journal);

    // Auto-ingest into persistent analytics store. A run that was meant to
    // be stored and was not fails once its status is checked.
    let not_stored = if stores {
        store_the_run(&journal, &experiment, journal_path).await
    } else {
        None
    };

    crate::out!("{}", super::why::of_run(&written, &journal, journal_path));
    outcome(journal.status, left, not_stored)
}

/// The result of the command for a run that ended with `status`, so its
/// exit code: a run that did not complete fails, and so does one that left
/// something behind or was not stored.
fn outcome(
    status: ExperimentStatus,
    left: Option<LeftBehind>,
    not_stored: Option<NotStored>,
) -> Result<()> {
    if status != ExperimentStatus::Completed {
        return Err(NotCompleted(status).into());
    }
    if let Some(left) = left {
        return Err(left.into());
    }
    not_stored.map_or(Ok(()), |not_stored| Err(not_stored.into()))
}

/// Checks the experiment again with its placeholders filled in. The first
/// check logged its warnings, such as `recovery.window.shorter_than_rto`;
/// this one keeps them to itself, so each warning is said once. The user
/// of the CLI owns the values, so the error keeps its full text.
pub(super) fn validate_filled_in(experiment: &Experiment) -> Result<()> {
    tracing::subscriber::with_default(tracing::subscriber::NoSubscriber::default(), || {
        tumult_core::engine::validate_filled(experiment)
    })
    .map_err(|error| anyhow::anyhow!(error.with_values()))
}

/// Reads the SLO files `paths` of `--slo`.
pub(super) fn read_slo_files(paths: &[PathBuf]) -> Result<Vec<SloDefinition>> {
    let mut slos = Vec::with_capacity(paths.len());
    for path in paths {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read the SLO file {}", path.display()))?;
        let slo = SloDefinition::from_yaml(&text)
            .map_err(|e| anyhow::anyhow!("{} is not valid: {e}", path.display()))?;
        slos.push(slo);
    }
    Ok(slos)
}

/// Checks that each SLO an objective of `experiment` names is one of
/// `slos`, before any step runs.
pub(super) fn check_slos_named(experiment: &Experiment, slos: &[SloDefinition]) -> Result<()> {
    check_named(&experiment.nfr, slos)
        .map_err(|unknown| anyhow::anyhow!("{unknown}: give its file with --slo"))
}

/// Says on stderr which SLO of `--slo` no objective of `experiments` names:
/// the journal says nothing about such an SLO.
pub(super) fn notice_unnamed_slos(slos: &[SloDefinition], experiments: &[Experiment]) {
    for slo in slos {
        let named = experiments
            .iter()
            .flat_map(|experiment| &experiment.nfr)
            .any(|objective| objective.slo.as_deref() == Some(slo.id()));
        if !named {
            crate::errln!(
                "notice: no objective names the SLO {} of --slo, so the journal says nothing \
                 about it",
                slo.id()
            );
        }
    }
}

/// Makes the folder of the journal and every folder above it that is not
/// there: `--journal-path runs/2026/a.journal.toon` names where the journal
/// goes, as `mkdir -p` would.
fn make_the_journal_folder(journal_path: &Path) -> Result<()> {
    let Some(folder) = journal_path.parent() else {
        return Ok(());
    };
    std::fs::create_dir_all(folder).with_context(|| {
        format!(
            "failed to make the folder {} of the journal",
            folder.display()
        )
    })
}

/// Whether a run of `experiment` watches its steady-state probes for
/// recovery after the method.
fn has_steady_state_probes(experiment: &Experiment) -> bool {
    experiment
        .steady_state_hypothesis
        .as_ref()
        .is_some_and(|hypothesis| !hypothesis.probes.is_empty())
}

/// Says on stderr that the run waits before its fault, and for how long.
fn say_that_a_baseline_comes(experiment: &Experiment) {
    let Some(block) = &experiment.baseline else {
        return;
    };
    if !has_steady_state_probes(experiment) {
        return;
    }
    crate::errln!(
        "Measuring what is normal for {} s before the fault. --baseline-mode skip leaves it out",
        block.warmup_s.unwrap_or(0.0) + block.duration_s
    );
}

/// Says on stderr why the target did not look normal before the fault.
fn say_what_the_baseline_found(journal: &Journal) {
    let Some(measured) = &journal.baseline_result else {
        return;
    };
    for why in &measured.anomalies {
        crate::errln!("The target did not look normal before the fault: {why}");
    }
    if measured.anomaly_detected {
        crate::errln!(
            "So this run may say little about the fault. Look at the target, then run it again"
        );
    }
}

/// Says on stderr when the method has ended and the run starts to watch
/// for recovery, and for how long at most. The watch is silent otherwise:
/// a target that does not come back holds the run for the whole window.
struct RecoveryWatch {
    window_s: f64,
}

impl ControlHandler for RecoveryWatch {
    fn name(&self) -> &'static str {
        "recovery-watch"
    }

    fn on_event(&self, event: &LifecycleEvent) {
        if *event != LifecycleEvent::AfterMethod {
            return;
        }
        crate::errln!("Watching for recovery for at most {} s", self.window_s);
    }
}

/// Stores the journal of the run and says where it went. A run that was
/// not stored is said in one line on stderr, and returned.
pub(super) async fn store_the_run(
    journal: &Journal,
    experiment: &Experiment,
    journal_path: &Path,
) -> Option<NotStored> {
    let error = match auto_ingest_journal(journal, experiment).await {
        Ok((true, via)) => {
            crate::outln!(
                "Ingested into persistent analytics store{}",
                via.map_or_else(String::new, |url| format!(
                    " via daemon ({})",
                    sanitize_url(&url)
                ))
            );
            return None;
        }
        Ok((false, _)) => {
            crate::outln!("Already in analytics store (duplicate)");
            return None;
        }
        Err(error) => error,
    };
    Some(not_stored("run", &error, journal_path))
}

/// Env var pointing the CLI at a running tumultd: when set, auto-ingest
/// POSTs the journal to the daemon's `/api/import/journal` so the write
/// rides the daemon's single-writer channel instead of racing its
/// `DuckDB` lock.
pub(super) const DAEMON_URL_ENV: &str = "TUMULT_DAEMON_URL";

/// Env var with the daemon API token (`kro_...`): when set, the journal
/// POST sends `Authorization: Bearer <token>`. Unset means no header
/// (loopback dev daemon).
pub(super) const DAEMON_TOKEN_ENV: &str = "TUMULT_DAEMON_TOKEN";

/// What a run beside a lake with a writer can do instead.
const LAKE_IN_USE_WAYS_OUT: &str = "the run did not start, because a running tumultd holds the \
     store. Give the run to it with two settings: TUMULT_DAEMON_URL, its address, such as \
     http://127.0.0.1:4318, and TUMULT_DAEMON_TOKEN, the token of a user with the role operator, \
     which an admin makes on the page Users of Krönika. Or run it and store nothing with \
     --no-ingest";

/// Fail when a run that `stores` its journal could not be stored: another
/// process writes the lake, or the daemon that `TUMULT_DAEMON_URL` names
/// would not take the journal from whoever `TUMULT_DAEMON_TOKEN` names.
/// Every command that stores runs the way `tumult run` does asks this
/// before its first step.
pub(super) async fn refuse_what_can_not_be_stored(stores: bool) -> Result<()> {
    refuse_a_held_lake(stores)?;
    if !stores || tumult_clickhouse::ClickHouseConfig::is_configured() {
        return Ok(());
    }
    let Ok(base) = std::env::var(DAEMON_URL_ENV) else {
        return Ok(());
    };
    super::daemon_client::refuse_who_may_not_import(&base).await
}

/// Fail when a run that `stores` its journal would store it into a lake
/// that another process writes.
fn refuse_a_held_lake(stores: bool) -> Result<()> {
    if !stores || !ingests_into_the_lake() {
        return Ok(());
    }
    refuse_a_lake_in_use()
}

/// Whether the auto-ingest writes the lake file itself: no `ClickHouse`
/// and no daemon to send the journal to.
fn ingests_into_the_lake() -> bool {
    !tumult_clickhouse::ClickHouseConfig::is_configured() && std::env::var(DAEMON_URL_ENV).is_err()
}

/// Fail when another process holds the writer lock of the lake the run
/// would ingest into: tumultd, or another tumult. An MCP run makes the
/// same check.
fn refuse_a_lake_in_use() -> Result<()> {
    // Without a path, the ingest reports the error when it opens the lake.
    let Ok(db_path) = tumult_lake::AnalyticsStore::default_path() else {
        return Ok(());
    };
    tumult_lake::LakeLock::check(&db_path)
        .map_err(|in_use| anyhow::Error::new(in_use).context(LAKE_IN_USE_WAYS_OUT))
}

/// Why a daemon import attempt did not succeed.
pub(super) enum DaemonPostError {
    /// No HTTP response at all (connect refused, timeout): the journal
    /// never reached the daemon, so a direct store write cannot double-write.
    Unreachable(String),
    /// The daemon answered but did not ingest: honored as final — retrying
    /// directly could double-write if the daemon persisted despite the
    /// error response.
    Rejected(String),
    /// The journal was not sent: the CA file cannot be used, or TLS
    /// failed, such as for a daemon certificate the client does not trust.
    /// A daemon may well be there, so this is final as well: the store is
    /// not written in its place.
    NotSent(String),
}

/// Returns `(ingested, daemon_url)`: `daemon_url` is `Some` when the journal
/// went through the daemon (used for the user-facing confirmation line).
async fn auto_ingest_journal(
    journal: &Journal,
    experiment: &Experiment,
) -> Result<(bool, Option<String>)> {
    use tumult_lake::AnalyticsBackend;

    // Dual-mode: ClickHouse if configured (deprecated, a later release removes it),
    // DuckDB otherwise
    if tumult_clickhouse::ClickHouseConfig::is_configured() {
        events::clickhouse_deprecated();
        let config = tumult_clickhouse::ClickHouseConfig::from_env();
        let store = tumult_clickhouse::ClickHouseStore::connect(&config)
            .await
            .context("failed to connect to ClickHouse analytics backend")?;
        let ingested = store.ingest_journal(journal)?;
        return Ok((ingested, None));
    }

    // Daemon-first: a running tumultd holds the store's single-writer lock,
    // so a direct open would fail. Fall back to the direct write ONLY when
    // the daemon never answered (no HTTP response at all).
    if let Ok(base) = std::env::var(DAEMON_URL_ENV) {
        match post_journal_to_daemon(&base, journal, experiment).await {
            Ok(ingested) => return Ok((ingested, Some(base))),
            Err(DaemonPostError::Unreachable(reason)) => {
                events::daemon_unreachable(&base, &reason);
                let ingested = ingest_into_the_lake(journal, experiment).with_context(|| {
                    format!(
                        "no daemon answered at {}, and the store did not take the journal",
                        sanitize_url(&base)
                    )
                })?;
                return Ok((ingested, None));
            }
            Err(DaemonPostError::Rejected(reason)) => {
                bail!("daemon rejected journal import: {reason}");
            }
            Err(DaemonPostError::NotSent(reason)) => {
                bail!(
                    "the journal was not sent to the daemon at {}: {reason}",
                    sanitize_url(&base)
                );
            }
        }
    }

    // Default: DuckDB embedded
    Ok((ingest_into_the_lake(journal, experiment)?, None))
}

/// Writes the journal into the lake file itself; whether it was new there.
fn ingest_into_the_lake(journal: &Journal, experiment: &Experiment) -> Result<bool> {
    let db_path = tumult_lake::AnalyticsStore::default_path()
        .context("failed to resolve analytics store path")?;
    let store = tumult_lake::AnalyticsStore::open_for_one_write(&db_path)
        .with_context(|| format!("failed to open analytics store: {}", db_path.display()))?;
    let ingested = store.ingest_journal_with_experiment(journal, Some(experiment))?;

    emit_store_metrics(&db_path, &store);

    Ok(ingested)
}

/// POST `{journal, experiment}` to `{base}/api/import/journal`. The daemon
/// dedups on `experiment_id`; the response's `ingested` flag says whether
/// this call wrote anything.
async fn post_journal_to_daemon(
    base: &str,
    journal: &Journal,
    experiment: &Experiment,
) -> std::result::Result<bool, DaemonPostError> {
    let payload = serde_json::json!({"journal": journal, "experiment": experiment});
    let body = post_to_daemon(base, "/api/import/journal", &payload).await?;
    Ok(body
        .get("ingested")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false))
}

/// POST `payload` to `{base}{path}`, with the token of
/// `TUMULT_DAEMON_TOKEN`; the JSON body of the answer of a daemon that took
/// it.
pub(super) async fn post_to_daemon(
    base: &str,
    path: &str,
    payload: &serde_json::Value,
) -> std::result::Result<serde_json::Value, DaemonPostError> {
    // A CA file that cannot be used stops the request before it is sent.
    let client = super::daemon_client::client(std::time::Duration::from_secs(3))
        .map_err(|e| DaemonPostError::NotSent(format!("{e:#}")))?;
    let url = format!("{}{path}", base.trim_end_matches('/'));
    let mut request = client.post(&url).json(payload);
    if let Ok(token) = std::env::var(DAEMON_TOKEN_ENV) {
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
    }
    let resp = request.send().await.map_err(send_failed)?;
    let status = resp.status();
    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| DaemonPostError::Rejected(format!("HTTP {status}, unreadable body: {e}")))?;
    if !status.is_success() {
        let msg = body
            .get("error")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown error");
        return Err(DaemonPostError::Rejected(format!("HTTP {status}: {msg}")));
    }
    Ok(body)
}

/// The transport failure behind a request that got no answer, with its
/// cause chain and without the request URL: `TUMULT_DAEMON_URL` may carry
/// credentials, and the caller reports the (sanitised) URL separately. A
/// refused daemon certificate also says what to do. A failure in TLS is
/// not a daemon that is down: the journal was not sent to a daemon that is
/// there.
fn send_failed(error: reqwest::Error) -> DaemonPostError {
    let in_tls = super::daemon_client::failed_in_tls(&error);
    let reason = super::daemon_client::transport_error(error);
    if in_tls {
        return DaemonPostError::NotSent(reason);
    }
    DaemonPostError::Unreachable(reason)
}

fn emit_store_metrics(db_path: &Path, store: &tumult_lake::AnalyticsStore) {
    let size_bytes = std::fs::metadata(db_path).map(|m| m.len()).ok();
    if let Ok(stats) = store.stats() {
        tumult_lake::telemetry::record_store_gauges(
            stats.experiment_count,
            stats.activity_count,
            size_bytes,
        );
    }

    // Disk usage percentage via df (Unix only)
    #[cfg(unix)]
    if let Some(parent) = db_path.parent() {
        if let Ok(output) = std::process::Command::new("df")
            .arg("-k")
            .arg(parent)
            .output()
        {
            if let Ok(stdout) = String::from_utf8(output.stdout) {
                if let Some(line) = stdout.lines().nth(1) {
                    let fields: Vec<&str> = line.split_whitespace().collect();
                    if fields.len() >= 5 {
                        if let Ok(pct) = fields[4].trim_end_matches('%').parse::<u64>() {
                            let meter = opentelemetry::global::meter("tumult-analytics");
                            let gauge = meter.u64_gauge("tumult.store.disk_usage_pct").build();
                            gauge.record(
                                pct,
                                &[opentelemetry::KeyValue::new(
                                    "tumult.store.path",
                                    db_path.display().to_string(),
                                )],
                            );
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_test_utils::EnvGuard;

    // Env vars are process-global; serialize every test that touches them on
    // the shared lock so command-handler tests in sibling modules cannot
    // observe this test's overrides.
    fn test_journal(id: &str) -> Journal {
        Journal {
            target_version: None,
            target: None,
            experiment_title: format!("Test {id}"),
            experiment_id: id.into(),
            status: ExperimentStatus::Completed,
            started_at_ns: 1_774_980_000_000_000_000,
            ended_at_ns: 1_774_980_300_000_000_000,
            duration_ms: 300_000,
            steady_state_before: None,
            steady_state_after: None,
            method_results: vec![],
            rollback_results: vec![],
            rollback_failures: 0,
            kind: tumult_core::types::TestKind::default(),
            objectives: None,
            probe_samples: vec![],
            halt: None,
            blast_radius: None,
            estimate: None,
            baseline_result: None,
            during_result: None,
            post_result: None,
            load_result: None,
            analysis: None,
            regulatory: None,
            slo_impacts: vec![],
            tool_policy: None,
            people: None,
            planned_outages: vec![],
            looks: None,
        }
    }

    /// A loopback "daemon" that closes every connection without answering.
    ///
    /// The port stays bound for as long as the stub lives, so nothing that
    /// would answer can take it: a port that merely happened to be free
    /// when it was picked gives no such guarantee.
    struct SilentDaemon {
        port: u16,
        accepting: tokio::task::JoinHandle<()>,
    }

    impl SilentDaemon {
        async fn start() -> Self {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let accepting = tokio::spawn(async move {
                while let Ok((connection, _peer)) = listener.accept().await {
                    drop(connection);
                }
            });
            Self { port, accepting }
        }
    }

    impl Drop for SilentDaemon {
        fn drop(&mut self) {
            self.accepting.abort();
        }
    }

    /// An unreachable daemon must fall back to the direct `DuckDB` write: a
    /// connection-level failure means the journal never left the process, so
    /// writing the store directly cannot double-write.
    // The guard covers the awaited ingest: the variables are read inside it.
    #[tokio::test]
    async fn unreachable_daemon_falls_back_to_direct_write() {
        let mut env = EnvGuard::lock();
        let tmp = tempfile::TempDir::new().unwrap();
        let db_path = tmp.path().join("lake.duckdb");
        // The connection is closed without an HTTP response.
        let daemon = SilentDaemon::start().await;
        env.set("TUMULT_LAKE_PATH", &db_path)
            .set(DAEMON_URL_ENV, format!("http://127.0.0.1:{}", daemon.port))
            .remove("TUMULT_CLICKHOUSE_URL");

        let journal = test_journal("fallback-e1");
        let experiment = Experiment::default();
        let (ingested, via) = auto_ingest_journal(&journal, &experiment).await.unwrap();
        assert!(ingested);
        assert_eq!(via, None, "unreachable daemon must not claim the ingest");

        let store = tumult_lake::AnalyticsStore::open_read_only(&db_path).unwrap();
        assert_eq!(store.experiment_count().unwrap(), 1);
    }

    #[tokio::test]
    async fn an_unreachable_daemon_is_reported_without_its_url_credentials() {
        // The daemon never answers; the URL carries userinfo the way a
        // misconfigured TUMULT_DAEMON_URL can.
        let daemon = SilentDaemon::start().await;
        let base = &format!(
            "http://operator:hunter2-daemon-pw@127.0.0.1:{}",
            daemon.port
        );
        let journal = test_journal("unreachable-1");
        let experiment: Experiment = toon_format::decode_default(
            &std::fs::read_to_string(crate::commands::tests::helpers::write_valid_experiment(
                tempfile::TempDir::new().unwrap().path(),
            ))
            .unwrap(),
        )
        .unwrap();

        let Err(DaemonPostError::Unreachable(reason)) =
            post_journal_to_daemon(base, &journal, &experiment).await
        else {
            panic!("a daemon that never answers must be unreachable");
        };
        assert!(!reason.contains("hunter2-daemon-pw"), "{reason}");

        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::WARN, || {
            super::super::events::daemon_unreachable(base, &reason);
        });
        let event = &logs.named("cli.daemon.unreachable")[0];
        assert_eq!(event["level"], "WARN");
        assert_eq!(
            event["url.full"],
            format!("http://127.0.0.1:{}", daemon.port)
        );
        assert_eq!(event["error.message"], reason.as_str());
        assert!(!logs.raw.contains("hunter2-daemon-pw"), "{}", logs.raw);
    }

    /// The registry names a control in the log of a panic; the watch the
    /// CLI adds has a name of its own there.
    #[test]
    fn the_recovery_watch_has_a_name_of_its_own_among_the_controls() {
        let watch = RecoveryWatch { window_s: 30.0 };
        assert_eq!(watch.name(), "recovery-watch");
    }
}
