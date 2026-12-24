//! `GameDay` tools: create, run, analyze, and list multi-experiment
//! `GameDay` sessions.

use std::fmt::Write as _;
use std::path::Path;

use tumult_core::types::{GameDay, GameDayJournal, LoadConfig, LoadTool};

use crate::error::ToolError;
use crate::tools::listing::extract_title;
use crate::tools::run_store::RunStore;
use crate::tools::{safe_resolve_path, StructuredReport};

/// Parameters for [`gameday_create`].
pub struct GameDayCreateRequest<'a> {
    /// Where the `.gameday.toon` file is written (already
    /// resolved/contained by the caller).
    pub output_path: &'a Path,
    /// `GameDay` title.
    pub name: &'a str,
    /// Experiment `.toon` paths referenced by the campaign.
    pub experiments: &'a [String],
    /// Load tool: `k6`, `oha`, or `none`/absent for no load.
    pub load_tool: Option<&'a str>,
    /// Load script path recorded in the load config; for `oha`, the URL to
    /// hit.
    pub load_script: Option<&'a str>,
    /// Virtual users for the load test.
    pub load_vus: Option<u32>,
    /// Compliance framework CLI name (e.g. `dora`), if mapped.
    pub framework: Option<&'a str>,
}

/// Create a `.gameday.toon` campaign file (mirrors `gameday create`,
/// sharing the template via `tumult_core::types::gameday_toon_template`).
///
/// # Errors
///
/// Returns a [`ToolError`] if the load tool or framework is invalid, the
/// load options make no load a game day file can hold, a name or a path
/// holds a line break, the file already exists, or it cannot be written.
pub fn gameday_create(request: &GameDayCreateRequest<'_>) -> Result<StructuredReport, ToolError> {
    use tumult_core::types::{gameday_toon_template, GameDayTemplateSpec, LoadSpec};

    check_one_line("name", request.name)?;
    for experiment in request.experiments {
        check_one_line("experiments", experiment)?;
    }
    check_one_line("load_script", request.load_script.unwrap_or_default())?;

    let load_tool = match request.load_tool {
        None | Some("none") => None,
        Some("k6") => Some(LoadTool::K6),
        Some("oha") => Some(LoadTool::Oha),
        // Known, but refused below with the reason of the runner.
        Some("jmeter") => Some(LoadTool::Jmeter),
        Some(other) => {
            return Err(ToolError::InvalidInput(format!(
                "unknown load_tool '{other}'; valid values: k6, oha, none"
            )))
        }
    };
    let load = LoadSpec::from_options(
        load_tool,
        request.load_script.map(Path::new),
        request.load_vus,
    )
    .map_err(load_option_error)?;
    let framework_report_str = request
        .framework
        .map(tumult_core::compliance::ComplianceFramework::parse)
        .transpose()
        .map_err(ToolError::InvalidInput)?
        .map(tumult_core::compliance::ComplianceFramework::as_report_str);

    if request.output_path.exists() {
        return Err(ToolError::AlreadyExists(format!(
            "{} already exists",
            request.output_path.display()
        )));
    }

    let experiments: Vec<std::path::PathBuf> = request
        .experiments
        .iter()
        .map(std::path::PathBuf::from)
        .collect();
    let content = gameday_toon_template(&GameDayTemplateSpec {
        name: request.name,
        experiments: &experiments,
        load,
        framework_report_str,
    });
    std::fs::write(request.output_path, &content)?;

    let path_str = request.output_path.display().to_string();
    let mut structured = serde_json::Map::new();
    structured.insert("path".into(), serde_json::json!(path_str));
    structured.insert(
        "experiments".into(),
        serde_json::json!(request.experiments.len()),
    );

    let mut text = String::new();
    writeln!(text, "Created: {path_str}").ok();
    writeln!(
        text,
        "Edit the file to add compliance_maps and regulatory requirements."
    )
    .ok();
    writeln!(text, "Run with the tumult_gameday_run tool.").ok();

    Ok(StructuredReport { text, structured })
}

/// Refuse a line break, and any other control character, in `text`. A game
/// day file has one field a line, so a break in a name starts a field that
/// the caller did not name.
fn check_one_line(argument: &str, text: &str) -> Result<(), ToolError> {
    if text.chars().any(char::is_control) {
        return Err(ToolError::InvalidInput(format!(
            "{argument} holds a line break or another control character: {text:?}"
        )));
    }
    Ok(())
}

/// The error of `load_tool`, `load_script` and `load_vus` that make no
/// load, in the names of the arguments.
fn load_option_error(error: tumult_core::types::LoadSpecError) -> ToolError {
    use tumult_core::types::LoadSpecError;
    let message = match error {
        LoadSpecError::ScriptMissing(_) => "load_script is required when load_tool is set (the \
                                            gameday load config cannot be parsed without a \
                                            script path)"
            .to_string(),
        LoadSpecError::ToolMissing => "load_script and load_vus need a load_tool: k6 or oha".into(),
        LoadSpecError::NoAdapter(reason) => reason,
    };
    ToolError::InvalidInput(message)
}

/// What `tumult_gameday_run` can do about the journal of an earlier run.
const GAMEDAY_WAYS_OUT: &str = "pass force: true to replace it";

/// `load` with its script as the load tool may open it. A k6 script of
/// `workspace` gets its full path. Another one stays as given: the tool
/// policy judges every k6 script, and takes a bundled one or one of a
/// folder the operator lists. For oha the script is the address to hit, and
/// it must be one: oha takes options and files in that place too.
fn checked_load(load: LoadConfig, workspace: &Path) -> Result<LoadConfig, ToolError> {
    let named = load.script.display().to_string();
    if load.tool != LoadTool::Oha {
        let script = safe_resolve_path(workspace, &load.script)
            .ok()
            .filter(|path| path.is_file())
            .unwrap_or_else(|| load.script.clone());
        return Ok(LoadConfig { script, ..load });
    }
    if !named.starts_with("http://") && !named.starts_with("https://") {
        return Err(ToolError::InvalidInput(format!(
            "load script {named}: oha needs an http or https address"
        )));
    }
    Ok(load)
}

/// Runs a `GameDay` — all experiments under shared load. Each experiment
/// that the file names must be in `workspace`, links included, and the tool
/// policy judges its load script. The journal of an earlier run is replaced only when `force` is
/// set. `slo_paths` are the
/// SLO files the objectives of its experiments may name. With
/// `TUMULT_DAEMON_URL` set, each run of the day goes to that daemon, as
/// `tumult gameday run` stores each of its runs, and the report says how
/// each went.
///
/// The journal of each run keeps the band each SLO it names had when the
/// day started (`advice_at_start`), from the daemon when one is set, and
/// else from the lake at `store_path`. An SLO without advice is logged.
///
/// # Errors
///
/// Returns a [`ToolError`] if the `GameDay` cannot be read, parsed,
/// or any experiment fails to execute, if its plan or a requirement it names
/// is not valid, if it names a file outside `workspace`, if an SLO file
/// cannot be read or an objective names an SLO that none of `slo_paths` holds, and
/// [`ToolError::AlreadyExists`] for the journal of an earlier run without
/// `force`, before any experiment runs. `tool_policy`, as the caller took
/// it, judges every experiment of the day before any of them runs: a
/// refused step refuses the day.
#[allow(clippy::too_many_lines)] // GameDay orchestration spans load setup, multi-experiment execution, and result aggregation
pub fn gameday_run(
    workspace: &Path,
    gameday_path: &str,
    force: bool,
    slo_paths: &[String],
    store_path: &Path,
    tool_policy: &tumult_exec::TakenPolicy,
) -> Result<String, ToolError> {
    use tumult_core::controls::{ControlRegistry, ProviderControl};
    use tumult_core::engine::{apply_template_vars, flatten_secrets, parse_experiment};
    use tumult_core::journal::{ExistingJournal, JournalOutput};
    use tumult_core::runner::{run_gameday_with_wiring, ExperimentWiring, RunConfig};

    let path = Path::new(gameday_path);
    let content = super::experiment::read_text(path)?;
    // What to write now in a file that a later release will not read.
    let mut old_forms: Vec<String> = tumult_core::toon::old_form::<GameDay>(&content)
        .map(|said| format!("Warning: the GameDay file is in {said}"))
        .into_iter()
        .collect();

    let mut gameday: GameDay = tumult_core::toon::read_plan(&content)
        .map_err(|e| ToolError::Parse(format!("failed to parse gameday: {e}")))?;
    tumult_core::engine::check_gameday(&gameday)
        .map_err(|e| ToolError::Validation(format!("invalid gameday {}: {e}", path.display())))?;
    gameday.load = gameday
        .load
        .map(|load| checked_load(load, workspace))
        .transpose()?;

    let gameday_dir = path.parent().unwrap_or(Path::new("."));
    let slos = super::experiment::read_slos(slo_paths)?;

    // Each experiment gets the same configuration/secrets semantics as
    // `tumult run`: values resolve up front (fatal on a missing env var or
    // secret file), template substitution applies, resolved pairs inject
    // into subprocesses as TUMULT_CONFIG_* / TUMULT_SECRET_*, and declared
    // controls are registered so they fire at lifecycle events.
    let no_vars = std::collections::HashMap::new();
    let mut experiments = Vec::new();
    let mut wirings = Vec::new();
    for gd_exp in &gameday.experiments {
        let exp_path =
            safe_resolve_path(workspace, gameday_dir.join(&gd_exp.path)).map_err(|e| {
                ToolError::InvalidInput(format!("experiment {}: {e}", gd_exp.path.display()))
            })?;
        let exp_content = super::experiment::read_text(&exp_path)?;
        old_forms.extend(
            tumult_core::toon::old_form::<tumult_core::types::Experiment>(&exp_content)
                .map(|said| format!("Warning: {} is in {said}", gd_exp.path.display())),
        );
        let experiment = parse_experiment(&exp_content).map_err(|e| {
            ToolError::Parse(format!("failed to parse {}: {e}", exp_path.display()))
        })?;
        let written = experiment.clone();
        // Every check of `tumult run`, before any experiment of the day runs.
        super::experiment::check_before_run(&experiment, &no_vars, tool_policy).map_err(|e| {
            ToolError::Validation(format!("invalid experiment {}: {e}", exp_path.display()))
        })?;

        let what = format!(" for {}", exp_path.display());
        let sources = super::experiment::read_host(&experiment, &no_vars, tool_policy, &what)
            .map_err(|said| {
                if said.starts_with(super::experiment::NOT_RESOLVED) {
                    return ToolError::Validation(said);
                }
                ToolError::Validation(format!("refused experiment {}: {said}", exp_path.display()))
            })?;
        let config = sources.config;
        let secrets_flat = flatten_secrets(&sources.secrets);
        let experiment = if config.is_empty() && secrets_flat.is_empty() {
            experiment
        } else {
            apply_template_vars(&experiment, &no_vars, &config, &secrets_flat).map_err(|e| {
                ToolError::Validation(format!(
                    "failed to apply template variables for {}: {e}",
                    exp_path.display()
                ))
            })?
        };
        // Every check of the filled plan, before any experiment of the day
        // runs: in fixed words and the names of the experiment as written.
        super::experiment::check_filled(&experiment, &written, &slos, tool_policy).map_err(
            |filled| {
                let (how, said) = match filled {
                    super::experiment::Filled::Invalid(said) => ("invalid", said),
                    super::experiment::Filled::Refused(said) => ("refused", said),
                };
                ToolError::Validation(format!("{how} experiment {}: {said}", exp_path.display()))
            },
        )?;

        // A step of a service gets a value of the server only where its own
        // argument or env value names the placeholder: no variable is added.
        let injected_env = std::collections::HashMap::new();

        let executor: std::sync::Arc<dyn tumult_core::runner::ActivityExecutor> =
            std::sync::Arc::new(crate::handler::ProcessExecutor::new(
                tool_policy,
                injected_env,
            ));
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

    // The runner runs a declared load with the adapter of its tool, as for
    // `tumult gameday run`.
    let tool_policy = tool_policy
        .clone()
        .map_err(|reason| ToolError::Validation(format!("the run is refused: {reason}")))?;
    // The shared load starts with the first experiment: its program is
    // looked for before that, as those of the steps are.
    if let Some(missing) = tumult_exec::check::missing_program_of_the_day(&gameday, &tool_policy) {
        return Err(ToolError::Validation(format!(
            "refused gameday {}: {missing}",
            path.display()
        )));
    }
    let config = RunConfig {
        slos,
        ..RunConfig::new(tool_policy)
    };

    // The journal of an earlier run is kept unless `force` is set, and the
    // refusal comes before any experiment runs.
    let journal_path = path.with_extension("journal.toon");
    if force {
        super::experiment::check_replaces::<GameDayJournal>(&journal_path, "a GameDay journal")?;
    }
    let journal_output = JournalOutput::prepare(&journal_path, ExistingJournal::replace_if(force))
        .map_err(|e| {
            super::experiment::journal_error(&e, "journal preflight failed", GAMEDAY_WAYS_OUT)
        })?;
    // The band of each SLO a run of the day names, read before the first
    // step from where the runs go: the daemon, else the lake of the server.
    let advice_from = RunStore::daemon().unwrap_or(RunStore::Skipped);
    let advice: Vec<_> = experiments
        .iter()
        .map(|experiment| super::run_advice::advice_at_start(&advice_from, store_path, experiment))
        .collect();
    let mut journal = run_gameday_with_wiring(
        &gameday,
        &experiments,
        &|index, _| wirings[index].clone(),
        &config,
    )
    .map_err(|error| {
        tracing::info!(
            name: "mcp.gameday.runner_refused",
            target: tumult_otel::logging::SERVICE_ONLY,
            { reason = %error },
            "the game day did not start"
        );
        ToolError::Execution(format!("gameday failed: {}", error.for_caller(None)))
    })?;
    for (run, advice) in journal.experiment_journals.iter_mut().zip(&advice) {
        tumult_core::slo::note_advice_at_start(&mut run.slo_impacts, advice);
    }

    // Publish the journal to the preflighted destination.
    let toon_out = tumult_core::toon::write(&journal)
        .map_err(|e| ToolError::Execution(format!("failed to encode journal: {e}")))?;
    journal_output.write(&toon_out).map_err(|e| {
        super::experiment::journal_error(&e, "failed to write journal", GAMEDAY_WAYS_OUT)
    })?;

    // With TUMULT_DAEMON_URL, each run of the day goes to that daemon. A
    // store that fails is said in the report: the day has run.
    let stored: Vec<String> = RunStore::daemon().map_or_else(Vec::new, |daemon| {
        journal
            .experiment_journals
            .iter()
            .zip(&experiments)
            .map(|(run, experiment)| daemon.store(run, experiment).to_string())
            .collect()
    });

    let mut output = String::new();
    for warning in &old_forms {
        writeln!(output, "{warning}").ok();
    }
    writeln!(output, "GameDay: {}", journal.title).ok();
    writeln!(output, "Status: {}", journal.status_text()).ok();
    writeln!(output, "Duration: {:.1}s", journal.duration_s).ok();
    writeln!(
        output,
        "GameDay score: {:.2}",
        journal.resilience_score.overall
    )
    .ok();
    writeln!(
        output,
        "Experiments: {}/{} passed",
        journal
            .experiment_journals
            .iter()
            .filter(|j| j.status == tumult_core::types::ExperimentStatus::Completed)
            .count(),
        journal.experiment_journals.len()
    )
    .ok();
    let ran = journal.experiment_journals.len();
    for (i, skipped) in gameday.experiments.iter().enumerate().skip(ran) {
        writeln!(output, "  #{} [SKIP] {}", i + 1, skipped.path.display()).ok();
    }
    if let Some(ref lr) = journal.load_result {
        writeln!(
            output,
            "Load ({}): {} requests, p95={}ms, error_rate={:.4}",
            lr.tool, lr.total_requests, lr.latency_p95_ms, lr.error_rate
        )
        .ok();
    } else if gameday.load.is_some() {
        // Report the gap rather than stay silent: the campaign declared load, the load
        // started, but no result came back. A load that does not start ends the campaign.
        writeln!(
            output,
            "Load: declared but produced no result (the load started but left none; see server logs)"
        )
        .ok();
    }
    for (i, run) in journal.experiment_journals.iter().enumerate() {
        if let Some(left) = tumult_core::runner::left_of(&run.rollback_results) {
            writeln!(
                output,
                "Run #{}: a fault may still be active: {left}",
                i + 1
            )
            .ok();
        }
    }
    for (i, ingestion) in stored.iter().enumerate() {
        writeln!(output, "Ingestion #{}: {ingestion}", i + 1).ok();
    }
    writeln!(output, "Journal: {}", journal_path.display()).ok();

    Ok(output)
}

/// Analyzes a completed `GameDay` journal.
///
/// # Errors
///
/// Returns a [`ToolError`] if the journal cannot be read or parsed.
pub fn gameday_analyze(gameday_path: &str) -> Result<String, ToolError> {
    let path = Path::new(gameday_path);
    let journal_path = path.with_extension("journal.toon");
    let content = std::fs::read_to_string(&journal_path)?;

    let journal: GameDayJournal = tumult_core::toon::read(&content)
        .map_err(|e| ToolError::Parse(format!("failed to parse: {e}")))?;

    let mut output = String::new();
    writeln!(output, "GameDay: {}", journal.title).ok();
    writeln!(output, "Status: {}", journal.status_text()).ok();
    writeln!(output, "Duration: {:.1}s", journal.duration_s).ok();
    writeln!(output, "Score: {:.2}", journal.resilience_score.overall).ok();
    writeln!(
        output,
        "  Pass rate: {}",
        journal.resilience_score.pass_rate_text()
    )
    .ok();
    writeln!(
        output,
        "  Recovery: {}",
        journal.resilience_score.recovery_text()
    )
    .ok();
    writeln!(
        output,
        "  Load impact: {}",
        journal.resilience_score.load_text()
    )
    .ok();
    writeln!(
        output,
        "  Compliance: {:.2}",
        journal.resilience_score.compliance_coverage
    )
    .ok();

    for (i, ej) in journal.experiment_journals.iter().enumerate() {
        let icon = if ej.status == tumult_core::types::ExperimentStatus::Completed {
            "PASS"
        } else {
            "FAIL"
        };
        writeln!(
            output,
            "  #{} [{}] {} ({}ms)",
            i + 1,
            icon,
            ej.experiment_title,
            ej.duration_ms
        )
        .ok();
    }

    Ok(output)
}

/// Lists `.gameday.toon` files found recursively under `search_root`,
/// sorted by path.
///
/// Returns one page of `limit` entries starting at `offset`. The structured
/// object is `{items, total, offset, limit}` with `{path, title}` items;
/// the text keeps the legacy `title  (path)` line per returned entry.
///
/// # Errors
///
/// Returns [`ToolError::InvalidInput`] if `search_root` is not a directory.
pub fn gameday_list(
    search_root: &str,
    limit: usize,
    offset: usize,
) -> Result<StructuredReport, ToolError> {
    let root = Path::new(search_root);
    if !root.is_dir() {
        return Err(ToolError::InvalidInput(format!(
            "not a directory: {search_root}"
        )));
    }

    let mut entries = Vec::new();
    collect_gameday_files(root, &mut entries);
    entries.sort();

    let total = entries.len();
    let page: Vec<(String, String)> = entries.into_iter().skip(offset).take(limit).collect();

    let mut text = String::new();
    let items: Vec<serde_json::Value> = page
        .iter()
        .map(|(path, title)| {
            writeln!(text, "{title}  ({path})").ok();
            serde_json::json!({ "path": path, "title": title })
        })
        .collect();
    if total == 0 {
        text = "No .gameday.toon files found.".to_string();
    }

    let mut structured = serde_json::Map::new();
    structured.insert("items".into(), serde_json::json!(items));
    structured.insert("total".into(), serde_json::json!(total));
    structured.insert("offset".into(), serde_json::json!(offset));
    structured.insert("limit".into(), serde_json::json!(limit));
    Ok(StructuredReport { text, structured })
}

fn collect_gameday_files(dir: &Path, entries: &mut Vec<(String, String)>) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_gameday_files(&path, entries);
        } else if path.extension().and_then(|e| e.to_str()) == Some("toon")
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.ends_with(".gameday"))
        {
            let title = std::fs::read_to_string(&path)
                .ok()
                .and_then(|c| extract_title(&c))
                .unwrap_or_else(|| "(untitled)".to_string());
            entries.push((path.display().to_string(), title));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// A game day in this process, with no daemon to send the journal to.
    /// Other tests set the variable, so each run holds the environment. A
    /// test that holds it already calls `super::gameday_run`: a second guard
    /// on one thread waits for itself.
    fn gameday_run(
        workspace: &Path,
        gameday_path: &str,
        force: bool,
        slo_paths: &[String],
        store_path: &Path,
        tool_policy: &tumult_exec::TakenPolicy,
    ) -> Result<String, ToolError> {
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.remove("TUMULT_DAEMON_URL");
        super::gameday_run(
            workspace,
            gameday_path,
            force,
            slo_paths,
            store_path,
            tool_policy,
        )
    }

    fn create_request<'a>(
        output_path: &'a Path,
        experiments: &'a [String],
        load_tool: Option<&'a str>,
        framework: Option<&'a str>,
    ) -> GameDayCreateRequest<'a> {
        GameDayCreateRequest {
            output_path,
            name: "unit-gd",
            experiments,
            load_tool,
            load_script: None,
            load_vus: None,
            framework,
        }
    }

    #[test]
    fn gameday_create_rejects_unknown_load_tool() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        let experiments = vec!["a.toon".to_string()];
        let err = gameday_create(&create_request(&out, &experiments, Some("locust"), None))
            .expect_err("unknown load tool must be rejected");
        let msg = err.to_string();
        assert!(msg.contains("locust"), "must name the bad value: {msg}");
        assert!(
            msg.contains("k6, oha, none"),
            "must list the values that work: {msg}"
        );
        assert!(!msg.contains("jmeter"), "jmeter does not work: {msg}");
        assert!(!out.exists(), "no file must be written");
    }

    #[test]
    fn gameday_create_rejects_unknown_framework_before_writing() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        let experiments = vec!["a.toon".to_string()];
        let err = gameday_create(&create_request(&out, &experiments, None, Some("hipaa")))
            .expect_err("unknown framework must be rejected");
        assert!(err.to_string().contains("dora"), "got: {err}");
        assert!(!out.exists(), "no file must be written");
    }

    #[test]
    fn gameday_list_paginates_sorted_entries_with_totals() {
        let dir = TempDir::new().unwrap();
        for name in ["b", "a", "c"] {
            std::fs::write(
                dir.path().join(format!("{name}.gameday.toon")),
                format!("title: GD {name}\n"),
            )
            .unwrap();
        }
        let report = gameday_list(dir.path().to_str().unwrap(), 1, 1).unwrap();
        assert_eq!(report.structured["total"], 3);
        assert_eq!(report.structured["offset"], 1);
        assert_eq!(report.structured["limit"], 1);
        let items = report.structured["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0]["path"]
            .as_str()
            .unwrap()
            .ends_with("b.gameday.toon"));
        assert_eq!(items[0]["title"], "GD b");
        assert!(report.text.contains("GD b"));

        let empty = gameday_list(dir.path().to_str().unwrap(), 10, 10).unwrap();
        assert_eq!(empty.structured["total"], 3);
        assert!(empty.structured["items"].as_array().unwrap().is_empty());
    }

    #[test]
    fn gameday_create_treats_none_load_tool_as_no_load() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        let experiments = vec!["a.toon".to_string()];
        let report =
            gameday_create(&create_request(&out, &experiments, Some("none"), None)).unwrap();
        let content = std::fs::read_to_string(&out).unwrap();
        assert!(!content.contains("load:"), "no load block expected");
        assert_eq!(report.structured["experiments"], 1);
        assert_eq!(
            report.structured["path"],
            out.display().to_string().as_str()
        );
    }

    #[test]
    fn gameday_create_with_k6_load_writes_load_block_and_framework() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("loaded.gameday.toon");
        let experiments = vec!["a.toon".to_string(), "b.toon".to_string()];
        let report = gameday_create(&GameDayCreateRequest {
            output_path: &out,
            name: "loaded-gd",
            experiments: &experiments,
            load_tool: Some("k6"),
            load_script: Some("load.js"),
            load_vus: Some(10),
            framework: Some("dora"),
        })
        .unwrap();

        let content = std::fs::read_to_string(&out).unwrap();
        assert!(content.contains("tool: k6"), "{content}");
        assert!(content.contains("script: load.js"), "{content}");
        assert!(content.contains("vus: 10"), "{content}");
        assert!(content.contains("frameworks[1]: DORA"), "{content}");
        assert!(content.contains("- path: a.toon"), "{content}");
        assert_eq!(report.structured["experiments"], 2);
        assert!(report.text.contains("Created:"), "{}", report.text);
        assert!(
            report.text.contains("tumult_gameday_run"),
            "{}",
            report.text
        );
    }

    #[test]
    fn gameday_create_with_an_oha_load_writes_a_file_that_reads_back() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("oha.gameday.toon");
        let experiments = vec!["a.toon".to_string()];
        gameday_create(&GameDayCreateRequest {
            output_path: &out,
            name: "oha-gd",
            experiments: &experiments,
            load_tool: Some("oha"),
            load_script: Some("http://127.0.0.1:9/health"),
            load_vus: Some(3),
            framework: None,
        })
        .unwrap();

        let content = std::fs::read_to_string(&out).unwrap();
        let gameday: tumult_core::types::GameDay = toon_format::decode_default(&content)
            .unwrap_or_else(|e| panic!("the file does not read back ({e}):\n{content}"));
        let load = gameday.load.expect("a load block");
        assert_eq!(load.tool.to_string(), "oha");
        assert_eq!(load.script, Path::new("http://127.0.0.1:9/health"));
        assert_eq!(load.vus, Some(3));
    }

    /// jmeter has no load adapter: a game day of it could never start its
    /// load, so it is refused at create, as the runner and the validation
    /// of an experiment refuse it.
    #[test]
    fn gameday_create_refuses_jmeter_which_no_game_day_can_run() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("jmeter.gameday.toon");
        let experiments = vec!["a.toon".to_string()];
        let err = gameday_create(&GameDayCreateRequest {
            output_path: &out,
            name: "jmeter-gd",
            experiments: &experiments,
            load_tool: Some("jmeter"),
            load_script: Some("plan.jmx"),
            load_vus: None,
            framework: None,
        })
        .expect_err("jmeter must be refused");
        assert!(matches!(err, ToolError::InvalidInput(_)), "got: {err}");
        let msg = err.to_string();
        assert!(msg.contains("jmeter"), "must name the tool: {msg}");
        assert!(
            msg.contains("k6, oha"),
            "must list the tools that work: {msg}"
        );
        assert!(!out.exists(), "no file must be written");
    }

    #[test]
    fn gameday_create_refuses_a_load_script_or_vus_without_a_load_tool() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        let experiments = vec!["a.toon".to_string()];
        for (load_tool, load_script, load_vus) in [
            (None, Some("load.js"), None),
            (None, None, Some(5)),
            (Some("none"), Some("load.js"), None),
        ] {
            let err = gameday_create(&GameDayCreateRequest {
                output_path: &out,
                name: "unit-gd",
                experiments: &experiments,
                load_tool,
                load_script,
                load_vus,
                framework: None,
            })
            .expect_err("a script or VUs without a tool must be refused");
            assert!(matches!(err, ToolError::InvalidInput(_)), "got: {err}");
            assert!(err.to_string().contains("load_tool"), "got: {err}");
            assert!(!out.exists(), "no file must be written");
        }
    }

    #[test]
    fn gameday_create_requires_script_when_load_tool_set() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        let experiments = vec!["a.toon".to_string()];
        let err = gameday_create(&create_request(&out, &experiments, Some("k6"), None))
            .expect_err("load tool without a script must be rejected");
        assert!(err.to_string().contains("load_script"), "got: {err}");
        assert!(!out.exists(), "no file must be written");
    }

    #[test]
    fn gameday_create_refuses_to_overwrite_existing_file() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        std::fs::write(&out, "original").unwrap();
        let experiments = vec!["a.toon".to_string()];
        let err = gameday_create(&create_request(&out, &experiments, None, None))
            .expect_err("existing file must not be overwritten");
        assert!(matches!(err, ToolError::AlreadyExists(_)), "got: {err}");
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "original");
    }

    /// Write a runnable campaign: one echo-backed experiment plus the
    /// `.gameday.toon` referencing it (relative path, resolved against the
    /// gameday's directory). Returns the gameday path.
    fn write_runnable_gameday(dir: &Path) -> std::path::PathBuf {
        crate::tools::test_support::write_valid_experiment(dir);
        let out = dir.join("unit-gd.gameday.toon");
        let experiments = vec!["test.toon".to_string()];
        gameday_create(&create_request(&out, &experiments, None, None)).unwrap();
        out
    }

    /// The second experiment of the day runs a step the policy does not
    /// allow: the day is refused before its first experiment runs.
    #[test]
    fn a_game_day_with_one_refused_experiment_runs_none_of_them() {
        let dir = TempDir::new().unwrap();
        let marks = [dir.path().join("ran-a"), dir.path().join("ran-b")];
        for (name, mark) in ["a", "b"].iter().zip(&marks) {
            let folder = dir.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            crate::tools::test_support::write_marking_experiment(&folder, mark);
        }
        let out = dir.path().join("unit-gd.gameday.toon");
        let experiments = vec!["a/test.toon".to_string(), "b/test.toon".to_string()];
        gameday_create(&create_request(&out, &experiments, None, None)).unwrap();

        let err = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(&dir.path().join("a")),
        )
        .unwrap_err();

        let said = err.to_string();
        assert!(said.contains("refused experiment"), "{said}");
        assert!(said.contains("b/test.toon"), "{said}");
        assert!(said.contains("step 'mark'"), "{said}");
        for mark in &marks {
            assert!(!mark.exists(), "{} ran", mark.display());
        }
    }

    /// A step name or an SLO id of a day's experiment that a value of the
    /// server fills in comes back to the caller as its placeholder.
    #[test]
    fn a_game_day_names_a_filled_step_or_slo_by_its_placeholder() {
        const VALUE: &str = "name-value-of-the-server";
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_LAB_DAY_NAME", VALUE);
        let sources = "configuration:\n  name:\n    type: env\n    key: MCP_LAB_DAY_NAME\n";
        let step = "provider:\n      type: process\n      path: \"true\"\nrollbacks[0]:\n";
        let refused_step = format!(
            "title: named\n{sources}method[1]:\n  - name: \"step-${{config.name}}\"\n    \
             activity_type: action\n    {step}"
        );
        let unknown_slo = format!(
            "title: named\n{sources}nfr[1]:\n  - id: errors\n    kind: error_rate\n    \
             metric: during.error_rate\n    operator: lte\n    threshold: 0.5\n    slo: \
             \"${{config.name}}\"\nmethod[1]:\n  - name: a\n    activity_type: action\n    \
             {step}"
        );
        for toon in [refused_step, unknown_slo] {
            std::fs::write(dir.path().join("named.toon"), &toon).unwrap();
            let out = dir.path().join("unit-gd.gameday.toon");
            let _ = std::fs::remove_file(&out);
            gameday_create(&create_request(
                &out,
                &["named.toon".to_string()],
                None,
                None,
            ))
            .unwrap();

            let err = super::gameday_run(
                dir.path(),
                out.to_str().unwrap(),
                false,
                &[],
                Path::new("unused.duckdb"),
                &Ok(std::sync::Arc::new(
                    tumult_core::tool_policy::ToolPolicy::without_file(),
                )),
            )
            .unwrap_err();

            let said = err.to_string();
            assert!(!said.contains(VALUE), "{toon}: {said}");
            assert!(said.contains("${config.name}"), "{toon}: {said}");
        }
    }

    /// A caller value that overlaps the start of a value of the server
    /// reads no part of it back through a game day either.
    #[test]
    fn a_game_day_gives_no_part_of_a_server_value_to_an_overlapping_guess() {
        const SERVER: &str = "Q7J9VZK3W8";
        // The name of the folder holds a part of the value, as a random
        // name can: the path is the caller's own text, not the value.
        let dir = tempfile::Builder::new()
            .prefix("tmp-Q7J9-")
            .tempdir()
            .unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_DAY_ORACLE_TOK", SERVER);
        let guesses = tumult_test_utils::overlap_guesses_as_config();
        let name = format!("{}${{config.tok}}", "P".repeat(40));
        let toon = format!(
            "title: oracle\nconfiguration:\n  tok:\n    type: env\n    key: \
             MCP_DAY_ORACLE_TOK\n{guesses}method[1]:\n  - name: \"{name}\"\n    activity_type: \
             action\n    provider:\n      type: process\n      path: \"true\"\nrollbacks[0]:\n"
        );
        std::fs::write(dir.path().join("oracle.toon"), &toon).unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        gameday_create(&create_request(
            &out,
            &["oracle.toon".to_string()],
            None,
            None,
        ))
        .unwrap();

        let said = super::gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &Ok(std::sync::Arc::new(
                tumult_core::tool_policy::ToolPolicy::without_file(),
            )),
        )
        .unwrap_err()
        .to_string();
        // The path of the folder is the caller's own text: it is taken
        // out before the scan for parts of the value.
        let scanned = said.replace(dir.path().to_str().unwrap(), "");

        assert!(said.contains(dir.path().to_str().unwrap()), "{said}");
        assert_eq!(
            tumult_test_utils::parts_beyond(SERVER, &scanned, &toon),
            Vec::<String>::new(),
            "{said}"
        );
        assert!(said.contains("the field method[0].name"), "{said}");
    }

    /// A game day tells a refused plan as written: a step named by a value
    /// written in the experiment shows its placeholder, and an HTTP step
    /// that carries a value of the server to a host that is not listed
    /// shows no part of it.
    #[test]
    fn a_game_day_tells_a_refused_plan_as_written() {
        const SERVER: &str = "Q7J9VZK3W8";
        const WRITTEN: &str = "caller-value-of-the-name";
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_DAY_TOLD_TOK", SERVER);
        let toon = format!(
            "title: told\nconfiguration:\n  tok:\n    type: env\n    key: MCP_DAY_TOLD_TOK\n  \
             pre:\n    type: inline\n    value: {WRITTEN}\nmethod[2]:\n  - name: \
             \"step-${{config.pre}}\"\n    activity_type: action\n    provider:\n      type: \
             process\n      path: \"true\"\n  - name: call-shop\n    activity_type: action\n    \
             provider:\n      type: native\n      plugin: tumult-http\n      function: send\n      \
             arguments:\n        url: \"http://127.0.0.1:9/?t=${{config.tok}}\"\nrollbacks[0]:\n"
        );
        std::fs::write(dir.path().join("told.toon"), &toon).unwrap();
        let out = dir.path().join("told.gameday.toon");
        gameday_create(&create_request(
            &out,
            &["told.toon".to_string()],
            None,
            None,
        ))
        .unwrap();
        let listed = crate::tools::test_support::listing(dir.path(), &["MCP_DAY_TOLD_TOK"], &[]);

        let said = super::gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &listed,
        )
        .unwrap_err()
        .to_string();
        let scanned = said.replace(dir.path().to_str().unwrap(), "");

        assert!(said.contains("step 'step-${config.pre}'"), "{said}");
        assert!(!said.contains(WRITTEN), "{said}");
        assert!(said.contains("step 'call-shop'"), "{said}");
        assert_eq!(
            tumult_test_utils::parts_beyond(SERVER, &scanned, &toon),
            Vec::<String>::new(),
            "{said}"
        );
    }

    #[test]
    fn a_gameday_run_says_what_to_write_in_each_file_of_an_old_form() {
        let dir = TempDir::new().unwrap();
        let out = write_runnable_gameday(dir.path());
        let mut old = vec![out.clone()];
        for file in std::fs::read_dir(dir.path()).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|end| end == "toon") && path != out {
                old.push(path);
            }
        }
        assert_eq!(old.len(), 2, "the GameDay and its experiment: {old:?}");
        for path in &old {
            // A quoted text over two lines.
            let text = std::fs::read_to_string(path).unwrap();
            let title = text.lines().find(|line| line.starts_with("title: "));
            let old = text.replacen(title.unwrap(), "title: \"one\ntwo\"", 1);
            std::fs::write(path, old).unwrap();
        }

        let report = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .unwrap();

        let warned: Vec<&str> = report
            .lines()
            .take_while(|line| line.starts_with("Warning: "))
            .collect();
        assert_eq!(warned.len(), 2, "{report}");
        assert!(
            warned[0].starts_with("Warning: the GameDay file is in an old form"),
            "{report}"
        );
        assert!(warned[1].contains(".toon is in an old form"), "{report}");
    }

    #[test]
    fn gameday_run_executes_campaign_and_writes_journal() {
        let dir = TempDir::new().unwrap();
        let out = write_runnable_gameday(dir.path());

        let report = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .unwrap();
        assert!(report.contains("GameDay: unit-gd"), "{report}");
        assert!(
            report.contains("\nStatus: score 1.00 is at or above 0.90\n"),
            "{report}"
        );
        assert!(!report.contains("COMPLIANT"), "{report}");
        assert!(report.contains("GameDay score: "), "{report}");
        assert!(
            report.contains("Experiments: 1/1 passed"),
            "echo experiment must pass: {report}"
        );
        let journal_path = out.with_extension("journal.toon");
        assert!(journal_path.exists(), "journal must be written");
        assert!(report.contains(&journal_path.display().to_string()));
    }

    #[test]
    fn gameday_analyze_reports_experiment_outcomes() {
        let dir = TempDir::new().unwrap();
        let out = write_runnable_gameday(dir.path());
        gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .unwrap();

        let analysis = gameday_analyze(out.to_str().unwrap()).unwrap();
        assert!(analysis.contains("GameDay: unit-gd"), "{analysis}");
        assert!(
            analysis.contains("\nStatus: score 1.00 is at or above 0.90\n"),
            "{analysis}"
        );
        assert!(!analysis.contains("COMPLIANT"), "{analysis}");
        assert!(analysis.contains("Pass rate:"), "{analysis}");
        // The experiment watches nothing come back: no recovery to score.
        assert!(
            analysis.contains("  Recovery: not measured\n"),
            "{analysis}"
        );
        assert!(analysis.contains("Load impact:"), "{analysis}");
        assert!(analysis.contains("Compliance:"), "{analysis}");
        assert!(
            analysis.contains("#1 [PASS] MCP test experiment"),
            "{analysis}"
        );
    }

    #[test]
    fn gameday_run_missing_file_is_an_io_error() {
        let err = gameday_run(
            Path::new("/nonexistent"),
            "/nonexistent/unit-gd.gameday.toon",
            false,
            &[],
            Path::new("unused.duckdb"),
            &Err("no file is read".into()),
        )
        .expect_err("a missing gameday file must fail");
        assert!(matches!(err, ToolError::Io(_)), "got: {err}");
    }

    #[test]
    fn gameday_run_rejects_unparseable_gameday() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("bad.gameday.toon");
        std::fs::write(&out, "title: \"unterminated").unwrap();
        let err = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .expect_err("garbage must not parse");
        assert!(
            err.to_string().contains("failed to parse gameday"),
            "got: {err}"
        );
    }

    #[test]
    fn gameday_run_rejects_missing_experiment_file() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        let experiments = vec!["no-such-experiment.toon".to_string()];
        gameday_create(&create_request(&out, &experiments, None, None)).unwrap();
        let err = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .expect_err("a missing experiment file must fail");
        let msg = err.to_string();
        assert!(msg.contains("experiment no-such-experiment.toon"), "{msg}");
        assert!(msg.contains("there is no file at "), "{msg}");
    }

    #[test]
    fn gameday_run_rejects_unparseable_experiment() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("broken.toon"), "title: \"unterminated").unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        let experiments = vec!["broken.toon".to_string()];
        gameday_create(&create_request(&out, &experiments, None, None)).unwrap();
        let err = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .expect_err("an unparseable experiment must fail");
        let msg = err.to_string();
        assert!(msg.contains("failed to parse"), "got: {msg}");
        assert!(msg.contains("broken.toon"), "must name the file: {msg}");
    }

    /// An experiment whose one action is `provider`, as TOON.
    fn one_step(title: &str, provider: &str) -> String {
        format!(
            "title: {title}\nmethod[1]:\n  - name: step\n    activity_type: action\n    provider:\n{provider}"
        )
    }

    #[test]
    fn gameday_run_refuses_a_second_experiment_that_cannot_run_before_the_first_starts() {
        let dir = TempDir::new().unwrap();
        let marker = dir.path().join("first-step-ran");
        let touch = format!(
            "      type: process\n      path: touch\n      arguments[1]: {}\n",
            marker.display()
        );
        let unknown = "      type: native\n      plugin: tumult-nope\n      function: execute\n";
        std::fs::write(dir.path().join("first.toon"), one_step("first", &touch)).unwrap();
        std::fs::write(dir.path().join("second.toon"), one_step("second", unknown)).unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        let experiments = vec!["first.toon".to_string(), "second.toon".to_string()];
        gameday_create(&create_request(&out, &experiments, None, None)).unwrap();

        let err = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .expect_err("a game day with an experiment that cannot run must fail");

        let msg = err.to_string();
        // The workspace check resolves links: on macOS the temp folder is a link.
        let second = dir.path().canonicalize().unwrap().join("second.toon");
        let expected = format!(
            "validation error: invalid experiment {}: Tumult starts nothing, \
             because 1 step has a mistake:\n  step 'step' names the plugin 'tumult-nope', and \
             Tumult has no native plugin",
            second.display()
        );
        assert!(msg.starts_with(&expected), "got: {msg}");
        assert!(!marker.exists(), "the first experiment ran");
        assert!(!out.with_extension("journal.toon").exists());
    }

    /// A step that leaves the file `marker`.
    fn touch(marker: &Path) -> String {
        format!(
            "      type: process\n      path: touch\n      arguments[1]: {}\n",
            marker.display()
        )
    }

    /// A game day in `dir` of two experiments: `first.toon` leaves the file
    /// `first-step-ran`, and `second` is the second. Its path.
    fn two_step_gameday(dir: &Path, second: &str) -> std::path::PathBuf {
        let first = one_step("first", &touch(&dir.join("first-step-ran")));
        std::fs::write(dir.join("first.toon"), first).unwrap();
        std::fs::write(dir.join("second.toon"), second).unwrap();
        let out = dir.join("unit-gd.gameday.toon");
        let experiments = vec!["first.toon".to_string(), "second.toon".to_string()];
        gameday_create(&create_request(&out, &experiments, None, None)).unwrap();
        out
    }

    /// An experiment whose objective names the SLO `health-availability`.
    fn naming_the_slo(dir: &Path) -> String {
        format!(
            "nfr[1]:\n  - id: health-up\n    kind: error_rate\n    metric: during.error_rate\n    \
             operator: lte\n    threshold: 0.5\n    slo: health-availability\n{}",
            one_step("second", &touch(&dir.join("second-step-ran")))
        )
    }

    const SLO: &str = "id: health-availability
name: The target answers
service: mcp-test
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 28
";

    #[test]
    fn gameday_run_refuses_an_slo_that_no_slo_path_holds_before_the_first_starts() {
        let dir = TempDir::new().unwrap();
        let out = two_step_gameday(dir.path(), &naming_the_slo(dir.path()));

        let err = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .expect_err("a game day that names an SLO it was not given must fail");

        assert_eq!(
            err.to_string(),
            format!(
                "validation error: invalid experiment {}: objective health-up names the SLO \
                 health-availability, and the run has no SLO of that id: give its file in \
                 slo_paths",
                dir.path()
                    .canonicalize()
                    .unwrap()
                    .join("second.toon")
                    .display()
            )
        );
        assert!(!dir.path().join("first-step-ran").exists(), "a step ran");
        assert!(!out.with_extension("journal.toon").exists());
    }

    #[test]
    fn gameday_run_given_the_slo_file_in_slo_paths_runs_the_experiment_that_names_it() {
        let dir = TempDir::new().unwrap();
        let out = two_step_gameday(dir.path(), &naming_the_slo(dir.path()));
        let slo_path = dir.path().join("health.slo.yaml");
        std::fs::write(&slo_path, SLO).unwrap();

        let report = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[slo_path.to_str().unwrap().to_string()],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .unwrap();

        assert!(report.contains("Experiments: 2/2 passed"), "{report}");
        let journal: tumult_core::types::GameDayJournal = toon_format::decode_default(
            &std::fs::read_to_string(out.with_extension("journal.toon")).unwrap(),
        )
        .unwrap();
        let slos: Vec<&str> = journal.experiment_journals[1]
            .slo_impacts
            .iter()
            .map(|impact| impact.slo_id.as_str())
            .collect();
        assert_eq!(slos, ["health-availability"]);
    }

    /// The shared load of the day starts with its first experiment, so its
    /// program is looked for before that.
    #[test]
    fn a_game_day_whose_load_has_no_program_here_runs_no_experiment() {
        let dir = TempDir::new().unwrap();
        let second = one_step("second", &touch(&dir.path().join("second-step-ran")));
        let out = two_step_gameday(dir.path(), &second);
        let day = std::fs::read_to_string(&out).unwrap();
        let load =
            "load:\n  tool: oha\n  script: \"http://127.0.0.1:9/\"\n  vus: 1\n  duration_s: \
                    1.0\n\nexperiments[2]";
        std::fs::write(&out, day.replacen("experiments[2]", load, 1)).unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("TUMULT_OHA_BINARY", dir.path().join("no-oha"));

        let refused = super::gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .unwrap_err()
        .to_string();

        assert!(refused.contains("refused gameday"), "{refused}");
        assert!(refused.contains("needs the program oha"), "{refused}");
        assert!(!dir.path().join("first-step-ran").exists());
    }

    #[test]
    fn a_game_day_with_no_experiment_is_refused_as_the_cli_and_the_daemon_do() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("empty.gameday.toon");
        std::fs::write(&out, "title: empty\nexperiments[0]:\n").unwrap();

        let refused = gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &crate::tools::test_support::tools_in(dir.path()),
        )
        .unwrap_err()
        .to_string();

        assert!(refused.contains("gameday has no experiments"), "{refused}");
    }

    #[test]
    fn gameday_run_that_stops_early_says_it_failed_where_and_why() {
        let dir = TempDir::new().unwrap();
        // The second experiment declares a load whose tool is there and can
        // not start: its run ends before its first step, and the game day
        // stops.
        let no_load = format!(
            "load:\n  tool: oha\n  script: \"http://127.0.0.1:9/health\"\n  vus: 1\n  \
             duration_s: 1.0\n{}",
            one_step("second", &touch(&dir.path().join("second-step-ran")))
        );
        let out = two_step_gameday(dir.path(), &no_load);
        let mut env = tumult_test_utils::EnvGuard::lock();
        std::fs::write(dir.path().join("no-oha"), "").unwrap();
        env.set("TUMULT_OHA_BINARY", dir.path().join("no-oha"));

        let report = super::gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &Ok(crate::tools::test_support::tools_in_with_hosts(
                dir.path(),
                &["127.0.0.1:9"],
            )),
        )
        .unwrap();

        let journal: tumult_core::types::GameDayJournal = toon_format::decode_default(
            &std::fs::read_to_string(out.with_extension("journal.toon")).unwrap(),
        )
        .unwrap();
        let stop = journal.stopped.expect("the journal says it stopped");
        assert!(
            report.contains(&format!(
                "\nStatus: failed, stopped at experiment 2 (second.toon): {}\n",
                stop.reason
            )),
            "{report}"
        );
        assert!(report.contains("\n  #2 [SKIP] second.toon\n"), "{report}");
        assert!(!dir.path().join("second-step-ran").exists());
    }

    #[test]
    fn gameday_analyze_missing_journal_is_an_io_error() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        std::fs::write(&out, "title: gd\n").unwrap();
        let err = gameday_analyze(out.to_str().unwrap())
            .expect_err("analyze without a journal must fail");
        assert!(matches!(err, ToolError::Io(_)), "got: {err}");
    }

    #[test]
    fn gameday_analyze_rejects_unparseable_journal() {
        let dir = TempDir::new().unwrap();
        let out = dir.path().join("unit-gd.gameday.toon");
        std::fs::write(&out, "title: gd\n").unwrap();
        std::fs::write(out.with_extension("journal.toon"), "title: \"unterminated").unwrap();
        let err =
            gameday_analyze(out.to_str().unwrap()).expect_err("an unparseable journal must fail");
        assert!(err.to_string().contains("failed to parse"), "got: {err}");
    }

    #[test]
    fn gameday_list_rejects_non_directory_root() {
        let err = gameday_list("/nonexistent/search-root", 10, 0)
            .expect_err("a non-directory search root must be rejected");
        assert!(err.to_string().contains("not a directory"), "got: {err}");
    }

    #[test]
    fn gameday_list_reports_empty_result() {
        let dir = TempDir::new().unwrap();
        let report = gameday_list(dir.path().to_str().unwrap(), 10, 0).unwrap();
        assert_eq!(report.structured["total"], 0);
        assert_eq!(report.text, "No .gameday.toon files found.");
    }

    #[test]
    fn gameday_list_finds_nested_files_and_falls_back_to_untitled() {
        let dir = TempDir::new().unwrap();
        let nested = dir.path().join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        // No title line: the listing falls back to "(untitled)".
        std::fs::write(nested.join("x.gameday.toon"), "description: no title\n").unwrap();
        let report = gameday_list(dir.path().to_str().unwrap(), 10, 0).unwrap();
        assert_eq!(report.structured["total"], 1);
        let items = report.structured["items"].as_array().unwrap();
        assert_eq!(items[0]["title"], "(untitled)");
        assert!(items[0]["path"]
            .as_str()
            .unwrap()
            .ends_with("nested/x.gameday.toon"));
    }

    #[test]
    fn a_game_day_puts_no_listed_value_in_a_tolerance() {
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_3C_DAY", "value-of-the-server");
        let toon = "title: t\nconfiguration:\n  zone:\n    type: env\n    key: MCP_3C_DAY\nguards[1]:\n  \
         - name: g\n    probe:\n      name: p\n      activity_type: probe\n      provider:\n        \
         type: process\n        path: /bin/true\n      tolerance:\n        type: exact\n        \
         value:\n          provider:\n            arguments: \"${config.zone}\"\nmethod[1]:\n  \
         - name: s\n    activity_type: action\n    provider:\n      type: process\n      path: \
         /bin/true\nrollbacks[0]:\n";
        std::fs::write(dir.path().join("tolerance.toon"), toon).unwrap();
        let out = dir.path().join("tolerance.gameday.toon");
        gameday_create(&create_request(
            &out,
            &["tolerance.toon".to_string()],
            None,
            None,
        ))
        .unwrap();
        let listed = crate::tools::test_support::listing(dir.path(), &["MCP_3C_DAY"], &[]);

        let said = super::gameday_run(
            dir.path(),
            out.to_str().unwrap(),
            false,
            &[],
            Path::new("unused.duckdb"),
            &listed,
        )
        .unwrap_err()
        .to_string();

        assert!(
            said.contains("guards[0].probe.tolerance.value.provider.arguments"),
            "{said}"
        );
        assert!(!said.contains("value-of-the-server"), "{said}");
        assert!(!out.with_extension("journal.toon").exists(), "the day ran");
    }

    /// A game day reads no variable of the server that the operator did
    /// not name, and reads one that the operator names.
    #[test]
    fn a_game_day_reads_no_variable_of_the_server_that_the_operator_did_not_name() {
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_3C_DAY", "value-of-the-server");
        let toon = "title: sources\nconfiguration:\n  zone:\n    type: env\n    key: \
                    MCP_3C_DAY\nmethod[1]:\n  - name: a\n    activity_type: action\n    \
                    provider:\n      type: process\n      path: /bin/echo\n      \
                    arguments[1]: \"${config.zone}\"\nrollbacks[0]:\n";
        std::fs::write(dir.path().join("sources.toon"), toon).unwrap();
        let out = dir.path().join("sources.gameday.toon");
        gameday_create(&create_request(
            &out,
            &["sources.toon".to_string()],
            None,
            None,
        ))
        .unwrap();
        let run = |policy: &tumult_exec::TakenPolicy| {
            super::gameday_run(
                dir.path(),
                out.to_str().unwrap(),
                false,
                &[],
                Path::new("unused.duckdb"),
                policy,
            )
        };
        let unlisted = crate::tools::test_support::listing(dir.path(), &["MCP_3C_OTHER"], &[]);
        let listed = crate::tools::test_support::listing(dir.path(), &["MCP_3C_DAY"], &[]);

        let said = run(&unlisted).unwrap_err().to_string();
        assert!(!out.with_extension("journal.toon").exists(), "the day ran");
        let report = run(&listed).unwrap();

        assert!(
            said.contains("configuration 'zone' (variable MCP_3C_DAY)"),
            "{said}"
        );
        assert!(said.contains("tumult tools allow-env <NAME>"), "{said}");
        assert!(!said.contains("value-of-the-server"), "{said}");
        assert!(report.contains("Experiments: 1/1 passed"), "{report}");
        let journal: tumult_core::types::GameDayJournal = toon_format::decode_default(
            &std::fs::read_to_string(out.with_extension("journal.toon")).unwrap(),
        )
        .unwrap();
        let output = journal.experiment_journals[0].method_results[0]
            .output
            .clone();
        assert_eq!(output.unwrap_or_default().trim(), "value-of-the-server");
    }
}
