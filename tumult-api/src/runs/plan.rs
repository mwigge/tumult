//! The dry run (`POST /api/runs/dry-run`): the plan, what the daemon says to
//! it, and the blast-radius scope summary it carries.

use crate::error::ApiError;
use std::collections::HashMap;

use crate::auth::Principal;
use axum::extract::State;
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_core::types::Experiment;
use tumult_ingest::approvals::Tier;
use tumult_ingest::runs::{Refusal, Tools, RULE_DEFINITION};
use tumult_lake::RegisteredDefinition;

use crate::sql_util::with_reader;
use crate::ApiState;

/// JSON body: which registered definition, or which candidate that has no
/// draft yet, plus optional template variables.
#[derive(Debug, Deserialize)]
pub struct DryRunRequest {
    registry_id: Option<String>,
    candidate: Option<String>,
    #[serde(default)]
    vars: HashMap<String, String>,
    /// The environment of the run; `dev` when it is left out, as for a run.
    #[serde(default)]
    env: crate::asked_env::AskedEnv,
    target: Option<String>,
}

/// `POST /api/runs/dry-run` — what a run of a registered definition would
/// do, with nothing started. A `candidate` in place of the `registry_id` is
/// the dry run of the draft it would be, and keeps none. The answer holds:
///
/// - `plan`: the resolved plan (title, estimate, baseline, hypothesis
///   probes, method steps in order, guards, rollbacks), the JSON counterpart
///   of the CLI's `--dry-run`, with server-derived values masked, and its
///   `scope`, the blast radius for the launch preview;
/// - `allowed`: whether the daemon would run it, and `refusals`, each rule
///   that says no with its `reason`. `stops` is `run` for a rule that ends
///   the run before its first step, and `approval` for one that holds its
///   approval as things are now;
/// - `warnings`: what a fault of the plan lacks, each with its `rule` and
///   its `reason`: a guard, a rollback where it does not end by itself, an
///   environment or a note of its blast radius. For a run that an agent asks
///   for they are `refusals`, and for a person they stop nothing. A
///   definition in an old form, which a later release will not read, is
///   among them with the rule `definition.old_form`, and stops no one;
/// - `operator_steps`: a line for each step that runs under an entry of the
///   operator, not as a tool Tumult provides;
/// - `tier`, `needs_approval` and `approver_role`, for the `env` of the
///   request, or `dev`;
/// - `execution_hash`: what `POST /api/runs` takes to ask for the plan that
///   was seen, with the same `env` and `target` and no other;
/// - `tools`: each tool the plan uses with its digest, which an approval
///   binds.
///
/// A definition that can not be filled in, or whose objective names a
/// retired SLO or one the lake does not keep, is not `valid`: it has no
/// plan, and its one refusal says why. A GameDay is a 422: it starts on its
/// own page.
///
/// It writes nothing but its line in the log of the service: no run, no
/// registry row, no file. No answer holds a value or a folder of the host.
pub async fn dry_run(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<DryRunRequest>,
) -> Result<Json<Value>, ApiError> {
    if !principal.env_allowed(&req.env) {
        return Err(crate::error::forbidden(
            "environment is outside the principal's scopes",
        ));
    }
    let (env, target) = (&*req.env, req.target.as_deref());
    let def = match (&req.registry_id, &req.candidate) {
        (Some(id), None) => {
            let def = super::registry_or_404(&state, &principal, id, Some(env), target).await?;
            super::require_runnable(&state, &def).await?;
            def
        }
        (None, Some(id)) => {
            crate::drafts::definition_of(&state, &principal, id, env, target).await?
        }
        _ => {
            return Err(crate::error::bad_request(
                "name one of registry_id and candidate",
            ))
        }
    };
    let answer = answer_of(&state, &principal, &req, &def).await?;
    log_the_dry_run(&principal, &def.id, &answer);
    Ok(Json(answer))
}

/// The line in the log for a dry run: who asked, through which agent, for
/// which definition, and what the answer was.
fn log_the_dry_run(principal: &Principal, registry_id: &str, answer: &Value) {
    let agent = principal.through_agent.as_ref();
    let rules: Vec<&str> = answer["refusals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|refusal| refusal["rule"].as_str())
        .collect();
    tracing::info!(
        name: "api.run.dry_run",
        {
            enduser.id = principal.user_id.as_str(),
            enduser.name = principal.username.as_str(),
            tumult.token.id = agent.map(|agent| agent.token_id.as_str()),
            mcp.client.name = agent.map(|agent| agent.client.as_str()),
            tumult.registry.id = registry_id,
            tumult.run.tier = answer["tier"].as_str(),
            tumult.run.allowed = answer["allowed"].as_bool(),
            tumult.run.refused_by = rules.join(","),
        },
        "a dry run was asked for"
    );
}

/// The answer for a plan that is not valid, for `reason`.
fn not_valid(rule: &str, reason: &str) -> Value {
    json!({
        "valid": false,
        "error": reason,
        "allowed": false,
        "refusals": [stopping("run", &Refusal::new(rule, reason))],
    })
}

/// `refusal` as the answer gives it: `stops` says what it stops.
fn stopping(stops: &str, refusal: &Refusal) -> Value {
    json!({"rule": refusal.rule, "reason": refusal.reason, "stops": stops})
}

/// The rule of a preparation error, by its stage: a value of the host that
/// the tool policy does not list, or a definition that does not hold.
fn rule_of(error: &str) -> &'static str {
    if error.starts_with("sources:") {
        return "tool.server_source";
    }
    RULE_DEFINITION
}

/// What an admin binds of the plan of `def` with the values `vars` to `env`:
/// its private hash, and its tools with their digests. A plan that the daemon
/// would refuse there is a 422 with each refusal, as for a run. So is one that
/// is not what it says: for another environment, or a fault called a probe.
pub(crate) async fn plan_to_bind(
    state: &ApiState,
    def: &RegisteredDefinition,
    vars: &HashMap<String, String>,
    env: &str,
) -> Result<(String, Tools), ApiError> {
    let toon = &def.definition_toon;
    let refused = |rule: &str, reason: &str| super::can_not_start(&[Refusal::new(rule, reason)]);
    let (resolved, injected) = super::prepared(state, toon, vars)
        .await?
        .map_err(|error| refused(rule_of(&error), &error))?;
    if let Some(reason) = super::slo_refusal(state, &resolved, toon).await? {
        return Err(refused("slo.not_in_use", &reason));
    }
    let refusals = super::refusals_of(state, toon, vars, &resolved, Some(env)).await?;
    if !refusals.is_empty() {
        return Err(super::can_not_start(&refusals));
    }
    let known = super::known(state, &resolved, env).await?;
    let untrue: Vec<Refusal> = known
        .not_as_it_says(&resolved, env)
        .into_iter()
        .map(|reason| Refusal::new(NOT_AS_IT_SAYS, reason))
        .collect();
    if !untrue.is_empty() {
        return Err(super::can_not_start(&untrue));
    }
    let tools = known
        .tools
        .ok_or_else(|| refused("tool.not_ready", "the tools of the test can not be read"))?;
    let hash = tumult_ingest::execution_policy::execution_hash(&resolved, &injected)
        .map_err(crate::error::bad_request)?;
    Ok((hash, tools))
}

/// The rule of a plan that an admin can not allow, as it says something that
/// is not so.
const NOT_AS_IT_SAYS: &str = "binding.not_as_it_says";

/// What the daemon says to a run of `def` as `req` asks for it.
async fn answer_of(
    state: &ApiState,
    principal: &Principal,
    req: &DryRunRequest,
    def: &RegisteredDefinition,
) -> Result<Value, ApiError> {
    let toon = &def.definition_toon;
    let prepared = super::prepared(state, toon, &req.vars).await?;
    let (resolved, injected) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => return Ok(not_valid(rule_of(&error), &error)),
    };
    if let Some(refusal) = super::slo_refusal(state, &resolved, toon).await? {
        return Ok(not_valid("slo.not_in_use", &refusal));
    }
    let experiment = super::previewed(toon, &req.vars)
        .await?
        .map_err(crate::error::bad_request)?;
    let execution_hash = tumult_ingest::execution_policy::execution_hash(&resolved, &injected)
        .map_err(crate::error::bad_request)?;

    let judged = super::judged(state, toon, &req.vars, &resolved, Some(&*req.env)).await?;
    // A daemon without a run queue runs nothing.
    let (judged, tools) = judged.unwrap_or_else(|| {
        let refusal = Refusal::new("run_queue.off", "run queue is not wired");
        (vec![refusal], Tools::new())
    });
    let mut refusals: Vec<Value> = judged.iter().map(|one| stopping("run", one)).collect();
    // An agent has to give a fault all of it; a person is warned.
    let mut warnings =
        super::lacks_for_an_agent(state, experiment.clone(), &resolved, &req.env).await?;
    if principal.is_an_agent() {
        refusals.extend(warnings.drain(..).map(|one| stopping("run", &one)));
    }
    // The file runs as it is, so this stops no one.
    warnings.extend(super::old_form(toon));
    let context = context_of(state, principal, req, &resolved, &injected).await?;
    if let Some(error) = context["error"].as_str() {
        let refusal = Refusal::new("execution.not_bound", error);
        refusals.push(stopping("run", &refusal));
    }
    let tier = context["tier"].as_str().map(str::to_string);
    let approver = tier
        .as_deref()
        .filter(|_| context["starts_alone"].is_null())
        .map(crate::release::approver_role);
    let stopped = !refusals.is_empty();
    refusals.extend(holds_of(state, req, tier.as_deref(), &resolved).await?);
    // A digest tells of a file of the host: no answer with a refusal has any.
    let tools = if refusals.is_empty() {
        tools
    } else {
        Tools::new()
    };

    let operator_steps = super::operator_steps(state, toon, &resolved, &req.env).await?;

    let mut answer = json!({
        "valid": true,
        "registry_id": def.id,
        "allowed": !stopped,
        "refusals": refusals,
        "warnings": warnings,
        "operator_steps": operator_steps,
        "tier": tier,
        "needs_approval": tier.as_ref().map(|_| approver.is_some()),
        "approver_role": approver.map(|role| role.as_str()),
        "tools": tools,
        "execution_hash": tumult_ingest::execution_policy::preview_token(
            &execution_hash,
            Some(&*req.env),
            req.target.as_deref(),
        ),
        "execution_context": context,
        "plan": {
            "title": experiment.title,
            "description": experiment.description,
            "tags": experiment.tags,
            "estimate": experiment.estimate,
            "baseline": experiment.baseline,
            "hypothesis": experiment.steady_state_hypothesis,
            "guards": experiment.guards,
            "method": experiment.method,
            "rollbacks": experiment.rollbacks,
            "rollbacks_only_after_method": experiment.rollbacks_only_after_method,
            "controls": experiment.controls,
            "load": experiment.load,
            "regulatory": experiment.regulatory,
            "blast_radius": experiment.blast_radius,
            "scope": scope_of(&experiment),
        },
    });
    hide_secrets(&mut answer["plan"]);
    if principal.role == tumult_auth::Role::Admin && principal.env_scopes.is_empty() {
        answer["binding_hash"] = json!(execution_hash);
    }
    Ok(answer)
}

/// Show each address in `plan` without what can be a secret in it, and `***`
/// for each value of the headers and the body that a step sends. The names of
/// the headers stay. Any other text of the definition is shown as it is.
fn hide_secrets(plan: &mut Value) {
    match plan {
        Value::String(text) => *text = tumult_core::types::shown_text(text).into_owned(),
        Value::Array(items) => items.iter_mut().for_each(hide_secrets),
        Value::Object(fields) => {
            for (name, value) in fields {
                if name == "headers" {
                    hide_values(value);
                } else {
                    hide_secrets(value);
                }
            }
        }
        _ => {}
    }
}

/// Put `***` in the place of each value in `value`. The names stay.
fn hide_values(value: &mut Value) {
    match value {
        Value::Object(fields) => fields.values_mut().for_each(hide_values),
        _ => *value = "***".into(),
    }
}

/// The `execution_context` of the answer: the tier of the run in the
/// environment it asks for and why no one could approve it, or the error of
/// an execution that is not bound there. `starts_alone` says who allowed its
/// test, for a run that needs no approval, and is `null` for any other.
/// `binding` is what an admin who
/// binds the plan there changes ([`crate::bindings::of_a_dry_run`]).
async fn context_of(
    state: &ApiState,
    principal: &Principal,
    req: &DryRunRequest,
    resolved: &Experiment,
    injected: &HashMap<String, String>,
) -> Result<Value, ApiError> {
    use tumult_ingest::execution_policy::is_bound;
    let env = &*req.env;
    let target = req.target.as_deref();
    let scoped = !principal.env_scopes.is_empty();
    let daemon = state.daemon();
    let daemon_name = daemon.environment.as_deref();
    let place = tumult_ingest::own_run::place_of(
        &state.db_path,
        &tumult_ingest::own_run::Asked {
            env,
            target,
            plan: Some((resolved, injected)),
            daemon: daemon.environment.as_deref(),
        },
    );
    let run = super::Run {
        plan: resolved.clone(),
        injected: injected.clone(),
        env: env.to_string(),
        target: req.target.clone(),
    };
    let agent = principal.is_an_agent();
    let (judged, once_allowed) = super::judge(state, run, scoped, agent).await?;
    // Bindings that can not be read are the error of the run below.
    let bound = is_bound(&state.db_path, resolved, injected, env, target);
    let binding = bound.is_ok().then(|| {
        let known_here = judged.as_ref().ok();
        crate::bindings::of_a_dry_run(principal, known_here, once_allowed, &place, daemon_name)
    });
    let judged = match judged {
        Ok(judged) => judged,
        Err(error) => {
            return Ok(json!({"env": env, "target": target, "error": error, "binding": binding}))
        }
    };
    let approvers = with_reader(&state.db_path, crate::release::approvers).await?;
    let requester = principal
        .actor()
        .unwrap_or_else(|| crate::release::OPEN_REQUESTER.into());
    let tier = judged.waits(agent).tier;
    let starts_alone = judged.starts_alone(agent);
    let needs_another_person = place
        .needs_another_person()
        .filter(|_| starts_alone.is_none());
    // Why no one could approve the run this dry run would ask for.
    let cannot_approve = if starts_alone.is_some() {
        Value::Null
    } else {
        crate::release::for_request(
            tier,
            env,
            &requester,
            state.autopilot_policy_broken(),
            &approvers,
            place,
            || bound,
        )
    };
    Ok(json!({
        "env": env,
        "target": target,
        "tier": tier.as_str(),
        "error": null,
        "starts_alone": starts_alone,
        "cannot_approve": cannot_approve,
        "needs_another_person": needs_another_person,
        "daemon_environment": daemon.environment,
        "binding": binding,
    }))
}

/// What would hold the approval of a run of the tier `tier` now: a rule of
/// the T3 gate, or an autopilot policy that did not load. The run could
/// still be asked for, and it would wait.
async fn holds_of(
    state: &ApiState,
    req: &DryRunRequest,
    tier: Option<&str>,
    resolved: &Experiment,
) -> Result<Option<Value>, ApiError> {
    if tier != Some(Tier::T3.as_str()) {
        return Ok(None);
    }
    let env = req.env.name.clone();
    if state.autopilot_policy_broken() {
        let refusal = Refusal::new("autopilot_policy", crate::release::BROKEN_POLICY);
        return Ok(Some(stopping("approval", &refusal)));
    }
    let (policy, target) = (state.autopilot_policy(), req.target.clone());
    let resolved = resolved.clone();
    let hold = with_reader(&state.db_path, move |reader| {
        let gate = crate::approvals::T3Gate {
            policy: policy.as_deref(),
            run_id: "dry-run",
            env: &env,
            target: target.as_deref(),
            now_ns: crate::sql_util::now_ns(),
        };
        gate.hold_now(reader, &resolved)
    })
    .await?;
    Ok(hold.map(|(rule, reason)| stopping("approval", &Refusal::new(rule, reason))))
}

/// The blast-radius summary of a resolved experiment: the declared note, the
/// fault-injecting method steps with their identifying arguments, the guards
/// and the concurrent-fault cap. `only_measures` is whether nothing in the
/// plan can act: a plan without a fault can still have a rollback, a control
/// or a load. `target` is the target the definition declares, and `affects`
/// the different targets the steps name. Nulls and empty lists stand for "nothing
/// declared" — the block is always present.
fn scope_of(experiment: &tumult_core::types::Experiment) -> Value {
    let actions: Vec<Value> = experiment
        .method
        .iter()
        .filter(|a| a.activity_type == tumult_core::types::ActivityType::Action)
        .map(|a| {
            let (provider, action, targets) = provider_summary(&a.provider);
            json!({
                "step": a.name,
                "provider": provider,
                "action": action,
                "targets": targets,
            })
        })
        .collect();
    let guards: Vec<Value> = experiment
        .guards
        .iter()
        .map(|g| {
            json!({
                "name": g.name,
                "probe": g.probe.name,
                "min_breaches": g.min_breaches,
                "back_within_s": g.back_within_s,
            })
        })
        .collect();
    json!({
        "blast_radius": experiment.blast_radius,
        "actions": actions,
        "guards": guards,
        "max_concurrent_faults": experiment.max_concurrent_faults,
        "only_measures": experiment.only_measures(),
        "target": super::aims::declared(experiment),
        "affects": super::aims::affects(experiment),
    })
}

/// One-line provider identity plus the arguments that name its target.
fn provider_summary(provider: &tumult_core::types::Provider) -> (String, String, Value) {
    use tumult_core::types::Provider;
    let targets = Value::Object(super::aims::target_arguments(provider));
    match provider {
        Provider::Native {
            plugin, function, ..
        }
        | Provider::Script {
            plugin, function, ..
        } => (plugin.clone(), function.clone(), targets),
        Provider::Process { path, .. } => (String::from("process"), path.clone(), targets),
    }
}
