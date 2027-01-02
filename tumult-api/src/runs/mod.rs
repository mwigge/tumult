//! Run-control endpoints (`/api/runs*`) — validate, dry-run, enqueue,
//! e-stop and inspect daemon-managed experiment runs (schema v5
//! `run_registry` / `runs` / `run_audit`).
//!
//! Definitions register through `POST /api/runs/validate`: the exact
//! parse/resolve/validate pipeline the CLI's `tumult run` applies
//! ([`tumult_ingest::prepare_run`]), then a content-hash-deduped row in
//! `run_registry`. `POST /api/runs` enqueues onto the daemon's bounded
//! [`tumult_ingest::RunQueue`] (429 on overload — never silently queued);
//! `POST /api/runs/{id}/stop` cancels the run's e-stop token. All reads
//! run on a fresh read-only connection, all mutations ride the daemon's
//! single-writer channel — this module never opens a write connection.
//!
//! Split by feature area: `registry` (registry reads + validate),
//! `plan` (dry-run + scope summary), `control` (create/stop/stop-all),
//! `read` (list/detail/audit_verify), `reads` (the secrets of a test),
//! `runnable` (what the queue can run).

mod aims;
mod control;
mod plan;
mod read;
mod reads;
mod registry;
mod runnable;

use crate::error::ApiError;
use tumult_ingest::runs::{Refusal, Tools};
use tumult_lake::RegisteredDefinition;

use crate::auth::Principal;
use crate::error::{bad_request, not_found};
use crate::sql_util::with_reader;
use crate::ApiState;

pub(crate) use control::require_the_seen_plan;
pub use control::{create, retry_rollback, stop, stop_all, CreateRunRequest};
pub(crate) use plan::plan_to_bind;
pub use plan::{dry_run, DryRunRequest};
pub use read::{audit_verify, detail, list, ListParams};
pub(crate) use reads::{secrets_read, to_do_first};
pub(crate) use registry::{checked, checked_unread};
pub use registry::{registry_detail, registry_list, validate, ValidateRequest};
pub(crate) use runnable::require_runnable;

/// Fetch one registered definition by id, or a 404 response. A draft of an
/// environment `principal` does not see is not there, and a draft runs only
/// in its own environment and on its own target: `env` is where a run of it
/// would go, and `target` what it would act on.
pub(crate) async fn registry_or_404(
    state: &ApiState,
    principal: &Principal,
    registry_id: &str,
    env: Option<&str>,
    target: Option<&str>,
) -> Result<RegisteredDefinition, ApiError> {
    if registry_id.chars().count() > 100 {
        return Err(bad_request("registry id too long"));
    }
    let id = registry_id.to_string();
    let def = with_reader(&state.db_path, move |reader| {
        reader.registry_definition(&id).map_err(|e| e.to_string())
    })
    .await?;
    let def = def.ok_or_else(|| unknown_definition(registry_id))?;
    let draft = crate::drafts::draft_for(state, principal, registry_id).await?;
    crate::drafts::require_its_environment(draft.as_ref(), env)?;
    crate::drafts::require_its_target(draft.as_ref(), &def, target)?;
    Ok(def)
}

/// The 404 of a definition that is not there.
pub(crate) fn unknown_definition(registry_id: &str) -> ApiError {
    not_found(format!("unknown registry id {registry_id:?}. Check the text of the experiment once more: that gives it \
         a new id"))
}

/// Why a run of `experiment` may not start: an objective names a retired
/// SLO, or one the lake does not keep ([`tumult_ingest::runs::slos_for_run`]).
/// `None` when it may. The lake is read only when an objective names an
/// SLO.
///
/// The refusal names the objective and the SLO as `toon`, the definition
/// as written, names them: never a value the daemon filled in. The full
/// text goes to the log of the daemon.
pub(crate) async fn slo_refusal(
    state: &ApiState,
    experiment: &tumult_core::types::Experiment,
    toon: &str,
) -> Result<Option<String>, ApiError> {
    use tumult_ingest::runs::{slos_for_run, SlosRefused};
    if experiment
        .nfr
        .iter()
        .all(|objective| objective.slo.is_none())
    {
        return Ok(None);
    }
    let (experiment, toon) = (experiment.clone(), toon.to_string());
    let refused = with_reader(&state.db_path, move |reader| {
        match slos_for_run(reader, &experiment) {
            Ok(_) => Ok(None),
            Err(SlosRefused::Read(error)) => Err(error.to_string()),
            Err(refused) => {
                // The definition parsed before it was filled in.
                let written = tumult_core::engine::parse_experiment(&toon)
                    .map_err(|_| "the definition cannot be read".to_string())?;
                Ok(Some((refused.to_string(), refused.for_caller(&written))))
            }
        }
    })
    .await?;
    let Some((full, caller)) = refused else {
        return Ok(None);
    };
    tracing::info!(
        target: tumult_core::tool_policy::SERVICE_ONLY,
        reason = %full,
        "a run names an SLO that is not in use"
    );
    Ok(Some(caller))
}

/// Every refusal a run of the definition `toon` with the values `vars` would
/// get when it starts, and the tools it uses: `resolved` is its plan with
/// its values filled in, for a run in `env`, or `None` when no environment
/// is named yet. The run queue judges it with the executor of a
/// run, as the seat that runs it, and looks for its programs. `None` when
/// the daemon has no run queue. Validate, the dry run, a request and a
/// GameDay all ask it, so they refuse the same plans.
pub(crate) async fn judged(
    state: &ApiState,
    toon: &str,
    vars: &std::collections::HashMap<String, String>,
    resolved: &tumult_core::types::Experiment,
    env: Option<&str>,
) -> Result<Option<(Vec<Refusal>, Tools)>, ApiError> {
    let Some(queue) = state.runs_handle().cloned() else {
        return Ok(None);
    };
    let (toon, vars, resolved) = (toon.to_string(), vars.clone(), resolved.clone());
    let env = env.map(str::to_string);
    // It reads the plugin folders of the admin.
    let judge = move || {
        let written = tumult_core::engine::parse_experiment(&toon).ok()?;
        Some(queue.judge_plan(&toon, &vars, &written, &resolved, env.as_deref()))
    };
    off_the_server_threads(judge)
        .await?
        .map(Some)
        .ok_or_else(|| bad_request("the definition cannot be read"))
}

/// A run that the API judges: its plan with its values, and where it goes.
#[derive(Clone)]
pub(crate) struct Run {
    pub(crate) plan: tumult_core::types::Experiment,
    pub(crate) injected: std::collections::HashMap<String, String>,
    pub(crate) env: String,
    pub(crate) target: Option<String>,
}

impl Run {
    fn to_judge(&self) -> tumult_ingest::execution_policy::RunToJudge<'_> {
        tumult_ingest::execution_policy::RunToJudge {
            plan: &self.plan,
            injected: &self.injected,
            env: &self.env,
            target: self.target.as_deref(),
        }
    }
}

/// How the run queue judges a run, and what it would wait for once an admin
/// allowed its test, for an agent when `by_an_agent`. A daemon without a run
/// queue starts nothing, and knows the plan and no tool of it.
pub(crate) async fn judge(
    state: &ApiState,
    run: Run,
    require_binding: bool,
    by_an_agent: bool,
) -> Result<
    (
        Result<tumult_ingest::execution_policy::Judged, String>,
        tumult_ingest::execution_policy::Waits,
    ),
    ApiError,
> {
    use tumult_ingest::execution_policy::{judge_execution, once_bound};
    let queue = state.runs_handle().cloned();
    let (db_path, daemon) = (state.db_path.clone(), state.daemon().environment);
    // It reads the plugin folders and the tools of the operator.
    off_the_server_threads(move || {
        let run = run.to_judge();
        if let Some(queue) = queue {
            return (
                queue.judge(run, require_binding),
                queue.once_allowed(run, by_an_agent),
            );
        }
        let known = tumult_ingest::alone::Known::default();
        let daemon = daemon.as_deref();
        (
            judge_execution(&db_path, run, require_binding, daemon, || known.clone()),
            once_bound(&db_path, run, by_an_agent, daemon, &known),
        )
    })
    .await
}

/// What the executor of a run of `plan` in `env` knows of it; nothing on a
/// daemon without a run queue.
pub(crate) async fn known(
    state: &ApiState,
    plan: &tumult_core::types::Experiment,
    env: &str,
) -> Result<tumult_ingest::alone::Known, ApiError> {
    let Some(queue) = state.runs_handle().cloned() else {
        return Ok(tumult_ingest::alone::Known::default());
    };
    let (plan, env) = (plan.clone(), env.to_string());
    off_the_server_threads(move || queue.known(&plan, &env)).await
}

/// The environment that the definition `toon` names for its target; `None`
/// when it names none, or leaves it to a value.
pub(crate) fn environment_of(toon: &str) -> Option<String> {
    let experiment = tumult_core::engine::parse_experiment(toon).ok()?;
    let named = experiment.target?.environment?;
    (!named.trim().is_empty() && !named.contains("${")).then_some(named)
}

/// The environment that a page fills in for `principal`: `named`, which the
/// file gives, else where the operator says that the daemon runs, else the
/// first one of a user who may use only some. It is never one that they may
/// not use.
pub(crate) fn suggested_environment(
    principal: &Principal,
    named: Option<String>,
    state: &ApiState,
) -> Option<String> {
    let known = named.into_iter().chain(state.daemon().environment);
    let mut known = known.chain(principal.env_scopes.first().cloned());
    known.find(|env| principal.env_allowed(env))
}

/// The warning for the definition `toon` when it is in a form that only the
/// versions up to 3.1.1 read: what to write now.
pub(crate) fn old_form(toon: &str) -> Option<Refusal> {
    tumult_core::toon::old_form::<tumult_core::types::Experiment>(toon)
        .map(|said| Refusal::new("definition.old_form", said))
}

/// The refusals of [`judged`] alone: none when the plan may start.
pub(crate) async fn refusals_of(
    state: &ApiState,
    toon: &str,
    vars: &std::collections::HashMap<String, String>,
    resolved: &tumult_core::types::Experiment,
    env: Option<&str>,
) -> Result<Vec<Refusal>, ApiError> {
    let judged = judged(state, toon, vars, resolved, env).await?;
    Ok(judged.map(|(refusals, _)| refusals).unwrap_or_default())
}

/// What the plan `preview`, as a page shows it, lacks for a run in `env` that
/// an agent asks for ([`tumult_intelligence::agent_policy`]). `resolved` is
/// the plan with its values: its environment is compared, and not told.
pub(crate) async fn lacks_for_an_agent(
    state: &ApiState,
    mut preview: tumult_core::types::Experiment,
    resolved: &tumult_core::types::Experiment,
    env: &str,
) -> Result<Vec<Refusal>, ApiError> {
    if let (Some(shown), Some(filled)) = (&mut preview.target, &resolved.target) {
        shown.environment.clone_from(&filled.environment);
    }
    let (sources, env) = (state.server_sources(), env.to_string());
    // It reads the plugin folders of the operator.
    let judge = move || {
        // A policy that is not taken refuses the plan by its own rule.
        let policy = sources().ok();
        let asked = tumult_intelligence::agent_policy::Asked {
            environment: Some(&env),
            policy: policy.as_deref(),
        };
        tumult_intelligence::agent_policy::lacks(&preview, asked)
    };
    let lacks = tokio::task::spawn_blocking(judge)
        .await
        .map_err(|e| crate::sql_util::internal(format!("judge task failed: {e}")))?;
    let refusal =
        |lack: tumult_intelligence::agent_policy::Lack| Refusal::new(lack.rule, lack.reason);
    Ok(lacks.into_iter().map(refusal).collect())
}

/// Each step of the plan `resolved` that a run in `env` starts under an
/// entry of the operator, as the definition `toon` names it: none when the
/// daemon has no run queue.
pub(crate) async fn operator_steps(
    state: &ApiState,
    toon: &str,
    resolved: &tumult_core::types::Experiment,
    env: &str,
) -> Result<Vec<String>, ApiError> {
    let Some(queue) = state.runs_handle().cloned() else {
        return Ok(Vec::new());
    };
    let (toon, resolved, env) = (toon.to_string(), resolved.clone(), env.to_string());
    // It reads the plugin folders of the admin.
    let steps = move || {
        let written = tumult_core::engine::parse_experiment(&toon).ok()?;
        Some(queue.operator_steps(&written, &resolved, &env))
    };
    off_the_server_threads(steps)
        .await?
        .ok_or_else(|| bad_request("the definition cannot be read"))
}

/// The answer of `work` from a thread that may take its time: a long
/// definition or a slow file of the host holds up no other request.
async fn off_the_server_threads<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| crate::sql_util::internal(format!("the check of the definition failed: {e}")))
}

/// A run as [`prepare_for_api`] prepares it: its experiment and the values it
/// gives its steps.
type Prepared = (
    tumult_core::types::Experiment,
    std::collections::HashMap<String, String>,
);

/// [`prepare_for_api`] for a handler.
pub(crate) async fn prepared(
    state: &ApiState,
    toon: &str,
    vars: &std::collections::HashMap<String, String>,
) -> Result<Result<Prepared, String>, ApiError> {
    let (sources, toon, vars) = (state.server_sources(), toon.to_string(), vars.clone());
    off_the_server_threads(move || prepare_for_api(&sources, &toon, &vars)).await
}

/// [`preview_experiment`] for a handler.
pub(crate) async fn previewed(
    toon: &str,
    vars: &std::collections::HashMap<String, String>,
) -> Result<Result<tumult_core::types::Experiment, String>, ApiError> {
    let (toon, vars) = (toon.to_string(), vars.clone());
    off_the_server_threads(move || preview_experiment(&toon, &vars)).await
}

/// The 422 of a run that could not start: every reason, and each refusal
/// with its rule.
pub(crate) fn can_not_start(refusals: &[Refusal]) -> ApiError {
    use axum::response::IntoResponse;
    let body = serde_json::json!({
        "error": Refusal::all_in_words(refusals),
        "refusals": refusals,
    });
    let status = axum::http::StatusCode::UNPROCESSABLE_ENTITY;
    (status, axum::Json(body)).into_response().into()
}

/// Preparation failures may contain a resolved credential in a parser diagnostic.
/// Keep those diagnostics out of HTTP responses and logs.
///
/// The rule: a fault of the definition itself is named, as `tumult
/// validate` names it. Its reason is found again on the preview, where
/// every secret and every configuration value read from the environment
/// is `[REDACTED]`, so it holds only what the caller sent. A `config` or
/// `secrets` failure, or a fault that only shows with the real values in
/// place, stays hidden. A refusal of the tool policy of `sources` is given
/// as it is: it names the fields and the placeholders as written and the
/// command of the admin, never a value.
pub(crate) fn prepare_for_api(
    sources: &tumult_ingest::runs::ServerSources,
    toon: &str,
    vars: &std::collections::HashMap<String, String>,
) -> Result<
    (
        tumult_core::types::Experiment,
        std::collections::HashMap<String, String>,
    ),
    String,
> {
    tumult_ingest::prepare_run(toon, vars, sources).map_err(|diagnostic| {
        if diagnostic.starts_with("sources:") {
            let Ok(policy) = sources() else {
                return diagnostic;
            };
            return tumult_core::tool_policy::for_the_service(vec![diagnostic], &policy).concat();
        }
        let stage = ["parse", "config", "secrets", "template", "validate"]
            .into_iter()
            .find(|stage| diagnostic.starts_with(&format!("{stage}:")))
            .unwrap_or("prepare");
        if !matches!(stage, "parse" | "template" | "validate") {
            return hidden(stage);
        }
        structural_fault(toon, vars).unwrap_or_else(|| hidden(stage))
    })
}

/// The answer for a failure at `stage` whose reason may hold a value.
fn hidden(stage: &str) -> String {
    format!(
        "{stage}: definition could not be resolved; check its syntax, parameters and configured sources"
    )
}

/// The fault of the definition as the caller sent it, with its stage:
/// found on the preview, which reads no secret or environment value.
/// `None` when the preview holds up.
fn structural_fault(
    toon: &str,
    vars: &std::collections::HashMap<String, String>,
) -> Option<String> {
    use tumult_core::engine::{validate_experiment, validate_regulatory};
    match preview_experiment(toon, vars) {
        Err(fault) => Some(fault),
        Ok(preview) => validate_experiment(&preview)
            .and_then(|()| validate_regulatory(&preview))
            .err()
            .map(|e| format!("validate: {e}")),
    }
}

/// Resolve a display artifact with placeholders instead of reading credential
/// sources. This avoids value-based redaction gaps (numeric secrets, colliding
/// injection keys, and secrets embedded in other strings). An error names
/// its stage, `parse` or `template`, and holds only what the caller sent.
pub(crate) fn preview_experiment(
    toon: &str,
    vars: &std::collections::HashMap<String, String>,
) -> Result<tumult_core::types::Experiment, String> {
    use tumult_core::{
        engine::{apply_template_vars, parse_experiment, validate_placeholders},
        types::ConfigValue,
    };
    let raw = parse_experiment(toon).map_err(|e| format!("parse: {e}"))?;
    let config = raw
        .configuration
        .iter()
        .map(|(key, value)| {
            let value = match value {
                ConfigValue::Inline { value } => value.clone(),
                ConfigValue::Env { .. } => "[REDACTED]".into(),
            };
            (key.clone(), value)
        })
        .collect::<std::collections::HashMap<_, _>>();
    let secrets = raw
        .secrets
        .iter()
        .flat_map(|(group, entries)| {
            entries
                .keys()
                .map(move |key| (format!("{group}.{key}"), "[REDACTED]".to_string()))
        })
        .collect::<std::collections::HashMap<_, _>>();
    apply_template_vars(&raw, vars, &config, &secrets).map_err(|error| {
        // A placeholder that nothing fills is told in the words of the CLI
        // and of MCP.
        let unfilled = validate_placeholders(&raw, vars).err();
        format!("template: {}", unfilled.unwrap_or(error))
    })
}

/// The statements of the runs, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    [control::sql_corpus(), read::sql_corpus()].concat()
}
