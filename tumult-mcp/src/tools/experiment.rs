//! Experiment lifecycle tools: validate, run, and scaffold experiments.

use std::path::Path;

use crate::error::ToolError;
use crate::tools::run_store::RunStore;
use crate::tools::StructuredReport;

/// The largest definition the daemon takes, in bytes: 256,000 characters.
const MAX_DEFINITION_BYTES: u64 = 1_024_000;

/// Check an experiment file with the answer the CLI and the daemon give:
/// the file, what its steps call, and the verdict of the tool policy on the
/// plan with its values filled in. `runs_here` is whether this machine runs
/// it: then a program that is not here refuses it too, and else it is a
/// warning. A value that is not on this machine is a warning, as for
/// `tumult validate`.
///
/// # Errors
///
/// Returns a [`ToolError`] if the file cannot be read, parsed, or fails
/// validation.
pub fn validate_experiment(
    experiment_path: &str,
    tool_policy: &tumult_exec::TakenPolicy,
    runs_here: bool,
) -> Result<String, ToolError> {
    let (experiment, old_form) = parse_file(experiment_path)?;
    let no_vars = std::collections::HashMap::new();
    check_before_run(&experiment, &no_vars, tool_policy).map_err(ToolError::Validation)?;
    let mut valid = format!(
        "Valid: '{}' — {} method steps, {} rollbacks",
        experiment.title,
        experiment.method.len(),
        experiment.rollbacks.len()
    );
    valid.push_str(&old_form);
    let policy = tool_policy.as_ref().ok().map(AsRef::as_ref);
    for line in tumult_intelligence::agent_policy::warning_lines(&experiment, policy) {
        valid.push('\n');
        valid.push_str(&line);
    }
    let filled = match filled_from_host(&experiment, &no_vars, tool_policy) {
        Ok(filled) => filled,
        Err(NotFilled::Refused(reason)) => return Err(ToolError::Validation(reason)),
        Err(NotFilled::Missing(reason)) => {
            add_looks(&mut valid, &experiment, &experiment, policy);
            return Ok(format!(
                "{valid}\nWarning: the values it is filled in with are not checked, and the tool \
                 policy judges the plan once its values are there: {reason}"
            ));
        }
    };
    valid_when_filled(&filled).map_err(ToolError::Validation)?;
    clear_before_run(&filled, tool_policy, &experiment, runs_here)
        .map_err(ToolError::Validation)?;
    add_looks(&mut valid, &experiment, &filled, policy);
    let missing = tool_policy
        .as_ref()
        .ok()
        .and_then(|policy| tumult_exec::check::missing_programs(&filled, policy));
    Ok(match missing {
        Some(missing) => {
            format!("{valid}\nWarning: a run on this machine is refused: {missing}")
        }
        None => valid,
    })
}

/// Add to `said` where the checks of the experiment look from, one line
/// each, as `tumult validate` says it. Without a tool policy the plugins are
/// not known, and nothing is added.
fn add_looks(
    said: &mut String,
    written: &tumult_core::types::Experiment,
    filled: &tumult_core::types::Experiment,
    policy: Option<&tumult_core::tool_policy::ToolPolicy>,
) {
    let Some(policy) = policy else {
        return;
    };
    let plugins = tumult_exec::policy::plugins_of(policy);
    for line in tumult_exec::layer::looks_from(written, filled, &plugins) {
        said.push('\n');
        said.push_str(&line);
    }
}

/// The experiment in the file at `path`, and a warning on a new line when the
/// file is in a form that only the versions up to 3.1.1 read, else no text.
fn parse_file(path: &str) -> Result<(tumult_core::types::Experiment, String), ToolError> {
    use tumult_core::types::Experiment;
    let content = read_text(Path::new(path))?;
    let experiment = tumult_core::engine::parse_experiment(&content)
        .map_err(|e| ToolError::Parse(e.to_string()))?;
    let old_form = tumult_core::toon::old_form::<Experiment>(&content)
        .map_or_else(String::new, |said| {
            format!("\nWarning: the file is in {said}")
        });
    Ok((experiment, old_form))
}

/// The text of the experiment or the `GameDay` in the file at `path`. No more
/// is read than the daemon takes, whatever the file says of its size.
///
/// # Errors
///
/// Returns a [`ToolError`] when the file cannot be read or holds more.
pub(super) fn read_text(path: &Path) -> Result<String, ToolError> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(MAX_DEFINITION_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_DEFINITION_BYTES {
        return Err(ToolError::InvalidInput(
            "the file is too large: an experiment or a GameDay may have 1 MB. Check that the \
             path leads to the right file"
                .into(),
        ));
    }
    Ok(text)
}

/// The text of the definition at `path`, which the call names `named`, to
/// send to the daemon.
///
/// # Errors
///
/// Returns why it is not read, in the name of the call.
pub fn read_definition(path: &str, named: &str) -> Result<String, ToolError> {
    read_text(Path::new(path)).map_err(|error| {
        let why = match error {
            ToolError::Io(error) => error.to_string(),
            ToolError::InvalidInput(why) => why,
            other => other.to_string(),
        };
        ToolError::InvalidInput(format!("{named}: {why}"))
    })
}

/// What `tumult run --dry-run` says of the experiment at `experiment_path`
/// with the template values `vars` and the SLO files `slo_paths`: the same
/// checks and the same words. Nothing starts.
///
/// # Errors
///
/// Returns a [`ToolError`] with the reason when a run would be refused.
pub fn dry_run(
    experiment_path: &str,
    vars: &std::collections::BTreeMap<String, String>,
    slo_paths: &[String],
    tool_policy: &tumult_exec::TakenPolicy,
) -> Result<LookedAt, ToolError> {
    let vars = &vars.clone().into_iter().collect();
    let (written, old_form) = parse_file(experiment_path)?;
    check_before_run(&written, vars, tool_policy).map_err(ToolError::Validation)?;
    let filled = filled_from_host(&written, vars, tool_policy).map_err(
        |(NotFilled::Refused(said) | NotFilled::Missing(said))| ToolError::Validation(said),
    )?;
    let slos = read_slos(slo_paths)?;
    let cleared = check_filled(&filled, &written, &slos, tool_policy)
        .map_err(|(Filled::Invalid(said) | Filled::Refused(said))| ToolError::Validation(said))?;
    // The plan as it is written: a value of the host is not shown.
    Ok(LookedAt {
        plan: tumult_exec::plan_text::dry_run(&written, &cleared.admin) + &old_form,
        lacks: tumult_intelligence::agent_policy::lacks(
            &written,
            tumult_intelligence::agent_policy::Asked {
                environment: None,
                policy: tool_policy.as_ref().ok().map(AsRef::as_ref),
            },
        ),
    })
}

/// A plan that a dry run on this machine clears.
#[derive(Debug)]
pub struct LookedAt {
    /// The plan, as `tumult run --dry-run` prints it.
    pub plan: String,
    /// What a daemon would refuse it for, when an agent asks it for the run.
    pub lacks: Vec<tumult_intelligence::agent_policy::Lack>,
}

/// Every check of `tumult run` before the first step of `experiment` with
/// the template values `vars`: the file, and what its steps, guards and
/// controls call. The script plugins are those that may run under
/// `tool_policy`. What was left out is logged, so a refused plugin folder
/// does not silently shrink the plugins there are.
pub(super) fn check_before_run(
    experiment: &tumult_core::types::Experiment,
    vars: &std::collections::HashMap<String, String>,
    tool_policy: &tumult_exec::TakenPolicy,
) -> Result<(), String> {
    let policy = tool_policy
        .as_ref()
        .map_err(|reason| format!("the run is refused: {reason}"))?;
    let warn = |warning: &str| {
        tracing::warn!(
            name: "mcp.plugin.discovery.warning",
            { warning = %warning },
            "a script plugin was left out"
        );
    };
    if let Some(warning) = tumult_plugin::discovery::plugin_path_warning() {
        warn(&warning);
    }
    tumult_exec::check::check_under(experiment, vars, policy, warn).map_err(|e| e.to_string())
}

/// Why the values of an experiment were not filled in.
enum NotFilled {
    /// The tool policy keeps one from the run.
    Refused(String),
    /// One is not on this machine, or can not be filled in.
    Missing(String),
}

/// `experiment` with the template values `vars` and the values of this host
/// filled in, as far as the tool policy lists them.
fn filled_from_host(
    experiment: &tumult_core::types::Experiment,
    vars: &std::collections::HashMap<String, String>,
    tool_policy: &tumult_exec::TakenPolicy,
) -> Result<tumult_core::types::Experiment, NotFilled> {
    let sources = read_host(experiment, vars, tool_policy, "").map_err(|said| {
        if said.starts_with(NOT_RESOLVED) {
            return NotFilled::Missing(said);
        }
        NotFilled::Refused(said)
    })?;
    let secrets = tumult_core::engine::flatten_secrets(&sources.secrets);
    tumult_core::engine::fill_in(experiment.clone(), vars, &sources.config, &secrets)
        .map_err(|e| NotFilled::Missing(format!("failed to apply template variables: {e}")))
}

/// Reads the SLO files `paths` of `slo_paths`.
pub(super) fn read_slos(
    paths: &[String],
) -> Result<Vec<tumult_core::slo::SloDefinition>, ToolError> {
    paths
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).map_err(|e| {
                ToolError::Validation(format!("cannot read the SLO file {path}: {e}"))
            })?;
            tumult_core::slo::SloDefinition::from_yaml(&text)
                .map_err(|e| ToolError::Validation(format!("{path} is not valid: {e}")))
        })
        .collect()
}

/// Checks that each SLO an objective of `experiment` names is one of
/// `slos`, before any step runs.
/// The refusal names the objective and the SLO as `written`, the
/// experiment as written, names them: never a value that was filled in.
pub(super) fn check_slos(
    experiment: &tumult_core::types::Experiment,
    slos: &[tumult_core::slo::SloDefinition],
    written: &tumult_core::types::Experiment,
) -> Result<(), String> {
    tumult_core::slo::check_named(&experiment.nfr, slos).map_err(|unknown| {
        tracing::info!(
            name: "mcp.experiment.slo_refused",
            target: tumult_otel::logging::SERVICE_ONLY,
            { reason = %unknown },
            "an objective names an SLO no slo_path holds"
        );
        format!("{}: give its file in slo_paths", unknown.as_in(written))
    })
}

/// Checks the filled `experiment` as `tumult validate` checks a file. The
/// refusal holds no value; the log of the server has the full text.
fn valid_when_filled(experiment: &tumult_core::types::Experiment) -> Result<(), String> {
    tumult_core::engine::validate_filled(experiment).map_err(|error| {
        tracing::info!(
            name: "mcp.experiment.filled_invalid",
            target: tumult_otel::logging::SERVICE_ONLY,
            { reason = %error.with_values() },
            "the experiment, its values filled in, is not valid"
        );
        error.to_string()
    })
}

/// The checks of the filled `experiment` before its first step. Each
/// refusal goes to the caller in fixed words and the names of `written`,
/// the experiment as written: never a value that was filled in. The full
/// text goes to the log of the server.
pub(super) fn check_filled(
    experiment: &tumult_core::types::Experiment,
    written: &tumult_core::types::Experiment,
    slos: &[tumult_core::slo::SloDefinition],
    policy: &tumult_exec::TakenPolicy,
) -> Result<Cleared, Filled> {
    valid_when_filled(experiment).map_err(Filled::Invalid)?;
    // Each SLO an objective names must be in a file of slo_paths.
    check_slos(experiment, slos, written).map_err(Filled::Invalid)?;
    clear_before_run(experiment, policy, written, true).map_err(Filled::Refused)
}

/// A plan the tool policy lets run.
pub(super) struct Cleared {
    /// The policy, for the load of the run.
    pub(super) policy: std::sync::Arc<tumult_core::tool_policy::ToolPolicy>,
    /// One line for each step that runs under an entry of the admin.
    pub(super) admin: Vec<String>,
}

/// Why a filled plan may not start, in the words a caller gets.
pub(super) enum Filled {
    /// A check of the filled experiment fails.
    Invalid(String),
    /// The tool policy refuses it.
    Refused(String),
}

/// Parameters for [`run_experiment`].
pub struct RunExperimentRequest<'a> {
    /// Path to the experiment `.toon` file (already resolved/contained).
    pub experiment_path: &'a str,
    /// One of `on-deviation`, `always`, `never`.
    pub rollback_strategy: &'a str,
    /// Where the journal is written (already resolved/contained).
    pub journal_path: &'a Path,
    /// Replace a journal already at `journal_path` (parity with the CLI's
    /// `--force`); without it such a journal is kept and the run refused.
    pub force: bool,
    /// Analytics store the journal is ingested into (unless `no_ingest`).
    pub store_path: &'a str,
    /// Skip analytics-store ingestion (parity with the CLI's `--no-ingest`).
    pub no_ingest: bool,
    /// Text content format: `json` (default) or `toon`.
    pub format: &'a str,
    /// Optional `OTel` context to link the root `resilience.experiment` span
    /// to an upstream caller (e.g. an MCP tool span).
    pub parent_context: Option<opentelemetry::Context>,
    /// The SLO files the objectives may name, as `--slo` of `tumult run`
    /// (already resolved/contained).
    pub slo_paths: &'a [String],
    /// The tool policy the run is judged by, as the caller took it: the
    /// file of the operator for the server, the file of its user for the
    /// CLI. Nothing a call sends names it.
    pub tool_policy: &'a tumult_exec::TakenPolicy,
}

/// How the error of a value that is not on this host starts.
pub(super) const NOT_RESOLVED: &str = "failed to resolve";

/// The configuration and the secrets of `experiment`, read of this host
/// only as the tool policy of the server lists them: a variable under
/// `env_names`, a secret file in a folder under `secret_sources`, each as
/// the value of a step argument or of a step env entry. `what` names the
/// experiment in an error of the configuration or the secrets, which starts
/// with [`NOT_RESOLVED`].
///
/// # Errors
///
/// The refusal of the policy, which names the values as the experiment
/// writes them and the command of the admin, never a value; or why a
/// value that the policy lists could not be read.
pub(crate) fn read_host(
    experiment: &tumult_core::types::Experiment,
    vars: &std::collections::HashMap<String, String>,
    policy: &tumult_exec::TakenPolicy,
    what: &str,
) -> Result<tumult_core::engine::Sources, String> {
    use tumult_core::engine::{read_sources, SourcesError};
    let policy = policy
        .as_ref()
        .map_err(|reason| format!("the run is refused: {reason}"))?;
    read_sources(experiment, vars, policy).map_err(|error| match error {
        SourcesError::Refused(refusal) => refusal.to_string(),
        SourcesError::Config(e) => format!("{NOT_RESOLVED} configuration{what}: {e}"),
        SourcesError::Secrets(e) => format!("{NOT_RESOLVED} secrets{what}: {e}"),
    })
}

/// The verdict of the tool policy on the plan, its values filled in, before
/// the journal and the first step. It names every refused step and its
/// rule, never a value. With `runs_here` a program that is not on this
/// machine refuses the plan too, before the first fault.
///
/// # Errors
///
/// Returns the reason when the policy was not taken or refuses a step.
fn clear_before_run(
    experiment: &tumult_core::types::Experiment,
    policy: &tumult_exec::TakenPolicy,
    written: &tumult_core::types::Experiment,
    runs_here: bool,
) -> Result<Cleared, String> {
    let policy = policy
        .as_ref()
        .map_err(|reason| format!("the run is refused: {reason}"))?;
    let judged = if runs_here {
        tumult_exec::check::clear_to_start(experiment, policy)
    } else {
        tumult_exec::check::clear_plan(experiment, policy)
    };
    match judged {
        Ok(admin) => Ok(Cleared {
            policy: policy.clone(),
            admin,
        }),
        Err(tumult_exec::check::CheckError::Refused { full, refusal }) => {
            tracing::info!(
                name: "mcp.experiment.tool_policy_refused",
                target: tumult_otel::logging::SERVICE_ONLY,
                { reason = %full },
                "the tool policy refuses the plan"
            );
            Err(refusal.named_in(written))
        }
        Err(other) => Err(other.to_string()),
    }
}

/// Parse a rollback strategy string strictly.
///
/// # Errors
///
/// Returns [`ToolError::InvalidInput`] listing the valid values when the
/// string is not one of `on-deviation`, `always`, `never`.
fn parse_rollback_strategy(
    strategy: &str,
) -> Result<tumult_core::execution::RollbackStrategy, ToolError> {
    use tumult_core::execution::RollbackStrategy;
    match strategy {
        "on-deviation" => Ok(RollbackStrategy::OnDeviation),
        "always" => Ok(RollbackStrategy::Always),
        "never" => Ok(RollbackStrategy::Never),
        other => Err(ToolError::InvalidInput(format!(
            "unknown rollback_strategy '{other}'; valid values: on-deviation, always, never"
        ))),
    }
}

/// What `tumult_run_experiment` can do about a journal that is already
/// there.
const RUN_WAYS_OUT: &str = "pass force: true to replace it, or choose another journal_path";

/// The error of a journal that could not be reserved or published, at
/// `stage`. One that is already there says `ways_out`, the arguments of the
/// tool.
pub(super) fn journal_error(
    error: &tumult_core::journal::JournalError,
    stage: &str,
    ways_out: &str,
) -> ToolError {
    if let tumult_core::journal::JournalError::Exists(path) = error {
        return ToolError::AlreadyExists(format!("journal {}; {ways_out}", path.display()));
    }
    ToolError::Execution(format!("{stage}: {error}"))
}

/// Refuse to replace a file at `path` that does not read as a `J`, which is
/// `what`. `force` puts a new journal in the place of an earlier one; it
/// does not write over an experiment, or any other file a call names.
pub(super) fn check_replaces<J: serde::de::DeserializeOwned>(
    path: &Path,
    what: &str,
) -> Result<(), ToolError> {
    if !path.exists() {
        return Ok(());
    }
    let refused = |reason: String| {
        ToolError::InvalidInput(format!(
            "{} is not {what}, and force replaces only {what}: {reason}",
            path.display()
        ))
    };
    let content = std::fs::read_to_string(path).map_err(|e| refused(e.to_string()))?;
    tumult_core::toon::read::<J>(&content)
        .map(drop)
        .map_err(|e| refused(e.to_string()))
}

/// Run an experiment, persist the journal, and ingest it into the analytics
/// store (mirroring `tumult run`'s journal write + auto-ingest behavior).
///
/// Returns a [`StructuredReport`]: the structured object always contains
/// `journal` (the full journal as JSON), `journal_path`, and `ingestion`
/// (`ingested` | `duplicate` | `skipped` | `failed: <reason>`). The text
/// content is that object as pretty JSON (`format: "json"`, default) or the
/// journal encoded as TOON (`format: "toon"`); either is capped at 512 KiB.
/// For a run that could not be stored, a line before it says so, with the
/// path of the journal and how to store it.
///
/// Ingestion failures are reported in `ingestion` rather than failing the
/// call, matching the CLI's warning-only behavior. When another process,
/// such as a running tumultd, holds the lake at `store_path`, the journal
/// goes to the daemon of `TUMULT_DAEMON_URL`, as for `tumult run`.
///
/// For each SLO an objective names, the journal keeps the test advice the
/// SLO had when the run started (`advice_at_start` in `slo_impacts`). It
/// comes from the daemon when the journal goes there, and else from the
/// lake at `store_path`. An SLO without advice is logged, and the run runs.
///
/// # Errors
///
/// Returns a [`ToolError`] if the file cannot be read, parsed, or validated,
/// the rollback strategy or format is invalid, execution fails, or the
/// journal cannot be encoded or written. An SLO file that cannot be read or
/// is not valid, and an objective that names an SLO none of `slo_paths`
/// holds, are [`ToolError::Validation`] before anything runs. A journal already at
/// `journal_path` is [`ToolError::AlreadyExists`] without `force`, before
/// anything runs. A lake that another process holds, with no daemon URL
/// set, is [`ToolError::Store`] before anything runs.
pub fn run_experiment(request: RunExperimentRequest<'_>) -> Result<StructuredReport, ToolError> {
    use std::sync::Arc;
    use tumult_core::controls::{ControlRegistry, ProviderControl};
    use tumult_core::journal::{encode_journal, ExistingJournal, JournalOutput};
    use tumult_core::runner::{run_experiment as run, ActivityExecutor, RunConfig};
    use tumult_core::slo::note_advice_at_start;

    if request.format != "json" && request.format != "toon" {
        return Err(ToolError::InvalidInput(format!(
            "unsupported format '{}'; expected json or toon",
            request.format
        )));
    }
    let strategy = parse_rollback_strategy(request.rollback_strategy)?;

    // A run over MCP gets no template values. Same semantics as `tumult
    // run`: the configuration and the secrets resolve up front, and a
    // missing one fails the call.
    let written = parse_file(request.experiment_path)?.0;
    let no_vars = std::collections::HashMap::new();
    check_before_run(&written, &no_vars, request.tool_policy).map_err(ToolError::Validation)?;
    let experiment = filled_from_host(&written, &no_vars, request.tool_policy).map_err(
        |(NotFilled::Refused(said) | NotFilled::Missing(said))| ToolError::Validation(said),
    )?;
    let slos = read_slos(request.slo_paths)?;
    let tool_policy = check_filled(&experiment, &written, &slos, request.tool_policy)
        .map_err(|(Filled::Invalid(said) | Filled::Refused(said))| ToolError::Validation(said))?
        .policy;

    // A step of a service gets a value of the server only where its own
    // argument or env value names the placeholder: no variable is added.
    let injected_env = std::collections::HashMap::new();

    let executor: Arc<dyn ActivityExecutor> = Arc::new(crate::handler::ProcessExecutor::new(
        request.tool_policy,
        injected_env,
    ));

    // Wire experiment-declared controls into the registry so they actually
    // execute at lifecycle events (an empty registry would silently drop
    // them). Declared controls share the run's provider executor.
    let mut controls_registry = ControlRegistry::new();
    for control in &experiment.controls {
        controls_registry.register(Box::new(ProviderControl::new(
            control.clone(),
            executor.clone(),
        )));
    }
    let controls = Arc::new(controls_registry);
    let config = RunConfig {
        version_resolver: None,
        baseline_mode: tumult_core::runner::BaselineMode::default(),
        rollback_strategy: strategy,
        cancellation_token: None,
        parent_context: request.parent_context,
        // The runner runs a declared load with the adapter of its tool.
        load_executor: None,
        slos,
        experiment_id: None,
        tool_policy,
        // No request of a daemon: the plan alone names its environment.
        asked_environment: None,
    };

    // One writer per lake, as for `tumult run`: where the journal goes is
    // decided before the journal is reserved and before any step.
    let store = RunStore::decide(request.no_ingest, Path::new(request.store_path))?;
    if request.force {
        check_replaces::<tumult_core::types::Journal>(request.journal_path, "a journal")?;
    }
    let output = JournalOutput::prepare(
        request.journal_path,
        ExistingJournal::replace_if(request.force),
    )
    .map_err(|e| journal_error(&e, "journal preflight failed", RUN_WAYS_OUT))?;
    // The band of each SLO the run names, read before its first step: the
    // journal says why the test ran then. A run is never held for it.
    let advice =
        super::run_advice::advice_at_start(&store, Path::new(request.store_path), &experiment);
    // The runner judges the plan again before its first step: its error
    // goes to the caller in the names of the experiment as written.
    let mut journal = run(&experiment, &executor, &controls, &config).map_err(|error| {
        tracing::info!(
            name: "mcp.experiment.runner_refused",
            target: tumult_otel::logging::SERVICE_ONLY,
            { reason = %error.with_values(&experiment) },
            "the run did not start"
        );
        ToolError::Execution(error.for_caller(Some(&written)))
    })?;
    note_advice_at_start(&mut journal.slo_impacts, &advice);

    // Persist the journal (CLI parity: `tumult run` always writes it).
    output
        .write(&encode_journal(&journal).map_err(|e| ToolError::Execution(e.to_string()))?)
        .map_err(|e| journal_error(&e, "failed to write journal", RUN_WAYS_OUT))?;

    // Auto-ingest into the persistent analytics store (CLI parity:
    // ingest failures are warnings, not run failures).
    let ingestion = store.store(&journal, &experiment);

    let mut structured = serde_json::Map::new();
    structured.insert(
        "journal".into(),
        serde_json::to_value(&journal).map_err(|e| ToolError::Execution(e.to_string()))?,
    );
    structured.insert(
        "journal_path".into(),
        serde_json::Value::String(request.journal_path.display().to_string()),
    );
    structured.insert(
        "ingestion".into(),
        serde_json::Value::String(ingestion.to_string()),
    );

    let text = if request.format == "toon" {
        encode_journal(&journal).map_err(|e| ToolError::Execution(e.to_string()))?
    } else {
        serde_json::to_string_pretty(&serde_json::Value::Object(structured.clone()))
            .map_err(|e| ToolError::Execution(e.to_string()))?
    };

    // A run that was not stored is said first, in words: a client may show
    // the text and not the field `ingestion`.
    let text = match store.how_to_store(&ingestion, request.journal_path) {
        Some(words) => format!("{words}\n\n{text}"),
        None => text,
    };
    Ok(StructuredReport {
        text: crate::tools::cap_text(text, "full journal persisted at journal_path"),
        structured,
    })
}

/// Create an experiment file from the starter template. With `plugin`,
/// its first step reads a probe of that script plugin.
///
/// # Errors
///
/// Returns [`ToolError::AlreadyExists`] if the file already exists,
/// [`ToolError::InvalidInput`] if no installed script plugin `plugin` has
/// a probe, or [`ToolError::Io`] if the file cannot be written.
pub fn create_experiment(output_path: &str, plugin: Option<&str>) -> Result<String, ToolError> {
    create_experiment_from(output_path, plugin, || {
        Ok::<_, std::convert::Infallible>(tumult_authoring::build_catalog())
    })
}

/// [`create_experiment`], with the fault catalog from `catalog`.
fn create_experiment_from<E: std::fmt::Display>(
    output_path: &str,
    plugin: Option<&str>,
    catalog: impl FnOnce() -> Result<tumult_authoring::FaultCatalog, E>,
) -> Result<String, ToolError> {
    let path = Path::new(output_path);
    if path.exists() {
        return Err(ToolError::AlreadyExists(format!(
            "{output_path} already exists"
        )));
    }

    let experiment = match plugin {
        None => tumult_authoring::starter(),
        Some(plugin) => {
            let catalog = catalog().map_err(|e| ToolError::Execution(e.to_string()))?;
            tumult_authoring::starter_for(&catalog, plugin)
        }
    }
    .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
    let toon = tumult_authoring::encode_experiment(&experiment)
        .map_err(|e| ToolError::Execution(e.to_string()))?;

    std::fs::write(path, &toon)?;
    Ok(format!("Created {output_path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_support::write_valid_experiment;
    use tempfile::TempDir;

    /// A run in this process, with no daemon to send the journal to.
    /// Other tests set the variable, so each run holds the environment. A
    /// test that holds it already calls `super::run_experiment`: a second
    /// guard on one thread waits for itself.
    fn run_experiment(request: RunExperimentRequest<'_>) -> Result<StructuredReport, ToolError> {
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.remove("TUMULT_DAEMON_URL");
        super::run_experiment(request)
    }

    // ── validate_experiment ───────────────────────────────────

    /// The answer of the tool on a machine that runs the experiment at
    /// `path`, whose operator allows its steps.
    fn validated(path: &str) -> Result<String, ToolError> {
        validate_experiment(path, crate::tools::test_support::tools_beside(path), true)
    }

    #[test]
    fn validate_valid_experiment_succeeds() {
        let dir = TempDir::new().unwrap();
        let path = write_valid_experiment(dir.path());
        let result = validated(&path);
        assert!(result.is_ok());
        assert!(result.unwrap().contains("MCP test experiment"));
    }

    /// A `${...}` that nothing fills reaches its step as it stands. The
    /// tool refuses it, as `tumult validate` does.
    #[test]
    fn validate_refuses_a_placeholder_that_nothing_fills() {
        let dir = TempDir::new().unwrap();
        let path = write_valid_experiment(dir.path());
        let text = std::fs::read_to_string(&path).unwrap();
        let drain = text.replacen("MCP test experiment", "drain ${zone_a_node}", 1);
        std::fs::write(&path, drain).unwrap();

        let err = validated(&path).unwrap_err();

        assert!(matches!(err, ToolError::Validation(_)), "{err}");
        assert!(
            err.to_string()
                .contains("nothing gives a value to ${zone_a_node}. "),
            "{err}"
        );
    }

    #[test]
    fn validate_refuses_a_dora_requirement_the_registry_does_not_know() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("mapped.toon");
        let mapped = |id: &str| {
            format!(
                "title: Mapped\nregulatory:\n  frameworks[1]: DORA\n  requirements[1]:\n    \
                 - id: {id}\n      description: d\n      evidence: e\nmethod[1]:\n  - name: a\n    \
                 activity_type: action\n    provider:\n      type: process\n      path: \
                 \"true\"\nrollbacks[0]:\n"
            )
        };
        std::fs::write(&path, mapped("dora.art12.9")).unwrap();
        let err = validated(path.to_str().unwrap()).unwrap_err();
        assert!(
            err.to_string().contains("did you mean 'dora.art12'?"),
            "{err}"
        );
        std::fs::write(&path, mapped("Art. 12(1)")).unwrap();
        assert!(validated(path.to_str().unwrap()).is_ok());
    }

    #[test]
    fn validate_nonexistent_file_returns_error() {
        let result = validated("/nonexistent/file.toon");
        assert!(result.is_err());
    }

    #[test]
    fn validate_invalid_toon_returns_error() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("bad.toon");
        std::fs::write(&path, "not valid toon {{{").unwrap();
        let result = validated(path.to_str().unwrap());
        assert!(result.is_err());
    }

    /// A load whose program is not here: refused where the run starts here,
    /// and a warning where a daemon runs it.
    #[test]
    fn validate_refuses_a_missing_program_only_where_this_machine_runs_the_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("load.toon");
        std::fs::write(
            &path,
            "title: load\nload:\n  tool: oha\n  script: \"http://127.0.0.1:9/\"\n  vus: 1\n  \
             duration_s: 1.0\nmethod[1]:\n  - name: rest\n    activity_type: action\n    \
             provider:\n      type: native\n      plugin: tumult-hold\n      function: noop\n      \
             arguments:\n        text: nothing\n",
        )
        .unwrap();
        let path = path.to_str().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("TUMULT_OHA_BINARY", dir.path().join("no-oha"));
        let policy = Ok(crate::tools::test_support::tools_in_with_hosts(
            dir.path(),
            &["127.0.0.1:9"],
        ));

        let here = validate_experiment(path, &policy, true).unwrap_err();
        let there = validate_experiment(path, &policy, false).unwrap();

        let missing = "the load needs the program oha, and Tumult did not find it";
        assert!(here.to_string().contains(missing), "{here}");
        assert!(there.starts_with("Valid: "), "{there}");
        assert!(there.contains(&format!("is refused: {missing}")), "{there}");
    }

    /// The value of the address comes from the environment: with it and
    /// without it the answer says where the checks look from, as far as it
    /// is known, and never shows the address.
    #[test]
    fn validate_says_where_the_checks_look_from_and_hides_the_address() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("look.toon");
        std::fs::write(
            &path,
            "title: look\nconfiguration:\n  page:\n    type: env\n    key: MCP_LAB_PAGE\n\
             method[1]:\n  - name: ask\n    activity_type: probe\n    provider:\n      type: \
             native\n      plugin: tumult-http\n      function: check\n      arguments:\n        \
             url: \"${config.page}\"\n",
        )
        .unwrap();
        let path = path.to_str().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        let admin = dir.path().join("tools.toon");
        let listed = tumult_core::tool_policy::PolicyFile {
            env_names: vec!["MCP_LAB_PAGE".into()],
            http_hosts: vec!["127.0.0.1:9".into()],
            ..Default::default()
        };
        std::fs::write(&admin, listed.to_toon().unwrap()).unwrap();
        std::fs::set_permissions(&admin, std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .unwrap();
        let reader = tumult_core::tool_policy::Reader::Service {
            operator: Some(admin),
        };
        let policy: tumult_exec::TakenPolicy = Ok(std::sync::Arc::new(
            tumult_core::tool_policy::ToolPolicy::load(&reader).unwrap(),
        ));

        env.set("MCP_LAB_PAGE", "http://127.0.0.1:9/inner/health");
        let here = validate_experiment(path, &policy, false).unwrap();
        env.remove("MCP_LAB_PAGE");
        let not_here = validate_experiment(path, &policy, false).unwrap();

        assert!(here.contains("\nLooks from: Told (1 check)\n"), "{here}");
        assert!(
            here.contains("No check looks from outside, as a user does"),
            "{here}"
        );
        assert!(!here.contains("inner"), "{here}");
        assert!(
            not_here.contains("\nLooks from: not known yet\n"),
            "{not_here}"
        );
    }

    #[test]
    fn validate_warns_of_a_value_that_is_not_here_and_refuses_one_the_policy_keeps() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zone.toon");
        std::fs::write(
            &path,
            "title: zone\nconfiguration:\n  zone:\n    type: env\n    key: MCP_LAB_ZONE\n\
             method[1]:\n  - name: rest\n    activity_type: action\n    provider:\n      type: \
             native\n      plugin: tumult-hold\n      function: noop\n      arguments:\n        \
             text: \"${config.zone}\"\n",
        )
        .unwrap();
        let path = path.to_str().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.remove("MCP_LAB_ZONE");
        let policy_of = |names: &[&str]| -> tumult_exec::TakenPolicy {
            let admin = dir.path().join("admin");
            std::fs::create_dir_all(&admin).unwrap();
            Ok(tumult_test_utils::tool_policy_listing(
                &admin,
                names,
                &[],
                &[],
            ))
        };

        let missing = validate_experiment(path, &policy_of(&["MCP_LAB_ZONE"]), true).unwrap();
        let kept = validate_experiment(path, &policy_of(&[]), true).unwrap_err();

        assert!(missing.contains("Warning: "), "{missing}");
        assert!(missing.contains("MCP_LAB_ZONE"), "{missing}");
        assert!(missing.contains("are not checked"), "{missing}");
        assert!(matches!(kept, ToolError::Validation(_)), "{kept}");
        assert!(kept.to_string().contains("allow-env"), "{kept}");
    }

    /// The version is too long only once the value is there.
    #[test]
    fn validate_and_the_dry_run_check_the_file_with_its_values_filled_in() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("version.toon");
        let value = "v".repeat(129);
        std::fs::write(
            &path,
            format!(
                "title: version\ntarget:\n  system: shop\n  version: \"${{config.v}}\"\n\
                 configuration:\n  v:\n    type: inline\n    value: \"{value}\"\nmethod[1]:\n  \
                 - name: rest\n    activity_type: action\n    provider:\n      type: native\n      \
                 plugin: tumult-hold\n      function: noop\n      arguments:\n        text: \
                 nothing\n"
            ),
        )
        .unwrap();
        let path = path.to_str().unwrap();
        let policy = crate::tools::test_support::tools_beside(path);

        let checked = validate_experiment(path, policy, true).unwrap_err();
        let looked = dry_run(path, &std::collections::BTreeMap::new(), &[], policy).unwrap_err();

        assert_eq!(checked.to_string(), looked.to_string());
        let said = checked.to_string();
        assert!(
            said.contains("its values filled in, is not valid"),
            "{said}"
        );
        assert!(!said.contains(&value), "{said}");
    }

    #[test]
    fn validate_and_the_dry_run_say_what_to_write_in_a_file_of_an_old_form() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("old.toon");
        let toon = |gap: &str| {
            format!(
                "title: old\nmethod[1]:\n  - name: rest\n    activity_type: action\n    \
                 provider:\n      type: native\n      plugin: tumult-hold\n{gap}      function: \
                 noop\n      arguments:\n        text: nothing\n"
            )
        };
        let warning = "\nWarning: the file is in an old form that a later release will not read: line 8: remove \
                       the blank line";
        for (gap, warned) in [("\n", true), ("", false)] {
            std::fs::write(&path, toon(gap)).unwrap();
            let path = path.to_str().unwrap();
            let policy = crate::tools::test_support::tools_beside(path);

            let valid = validate_experiment(path, policy, true).unwrap();
            let no_vars = std::collections::BTreeMap::new();
            let looked = dry_run(path, &no_vars, &[], policy).unwrap().plan;

            assert_eq!(valid.contains(warning), warned, "{valid}");
            assert_eq!(looked.contains(warning), warned, "{looked}");
        }
    }

    // ── dry_run ───────────────────────────────────────────────

    #[test]
    fn a_dry_run_fills_the_placeholders_and_shows_the_plan_as_it_is_written() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zone.toon");
        std::fs::write(
            &path,
            "title: \"drain ${zone}\"\nmethod[1]:\n  - name: rest\n    activity_type: action\n    \
             provider:\n      type: native\n      plugin: tumult-hold\n      function: noop\n      \
             arguments:\n        text: nothing\n",
        )
        .unwrap();
        let path = path.to_str().unwrap();
        let policy = crate::tools::test_support::tools_beside(path);
        let vars = std::collections::BTreeMap::from([("zone".to_string(), "a-1".to_string())]);

        let said = dry_run(path, &vars, &[], policy).unwrap().plan;
        let unfilled = dry_run(path, &std::collections::BTreeMap::new(), &[], policy).unwrap_err();

        assert!(said.contains("Experiment: drain ${zone}\n"), "{said}");
        assert!(said.contains("  1. rest (Action)\n"), "{said}");
        assert!(unfilled.to_string().contains("${zone}"), "{unfilled}");
    }

    #[test]
    fn a_file_over_the_limit_is_neither_validated_nor_dry_run() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("big.toon");
        let bytes = usize::try_from(MAX_DEFINITION_BYTES).unwrap();
        std::fs::write(&path, format!("title: t\n{}", "#\n".repeat(bytes / 2))).unwrap();
        let path = path.to_str().unwrap();
        let policy = crate::tools::test_support::tools_beside(path);

        let valid = validate_experiment(path, policy, true).unwrap_err();
        let no_vars = std::collections::BTreeMap::new();
        let looked = dry_run(path, &no_vars, &[], policy).unwrap_err();

        for said in [valid.to_string(), looked.to_string()] {
            assert!(said.contains("may have 1 MB"), "{said}");
        }
    }

    #[test]
    fn a_definition_over_the_limit_of_the_daemon_is_not_read() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("big.toon");
        let bytes = usize::try_from(MAX_DEFINITION_BYTES).unwrap();
        std::fs::write(&path, "x".repeat(bytes)).unwrap();
        let read = |path: &Path| read_definition(path.to_str().unwrap(), "big.toon");
        assert_eq!(read(&path).unwrap().len(), bytes);

        std::fs::write(&path, "x".repeat(bytes + 1)).unwrap();
        let refused = read(&path).unwrap_err().to_string();
        std::fs::remove_file(&path).unwrap();
        let gone = read(&path).unwrap_err().to_string();

        assert!(
            refused.contains("big.toon: the file is too large"),
            "{refused}"
        );
        for said in [refused, gone] {
            assert!(!said.contains(dir.path().to_str().unwrap()), "{said}");
        }
    }

    // ── run_experiment ────────────────────────────────────────

    /// Build a run request with journal + store inside `dir`.
    fn run_request<'a>(
        experiment_path: &'a str,
        strategy: &'a str,
        journal_path: &'a std::path::Path,
        store_path: &'a str,
        no_ingest: bool,
        format: &'a str,
    ) -> RunExperimentRequest<'a> {
        RunExperimentRequest {
            experiment_path,
            rollback_strategy: strategy,
            journal_path,
            force: false,
            store_path,
            no_ingest,
            format,
            parent_context: None,
            slo_paths: &[],
            tool_policy: crate::tools::test_support::tools_beside(experiment_path),
        }
    }

    /// An SLO of the probe `health-check`: it answers for 99 % of its
    /// samples.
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

    /// An experiment in `dir` whose first step leaves the file
    /// `first-step-ran`, with an objective that names the SLO
    /// `health-availability`; its path.
    fn naming_the_slo(dir: &std::path::Path) -> String {
        let path = dir.join("slo-run.toon");
        std::fs::write(
            &path,
            format!(
                "title: SLO run\nnfr[1]:\n  - id: health-up\n    kind: error_rate\n    \
                 metric: during.error_rate\n    operator: lte\n    threshold: 0.5\n    \
                 slo: health-availability\nmethod[1]:\n  - name: mark\n    activity_type: action\n    \
                 provider:\n      type: process\n      path: touch\n      arguments[1]: {}\n",
                dir.join("first-step-ran").display()
            ),
        )
        .unwrap();
        path.to_str().unwrap().to_string()
    }

    /// A value from a secret or from the environment of the server never
    /// comes back to the caller in an error: not from the parse, not from
    /// the fill, not from the checks of the filled experiment.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_gives_the_caller_no_value_of_the_server_in_an_error() {
        const VALUE: &str = "([value-of-the-server";
        let dir = TempDir::new().unwrap();
        let secret = dir.path().join("token");
        std::fs::write(&secret, VALUE).unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_LAB_ZONE", VALUE);
        let sources = format!(
            "configuration:\n  zone:\n    type: env\n    key: MCP_LAB_ZONE\nsecrets:\n  \
             vault:\n    token:\n      type: file\n      path: {}\n",
            secret.display()
        );
        let path = dir.path().join("valued.toon");
        let journal_path = dir.path().join("journal.toon");
        for placeholder in ["${secrets.vault.token}", "${config.zone}"] {
            for (version, kind, pattern) in [
                (placeholder, "action", "ok"),
                ("v1", placeholder, "ok"),
                ("v1", "probe", placeholder),
            ] {
                std::fs::write(
                    &path,
                    format!(
                        "title: valued\nversion: \"{version}\"\n{sources}method[1]:\n  - name: a\n    \
                         activity_type: \"{kind}\"\n    provider:\n      type: native\n      \
                         plugin: tumult-http\n      function: get\n    tolerance:\n      type: \
                         regex\n      pattern: \"{pattern}\"\nrollbacks[0]:\n"
                    ),
                )
                .unwrap();

                let err = super::run_experiment(run_request(
                    path.to_str().unwrap(),
                    "on-deviation",
                    &journal_path,
                    "unused",
                    true,
                    "json",
                ))
                .unwrap_err();

                let said = err.to_string();
                assert!(!said.contains(VALUE), "{version} {kind} {pattern}: {said}");
            }
        }
    }

    /// A step name or an SLO id that a value of the server fills in comes
    /// back to the caller as its placeholder: in the refusal of the tool
    /// policy and in the check of the SLOs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_names_a_filled_step_or_slo_by_its_placeholder() {
        const VALUE: &str = "name-value-of-the-server";
        const SECRET: &str = "token-value-of-the-server";
        let dir = TempDir::new().unwrap();
        let secret = dir.path().join("token");
        std::fs::write(&secret, SECRET).unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_LAB_NAME", VALUE);
        let sources = format!(
            "configuration:\n  name:\n    type: env\n    key: MCP_LAB_NAME\nsecrets:\n  \
             vault:\n    token:\n      type: file\n      path: {}\n",
            secret.display()
        );
        let path = dir.path().join("named.toon");
        let journal_path = dir.path().join("journal.toon");
        let no_policy_file: tumult_exec::TakenPolicy = Ok(std::sync::Arc::new(
            tumult_core::tool_policy::ToolPolicy::without_file(),
        ));
        for placeholder in ["${secrets.vault.token}", "${config.name}"] {
            // A process step no entry allows, and an objective that names
            // an SLO no slo_path holds (checked before the tool policy).
            let refused_step = format!(
                "title: named\n{sources}method[1]:\n  - name: \"step-{placeholder}\"\n    \
                 activity_type: action\n    provider:\n      type: process\n      path: \
                 \"true\"\nrollbacks[0]:\n"
            );
            let unknown_slo = format!(
                "title: named\n{sources}nfr[1]:\n  - id: errors\n    kind: error_rate\n    \
                 metric: during.error_rate\n    operator: lte\n    threshold: 0.5\n    slo: \
                 \"{placeholder}\"\nmethod[1]:\n  - name: a\n    activity_type: action\n    \
                 provider:\n      type: process\n      path: \"true\"\nrollbacks[0]:\n"
            );
            for toon in [refused_step, unknown_slo] {
                std::fs::write(&path, &toon).unwrap();

                let err = super::run_experiment(RunExperimentRequest {
                    // No policy file: a process step is refused.
                    tool_policy: &no_policy_file,
                    ..run_request(
                        path.to_str().unwrap(),
                        "on-deviation",
                        &journal_path,
                        "unused",
                        true,
                        "json",
                    )
                })
                .unwrap_err();

                let said = err.to_string();
                assert!(!said.contains(VALUE), "{toon}: {said}");
                assert!(!said.contains(SECRET), "{toon}: {said}");
                assert!(said.contains(placeholder), "{toon}: {said}");
            }
        }
    }

    /// A run of a plugin of an admin folder that changed is refused with
    /// the name of the plugin; the folder of the host is not named.
    #[test]
    fn a_refused_admin_plugin_is_named_to_the_caller_without_its_folder() {
        let dir = TempDir::new().unwrap();
        let _env = crate::tools::test_support::catalog_guard(dir.path(), &[("p", &["do_thing"])]);
        let policy = policy_with_plugin_p(dir.path());
        crate::tools::test_support::change_after_it_was_allowed(dir.path(), "p");
        let toon = "title: admin plugin\ndescription: one step\nmethod[1]:\n  - name: act\n    \
                    activity_type: action\n    provider:\n      type: script\n      plugin: p\n      \
                    function: do_thing\nrollbacks[0]:\n";

        let said = refusal_under(&policy, dir.path(), toon);

        assert!(
            said.contains("the plugin 'p' of an admin folder changed: "),
            "{said}"
        );
        assert!(
            said.contains("tumult tools allow-plugin <folder>"),
            "{said}"
        );
        assert!(!said.contains(&dir.path().display().to_string()), "{said}");
    }

    /// A plugin folder that was refused because others could write a file
    /// of it passes the check before a run once the file is fixed.
    #[cfg(unix)]
    #[test]
    fn a_plugin_folder_fixed_after_a_refusal_passes_the_check_before_a_run() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = TempDir::new().unwrap();
        let _env = crate::tools::test_support::catalog_guard(dir.path(), &[("p", &["do_thing"])]);
        let policy = policy_with_plugin_p(dir.path());
        let manifest = dir.path().join("catalog/p/plugin.toon");
        let toon = "title: admin plugin\ndescription: one step\nmethod[1]:\n  - name: act\n    \
                    activity_type: action\n    provider:\n      type: script\n      plugin: p\n      \
                    function: do_thing\nrollbacks[0]:\n";
        std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o666)).unwrap();

        let refused = refusal_under(&policy, dir.path(), toon);
        std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o644)).unwrap();
        let fixed = refusal_under(&policy, dir.path(), toon);

        assert!(
            refused.contains("names the plugin 'p', and Tumult has no script plugin"),
            "{refused}"
        );
        assert!(
            !fixed.contains("names the plugin 'p', and Tumult has no script plugin"),
            "{fixed}"
        );
    }

    /// A policy that allows the plugin `p` of the catalog in `dir` with its
    /// tree of now.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the tools take the policy as a run takes it, also when it was not taken"
    )]
    fn policy_with_plugin_p(dir: &std::path::Path) -> tumult_exec::TakenPolicy {
        let admin = dir.join("admin");
        std::fs::create_dir_all(&admin).unwrap();
        let plugin = dir.join("catalog/p");
        Ok(tumult_test_utils::tool_policy_allowing_plugins(
            &admin,
            &[&plugin],
            [],
        ))
    }

    /// What the run tool answers for `toon`, written to a file in `dir`,
    /// under no policy file.
    fn refusal_of(dir: &std::path::Path, toon: &str) -> String {
        let no_policy_file = Ok(std::sync::Arc::new(
            tumult_core::tool_policy::ToolPolicy::without_file(),
        ));
        refusal_under(&no_policy_file, dir, toon)
    }

    /// What the run tool answers for `toon`, written to a file in `dir`,
    /// under `policy`.
    fn refusal_under(
        policy: &tumult_exec::TakenPolicy,
        dir: &std::path::Path,
        toon: &str,
    ) -> String {
        let path = dir.join("oracle.toon");
        std::fs::write(&path, toon).unwrap();
        super::run_experiment(RunExperimentRequest {
            tool_policy: policy,
            ..run_request(
                path.to_str().unwrap(),
                "on-deviation",
                &dir.join("journal.toon"),
                "unused",
                true,
                "json",
            )
        })
        .unwrap_err()
        .to_string()
    }

    /// The answer of a run of `toon` under a tool policy that lists the
    /// variable `listed` under `env_names`, which is refused.
    fn refusal_listing(dir: &std::path::Path, toon: &str, listed: &str) -> String {
        let path = dir.join("oracle.toon");
        std::fs::write(&path, toon).unwrap();
        let folder = dir.join("policy");
        std::fs::create_dir_all(&folder).unwrap();
        let policy: tumult_exec::TakenPolicy = Ok(tumult_test_utils::tool_policy_listing(
            &folder,
            &[listed],
            &[],
            &[],
        ));
        super::run_experiment(RunExperimentRequest {
            tool_policy: &policy,
            ..run_request(
                path.to_str().unwrap(),
                "on-deviation",
                &dir.join("journal.toon"),
                "unused",
                true,
                "json",
            )
        })
        .unwrap_err()
        .to_string()
    }

    /// The configuration of the oracle: `tok` from the environment of the
    /// server, and an inline guess for each letter that overlaps its start.
    fn oracle_sources(variable: &str) -> String {
        let guesses = tumult_test_utils::overlap_guesses_as_config();
        format!("configuration:\n  tok:\n    type: env\n    key: {variable}\n{guesses}")
    }

    /// A caller value that overlaps the start of a value of the server
    /// reads no part of it back: a value of the server never fills a step
    /// name or an objective id, and the refusal names the field as written.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_caller_value_that_overlaps_a_server_value_reads_no_part_of_it() {
        const SERVER: &str = "Q7J9VZK3W8";
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_ORACLE_TOK", SERVER);
        let name = format!("{}${{config.tok}}", "P".repeat(40));
        let step = "    activity_type: action\n    provider:\n      type: process\n      path: \
                    \"true\"\nrollbacks[0]:\n";
        let sources = oracle_sources("MCP_ORACLE_TOK");
        let refused_step =
            format!("title: oracle\n{sources}method[1]:\n  - name: \"{name}\"\n{step}");
        // Two objective ids that differ as written and are one id filled in.
        let objective = |id: &str| {
            format!(
                "  - id: \"{id}\"\n    kind: error_rate\n    metric: during.error_rate\n    \
                 operator: lte\n    threshold: 0.5\n"
            )
        };
        let filled_ids = format!(
            "title: oracle\n{sources}  pre:\n    type: inline\n    value: {}\nnfr[2]:\n{}{}\
             method[1]:\n  - name: a\n{step}",
            "P".repeat(40),
            objective(&name),
            objective("${config.pre}${config.tok}")
        );

        let said = refusal_of(dir.path(), &refused_step);
        let ids = refusal_of(dir.path(), &filled_ids);

        assert!(said.contains("the field method[0].name"), "{said}");
        assert!(ids.contains("the field nfr[0].id"), "{ids}");
        for (toon, said) in [(refused_step, said), (filled_ids, ids)] {
            assert_eq!(
                tumult_test_utils::parts_beyond(SERVER, &said, &toon),
                Vec::<String>::new(),
                "{said}"
            );
        }
    }

    /// An HTTP step that carries a value of the server to a host that is
    /// not in `http_hosts` is refused before the run. The answer names the
    /// step as written and the rule, and no part of the filled URL or
    /// header, also when caller values overlap the value of the server.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_http_step_with_a_server_value_is_refused_without_its_filled_url() {
        const SERVER: &str = "Q7J9VZK3W8";
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_HTTP_TOK", SERVER);
        let sources = oracle_sources("MCP_HTTP_TOK");
        let pre = "P".repeat(40);
        let toon = format!(
            "title: oracle\n{sources}method[1]:\n  - name: call-shop\n    activity_type: \
             action\n    provider:\n      type: native\n      plugin: tumult-http\n      \
             function: send\n      arguments:\n        url: \"http://127.0.0.1:9/?t={pre}${{config.tok}}\"\n\
             \x20       headers:\n          authorization: \"Bearer {pre}${{config.tok}}\"\n\
             rollbacks[0]:\n"
        );

        let said = refusal_listing(dir.path(), &toon, "MCP_HTTP_TOK");

        assert!(
            said.contains(
                &tumult_core::tool_policy::HttpRule::HostNotListed
                    .words()
                    .of("step 'call-shop'")
                    .replace("<host>", "127.0.0.1:9")
            ),
            "{said}"
        );
        assert!(!said.contains("?t="), "{said}");
        assert!(!said.contains("Bearer"), "{said}");
        assert_eq!(
            tumult_test_utils::parts_beyond(SERVER, &said, &toon),
            Vec::<String>::new(),
            "{said}"
        );
    }

    /// The command that lists a host names the one the caller wrote, and
    /// never one that a value of the server fills in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_host_that_is_a_server_value_is_not_named_in_the_refusal() {
        const SERVER: &str = "q7j9vzk3w8";
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_HTTP_HOST", SERVER);
        let sources = oracle_sources("MCP_HTTP_HOST");
        let toon = format!(
            "title: oracle\n{sources}method[1]:\n  - name: call-shop\n    activity_type: \
             action\n    provider:\n      type: native\n      plugin: tumult-http\n      \
             function: send\n      arguments:\n        url: \"http://${{config.tok}}.example/\"\n\
             rollbacks[0]:\n"
        );

        let said = refusal_listing(dir.path(), &toon, "MCP_HTTP_HOST");

        assert!(said.contains("tumult tools allow-host <host>"), "{said}");
        assert_eq!(
            tumult_test_utils::parts_beyond(SERVER, &said, &toon),
            Vec::<String>::new(),
            "{said}"
        );
    }

    /// A native step whose argument name or function is filled from a
    /// value of the server is refused before the run: the answer names the
    /// step as written and the rule, no part of the value, and no journal
    /// is written.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_native_step_with_a_filled_name_is_refused_without_the_value() {
        const SERVER: &str = "Q7J9VZK3W8";
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_NAME_TOK", SERVER);
        let sources = oracle_sources("MCP_NAME_TOK");
        for (function, key) in [
            ("check", "\"${config.tok}\""),
            ("\"${config.tok}\"", "body_contains"),
        ] {
            let toon = format!(
                "title: oracle\n{sources}method[1]:\n  - name: call-shop\n    activity_type: \
                 action\n    provider:\n      type: native\n      plugin: tumult-http\n      \
                 function: {function}\n      arguments:\n        url: \"http://127.0.0.1:9/\"\n\
                 \x20       {key}: x\nrollbacks[0]:\n"
            );

            let said = refusal_listing(dir.path(), &toon, "MCP_NAME_TOK");

            // A filled key is refused by the tool policy; a filled function
            // is refused first as a function this binary does not have,
            // named as written.
            assert!(
                said.contains(
                    &tumult_core::tool_policy::Rule::NativeNameFilled
                        .words()
                        .of("step 'call-shop'")
                ) || said.contains(
                    "step 'call-shop' names the function '${config.tok}', and tumult-http has no function of that name"
                ),
                "{said}"
            );
            assert_eq!(
                tumult_test_utils::parts_beyond(SERVER, &said, &toon),
                Vec::<String>::new(),
                "{said}"
            );
            assert!(!dir.path().join("journal.toon").exists());
        }
    }

    /// A step that the plan names by a value written in the experiment, and
    /// an HTTP step that carries a value of the server to a host that is not
    /// listed: the caller is told each step as written, with no part of the
    /// value of the server, and the full text goes to the log of the
    /// service only.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refused_plan_is_told_as_written_and_in_full_to_the_service_log_only() {
        const SERVER: &str = "Q7J9VZK3W8";
        const WRITTEN: &str = "caller-value-of-the-name";
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_TOLD_TOK", SERVER);
        let toon = format!(
            "title: told\nconfiguration:\n  tok:\n    type: env\n    key: MCP_TOLD_TOK\n  \
             pre:\n    type: inline\n    value: {WRITTEN}\nmethod[2]:\n  - name: \
             \"step-${{config.pre}}\"\n    activity_type: action\n    provider:\n      type: \
             process\n      path: \"true\"\n  - name: call-shop\n    activity_type: action\n    \
             provider:\n      type: native\n      plugin: tumult-http\n      function: send\n      \
             arguments:\n        url: \"http://127.0.0.1:9/?t=${{config.tok}}\"\nrollbacks[0]:\n"
        );
        let capture = tumult_otel::logging::testing::ExportCapture::start(
            &tumult_otel::logging::LogOptions::new("tumult-mcp"),
        );

        let said = refusal_listing(dir.path(), &toon, "MCP_TOLD_TOK");

        assert!(said.contains("step 'step-${config.pre}'"), "{said}");
        assert!(!said.contains(WRITTEN), "{said}");
        assert!(said.contains("step 'call-shop'"), "{said}");
        assert_eq!(
            tumult_test_utils::parts_beyond(SERVER, &said, &toon),
            Vec::<String>::new(),
            "{said}"
        );
        assert!(
            capture
                .local()
                .events
                .iter()
                .any(|event| event.to_string().contains(&format!("step-{WRITTEN}"))),
            "the full text is not in the log of the service"
        );
        assert!(
            capture
                .exported()
                .iter()
                .all(|event| event.event_name.as_deref()
                    != Some("mcp.experiment.tool_policy_refused"))
        );
    }

    /// A filled plan that is not valid, two objective ids written apart and
    /// one when filled in, is told in fixed words, with no value filled in
    /// and no part of a value of the server in an argument of a step.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_filled_plan_that_is_not_valid_is_told_in_fixed_words() {
        const SERVER: &str = "Q7J9VZK3W8";
        const WRITTEN: &str = "caller-objective-id";
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_FIXED_TOK", SERVER);
        let objective = |id: &str| {
            format!(
                "  - id: \"{id}\"\n    kind: error_rate\n    metric: during.error_rate\n    \
                 operator: lte\n    threshold: 0.5\n"
            )
        };
        let toon = format!(
            "title: fixed\nconfiguration:\n  tok:\n    type: env\n    key: MCP_FIXED_TOK\n  \
             a:\n    type: inline\n    value: {WRITTEN}\n  b:\n    type: inline\n    value: \
             {WRITTEN}\nnfr[2]:\n{}{}method[1]:\n  - name: call-shop\n    activity_type: \
             action\n    provider:\n      type: native\n      plugin: tumult-http\n      \
             function: send\n      arguments:\n        url: \
             \"http://127.0.0.1:9/?t=${{config.tok}}\"\nrollbacks[0]:\n",
            objective("${config.a}"),
            objective("${config.b}")
        );

        let said = refusal_listing(dir.path(), &toon, "MCP_FIXED_TOK");

        assert!(said.contains("the log of the service says why"), "{said}");
        assert!(!said.contains(WRITTEN), "{said}");
        assert_eq!(
            tumult_test_utils::parts_beyond(SERVER, &said, &toon),
            Vec::<String>::new(),
            "{said}"
        );
    }

    /// A run that would put a value of the server in the name of a step is
    /// refused before the value is read: no log, local or exported, holds
    /// it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_value_of_the_server_in_a_name_reaches_no_log() {
        const SERVER: &str = "Q7J9VZK3W8";
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_LOCAL_TOK", SERVER);
        let toon = "title: local\nconfiguration:\n  tok:\n    type: env\n    key: MCP_LOCAL_TOK\n\
                    method[1]:\n  - name: \"step-${config.tok}\"\n    activity_type: action\n    \
                    provider:\n      type: process\n      path: \"true\"\nrollbacks[0]:\n";
        let capture = tumult_otel::logging::testing::ExportCapture::start(
            &tumult_otel::logging::LogOptions::new("tumult-mcp"),
        );

        let said = refusal_of(dir.path(), toon);

        assert!(!said.contains(SERVER), "{said}");
        assert!(said.contains("${config.tok}"), "{said}");
        for event in capture.local().events {
            assert!(!event.to_string().contains(SERVER), "{event}");
        }
        for exported in capture.exported() {
            assert!(!exported.body.unwrap_or_default().contains(SERVER));
        }
    }

    /// A short value of the server that the plan does not use changes
    /// nothing the caller gets, byte for byte.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_short_server_value_changes_nothing_the_run_tool_says() {
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        let toon = "title: short\nconfiguration:\n  pin:\n    type: env\n    key: MCP_SHORT_PIN\n\
                    method[1]:\n  - name: start\n    activity_type: action\n    provider:\n      \
                    type: process\n      path: \"true\"\nrollbacks[0]:\n";
        env.set("MCP_SHORT_PIN", "#~#~#~");
        let unused = refusal_of(dir.path(), toon);

        for short in ["rt", "e", "1"] {
            env.set("MCP_SHORT_PIN", short);
            assert_eq!(refusal_of(dir.path(), toon), unused, "{short}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_refuses_an_slo_that_no_slo_path_holds_before_the_first_step() {
        let dir = TempDir::new().unwrap();
        let path = naming_the_slo(dir.path());
        let journal_path = dir.path().join("journal.toon");

        let err = run_experiment(run_request(
            &path,
            "on-deviation",
            &journal_path,
            "unused",
            true,
            "json",
        ))
        .unwrap_err();

        assert_eq!(
            err.to_string(),
            "validation error: objective health-up names the SLO health-availability, and the \
             run has no SLO of that id: give its file in slo_paths"
        );
        assert!(!dir.path().join("first-step-ran").exists(), "a step ran");
        assert!(!journal_path.exists());
    }

    /// An error of the runner, after every check of the tool passed, comes
    /// to the caller in the words the runner gives a caller. Its full text
    /// stays in the log of the service. The tool policy refusal of the
    /// runner can not be reached here: the tool judges the same filled plan
    /// with the same policy just before, so a load that does not start
    /// stands in for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_gives_the_caller_the_runner_error_in_the_words_for_a_caller() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("no-load.toon");
        std::fs::write(
            &path,
            format!(
                "title: no load\nload:\n  tool: oha\n  script: \"http://127.0.0.1:9/health\"\n  \
                 vus: 1\n  duration_s: 1.0\nmethod[1]:\n  - name: mark\n    activity_type: \
                 action\n    provider:\n      type: process\n      path: touch\n      \
                 arguments[1]: {}\n",
                dir.path().join("first-step-ran").display()
            ),
        )
        .unwrap();
        let journal_path = dir.path().join("journal.toon");
        let mut env = tumult_test_utils::EnvGuard::lock();
        // The program is there, so the plan is clear, and it can not start.
        std::fs::write(dir.path().join("no-oha"), "").unwrap();
        env.set("TUMULT_OHA_BINARY", dir.path().join("no-oha"));

        let tools = Ok(crate::tools::test_support::tools_in_with_hosts(
            dir.path(),
            &["127.0.0.1:9"],
        ));

        let err = super::run_experiment(RunExperimentRequest {
            tool_policy: &tools,
            ..run_request(
                path.to_str().unwrap(),
                "on-deviation",
                &journal_path,
                "unused",
                true,
                "json",
            )
        })
        .unwrap_err();

        assert_eq!(
            err.to_string(),
            "execution failed: load startup failed; the log of the service says why"
        );
        assert!(!dir.path().join("first-step-ran").exists(), "a step ran");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_given_the_slo_file_in_slo_paths_says_what_the_run_cost_it() {
        let dir = TempDir::new().unwrap();
        let path = naming_the_slo(dir.path());
        let slo_path = dir.path().join("health.slo.yaml");
        std::fs::write(&slo_path, SLO).unwrap();
        let slo_paths = [slo_path.to_str().unwrap().to_string()];
        let journal_path = dir.path().join("journal.toon");

        run_experiment(RunExperimentRequest {
            slo_paths: &slo_paths,
            ..run_request(&path, "on-deviation", &journal_path, "unused", true, "json")
        })
        .unwrap();

        let journal = tumult_core::journal::read_journal(&journal_path).unwrap();
        let slos: Vec<&str> = journal
            .slo_impacts
            .iter()
            .map(|impact| impact.slo_id.as_str())
            .collect();
        assert_eq!(slos, ["health-availability"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_refuses_an_slo_file_that_is_not_valid_and_names_it() {
        let dir = TempDir::new().unwrap();
        let path = naming_the_slo(dir.path());
        let slo_path = dir.path().join("health.slo.yaml");
        std::fs::write(&slo_path, SLO.replace("target: 0.99", "target: 1.5")).unwrap();
        let slo_paths = [slo_path.to_str().unwrap().to_string()];
        let journal_path = dir.path().join("journal.toon");

        let err = run_experiment(RunExperimentRequest {
            slo_paths: &slo_paths,
            ..run_request(&path, "on-deviation", &journal_path, "unused", true, "json")
        })
        .unwrap_err();

        let message = err.to_string();
        assert!(
            message.starts_with(&format!(
                "validation error: {} is not valid: ",
                slo_path.display()
            )),
            "{message}"
        );
        assert!(!dir.path().join("first-step-ran").exists(), "a step ran");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn invalid_journal_destination_prevents_method_execution() {
        let dir = TempDir::new().unwrap();
        let marker = dir.path().join("must-not-execute");
        let path = dir.path().join("experiment.toon");
        std::fs::write(&path, format!(
            "title: Journal preflight\nmethod[1]:\n  - name: mark\n    activity_type: action\n    provider:\n      type: process\n      path: touch\n      arguments[1]: {}\nrollbacks[0]:\n", marker.display()
        )).unwrap();
        let result = run_experiment(run_request(
            path.to_str().unwrap(),
            "on-deviation",
            dir.path(),
            "unused",
            true,
            "json",
        ));
        assert!(result.is_err());
        assert!(
            !marker.exists(),
            "fault ran before journal destination was checked"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_refuses_a_step_that_cannot_run_before_the_first_step() {
        let dir = TempDir::new().unwrap();
        let marker = dir.path().join("first-step-ran");
        let path = dir.path().join("experiment.toon");
        std::fs::write(&path, format!(
            "title: Cannot run\nmethod[2]:\n  - name: mark\n    activity_type: action\n    provider:\n      type: process\n      path: touch\n      arguments[1]: {}\n  - name: fault\n    activity_type: action\n    provider:\n      type: native\n      plugin: tumult-nope\n      function: execute\n", marker.display()
        )).unwrap();
        let journal_path = dir.path().join("journal.toon");

        let err = run_experiment(run_request(
            path.to_str().unwrap(),
            "on-deviation",
            &journal_path,
            "unused",
            true,
            "json",
        ))
        .unwrap_err();

        let msg = err.to_string();
        assert!(
            msg.starts_with(
                "validation error: Tumult starts nothing, because 1 step has a mistake:\n  \
                 step 'fault' names the plugin 'tumult-nope', and Tumult has no native plugin"
            ),
            "got: {msg}"
        );
        assert!(!marker.exists(), "the first step ran");
        assert!(!journal_path.exists());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_valid_experiment_returns_journal_and_persists() {
        // Another test may name a daemon in the environment meanwhile.
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.remove("TUMULT_DAEMON_URL");
        let dir = TempDir::new().unwrap();
        let path = write_valid_experiment(dir.path());
        let journal_path = dir.path().join("journal.toon");
        let store_path = dir.path().join("analytics.duckdb");

        let result = super::run_experiment(run_request(
            &path,
            "on-deviation",
            &journal_path,
            store_path.to_str().unwrap(),
            false,
            "json",
        ))
        .unwrap();

        assert!(result.text.contains("MCP test experiment"));
        assert_eq!(
            result.structured.get("ingestion").and_then(|v| v.as_str()),
            Some("ingested")
        );
        assert!(journal_path.exists(), "journal must be written to disk");

        // The persisted journal decodes back to the same experiment.
        let journal = tumult_core::journal::read_journal(&journal_path).unwrap();
        assert_eq!(journal.experiment_title, "MCP test experiment");

        // The run was ingested into the analytics store.
        let store = tumult_lake::AnalyticsStore::open(&store_path).unwrap();
        assert_eq!(store.stats().unwrap().experiment_count, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_with_no_ingest_skips_store() {
        let dir = TempDir::new().unwrap();
        let path = write_valid_experiment(dir.path());
        let journal_path = dir.path().join("journal.toon");
        let store_path = dir.path().join("analytics.duckdb");

        let result = run_experiment(run_request(
            &path,
            "always",
            &journal_path,
            store_path.to_str().unwrap(),
            true,
            "toon",
        ))
        .unwrap();

        assert_eq!(
            result.structured.get("ingestion").and_then(|v| v.as_str()),
            Some("skipped")
        );
        assert!(
            !store_path.exists(),
            "no store must be created when no_ingest is set"
        );
        // TOON format returns the journal itself as text.
        assert!(result.text.contains("experiment_title"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_rejects_unknown_rollback_strategy() {
        let dir = TempDir::new().unwrap();
        let path = write_valid_experiment(dir.path());
        let journal_path = dir.path().join("journal.toon");

        let err = run_experiment(run_request(
            &path,
            "sometimes",
            &journal_path,
            "unused.duckdb",
            true,
            "json",
        ))
        .expect_err("unknown rollback strategy must be rejected");
        let msg = err.to_string();
        assert!(msg.contains("sometimes"), "must name the bad value: {msg}");
        assert!(
            msg.contains("on-deviation") && msg.contains("always") && msg.contains("never"),
            "must list valid values: {msg}"
        );
        assert!(!journal_path.exists(), "no run must have happened");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_rejects_unknown_format() {
        let dir = TempDir::new().unwrap();
        let path = write_valid_experiment(dir.path());
        let journal_path = dir.path().join("journal.toon");

        let err = run_experiment(run_request(
            &path,
            "always",
            &journal_path,
            "unused.duckdb",
            true,
            "yaml",
        ))
        .expect_err("unknown format must be rejected");
        assert!(err.to_string().contains("expected json or toon"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_nonexistent_returns_error() {
        let dir = TempDir::new().unwrap();
        let journal_path = dir.path().join("journal.toon");
        let result = run_experiment(run_request(
            "/nonexistent.toon",
            "always",
            &journal_path,
            "unused.duckdb",
            true,
            "json",
        ));
        assert!(result.is_err());
    }

    /// End-to-end proof for the config/secrets/controls wiring on the MCP
    /// run path: a step of the server gets no `TUMULT_CONFIG_*` variable,
    /// and experiment-declared controls fire at lifecycle events.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_gives_no_config_variable_and_fires_declared_controls() {
        let dir = TempDir::new().unwrap();
        let events_file = dir.path().join("control-events.txt");
        let exp_path = dir.path().join("wired.toon");
        let experiment = format!(
            r#"title: MCP wiring experiment

tags[1]: test

configuration:
  marker:
    type: inline
    value: mcp-wired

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

        let journal_path = dir.path().join("journal.toon");
        let result = run_experiment(run_request(
            exp_path.to_str().unwrap(),
            "on-deviation",
            &journal_path,
            "unused.duckdb",
            true,
            "json",
        ))
        .unwrap();

        // The step names no placeholder, so it gets no value of the run.
        assert!(result.text.contains("cfg="), "{}", result.text);
        assert!(!result.text.contains("cfg=mcp-wired"), "{}", result.text);

        // The declared control fired at lifecycle events.
        let events = std::fs::read_to_string(&events_file).unwrap();
        for expected in ["before_experiment", "before_method", "after_experiment"] {
            assert!(
                events.contains(expected),
                "declared control did not fire on {expected}; events file: {events}"
            );
        }
    }

    // ── create_experiment ─────────────────────────────────────

    #[test]
    fn create_experiment_writes_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("new.toon");
        let result = create_experiment(path.to_str().unwrap(), None);
        assert!(result.is_ok());
        assert!(path.exists());
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("title:"));
    }

    /// The catalog of the script plugins shipped in the repository.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the tool takes a catalog that may fail to build"
    )]
    fn shipped_catalog() -> Result<tumult_authoring::FaultCatalog, String> {
        Ok(tumult_authoring::catalog_from_plugins(
            &tumult_plugin::discovery::bundled().plugins,
        ))
    }

    #[test]
    fn create_experiment_with_plugin_first_reads_a_probe_of_it() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("kafka.toon");

        create_experiment_from(
            path.to_str().unwrap(),
            Some("tumult-kafka"),
            shipped_catalog,
        )
        .unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        let experiment = tumult_core::engine::parse_experiment(&content).unwrap();
        assert!(
            matches!(&experiment.method[0].provider,
                tumult_core::types::Provider::Script { plugin, .. } if plugin == "tumult-kafka"),
            "{content}"
        );
    }

    #[test]
    fn create_experiment_refuses_a_plugin_without_a_probe() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("none.toon");

        let result =
            create_experiment_from(path.to_str().unwrap(), Some("tumult-nope"), shipped_catalog);

        assert!(
            matches!(result, Err(ToolError::InvalidInput(_))),
            "{result:?}"
        );
        assert!(!path.exists());
    }

    #[test]
    fn create_experiment_fails_if_exists() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("existing.toon");
        std::fs::write(&path, "existing").unwrap();
        let result = create_experiment(path.to_str().unwrap(), None);
        assert!(result.is_err());
    }

    /// A definition whose one step echoes `placeholder`, with `sources` as
    /// its configuration and secrets.
    fn reading(sources: &str, placeholder: &str) -> String {
        format!(
            "title: sources\n{sources}method[1]:\n  - name: a\n    activity_type: action\n    \
             provider:\n      type: process\n      path: /bin/echo\n      arguments[1]: \
             \"{placeholder}\"\nrollbacks[0]:\n"
        )
    }

    /// A policy in `dir` that allows the step of [`reading`] with
    /// `value-of-the-server` filled in, and lists nothing else.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the tools take the policy as a run takes it, also when it was not taken"
    )]
    fn allowing_the_filled_step(dir: &std::path::Path) -> tumult_exec::TakenPolicy {
        let filled = tumult_core::types::Provider::Process {
            path: "/bin/echo".into(),
            arguments: vec!["value-of-the-server".into()],
            env: std::collections::HashMap::new(),
            timeout_s: None,
        };
        Ok(tumult_test_utils::tool_policy_allowing(dir, [&filled]))
    }

    use crate::tools::test_support::listing;

    /// Run the experiment `toon` in `dir` under the policy `policy`; what
    /// its one step printed, and the record of the tool policy in its
    /// journal.
    fn read_run(
        dir: &std::path::Path,
        toon: &str,
        policy: &tumult_exec::TakenPolicy,
    ) -> (String, serde_json::Value) {
        let path = dir.join("sources.toon");
        std::fs::write(&path, toon).unwrap();
        let journal_path = dir.join("journal.json");
        super::run_experiment(RunExperimentRequest {
            tool_policy: policy,
            ..run_request(
                path.to_str().unwrap(),
                "never",
                &journal_path,
                "unused",
                true,
                "json",
            )
        })
        .unwrap();
        let journal: serde_json::Value =
            toon_format::decode_default(&std::fs::read_to_string(&journal_path).unwrap()).unwrap();
        let output = journal["method_results"][0]["output"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string();
        (output, journal["tool_policy"].clone())
    }

    /// Run the experiment `toon` in `dir` under the policy `policy`; the
    /// text of the error.
    fn refused_run(dir: &std::path::Path, toon: &str, policy: &tumult_exec::TakenPolicy) -> String {
        let path = dir.join("sources.toon");
        std::fs::write(&path, toon).unwrap();
        let journal_path = dir.join("journal.toon");
        let err = super::run_experiment(RunExperimentRequest {
            tool_policy: policy,
            ..run_request(
                path.to_str().unwrap(),
                "never",
                &journal_path,
                "unused",
                true,
                "json",
            )
        })
        .unwrap_err();
        assert!(!journal_path.exists(), "the run started");
        err.to_string()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_reads_no_variable_of_the_server_that_the_operator_did_not_name() {
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_3C_UNNAMED", "value-of-the-server");
        let toon = reading(
            "configuration:\n  zone:\n    type: env\n    key: MCP_3C_UNNAMED\n",
            "${config.zone}",
        );

        let said = refused_run(dir.path(), &toon, &allowing_the_filled_step(dir.path()));
        let other = listing(dir.path(), &["MCP_3C_OTHER"], &[]);
        let said_by_a_list = refused_run(dir.path(), &toon, &other);
        let listed = listing(dir.path(), &["MCP_3C_UNNAMED"], &[]);
        let (read, record) = read_run(dir.path(), &toon, &listed);

        for said in [said, said_by_a_list] {
            assert!(
                said.contains("configuration 'zone' (variable MCP_3C_UNNAMED)"),
                "{said}"
            );
            assert!(said.contains("tumult tools allow-env <NAME>"), "{said}");
            assert!(!said.contains("value-of-the-server"), "{said}");
        }
        assert_eq!(read, "value-of-the-server");
        assert_eq!(
            record["host_variables"],
            serde_json::json!(["MCP_3C_UNNAMED"])
        );
        assert!(
            !record.to_string().contains("value-of-the-server"),
            "{record}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_reads_no_secret_file_outside_a_folder_the_operator_listed() {
        let dir = TempDir::new().unwrap();
        let _env = tumult_test_utils::EnvGuard::lock();
        let folder = dir.path().join("secrets");
        std::fs::create_dir(&folder).unwrap();
        let secret = folder.join("token");
        std::fs::write(&secret, "value-of-the-server").unwrap();
        let toon = reading(
            &format!(
                "secrets:\n  vault:\n    token:\n      type: file\n      path: {}\n",
                secret.display()
            ),
            "${secrets.vault.token}",
        );

        let said = refused_run(dir.path(), &toon, &allowing_the_filled_step(dir.path()));
        let other = listing(dir.path(), &[], &[dir.path().join("other").as_path()]);
        let said_elsewhere = refused_run(dir.path(), &toon, &other);
        let listed = listing(dir.path(), &[], &[&folder]);
        let (read, record) = read_run(dir.path(), &toon, &listed);

        assert_eq!(
            record["secret_files"],
            serde_json::json!([secret.display().to_string()])
        );
        assert!(
            !record.to_string().contains("value-of-the-server"),
            "{record}"
        );
        for said in [said, said_elsewhere] {
            assert!(said.contains("secret 'vault.token' (its file)"), "{said}");
            assert!(
                said.contains("tumult tools allow-secret-folder <folder>"),
                "{said}"
            );
            assert!(!said.contains("value-of-the-server"), "{said}");
        }
        assert_eq!(read, "value-of-the-server");
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_refuses_a_name_that_is_not_plain_before_it_reads_the_server() {
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_3C_LISTED", "value-of-the-server");
        let listed = listing(dir.path(), &["MCP_3C_LISTED"], &[]);
        let shapes = [
            "title: \"run ${config.a\\\"b}\"\nconfiguration:\n  \"a\\\\\\\"b\":\n    type: env\n    \
             key: MCP_3C_LISTED\nmethod[1]:\n  - name: s\n    activity_type: action\n    \
             provider:\n      type: process\n      path: /bin/echo\nrollbacks[0]:\n",
            "title: run\nsecrets:\n  g:\n    \"t\\\\\\\\\":\n      type: env\n      key: \
             MCP_3C_LISTED\nmethod[1]:\n  - name: \"step ${secrets.g.t\\\\}\"\n    activity_type: \
             action\n    provider:\n      type: process\n      path: /bin/echo\nrollbacks[0]:\n",
        ];

        for toon in shapes {
            let said = refused_run(dir.path(), toon, &listed);
            assert!(said.contains("is not a name that Tumult takes"), "{said}");
            assert!(!said.contains("value-of-the-server"), "{said}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_puts_no_listed_value_in_a_tolerance() {
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_3C_LISTED", "value-of-the-server");
        let listed = listing(dir.path(), &["MCP_3C_LISTED"], &[]);
        let toon = "title: t\nconfiguration:\n  zone:\n    type: env\n    key: MCP_3C_LISTED\nguards[1]:\n  \
         - name: g\n    probe:\n      name: p\n      activity_type: probe\n      provider:\n        \
         type: process\n        path: /bin/true\n      tolerance:\n        type: exact\n        \
         value:\n          provider:\n            arguments: \"${config.zone}\"\nmethod[1]:\n  \
         - name: s\n    activity_type: action\n    provider:\n      type: process\n      path: \
         /bin/true\nrollbacks[0]:\n";

        let said = refused_run(dir.path(), toon, &listed);

        assert!(
            said.contains("guards[0].probe.tolerance.value.provider.arguments"),
            "{said}"
        );
        assert!(!said.contains("value-of-the-server"), "{said}");
        assert!(!dir.path().join("journal.toon").exists());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_gives_a_step_no_value_of_the_server_by_an_implicit_variable() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = TempDir::new().unwrap();
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("MCP_3C_LISTED", "value-of-the-server");
        let printing = tumult_core::types::Provider::Process {
            path: "/usr/bin/env".into(),
            arguments: Vec::new(),
            env: std::collections::HashMap::new(),
            timeout_s: None,
        };
        let file = tumult_core::tool_policy::PolicyFile {
            allow_steps: tumult_core::tool_policy::AllowedStep::exactly(&printing)
                .into_iter()
                .collect(),
            env_names: vec!["MCP_3C_LISTED".into()],
            ..Default::default()
        };
        let path = dir.path().join("listing.toon");
        std::fs::write(&path, file.to_toon().unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let reader = tumult_core::tool_policy::Reader::Service {
            operator: Some(path),
        };
        let policy: tumult_exec::TakenPolicy = Ok(std::sync::Arc::new(
            tumult_core::tool_policy::ToolPolicy::load(&reader).unwrap(),
        ));
        let toon = "title: sources\nconfiguration:\n  zone:\n    type: env\n    key: \
                    MCP_3C_LISTED\nmethod[1]:\n  - name: a\n    activity_type: action\n    \
                    provider:\n      type: process\n      path: /usr/bin/env\nrollbacks[0]:\n";

        let (printed, record) = read_run(dir.path(), toon, &policy);

        assert!(!printed.is_empty(), "the step printed its environment");
        assert!(!printed.contains("value-of-the-server"), "{printed}");
        assert!(!printed.contains("TUMULT_CONFIG_"), "{printed}");
        assert_eq!(
            record["host_variables"],
            serde_json::json!(["MCP_3C_LISTED"])
        );
    }
}
