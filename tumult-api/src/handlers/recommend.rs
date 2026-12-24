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

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde::Serialize;
use serde_json::{json, Value};
use tumult_autopilot::{AmbientContext, ConfidenceTier, Trigger};
use tumult_core::engine::parse_experiment;
use tumult_intelligence::generator::{Candidate, Generated, NotDrafted};
use tumult_risk::{Risk, Severity};

use crate::auth::Principal;
use crate::error::{not_found, unavailable, unprocessable, ApiError};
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
        experiment: String,
        rationale: String,
    },
}

/// The disciplines the generator has a fault or a load for.
const DRAFTED_KINDS: [&str; 4] = ["chaos", "dr", "robustness", "performance"];

/// Map one finding to the experiment that would retire it. `None` means no
/// automated experiment fits (security findings, for one).
pub(crate) fn wanted_for(risk: &Risk) -> Option<Wanted> {
    let target = risk.target.clone().unwrap_or_else(|| risk.subject.clone());
    let kind = risk
        .recommended_kind
        .clone()
        .unwrap_or_else(|| "chaos".into());
    let fitting = |rationale: String| {
        DRAFTED_KINDS
            .contains(&kind.as_str())
            .then(|| Wanted::Fitting {
                target: target.clone(),
                kind: kind.clone(),
                rationale,
            })
    };
    let rerun = |rationale: &str| {
        let experiment = risk.subject.split('/').next().unwrap_or("").to_string();
        (!experiment.is_empty()).then(|| Wanted::Rerun {
            experiment,
            rationale: rationale.to_string(),
        })
    };
    match risk.rule.as_str() {
        "discipline_gap" => fitting(format!(
            "no {kind} evidence for {target}; start with one bounded test"
        )),
        "stale_evidence" => rerun("evidence is stale; rerun the latest experiment")
            .or_else(|| fitting(format!("{kind} evidence for {target} is stale"))),
        "latest_run_failed" | "objective_breached" | "recovery_target_missed" => {
            rerun("the latest run deviated; rerun after the fix to close the finding")
        }
        "never_run_definition" => rerun("a registered definition that never ran"),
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
        _ => None,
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

/// Why nothing the generator has fits `target` for a test of `kind`.
fn nothing_fits(target: &str, kind: &str, found: Option<&Generated>) -> String {
    let because = match found {
        None => "no registered experiment names it as its target, so its kind of system and its \
             address are not known"
            .to_string(),
        Some(found) if !found.not_offered.is_empty() => {
            let reasons: std::collections::BTreeSet<&str> = found
                .not_offered
                .iter()
                .map(|not| not.reason.as_str())
                .collect();
            reasons.into_iter().collect::<Vec<_>>().join("; ")
        }
        Some(found) if found.candidates.is_empty() => {
            "no fault that fits it is due: each ran not long ago".to_string()
        }
        Some(_) => format!("what fits it is no {kind} test"),
    };
    format!("no {kind} test fits {target}: {because}")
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
    let envs = match &risk.environment {
        Some(environment) => vec![environment.clone()],
        None => principal.env_scopes.clone(),
    };
    let lake = crate::drafts::read_lake(state, envs).await?;
    let (system, discipline) = (target.to_string(), kind.to_string());
    let (found, drafted) = tokio::task::spawn_blocking(move || {
        let found = lake.suggest_for(&system);
        let fitting = found.iter().flat_map(|found| &found.candidates);
        let drafted: Vec<Result<Candidate, NotDrafted>> = fitting
            .filter(|candidate| tests_the(&discipline, candidate))
            .map(|candidate| lake.draft(&candidate.id, &std::collections::BTreeMap::new()))
            .collect();
        (found, drafted)
    })
    .await
    .map_err(|e| internal(format!("the generator failed: {e}")))?;
    if drafted.is_empty() {
        return Err(unprocessable(nothing_fits(target, kind, found.as_ref())));
    }
    let mut refused = Vec::new();
    for candidate in drafted {
        let candidate = match candidate {
            Ok(candidate) => candidate,
            Err(NotDrafted::NoSuchCandidate) => continue,
            Err(NotDrafted::Refused(reason)) => {
                refused.push(reason);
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

async fn find_registered(state: &ApiState, name: &str) -> Result<Registered, ApiError> {
    let needle = name.to_string();
    let row = with_reader(&state.db_path, move |reader| {
        let stmt = registered_sql(&needle);
        crate::sql_util::bound_rows(reader, &stmt).map(|rows| rows.into_iter().next())
    })
    .await?;
    let Some(row) = row else {
        return Err(not_found(format!(
            "no registered definition named {name}; register it first"
        )));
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
    let (_, report) = super::risks::scan_for(&state, &principal, None).await?;
    let Some(risk) = report
        .risks
        .iter()
        .chain(report.suppressed.iter())
        .find(|r| r.id == id)
        .cloned()
    else {
        return Err(not_found(format!("no current risk with id {id}")));
    };
    let Some(wanted) = wanted_for(&risk) else {
        return Err(ApiError::from(axum::response::IntoResponse::into_response(
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({
                    "error": format!("no automated experiment fits rule {} ({})", risk.rule, risk.title)
                })),
            ),
        )));
    };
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
            let registered = find_registered(&state, &experiment).await?;
            let rec = Recommendation::Rerun {
                experiment,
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

/// The newest registered definition with the name `name`.
fn registered_sql(name: &str) -> tumult_lake::bind::Bound {
    let mut binds = tumult_lake::bind::Binds::new();
    let sql = format!(
        "SELECT id, name, definition_toon FROM run_registry WHERE name = {} AND kind IS NULL \
         ORDER BY registered_at_ns DESC LIMIT 1",
        binds.text(name)
    );
    tumult_lake::bind::Bound { sql, binds }
}

/// The statements of the recommendations, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![registered_sql("checkout-latency")]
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

    #[test]
    fn a_discipline_gap_wants_a_fitting_test_of_the_kind() {
        let gap = |kind| wanted_for(&risk("discipline_gap", Some(kind), kind));
        for named in ["chaos", "dr", "robustness", "performance"] {
            assert!(
                matches!(
                    gap(named),
                    Some(Wanted::Fitting { ref target, ref kind, .. })
                        if target == "database" && kind == named
                ),
                "{named}"
            );
        }
        assert_eq!(gap("security"), None);
    }

    #[test]
    fn evidence_findings_rerun_the_experiment_they_are_about() {
        for (rule, subject, named) in [
            ("objective_breached", "pg-failover/p99", "pg-failover"),
            ("never_run_definition", "reg-1", "reg-1"),
            ("stale_evidence", "nightly", "nightly"),
        ] {
            assert!(
                matches!(
                    wanted_for(&risk(rule, None, subject)),
                    Some(Wanted::Rerun { ref experiment, .. }) if experiment == named
                ),
                "{rule}"
            );
        }
        assert_eq!(wanted_for(&risk("latest_run_failed", None, "")), None);
        assert!(matches!(
            wanted_for(&risk("stale_evidence", Some("dr"), "")),
            Some(Wanted::Fitting { .. })
        ));
    }

    #[test]
    fn manifest_and_dependency_findings_want_a_test_of_their_target() {
        let mut dependency = risk("untested_dependency", Some("chaos"), "payments");
        dependency.target = None;
        assert!(matches!(
            wanted_for(&dependency),
            Some(Wanted::Fitting { ref target, .. }) if target == "payments"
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
                    Some(Wanted::Fitting { ref kind, .. }) if kind == "chaos"
                ),
                "{rule}"
            );
        }
        assert_eq!(wanted_for(&risk("unknown_rule", None, "x")), None);
    }

    #[test]
    fn why_nothing_fits_says_what_is_known_of_the_target() {
        let not = |reason: &str| tumult_intelligence::generator::NotOffered {
            target: "def:database".into(),
            function: String::new(),
            reason: reason.into(),
        };
        let mut found = Generated::default();
        let unknown = nothing_fits("database", "dr", None);
        let nothing_due = nothing_fits("database", "dr", Some(&found));
        found.not_offered = vec![not("of no class"), not("of no class"), not("no host")];
        let not_offered = nothing_fits("database", "dr", Some(&found));

        assert!(unknown.starts_with("no dr test fits database: no registered"));
        assert!(nothing_due.contains("is due"), "{nothing_due}");
        assert_eq!(
            not_offered,
            "no dr test fits database: no host; of no class"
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
            nothing_fits("cache", "performance", Some(&fits_another)),
            "no performance test fits cache: what fits it is no performance test"
        );

        let mut load = found.candidates[0].clone();
        load.kind = "load";
        assert!(tests_the("performance", &load));
        assert!(!tests_the("dr", &load) && !tests_the("chaos", &load));
    }

    /// The text of a draft, which names the default kind.
    fn drafted() -> String {
        let toon = toon_format::encode_default(&Experiment {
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
