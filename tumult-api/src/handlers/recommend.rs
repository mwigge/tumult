//! `POST /api/risks/{id}/recommend` — risk → experiment → autopilot
//! candidate. A passive finding names what is missing; this turns it into
//! an experiment and an autopilot [`Candidate`] with a [`Trigger::Risk`] that the policy gate
//! evaluates and records when a policy is loaded. Operators only.
//!
//! The experiment is the one the finding is about, or a draft of the
//! generator ([`tumult_intelligence::generator`]) that fits the target of
//! the finding. A target that no fault or load fits gets a 422 that says
//! why, and nothing is kept. The draft is kept as `POST /api/drafts` keeps
//! one, so only who sees its environment finds it.
//!
//! `GET /api/risks` says of each finding whether a test of it can be made
//! (`say_of_each`), by the same rules and in the same words.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Serialize;
use serde_json::{json, Value};
use tumult_auth::Role;
use tumult_autopilot::{AmbientContext, ConfidenceTier, Trigger};
use tumult_core::engine::parse_experiment;
use tumult_intelligence::generator::{Candidate, Generated, Lake, NotDrafted, NotOffered, Refusal};
use tumult_risk::{Definition, ExperimentLatest, Inputs, Risk, Severity};

use crate::auth::Principal;
use crate::error::{unavailable, unprocessable, ApiError};
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

/// What the answer recommends: a draft that fits the target, or a rerun of
/// the experiment the finding is about.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Recommendation {
    Scaffold {
        plugin: String,
        action: String,
        target: String,
        kind: String,
        rationale: String,
    },
    Rerun {
        experiment: String,
        rationale: String,
    },
}

/// What a finding asks for, before a fault is looked for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Wanted {
    /// A test of the discipline `kind` that fits `target`.
    Fitting {
        target: String,
        kind: String,
        rationale: String,
    },
    Rerun {
        experiment: Registration,
        rationale: String,
    },
}

/// How a finding names the registered definition to run again.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Registration {
    Id(String),
    /// The newest one with this name.
    Name(String),
}

/// Why no test of a finding can be made.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NoTest {
    status: StatusCode,
    /// What is missing, with no full stop.
    why: String,
    /// What the reader does about it, in one short line.
    what_to_do: String,
}

impl NoTest {
    fn unfit(why: String, what_to_do: String) -> Self {
        Self {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            why,
            what_to_do,
        }
    }

    fn not_registered(name: &str) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            why: format!("no registered definition has the name {name}"),
            what_to_do: "Register its experiment first. Then Tumult can run it again.".into(),
        }
    }
}

impl From<NoTest> for ApiError {
    fn from(no: NoTest) -> Self {
        use axum::response::IntoResponse;
        (
            no.status,
            Json(json!({"error": format!("{}. {}", no.why, no.what_to_do)})),
        )
            .into_response()
            .into()
    }
}

/// The disciplines the generator has a fault or a load for.
const DRAFTED_KINDS: [&str; 4] = ["chaos", "dr", "robustness", "performance"];

/// The experiments of the target of `risk`, in its environment.
fn experiments_of<'i>(
    risk: &'i Risk,
    inputs: &'i Inputs,
) -> impl Iterator<Item = &'i ExperimentLatest> {
    let is_its = |t: &&tumult_risk::TargetEvidence| {
        Some(&t.target) == risk.target.as_ref() && t.environment == risk.environment
    };
    let its = inputs.targets.iter().filter(is_its);
    its.flat_map(|t| &t.experiments)
}

/// The name of the experiment that the subject of `risk` names before its
/// objective. Both may hold a `/`, so the subject alone does not tell.
fn before_its_objective(risk: &Risk, inputs: &Inputs) -> Option<String> {
    experiments_of(risk, inputs)
        .find(|e| {
            let objective = risk.subject.strip_prefix(e.name.as_str());
            objective
                .and_then(|rest| rest.strip_prefix('/'))
                .is_some_and(|id| id == "rto" || e.verdicts.iter().any(|v| v.nfr_id == id))
        })
        .map(|e| e.name.clone())
}

fn is_registered(name: &str, definitions: &[Definition]) -> bool {
    definitions.iter().any(|d| d.name == name)
}

/// The newest experiment that gave the stale evidence `risk` is about and
/// that is registered.
fn newest_registered(risk: &Risk, inputs: &Inputs) -> Option<String> {
    experiments_of(risk, inputs)
        .filter(|e| e.kind.as_ref() == Some(&risk.subject))
        .filter(|e| is_registered(&e.name, &inputs.definitions))
        .max_by_key(|e| e.last_run_ns)
        .map(|e| e.name.clone())
}

/// Map one finding of the scan of `inputs` to the experiment that would
/// retire it.
///
/// # Errors
///
/// Returns why there is none: no automated experiment fits (security
/// findings, for one), or the one to run again is not registered.
pub(crate) fn wanted_for(risk: &Risk, inputs: &Inputs) -> Result<Wanted, NoTest> {
    let target = risk.target.clone().unwrap_or_else(|| risk.subject.clone());
    let kind = risk
        .recommended_kind
        .clone()
        .unwrap_or_else(|| "chaos".into());
    let none_fits = || {
        NoTest::unfit(
            format!(
                "no automated experiment fits rule {} ({})",
                risk.rule, risk.title
            ),
            "Tumult has no test for this finding. Write one yourself, or do what the finding says."
                .into(),
        )
    };
    let fitting = |rationale: String| {
        if !DRAFTED_KINDS.contains(&kind.as_str()) {
            return Err(none_fits());
        }
        Ok(Wanted::Fitting {
            target: target.clone(),
            kind: kind.clone(),
            rationale,
        })
    };
    let rerun = |name: Option<String>, rationale: &str| {
        let name = name.ok_or_else(none_fits)?;
        if !is_registered(&name, &inputs.definitions) {
            return Err(NoTest::not_registered(&name));
        }
        Ok(Wanted::Rerun {
            experiment: Registration::Name(name),
            rationale: rationale.to_string(),
        })
    };
    let after_the_fix = "the latest run deviated; rerun after the fix to close the finding";
    match risk.rule.as_str() {
        "discipline_gap" => fitting(format!(
            "no {kind} evidence for {target}; start with one bounded test"
        )),
        "stale_evidence" => match newest_registered(risk, inputs) {
            None => fitting(format!("{kind} evidence for {target} is stale")),
            name => rerun(name, "evidence is stale; rerun the latest experiment"),
        },
        "latest_run_failed" => rerun(Some(risk.subject.clone()), after_the_fix),
        "objective_breached" | "recovery_target_missed" => {
            rerun(before_its_objective(risk, inputs), after_the_fix)
        }
        "never_run_definition" => Ok(Wanted::Rerun {
            experiment: Registration::Id(risk.subject.clone()),
            rationale: "a registered definition that never ran".into(),
        }),
        "untested_dependency" => fitting(format!("{target} is called but nothing ever tested it")),
        "single_replica" | "no_pod_disruption_budget" => fitting(format!(
            "{target} cannot lose an instance; prove what happens when it does"
        )),
        "no_resource_limits" => fitting(format!(
            "{target} has no limits; find out what a fault does to it"
        )),
        "no_readiness_probe" => fitting(format!(
            "{target} has no readiness probe; it keeps receiving traffic while it is down"
        )),
        _ => Err(none_fits()),
    }
}

/// Whether `candidate` tests the discipline `kind`: a load for performance,
/// a fault that a rollback recovers from for recovery, else any fault.
fn tests_the(kind: &str, candidate: &Candidate) -> bool {
    match kind {
        "performance" => candidate.kind == "load",
        "dr" => candidate.kind == "fault" && candidate.rollback.is_some(),
        _ => candidate.kind == "fault",
    }
}

/// Whether what is `not` offered would be a test of the discipline `kind`: a
/// load for performance, else a fault. A target that nothing fits has no
/// function, and its reason is for each kind.
fn could_test_the(kind: &str, not: &NotOffered) -> bool {
    let is_a_load = not.function.starts_with("load::");
    not.function.is_empty() || is_a_load == (kind == "performance")
}

/// Why nothing the generator has fits `target` for a test of `kind`.
fn nothing_fits(target: &str, kind: &str, found: Option<&Generated>) -> NoTest {
    // One reason of several: with all of them a reader could not tell which
    // advice is for which.
    let refused = found.and_then(|found| {
        let of_the_kind = found
            .not_offered
            .iter()
            .filter(|not| could_test_the(kind, not));
        of_the_kind.map(|not| &not.reason).min()
    });
    if let Some(Refusal {
        why, what_to_do, ..
    }) = refused
    {
        return NoTest::unfit(
            format!("no {kind} test fits {target}: {why}"),
            format!("{what_to_do}."),
        );
    }
    let (because, what_to_do) = match found {
        None => (
            "no registered experiment names it as its target, so its kind of system and its \
             address are not known"
                .to_string(),
            format!(
                "Tumult does not know {target} yet. Register an experiment that has it as target."
            ),
        ),
        Some(found) if found.candidates.is_empty() && found.not_offered.is_empty() => (
            "no fault that fits it is due: each ran not long ago".to_string(),
            format!("Each fault that fits {target} ran not long ago. Wait, or pick one yourself."),
        ),
        Some(_) => (
            format!("what fits it is no {kind} test"),
            format!("Tumult has no {kind} test for this kind of system. Write one yourself."),
        ),
    };
    NoTest::unfit(
        format!("no {kind} test fits {target}: {because}"),
        what_to_do,
    )
}

/// The candidates in `found` that test the discipline `kind` on `target`.
///
/// # Errors
///
/// Returns why there is none.
fn fitting_in<'g>(
    found: Option<&'g Generated>,
    target: &str,
    kind: &str,
) -> Result<Vec<&'g Candidate>, NoTest> {
    let candidates = found.iter().flat_map(|found| &found.candidates);
    let fitting: Vec<&Candidate> = candidates.filter(|c| tests_the(kind, c)).collect();
    if fitting.is_empty() {
        return Err(nothing_fits(target, kind, found));
    }
    Ok(fitting)
}

/// The environments the generator reads for `risk`: its own when it names
/// one, else what `principal` sees.
fn read_for(risk: &Risk, principal: &Principal) -> Vec<String> {
    match &risk.environment {
        Some(environment) => vec![environment.clone()],
        None => principal.env_scopes.clone(),
    }
}

/// Whether `principal` may ask for the test of a finding here. An agent may
/// not: it reads the findings as every role does.
pub(crate) fn may_ask(state: &ApiState, principal: &Principal) -> bool {
    principal.role >= Role::Operator && !principal.is_an_agent() && state.ingest_handle().is_some()
}

/// Say of each finding in `report`, the body of `GET /api/risks`, whether
/// Tumult can make a test of it, and else why not: the field `test`. Nothing
/// is drafted or kept, so the press may still find a reason of its own, such
/// as a program that is missing.
///
/// The lake is read once for each environment of the findings, all at the
/// same time.
pub(crate) async fn say_of_each(
    state: &ApiState,
    principal: &Principal,
    inputs: &Inputs,
    report: &tumult_risk::Report,
    body: &mut Value,
) -> Result<(), ApiError> {
    let lists = [("risks", &report.risks), ("suppressed", &report.suppressed)];
    let of_all = || lists.iter().flat_map(|(_, risks)| risks.iter());
    let mut systems: BTreeMap<Vec<String>, BTreeSet<String>> = BTreeMap::new();
    for risk in of_all() {
        if let Ok(Wanted::Fitting { target, .. }) = wanted_for(risk, inputs) {
            let targets = systems.entry(read_for(risk, principal)).or_default();
            targets.insert(target);
        }
    }
    let reads = systems.into_iter().map(|(envs, targets)| {
        let path = state.db_path.as_ref().clone();
        let readers = state.connectors.readers();
        tokio::task::spawn_blocking(move || {
            let lake = Lake::read_beside(&path, &envs, readers.as_ref())?;
            let suggest = |target: String| (target.clone(), lake.suggest_for(&target));
            Ok::<_, String>((envs, targets.into_iter().map(suggest).collect()))
        })
    });
    // Each read starts here, before the first is waited for.
    let reads: Vec<_> = reads.collect();
    let mut found: BTreeMap<Vec<String>, BTreeMap<String, Option<Generated>>> = BTreeMap::new();
    for read in reads {
        let (envs, suggested) = read
            .await
            .map_err(|e| internal(format!("the generator failed: {e}")))?
            .map_err(internal)?;
        found.insert(envs, suggested);
    }
    let test_of = |risk: &Risk| -> Result<(), NoTest> {
        let Wanted::Fitting { target, kind, .. } = wanted_for(risk, inputs)? else {
            return Ok(());
        };
        let suggested = found
            .get(&read_for(risk, principal))
            .and_then(|there| there.get(&target)?.as_ref());
        fitting_in(suggested, &target, &kind).map(|_| ())
    };
    for (list, risks) in lists {
        for (risk, row) in risks
            .iter()
            .zip(body[list].as_array_mut().into_iter().flatten())
        {
            row["test"] = match test_of(risk) {
                Ok(()) => json!({"can_make": true}),
                Err(no) => json!({
                    "can_make": false,
                    "why_not": no.why,
                    "what_to_do": no.what_to_do,
                }),
            };
        }
    }
    Ok(())
}

fn confidence(risk: &Risk) -> ConfidenceTier {
    if risk.severity >= Severity::High {
        ConfidenceTier::High
    } else {
        ConfidenceTier::Directional
    }
}

/// The draft `toon` as a test of the discipline `kind`, so its run scores
/// there.
fn with_kind(toon: &str, kind: &str) -> Result<String, String> {
    let mut experiment = parse_experiment(toon).map_err(|e| e.to_string())?;
    experiment.kind =
        serde_json::from_value(json!(kind)).map_err(|e| format!("unknown kind '{kind}': {e}"))?;
    tumult_authoring::encode_experiment(&experiment).map_err(|e| e.to_string())
}

struct Registered {
    id: String,
    name: String,
    registered: bool,
    toon: Option<String>,
    /// The draft it is, for one the generator made.
    draft: Option<Value>,
    introspection: tumult_ingest::approvals::Introspection,
}

/// Keep the draft of the first candidate that fits `target` for a test of
/// `kind` and that the daemon would run: its fault, and the definition.
///
/// The generator reads only what `principal` sees, and in the environment
/// of the finding when it names one.
async fn draft_what_fits(
    state: &ApiState,
    principal: &Principal,
    risk: &Risk,
    target: &str,
    kind: &str,
) -> Result<(String, Registered), ApiError> {
    let lake = crate::drafts::read_lake(state, read_for(risk, principal)).await?;
    let (system, discipline) = (target.to_string(), kind.to_string());
    let drafted = tokio::task::spawn_blocking(move || {
        let found = lake.suggest_for(&system);
        let fitting = fitting_in(found.as_ref(), &system, &discipline)?;
        let draft = |candidate: &Candidate| lake.draft(&candidate.id, &BTreeMap::new());
        Ok::<Vec<_>, NoTest>(fitting.into_iter().map(draft).collect())
    })
    .await
    .map_err(|e| internal(format!("the generator failed: {e}")))??;
    let mut refused = Vec::new();
    for candidate in drafted {
        let candidate = match candidate {
            Ok(candidate) => candidate,
            Err(NotDrafted::NoSuchCandidate) => continue,
            Err(NotDrafted::Refused(reason)) => {
                refused.push(reason.to_string());
                continue;
            }
        };
        let toon = with_kind(&candidate.draft, kind).map_err(internal)?;
        let preview = match crate::runs::checked(state, &toon, &HashMap::new()).await? {
            Ok(preview) => preview,
            Err(answer) => {
                let why = answer["error"].as_str().unwrap_or_default();
                refused.push(format!("{}: {why}", candidate.function));
                continue;
            }
        };
        let (draft, kept) =
            crate::drafts::keep_candidate(state, principal, &candidate, &toon, &preview.title)
                .await?;
        let definition = Registered {
            id: tumult_lake::draft_definition_id(&tumult_lake::definition_hash(&toon)),
            name: preview.title.clone(),
            registered: kept.made,
            toon: Some(toon),
            draft: Some(json!({"id": draft.id, "version": kept.version})),
            introspection: tumult_ingest::approvals::introspect(&preview),
        };
        return Ok((candidate.function, definition));
    }
    Err(unprocessable(format!(
        "no {kind} test that fits {target} can run here: {}",
        refused.join("; ")
    )))
}

async fn find_registered(
    state: &ApiState,
    experiment: Registration,
) -> Result<Registered, ApiError> {
    let stmt = registered_sql(&experiment);
    let row = with_reader(&state.db_path, move |reader| {
        crate::sql_util::bound_rows(reader, &stmt).map(|rows| rows.into_iter().next())
    })
    .await?;
    let Some(row) = row else {
        let (Registration::Id(named) | Registration::Name(named)) = experiment;
        return Err(NoTest::not_registered(&named).into());
    };
    let toon = row["definition_toon"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let experiment = crate::runs::previewed(&toon, &HashMap::new())
        .await?
        .map_err(internal)?;
    Ok(Registered {
        id: row["id"].as_str().unwrap_or_default().to_string(),
        name: row["name"].as_str().unwrap_or_default().to_string(),
        registered: false,
        toon: None,
        draft: None,
        introspection: tumult_ingest::approvals::introspect(&experiment),
    })
}

fn candidate_for(
    risk: &Risk,
    rec: &Recommendation,
    reg: &Registered,
) -> tumult_autopilot::Candidate {
    let (plugin, action) = match rec {
        Recommendation::Scaffold { plugin, action, .. } => (plugin.clone(), action.clone()),
        Recommendation::Rerun { .. } => reg
            .introspection
            .first_fault
            .clone()
            .unwrap_or_else(|| ("run".into(), "run".into())),
    };
    let rationale = match rec {
        Recommendation::Scaffold { rationale, .. } | Recommendation::Rerun { rationale, .. } => {
            rationale.clone()
        }
    };
    tumult_autopilot::Candidate {
        id: uuid::Uuid::new_v4().to_string(),
        service_id: risk.target.clone().unwrap_or_else(|| risk.subject.clone()),
        tier: risk.environment.clone(),
        plugin,
        action,
        article_id: risk.id.clone(),
        score: f64::from(risk.rank.min(100)) / 100.0,
        reasons: vec![risk.title.clone(), rationale],
        confidence: confidence(risk),
        playbook_experiment: Some(reg.name.clone()),
        experiment_has_guard: reg.introspection.has_guard,
        experiment_has_rollback: reg.introspection.has_rollback,
        experiment_has_steady_state: reg.introspection.has_steady_state,
        experiment_fault_count: reg.introspection.fault_count,
        playbook_error: None,
        trigger: Trigger::Risk {
            risk_id: risk.id.clone(),
            rule: risk.rule.clone(),
        },
    }
}

/// Run the validator and, when a policy is loaded, the gate; the decision
/// is recorded on the single writer so the audit trail holds it.
async fn decide(
    state: &ApiState,
    risk: &Risk,
    candidate: &tumult_autopilot::Candidate,
    open_deviation: bool,
) -> Result<(Value, Option<Value>), ApiError> {
    let validator = tumult_autopilot::validate(candidate);
    let validator_json = json!({
        "hollow": validator.hollow,
        "blockers": validator.blockers,
        "enactable": validator.enactable,
    });
    let Some(policy) = state.autopilot_policy() else {
        return Ok((validator_json, None));
    };
    let ambient = AmbientContext {
        open_deviation_for_target: open_deviation,
        runs_today: 0,
        hours_since_last_run_on_service: None,
        within_business_hours: true,
        concurrent_experiments: 0,
        // Unknown at pre-flight: the run-time approval gate re-evaluates
        // with live telemetry before anything is enacted.
        guard_telemetry_ok: None,
        // The approval gate reads the SLOs of the run when it starts.
        slo_freeze_hold: None,
    };
    let decision =
        tumult_autopilot::evaluate(&policy.policy, candidate, &ambient, None, &validator);
    let verdict = match &decision.verdict {
        tumult_autopilot::Verdict::Enact => "enact",
        tumult_autopilot::Verdict::Downgrade { .. } => "downgrade",
        tumult_autopilot::Verdict::Propose { .. } => "propose",
        tumult_autopilot::Verdict::Veto { .. } => "veto",
    }
    .to_string();
    let decision_json = json!({
        "verdict": verdict,
        "detail": serde_json::to_value(&decision.verdict).map_err(|e| internal(e.to_string()))?,
        "rules_evaluated": decision.rules_evaluated,
        "policy_hash": policy.policy_hash(),
    });
    let Some(ingest) = state.ingest_handle() else {
        return Ok((validator_json, Some(decision_json)));
    };
    let record = tumult_lake::duckdb_store::autopilot::DecisionRecord {
        id: candidate.id.clone(),
        decided_at_ns: now_ns(),
        trigger: "risk".into(),
        service_id: candidate.service_id.clone(),
        tier: candidate.tier.clone(),
        plugin: candidate.plugin.clone(),
        action: candidate.action.clone(),
        article_id: risk.id.clone(),
        score: candidate.score,
        reasons: json!(candidate.reasons),
        confidence: serde_json::to_value(candidate.confidence)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default(),
        playbook: candidate.playbook_experiment.clone(),
        validator: validator_json.clone(),
        verdict,
        gate_rules: json!(decision.rules_evaluated),
        gate_detail: decision_json["detail"].clone(),
        policy_hash: policy.policy_hash().to_string(),
        autonomy_score: None,
    };
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(move |writer| {
            writer
                .insert_autopilot_decision(&record)
                .map_err(|e| e.to_string())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    Ok((validator_json, Some(decision_json)))
}

pub(crate) async fn recommend(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (inputs, report) = super::risks::scan_for(&state, &principal, None).await?;
    let Some(risk) = report
        .risks
        .iter()
        .chain(report.suppressed.iter())
        .find(|r| r.id == id)
        .cloned()
    else {
        return Err(crate::error::not_found(format!(
            "no current risk with id {id}"
        )));
    };
    let wanted = wanted_for(&risk, &inputs)?;
    if state.ingest_handle().is_none() {
        return Err(unavailable(
            "recommendations are not wired (no ingest handle)",
        ));
    }
    let (rec, registered) = match wanted {
        Wanted::Fitting {
            target,
            kind,
            rationale,
        } => {
            let (function, registered) =
                draft_what_fits(&state, &principal, &risk, &target, &kind).await?;
            let (plugin, action) = function.split_once("::").unwrap_or((&function, ""));
            let rec = Recommendation::Scaffold {
                plugin: plugin.to_string(),
                action: action.to_string(),
                target,
                kind,
                rationale,
            };
            (rec, registered)
        }
        Wanted::Rerun {
            experiment,
            rationale,
        } => {
            let registered = find_registered(&state, experiment).await?;
            let rec = Recommendation::Rerun {
                experiment: registered.name.clone(),
                rationale,
            };
            (rec, registered)
        }
    };
    let candidate = candidate_for(&risk, &rec, &registered);
    let open_deviation = report.risks.iter().any(|r| {
        r.rule == "latest_run_failed"
            && r.target == risk.target
            && r.environment == risk.environment
    });
    let (validator, decision) = decide(&state, &risk, &candidate, open_deviation).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "risk_id": risk.id,
            "rule": risk.rule,
            "recommendation": rec,
            "experiment": {
                "registry_id": registered.id,
                "name": registered.name,
                "registered": registered.registered,
                "toon": registered.toon,
                "draft": registered.draft,
            },
            "candidate": candidate,
            "validator": validator,
            "decision": decision,
        })),
    ))
}

/// The registered definition that `experiment` names.
fn registered_sql(experiment: &Registration) -> tumult_lake::bind::Bound {
    let mut binds = tumult_lake::bind::Binds::new();
    let (column, value) = match experiment {
        Registration::Id(id) => ("id", id),
        Registration::Name(name) => ("name", name),
    };
    let sql = format!(
        "SELECT id, name, definition_toon FROM run_registry WHERE {column} = {} AND kind IS NULL \
         ORDER BY registered_at_ns DESC LIMIT 1",
        binds.text(value)
    );
    tumult_lake::bind::Bound { sql, binds }
}

/// The statements of the recommendations, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        registered_sql(&Registration::Name("checkout-latency".into())),
        registered_sql(&Registration::Id("reg-1".into())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_core::types::{Experiment, TestKind};

    fn risk(rule: &str, kind: Option<&str>, subject: &str) -> Risk {
        Risk {
            id: "r_1".into(),
            rule: rule.into(),
            severity: Severity::High,
            rank: 80,
            title: "t".into(),
            detail: "d".into(),
            target: Some("database".into()),
            environment: Some("demo".into()),
            subject: subject.into(),
            recommended_kind: kind.map(str::to_owned),
            evidence: vec![],
            suppression: None,
        }
    }

    /// The scan of a lake where `database` of `demo` had the experiments
    /// `ran`, as `(name, kind, last run, objectives)`, and where the
    /// definitions `registered` are.
    fn inputs(ran: &[(&str, &str, i64, &[&str])], registered: &[&str]) -> Inputs {
        let experiments = ran.iter().map(|(name, kind, last_run_ns, objectives)| {
            let verdicts: Vec<Value> = objectives
                .iter()
                .map(|id| {
                    json!({"nfr_id": id, "kind": "latency", "state": "breached",
                           "criticality": "major", "threshold": 1.0})
                })
                .collect();
            json!({"name": name, "kind": kind, "last_run_ns": last_run_ns, "passed": false,
                   "verdicts": verdicts})
        });
        let targets = json!([
            {"target": "database", "environment": "other",
             "experiments": [{"name": "elsewhere", "kind": "chaos", "last_run_ns": 99,
                              "passed": true}]},
            {"target": "database", "environment": "demo",
             "experiments": experiments.collect::<Vec<_>>()},
        ]);
        let definitions = registered.iter().map(|name| Definition {
            id: format!("reg-{name}"),
            name: (*name).into(),
            runs: 1,
        });
        Inputs {
            targets: serde_json::from_value(targets).unwrap(),
            definitions: definitions.collect(),
            ..Inputs::default()
        }
    }

    fn named(wanted: Result<Wanted, NoTest>) -> Option<String> {
        match wanted {
            Ok(Wanted::Rerun {
                experiment: Registration::Name(name),
                ..
            }) => Some(name),
            _ => None,
        }
    }

    #[test]
    fn a_discipline_gap_wants_a_fitting_test_of_the_kind() {
        let gap = |kind| {
            let risk = risk("discipline_gap", Some(kind), kind);
            wanted_for(&risk, &Inputs::default())
        };
        for named in ["chaos", "dr", "robustness", "performance"] {
            assert!(
                matches!(
                    gap(named),
                    Ok(Wanted::Fitting { ref target, ref kind, .. })
                        if target == "database" && kind == named
                ),
                "{named}"
            );
        }
        let no = gap("security").unwrap_err();
        assert_eq!(no.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            no.why,
            "no automated experiment fits rule discipline_gap (t)"
        );
    }

    #[test]
    fn evidence_findings_rerun_the_experiment_they_are_about() {
        let ran: [(&str, &str, i64, &[&str]); 3] = [
            ("pg", "dr", 1, &["p50"]),
            ("pg/failover", "dr", 2, &["p99", "a/b"]),
            ("nightly", "chaos", 3, &[]),
        ];
        let lake = inputs(&ran, &["pg", "pg/failover", "nightly"]);
        for (rule, subject, experiment) in [
            ("objective_breached", "pg/failover/p99", "pg/failover"),
            ("objective_breached", "pg/failover/a/b", "pg/failover"),
            ("recovery_target_missed", "pg/failover/rto", "pg/failover"),
            ("recovery_target_missed", "pg/rto", "pg"),
            ("latest_run_failed", "pg/failover", "pg/failover"),
        ] {
            let wanted = wanted_for(&risk(rule, None, subject), &lake);
            assert_eq!(named(wanted).as_deref(), Some(experiment), "{subject}");
        }
        let unknown = risk("objective_breached", None, "gone/p99");
        assert_eq!(named(wanted_for(&unknown, &lake)), None);

        let gone = wanted_for(&risk("latest_run_failed", None, "gone"), &lake).unwrap_err();
        assert_eq!(gone.status, StatusCode::NOT_FOUND);
        assert_eq!(gone.why, "no registered definition has the name gone");
    }

    #[test]
    fn a_definition_that_never_ran_is_named_by_its_id() {
        let never = risk("never_run_definition", None, "reg-1");
        assert!(matches!(
            wanted_for(&never, &Inputs::default()),
            Ok(Wanted::Rerun { experiment: Registration::Id(ref id), .. }) if id == "reg-1"
        ));
    }

    #[test]
    fn stale_evidence_reruns_the_newest_registered_experiment_of_its_discipline() {
        let ran: [(&str, &str, i64, &[&str]); 4] = [
            ("oldest", "chaos", 1, &[]),
            ("older", "chaos", 2, &[]),
            ("not registered", "chaos", 3, &[]),
            ("of another kind", "performance", 4, &[]),
        ];
        let registered = ["oldest", "older", "of another kind", "elsewhere"];
        let stale = risk("stale_evidence", Some("chaos"), "chaos");

        let known = wanted_for(&stale, &inputs(&ran, &registered));
        let unknown = wanted_for(&stale, &inputs(&ran, &["elsewhere"]));

        assert_eq!(named(known).as_deref(), Some("older"));
        assert!(matches!(
            unknown,
            Ok(Wanted::Fitting { ref target, ref kind, .. })
                if target == "database" && kind == "chaos"
        ));
    }

    #[test]
    fn manifest_and_dependency_findings_want_a_test_of_their_target() {
        let wanted_for = |risk: &Risk| wanted_for(risk, &Inputs::default());
        let mut dependency = risk("untested_dependency", Some("chaos"), "payments");
        dependency.target = None;
        assert!(matches!(
            wanted_for(&dependency),
            Ok(Wanted::Fitting { ref target, .. }) if target == "payments"
        ));
        for rule in [
            "single_replica",
            "no_pod_disruption_budget",
            "no_resource_limits",
            "no_readiness_probe",
        ] {
            assert!(
                matches!(
                    wanted_for(&risk(rule, None, "demo/api")),
                    Ok(Wanted::Fitting { ref kind, .. }) if kind == "chaos"
                ),
                "{rule}"
            );
        }
        assert!(wanted_for(&risk("unknown_rule", None, "x")).is_err());
    }

    #[test]
    fn why_nothing_fits_says_what_is_known_of_the_target() {
        let not = |reason: Refusal| NotOffered {
            target: "def:database".into(),
            function: String::new(),
            reason,
        };
        let mut found = Generated::default();
        let unknown = nothing_fits("database", "dr", None);
        let nothing_due = nothing_fits("database", "dr", Some(&found));
        found.not_offered = vec![
            not("a secret".into()),
            not(Refusal::new("no host", "Name the host")),
        ];
        let not_offered = nothing_fits("database", "dr", Some(&found));

        let starts = "no dr test fits database: no registered";
        assert!(unknown.why.starts_with(starts), "{unknown:?}");
        assert!(nothing_due.why.contains("is due"), "{nothing_due:?}");
        // What a small change mends comes before what only a person can write.
        assert_eq!(not_offered.why, "no dr test fits database: no host");
        assert_eq!(not_offered.what_to_do, "Name the host.");
        let to_do = [unknown, nothing_due, not_offered].map(|no| no.what_to_do);
        let different: BTreeSet<&String> = to_do.iter().collect();
        assert_eq!(different.len(), 3, "{to_do:?}");
    }

    /// The address that a load lacks is no help for a fault, and the other way
    /// round.
    #[test]
    fn the_reason_is_one_of_the_kind_that_is_asked_for() {
        let not = |function: &str, why: &str| NotOffered {
            target: "def:cart".into(),
            function: function.into(),
            reason: Refusal::new(why, "Name it"),
        };
        let found = Generated {
            not_offered: vec![
                not("load::oha", "an address"),
                not("tumult-containers::pause-container", "container"),
            ],
            ..Generated::default()
        };
        let why = |kind: &str| nothing_fits("cart", kind, Some(&found)).why;
        assert_eq!(why("chaos"), "no chaos test fits cart: container");
        assert_eq!(why("dr"), "no dr test fits cart: container");
        assert_eq!(
            why("performance"),
            "no performance test fits cart: an address"
        );
        let faults = Generated {
            not_offered: found.not_offered[1..].to_vec(),
            ..Generated::default()
        };
        assert_eq!(
            nothing_fits("cart", "performance", Some(&faults)).why,
            "no performance test fits cart: what fits it is no performance test"
        );
    }

    /// The faults of a Redis server in a container: some end by themselves,
    /// and the pause of the container ends by its rollback.
    #[test]
    fn a_recovery_test_has_a_rollback_and_a_performance_test_is_a_load() {
        use tumult_intelligence::generator::{generate, FitTable, Knowledge, Property, Target};
        let mut cache = Target::new("def:cache", "cache", "ext")
            .with(Property::Container, "cache-1", "a test")
            .with(Property::Host, "cache.shop", "a test")
            .with(Property::Port, "6379", "a test");
        cache.technology = Some("redis".into());
        cache.environment = Some("staging".into());
        let found = generate(
            &[cache],
            &FitTable::bundled().unwrap(),
            &Knowledge::default(),
            &tumult_plugin::discovery::bundled(),
            50,
        );
        let of = |kind: &str| -> Vec<bool> {
            let fitting = found.candidates.iter().filter(|c| tests_the(kind, c));
            fitting.map(|c| c.rollback.is_some()).collect()
        };

        assert!(of("chaos").contains(&true) && of("chaos").contains(&false));
        assert_eq!(of("robustness"), of("chaos"));
        assert!(!of("dr").is_empty() && of("dr").iter().all(|undone| *undone));
        assert_eq!(of("performance"), Vec::<bool>::new());

        let fits_another = Generated {
            not_offered: Vec::new(),
            ..found.clone()
        };
        assert_eq!(
            nothing_fits("cache", "performance", Some(&fits_another)).why,
            "no performance test fits cache: what fits it is no performance test"
        );

        let mut load = found.candidates[0].clone();
        load.kind = "load";
        assert!(tests_the("performance", &load));
        assert!(!tests_the("dr", &load) && !tests_the("chaos", &load));
    }

    /// The text of a draft, which names the default kind.
    fn drafted() -> String {
        let toon = tumult_core::toon::write(&Experiment {
            title: "t".into(),
            ..Default::default()
        })
        .unwrap();
        assert!(toon.contains("kind: chaos"), "{toon}");
        toon
    }

    #[test]
    fn the_kind_is_set_once_on_the_draft() {
        let toon = with_kind(&drafted(), "dr").unwrap();

        assert_eq!(parse_experiment(&toon).unwrap().kind, TestKind::Dr);
        assert_eq!(toon.matches("kind:").count(), 1, "{toon}");
    }

    #[test]
    fn a_kind_that_does_not_exist_is_an_error() {
        let error = with_kind(&drafted(), "mayhem").unwrap_err();

        assert!(error.contains("unknown kind 'mayhem'"), "{error}");
    }

    #[test]
    fn confidence_follows_severity() {
        let mut r = risk("discipline_gap", Some("chaos"), "chaos");
        assert_eq!(confidence(&r), ConfidenceTier::High);
        r.severity = Severity::Medium;
        assert_eq!(confidence(&r), ConfidenceTier::Directional);
    }
}
