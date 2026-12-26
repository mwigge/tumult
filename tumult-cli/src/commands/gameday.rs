use anyhow::{bail, Context, Result};

use tumult_exec::ProviderExecutor;

use super::events::EnvKey;
use super::{ComplianceFramework, LoadToolArg};

// ── GameDay commands ────────────────────────────────────────

/// The error of a `GameDay` that did not pass: it stopped before its last
/// experiment, or its score is below the bar. Its summary already says so.
#[derive(Debug, thiserror::Error)]
#[error("game day {0}")]
pub struct NotPassed(pub String);

/// Creates a `.gameday.toon` file from experiment paths.
///
/// # Errors
///
/// Returns an error if the name is not a plain file-name component, the
/// load options make no load a game day file can hold, the file already
/// exists, or it cannot be written.
#[must_use = "callers must handle gameday creation errors"]
pub fn cmd_gameday_create(
    name: &str,
    experiments: &[std::path::PathBuf],
    load_tool: Option<LoadToolArg>,
    load_script: Option<&std::path::Path>,
    load_vus: Option<u32>,
    framework: Option<ComplianceFramework>,
) -> Result<()> {
    use tumult_core::types::{gameday_toon_template, GameDayTemplateSpec, LoadSpec, LoadTool};

    // The name becomes `{name}.gameday.toon` in the current directory — it
    // must be a plain file-name component, not a path (`../x` would escape
    // the working directory).
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.contains('\0')
    {
        bail!(
            "invalid gameday name {name:?}: must be a plain file name \
             (no path separators or '..')"
        );
    }

    let core_load_tool = match load_tool {
        Some(LoadToolArg::K6) => Some(LoadTool::K6),
        Some(LoadToolArg::Oha) => Some(LoadTool::Oha),
        Some(LoadToolArg::None) | None => None,
    };
    let load =
        LoadSpec::from_options(core_load_tool, load_script, load_vus).map_err(load_option_error)?;
    let framework_report_str = framework.map(|fw| fw.as_report_str());
    let content = gameday_toon_template(&GameDayTemplateSpec {
        name,
        experiments,
        load,
        framework_report_str,
    });

    let filename = format!("{name}.gameday.toon");
    // A game day file of the name is kept, as the MCP tool keeps it.
    if std::path::Path::new(&filename).exists() {
        bail!("'{filename}' is here already, and Tumult does not write over it. Move it away, or give the GameDay another name");
    }
    std::fs::write(&filename, &content).with_context(|| format!("failed to write {filename}"))?;

    crate::outln!("Created: {filename}");
    crate::outln!("Edit the file to add compliance_maps and regulatory requirements.");
    crate::outln!("Run with: tumult gameday run {filename}");
    Ok(())
}

/// The error of `--load`, `--load-script` and `--load-vus` that make no
/// load, in the names of the options.
fn load_option_error(error: tumult_core::types::LoadSpecError) -> anyhow::Error {
    use tumult_core::types::LoadSpecError;
    match error {
        LoadSpecError::ScriptMissing(tool) => anyhow::anyhow!(
            "--load {tool} needs --load-script: the k6 `.js` script, or the URL to hit for oha"
        ),
        LoadSpecError::ToolMissing => {
            anyhow::anyhow!("--load-script and --load-vus need --load k6 or --load oha")
        }
        LoadSpecError::NoAdapter(reason) => anyhow::anyhow!(reason),
    }
}

/// What `tumult gameday run` can do about a journal that is already there.
const GAMEDAY_WAYS_OUT: &str = "To replace it, add --force to the same command";

/// Runs a `GameDay` — executes all experiments under shared load. The
/// journal of an earlier run is replaced only when `force` is set. With
/// `auto_ingest`, each run of the day is stored as `tumult run` stores its
/// run. `slo_files` hold the SLOs the objectives of its experiments may
/// name, as `--slo` of `tumult run`.
///
/// # Errors
///
/// Returns an error if the `GameDay` file cannot be read, parsed, or experiments fail,
/// if an SLO file cannot be read or an objective names an SLO that none of
/// `slo_files` holds, before any experiment runs,
/// if the journal of an earlier run is there without `force`,
/// if the lake its runs would go into has another writer,
/// when the game day stopped before its last experiment or its score is below
/// [`ResilienceScore::SCORE_BAR`](tumult_core::types::ResilienceScore::SCORE_BAR),
/// and when a run that was meant to be stored was not.
#[allow(clippy::too_many_lines)] // GameDay orchestration spans load setup, multi-experiment execution, and scoring summary
#[must_use = "callers must handle gameday run errors"]
pub async fn cmd_gameday_run(
    gameday_path: &std::path::Path,
    force: bool,
    auto_ingest: bool,
    slo_files: &[std::path::PathBuf],
) -> Result<()> {
    use tumult_core::controls::{ControlRegistry, ProviderControl};
    use tumult_core::engine::{
        apply_template_vars, build_config_env, build_secret_env, flatten_secrets, parse_experiment,
        resolve_config, resolve_secrets,
    };
    use tumult_core::journal::{ExistingJournal, JournalOutput};
    use tumult_core::runner::{run_gameday_with_wiring, ExperimentWiring, RunConfig};
    use tumult_core::types::GameDay;

    let content = std::fs::read_to_string(gameday_path).map_err(|error| {
        anyhow::anyhow!(super::files::cannot_read(
            gameday_path,
            &error,
            super::files::NO_GAMEDAY
        ))
    })?;

    let gameday: GameDay =
        tumult_core::toon::read_plan(&content).with_context(|| "failed to parse gameday file")?;
    super::warn_of_an_old_form(
        gameday_path,
        tumult_core::toon::old_form::<GameDay>(&content),
    );
    tumult_core::engine::check_gameday(&gameday)
        .map_err(anyhow::Error::msg)
        .with_context(|| format!("invalid gameday: {}", gameday_path.display()))?;

    crate::outln!("GameDay: {}", gameday.title);
    crate::outln!("Experiments: {}", gameday.experiments.len());

    // Parse all experiment files. Each experiment gets the same
    // configuration/secrets semantics as `tumult run`: values resolve up
    // front (a missing env var or secret file is fatal before anything
    // executes), template substitution applies, and the resolved pairs are
    // injected into provider subprocesses as TUMULT_CONFIG_* / TUMULT_SECRET_*.
    let gameday_dir = gameday_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    let no_vars: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let policy = super::tool_policy()?;
    if let Some(missing) = tumult_exec::check::missing_program_of_the_day(&gameday, &policy) {
        bail!("refused gameday: {}: {missing}", gameday_path.display());
    }
    let slos = super::run::read_slo_files(slo_files)?;
    let mut experiments = Vec::with_capacity(gameday.experiments.len());
    let mut wirings = Vec::with_capacity(gameday.experiments.len());
    // The files of the day as they read, which the GameDays page keeps.
    let mut steps = Vec::with_capacity(gameday.experiments.len());
    for gd_exp in &gameday.experiments {
        let exp_path = if gd_exp.path.is_absolute() {
            gd_exp.path.clone()
        } else {
            gameday_dir.join(&gd_exp.path)
        };
        let exp_content = std::fs::read_to_string(&exp_path).map_err(|error| {
            anyhow::anyhow!(super::files::cannot_read(
                &exp_path,
                &error,
                "The GameDay file names it: correct the path there, or make the file"
            ))
        })?;
        let experiment = parse_experiment(&exp_content)
            .with_context(|| format!("failed to parse: {}", exp_path.display()))?;
        super::warn_of_an_old_form(
            &exp_path,
            tumult_core::toon::old_form::<tumult_core::types::Experiment>(&exp_content),
        );
        steps.push(tumult_lake::ImportStep {
            path: gd_exp.path.to_string_lossy().into_owned(),
            title: experiment.title.clone(),
            toon: exp_content,
        });
        // Every check of `tumult run`, before any experiment of the day runs.
        super::check_experiment(&experiment, &no_vars, &policy)
            .with_context(|| format!("invalid experiment: {}", exp_path.display()))?;

        let config = resolve_config(&experiment.configuration)
            .with_context(|| format!("failed to resolve configuration: {}", exp_path.display()))?;
        let secrets = resolve_secrets(&experiment.secrets)
            .with_context(|| format!("failed to resolve secrets: {}", exp_path.display()))?;
        let secrets_flat = flatten_secrets(&secrets);
        let experiment = if config.is_empty() && secrets_flat.is_empty() {
            experiment
        } else {
            apply_template_vars(&experiment, &no_vars, &config, &secrets_flat)
                .map_err(|error| anyhow::anyhow!(error.with_values()))
                .with_context(|| {
                    format!("failed to apply template variables: {}", exp_path.display())
                })?
        };
        super::run::validate_filled_in(&experiment)
            .with_context(|| format!("invalid experiment: {}", exp_path.display()))?;
        // The tool policy judges each plan as it runs, and each program is
        // looked for, before the first experiment of the day.
        super::clear_to_start(&experiment, &policy)
            .with_context(|| format!("refused experiment: {}", exp_path.display()))?;
        // Each SLO an objective names must be in a file of --slo.
        super::run::check_slos_named(&experiment, &slos)
            .with_context(|| format!("invalid experiment: {}", exp_path.display()))?;

        // Per-experiment wiring: an executor carrying this experiment's
        // injected env, and a registry of its declared controls. The warning
        // names keys only, never values — the maps carry resolved secrets.
        let (config_env, skipped_config) = build_config_env(&config);
        let (secret_env, skipped_secrets) = build_secret_env(&secrets_flat);
        super::events::env_keys_skipped(EnvKey::Config, &skipped_config);
        super::events::env_keys_skipped(EnvKey::Secret, &skipped_secrets);
        let mut injected_env = config_env;
        injected_env.extend(secret_env);

        let executor: std::sync::Arc<dyn tumult_core::runner::ActivityExecutor> =
            std::sync::Arc::new(ProviderExecutor::new(policy.clone(), injected_env));
        let mut controls = ControlRegistry::new();
        for control in &experiment.controls {
            controls.register(Box::new(ProviderControl::new(
                control.clone(),
                executor.clone(),
            )));
        }
        wirings.push(ExperimentWiring {
            executor,
            controls: std::sync::Arc::new(controls),
        });
        experiments.push(experiment);
    }
    super::run::notice_unnamed_slos(&slos, &experiments);

    // Spawn a task that cancels the gameday if SIGINT (Ctrl-C) is received.
    let cancel_token = tokio_util::sync::CancellationToken::new();
    let cancel_token_for_signal = cancel_token.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::warn!(
                name: "cli.gameday.cancelled",
                { signal = "SIGINT" },
                "cancelling gameday"
            );
            cancel_token_for_signal.cancel();
        }
    });

    let config = RunConfig {
        experiment_id: None,
        version_resolver: None,
        baseline_mode: tumult_core::runner::BaselineMode::default(),
        rollback_strategy: tumult_core::execution::RollbackStrategy::OnDeviation,
        cancellation_token: Some(cancel_token),
        parent_context: None,
        // The runner runs a declared load with the adapter of its tool.
        load_executor: None,
        slos,
        tool_policy: policy,
        asked_environment: None,
    };

    // One writer per lake, as for `tumult run`: a day whose runs would go
    // into a lake that has a writer stops here, before its first fault.
    super::run::refuse_what_can_not_be_stored(auto_ingest).await?;

    // The journal is reserved before the first experiment runs, at the
    // path `gameday analyze` reads: the rule of the core refuses one that
    // is already there unless --force was given, and a path that cannot
    // take a journal fails before any fault.
    let journal_path = gameday_path.with_extension("journal.toon");
    let journal_output = JournalOutput::prepare(&journal_path, ExistingJournal::replace_if(force))
        .map_err(|error| super::run::existing_journal_error(error, GAMEDAY_WAYS_OUT))?;

    // The band of each SLO a run of the day names, read before the first
    // step as `tumult run` reads it: the journal of each run says why the
    // test ran then. In freeze it warns; a day you start is never held.
    let mut advice = Vec::with_capacity(experiments.len());
    for experiment in &experiments {
        advice.push(super::slo::advice_at_start(experiment).await);
    }
    crate::outln!("Running...\n");

    let mut journal = run_gameday_with_wiring(
        &gameday,
        &experiments,
        &|index, _| wirings[index].clone(),
        &config,
    )?;
    for (run, advice) in journal.experiment_journals.iter_mut().zip(&advice) {
        tumult_core::slo::note_advice_at_start(&mut run.slo_impacts, advice);
    }

    // Print summary
    crate::outln!("GameDay: {}", journal.title);
    crate::outln!("Status:  {}", status_line(&journal));
    crate::outln!("Duration: {:.1}s\n", journal.duration_s);

    for (i, ej) in journal.experiment_journals.iter().enumerate() {
        let icon = if ej.status == tumult_core::types::ExperimentStatus::Completed {
            "PASS"
        } else {
            "FAIL"
        };
        crate::outln!(
            "  #{} [{}] {} ({}ms)",
            i + 1,
            icon,
            ej.experiment_title,
            ej.duration_ms
        );
    }
    let mut left = None;
    for run in &journal.experiment_journals {
        left = left.or(super::run::left_behind(run));
    }
    let ran = journal.experiment_journals.len();
    for (i, skipped) in gameday.experiments.iter().enumerate().skip(ran) {
        crate::outln!("  #{} [SKIP] {}", i + 1, skipped.path.display());
    }

    crate::outln!("\nGameDay score: {:.2}", journal.resilience_score.overall);
    crate::outln!(
        "  Pass rate:        {}",
        journal.resilience_score.pass_rate_text()
    );
    crate::outln!(
        "  Recovery:         {}",
        journal.resilience_score.recovery_text()
    );
    crate::outln!(
        "  Load impact:      {}",
        journal.resilience_score.load_text()
    );
    crate::outln!(
        "  Compliance:       {:.2}",
        journal.resilience_score.compliance_coverage
    );

    if let Some(ref lr) = journal.load_result {
        crate::out!("\n{}", super::summary::load(lr));
    }

    // Publish the gameday journal at the reserved path.
    let toon =
        tumult_core::toon::write(&journal).with_context(|| "failed to encode gameday journal")?;
    journal_output
        .write(&toon)
        .map_err(|error| super::run::existing_journal_error(error, GAMEDAY_WAYS_OUT))?;
    crate::outln!("\nJournal: {}", journal_path.display());

    // Each run of the day is stored as `tumult run` stores its run, then the
    // day itself, so that the GameDays page shows it. A run or a day that
    // was meant to be stored and was not fails the day once its score is
    // checked.
    let not_stored = if auto_ingest {
        let day = tumult_lake::GameDayImport {
            gameday: &gameday,
            toon: &content,
            steps: &steps,
            campaign: &tumult_lake::CampaignRecord::of(&journal),
            actor: None,
        };
        match store_the_runs(&journal, &experiments, &journal_path).await {
            Some(not_stored) => Some(not_stored),
            None => store_the_day(&day, &journal_path).await,
        }
    } else {
        None
    };

    // Exit with non-zero if the game day stopped early or did not reach
    // its score
    if !journal.passed() {
        return Err(NotPassed(journal.status_text()).into());
    }
    if let Some(left) = left {
        return Err(left.into());
    }
    if let Some(not_stored) = not_stored {
        return Err(not_stored.into());
    }

    Ok(())
}

/// The status of a game day that has just run: where and why it stopped,
/// or how many of its runs completed, with its score against the bar.
fn status_line(journal: &tumult_core::types::GameDayJournal) -> String {
    if journal.stopped.is_some() {
        return journal.status_text();
    }
    let completed = journal
        .experiment_journals
        .iter()
        .filter(|j| j.status == tumult_core::types::ExperimentStatus::Completed)
        .count();
    format!(
        "{completed}/{} PASS ({})",
        journal.experiment_journals.len(),
        journal.status_text()
    )
}

/// Stores each run of `journal` with its definition, the experiment at the
/// same place in `experiments`, as `tumult run` stores its run. Each run
/// that was not stored is said on stderr; the first one is returned.
async fn store_the_runs(
    journal: &tumult_core::types::GameDayJournal,
    experiments: &[tumult_core::types::Experiment],
    journal_path: &std::path::Path,
) -> Option<super::NotStored> {
    let mut first = None;
    for (run, experiment) in journal.experiment_journals.iter().zip(experiments) {
        let not_stored = super::run::store_the_run(run, experiment, journal_path).await;
        first = first.or(not_stored);
    }
    first
}

/// Where `tumult gameday run` sends a game day to a daemon.
const IMPORT_GAMEDAY: &str = "/api/import/gameday";

/// Stores the game day `day` after its runs, where they went, and says so:
/// Krönika then lists it with its score, as a campaign. With `ClickHouse`
/// its runs are not in the lake, and the day is not stored. A day that was
/// not stored is said on stderr, and returned.
async fn store_the_day(
    day: &tumult_lake::GameDayImport<'_>,
    journal_path: &std::path::Path,
) -> Option<super::NotStored> {
    if tumult_clickhouse::ClickHouseConfig::is_configured() {
        return None;
    }
    match import_the_day(day).await {
        Ok((true, via)) => {
            crate::outln!(
                "GameDay stored in persistent analytics store{}",
                via.map_or_else(String::new, |url| format!(
                    " via daemon ({})",
                    tumult_otel::logging::sanitize_url(&url)
                ))
            );
            None
        }
        Ok((false, _)) => {
            crate::outln!("GameDay already in analytics store (duplicate)");
            None
        }
        Err(error) => Some(super::run::not_stored("GameDay", &error, journal_path)),
    }
}

/// Sends the game day `day` to the daemon that `TUMULT_DAEMON_URL` names,
/// or writes it into the lake when none is named or none answers, as the
/// runs of the day went. Whether it was new, and the URL of the daemon that
/// took it.
async fn import_the_day(day: &tumult_lake::GameDayImport<'_>) -> Result<(bool, Option<String>)> {
    use super::run::DaemonPostError;
    use tumult_otel::logging::sanitize_url;

    let Ok(base) = std::env::var(super::run::DAEMON_URL_ENV) else {
        return import_into_the_lake(day).map(|imported| (imported, None));
    };
    let experiments: serde_json::Map<String, serde_json::Value> = day
        .steps
        .iter()
        .map(|step| (step.path.clone(), step.toon.clone().into()))
        .collect();
    let payload = serde_json::json!({
        "toon": day.toon,
        "experiments": experiments,
        "campaign": day.campaign,
    });
    match super::run::post_to_daemon(&base, IMPORT_GAMEDAY, &payload).await {
        Ok(answer) => Ok((answer["imported"].as_bool().unwrap_or(false), Some(base))),
        Err(DaemonPostError::Unreachable(reason)) => {
            super::events::daemon_unreachable(&base, &reason);
            let imported = import_into_the_lake(day).with_context(|| {
                format!(
                    "no daemon answered at {}, and the store did not take the GameDay",
                    sanitize_url(&base)
                )
            })?;
            Ok((imported, None))
        }
        Err(DaemonPostError::Rejected(reason)) => bail!("daemon rejected GameDay import: {reason}"),
        Err(DaemonPostError::NotSent(reason)) => bail!(
            "the GameDay was not sent to the daemon at {}: {reason}",
            sanitize_url(&base)
        ),
    }
}

/// Writes the game day `day` into the lake file itself; whether it was new
/// there.
fn import_into_the_lake(day: &tumult_lake::GameDayImport<'_>) -> Result<bool> {
    let db_path = tumult_lake::AnalyticsStore::default_path()
        .context("failed to resolve analytics store path")?;
    let (_, writer) = tumult_lake::Store::open_to_write(&db_path, tumult_lake::Hold::OneWrite)
        .with_context(|| format!("failed to open analytics store: {}", db_path.display()))?;
    Ok(writer.import_gameday(day)?.imported)
}

/// The journal of a `GameDay`: `path` itself when it names a journal
/// (`x.gameday.journal.toon`), the journal next to the `GameDay` file
/// otherwise.
fn journal_of(path: &std::path::Path) -> std::path::PathBuf {
    let names_a_journal = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".journal.toon"));
    if names_a_journal {
        return path.to_path_buf();
    }
    path.with_extension("journal.toon")
}

/// Analyzes a completed `GameDay` journal.
///
/// # Errors
///
/// Returns an error if the journal cannot be read or parsed.
#[must_use = "callers must handle gameday analysis errors"]
pub fn cmd_gameday_analyze(gameday_path: &std::path::Path) -> Result<()> {
    use tumult_core::types::GameDayJournal;

    let journal_path = journal_of(gameday_path);
    let content = std::fs::read_to_string(&journal_path).map_err(|error| {
        anyhow::anyhow!(super::files::cannot_read(
            &journal_path,
            &error,
            super::files::NO_JOURNAL
        ))
    })?;

    let journal: GameDayJournal =
        tumult_core::toon::read(&content).with_context(|| "failed to parse gameday journal")?;

    crate::outln!("GameDay: {}", journal.title);
    // A journal written before 3.0.9 also holds a verdict word. The score
    // says the same, so the word is not shown.
    crate::outln!(
        "Status:  {} ({:.1}s)\n",
        journal.status_text(),
        journal.duration_s
    );

    for (i, ej) in journal.experiment_journals.iter().enumerate() {
        let icon = if ej.status == tumult_core::types::ExperimentStatus::Completed {
            "PASS"
        } else {
            "FAIL"
        };
        crate::outln!(
            "  #{} [{}] {} ({}ms)",
            i + 1,
            icon,
            ej.experiment_title,
            ej.duration_ms
        );
    }

    crate::outln!("\nGameDay score: {:.2}", journal.resilience_score.overall);
    crate::outln!(
        "  Pass rate:    {}  Recovery: {}  Load: {}  Compliance: {:.2}",
        journal.resilience_score.pass_rate_text(),
        journal.resilience_score.recovery_text(),
        journal.resilience_score.load_text(),
        journal.resilience_score.compliance_coverage
    );
    crate::outln!("  Status: {}", journal.status_text());

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gameday_create_rejects_path_traversal_names() {
        for bad in ["../escape", "sub/dir", "..", "a\\b", ""] {
            let result = cmd_gameday_create(bad, &[], None, None, None, None);
            assert!(result.is_err(), "{bad:?} must be rejected");
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("invalid gameday name"),
                "{bad:?}"
            );
        }
    }

    /// A game day that maps an experiment to a DORA id the registry does
    /// not know is refused before any experiment is read or run.
    #[tokio::test]
    async fn gameday_run_refuses_an_unknown_dora_id_before_anything_runs() {
        let dir = tempfile::TempDir::new().unwrap();
        let gameday_path = dir.path().join("ids.gameday.toon");
        std::fs::write(
            &gameday_path,
            "title: ids\n\nregulatory:\n  frameworks[1]: DORA\n  requirements[0]:\n\n\
             experiments[1]:\n  - path: missing.toon\n    compliance_maps[1]: Art. 99\n",
        )
        .unwrap();
        let err = cmd_gameday_run(&gameday_path, false, false, &[])
            .await
            .unwrap_err();
        let message = format!("{err:#}");
        assert!(
            message.contains(
                "experiment missing.toon: compliance_maps: 'Art. 99' is not a requirement id \
                 of the DORA registry; did you mean 'dora.art9'?"
            ),
            "{message}"
        );
        assert!(!gameday_path.with_extension("journal.toon").exists());
    }

    /// End-to-end proof for the gameday config/secrets/controls wiring:
    /// each experiment's resolved configuration is injected into provider
    /// subprocesses as `TUMULT_CONFIG_*`, and its declared controls fire at
    /// lifecycle events (previously the gameday path injected nothing and
    /// built an empty registry).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn gameday_run_injects_config_env_and_fires_declared_controls() {
        const CFG_ENV_VAR: &str = "TEST_TUMULT_GAMEDAY_CFG";
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set(CFG_ENV_VAR, "gameday-wired");

        let dir = tempfile::TempDir::new().unwrap();
        let events_file = dir.path().join("control-events.txt");
        let exp_path = dir.path().join("exp.toon");
        let experiment = format!(
            r#"title: gameday wiring experiment

tags[1]: test

configuration:
  marker:
    type: env
    key: {CFG_ENV_VAR}

controls[1]:
  - name: event-recorder
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "echo \"$TUMULT_CONTROL_EVENT\" >> {}"
      timeout_s: 5.0

method[1]:
  - name: read-injected-env
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "echo \"cfg=$TUMULT_CONFIG_MARKER\""
      timeout_s: 5.0
"#,
            events_file.display()
        );
        std::fs::write(&exp_path, experiment).unwrap();

        let gameday_path = dir.path().join("wiring.gameday.toon");
        std::fs::write(
            &gameday_path,
            "title: wiring gameday\ndescription: test gameday\n\ntags[1]: test\n\nexperiments[1]:\n  - path: exp.toon\n    compliance_maps[0]:\n\nscoring:\n  pass_threshold: 0.75\n  mttr_target_s: 30.0\n  recovery_required: true\n",
        )
        .unwrap();

        crate::commands::tests::helpers::admin_allows(&mut env, dir.path(), &gameday_path);

        cmd_gameday_run(&gameday_path, false, false, &[])
            .await
            .unwrap();

        // The resolved config reached the method subprocess as TUMULT_CONFIG_*.
        let journal = std::fs::read_to_string(gameday_path.with_extension("journal.toon")).unwrap();
        assert!(
            journal.contains("cfg=gameday-wired"),
            "TUMULT_CONFIG_* env injection missing from gameday journal: {journal}"
        );

        // The declared control fired at lifecycle events.
        let events = std::fs::read_to_string(&events_file).unwrap();
        for expected in ["before_experiment", "before_method", "after_experiment"] {
            assert!(
                events.contains(expected),
                "declared control did not fire on {expected}; events file: {events}"
            );
        }
    }
}
