//! `GET /api/gate/{target}` — the CI gate.
//!
//! One target's compliance score, turned into a `pass` / `warn` / `fail`
//! verdict a pipeline can act on, with the evidence behind it. The score is
//! the same freshness-decayed model as `/api/scores` (so the gate and the
//! scorecard never disagree); the verdict adds a floor (`min_score`) and a
//! freshness window (`max_age_days`). Failed experiments always surface as
//! at least a `warn`, whatever the aggregate score says.
//!
//! The answer also names the functions behind the target, the evidence
//! status of their DORA rows and the re-tests after a change that are
//! still open (`tumult_compliance::dora::gate`), read as `GET /api/dora`
//! reads them over every environment the caller may see; `env` narrows
//! the re-tests to its own and those of changes that name none. An open
//! re-test makes the verdict `warn` by default;
//! `retest=fail` makes it `fail` and `retest=off` leaves it alone. A
//! re-test whose finding is accepted (`POST /api/risks/{id}/suppress`)
//! holds nothing. The DORA rows never change the verdict. With `version=`
//! the answer says whether that new version of the target would ask for a
//! re-test.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{Path, Query, State};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tumult_compliance::dora::coverage::Matrix;
use tumult_compliance::dora::gate as dora_gate;
use tumult_compliance::dora::loader::{Loaded, Request};
use tumult_compliance::dora::model::{day_of, format_day};
use tumult_compliance::dora::status;
use tumult_compliance::dora::HouseParams;
use tumult_compliance::scoring::{ExperimentScore, RunState, Scorecard};
use tumult_core::compliance::REQUIREMENTS_VERSION;
use tumult_core::types::check_version_text;
use tumult_lake::{ChangeFilter, Reader};
use tumult_risk::{RetestDue, Suppression};

use super::{retest, risks};
use crate::auth::Principal;
use crate::error::{bad_request, forbidden, not_found, ApiError};
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

const DEFAULT_MIN_SCORE: f64 = 70.0;
const DEFAULT_MAX_AGE_DAYS: u32 = 30;
const DAY_NS: i64 = 86_400 * 1_000_000_000;

#[derive(Deserialize)]
pub(crate) struct GateQuery {
    min_score: Option<f64>,
    max_age_days: Option<u32>,
    env: Option<String>,
    /// `off`, `warn` (the default) or `fail`.
    retest: Option<String>,
    /// A new version of the target, to preview.
    version: Option<String>,
}

/// Gate thresholds after validation.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub(crate) struct Thresholds {
    pub min_score: f64,
    pub max_age_days: u32,
}

impl Thresholds {
    fn from_query(q: &GateQuery) -> Result<Self, ApiError> {
        let min_score = q.min_score.unwrap_or(DEFAULT_MIN_SCORE);
        if !(0.0..=100.0).contains(&min_score) || min_score.is_nan() {
            return Err(bad_request("min_score must be between 0 and 100"));
        }
        Ok(Self {
            min_score,
            max_age_days: q.max_age_days.unwrap_or(DEFAULT_MAX_AGE_DAYS),
        })
    }
}

/// The gate's answer. `pass` only when the score clears the floor, the
/// latest evidence is inside the window and no experiment is failing.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Verdict {
    Pass,
    Warn,
    Fail,
}

/// What an open re-test after a change does to the verdict.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum RetestSetting {
    /// The verdict is left alone.
    Off,
    /// The verdict is at least `warn`.
    Warn,
    /// The verdict is `fail`.
    Fail,
}

impl RetestSetting {
    /// The setting a query names; `warn` when it names none.
    fn parse(text: Option<&str>) -> Result<Self, ApiError> {
        match text {
            None | Some("warn") => Ok(Self::Warn),
            Some("off") => Ok(Self::Off),
            Some("fail") => Ok(Self::Fail),
            Some(_) => Err(bad_request("retest must be off, warn or fail")),
        }
    }
}

/// The version a query asks to preview: trimmed, `None` when blank, and a
/// 400 when it breaks the bounds every version is held to.
fn preview_version(text: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(version) = text.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    check_version_text(version)
        .map_err(|e| bad_request(format!("version is not a version: {e}")))?;
    Ok(Some(version.to_owned()))
}

/// Pure verdict: `fail` below the floor; `warn` on stale evidence or any
/// failed experiment; `pass` otherwise. Reasons explain every non-pass.
pub(crate) fn verdict(
    score: f64,
    experiments: &[&ExperimentScore],
    as_of_ns: i64,
    t: Thresholds,
) -> (Verdict, Vec<String>) {
    let mut reasons = Vec::new();
    let mut v = Verdict::Pass;
    if score < t.min_score {
        v = Verdict::Fail;
        reasons.push(format!(
            "score {score:.1} is below the minimum {:.1}",
            t.min_score
        ));
    }
    let last_run = experiments.iter().filter_map(|e| e.last_run_ns).max();
    match last_run {
        None => {
            v = Verdict::Fail;
            reasons.push("no run evidence for this target".into());
        }
        Some(ts) if as_of_ns - ts > i64::from(t.max_age_days) * DAY_NS => {
            if v == Verdict::Pass {
                v = Verdict::Warn;
            }
            reasons.push(format!(
                "evidence is stale: latest run is older than {} days",
                t.max_age_days
            ));
        }
        Some(_) => {}
    }
    let failed: Vec<&str> = experiments
        .iter()
        .filter(|e| e.state == RunState::Failed)
        .map(|e| e.name.as_str())
        .collect();
    if !failed.is_empty() {
        if v == Verdict::Pass {
            v = Verdict::Warn;
        }
        reasons.push(format!(
            "{} experiment(s) failed on the latest run: {}",
            failed.len(),
            failed.join(", ")
        ));
    }
    (v, reasons)
}

/// One open re-test as the gate shows it: the re-test, the id of its
/// finding and the acceptance of that finding in force.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct OpenRetest {
    #[serde(flatten)]
    pub due: RetestDue,
    pub finding_id: String,
    pub suppression: Option<Suppression>,
}

impl OpenRetest {
    /// The re-test `due` with the latest acceptance of its finding that is
    /// in force at `as_of_ns`.
    fn new(due: RetestDue, suppressions: &[Suppression], as_of_ns: i64) -> Self {
        let finding_id = tumult_risk::rules::retest_id(&due);
        let suppression = suppressions
            .iter()
            .filter(|s| s.risk_id == finding_id && s.active_at(as_of_ns))
            .max_by_key(|s| s.at_ns)
            .cloned();
        Self {
            due,
            finding_id,
            suppression,
        }
    }
}

/// An open re-test in words, such as `re-test asked for cif-0001 after
/// payments-api 1.5.0 in prod on 2026-12-04, due by 2027-01-03 (Art.
/// 11(6)(a), substantive changes)`.
fn retest_reason(d: &RetestDue) -> String {
    let changes: Vec<String> = d
        .changes
        .iter()
        .map(|c| format!("{} {}", c.service, c.version))
        .collect();
    let place = d.environment.as_deref().map_or_else(
        || "with no environment named".to_owned(),
        |e| format!("in {e}"),
    );
    let due = format_day(day_of(d.due_at_ns));
    let when = if d.overdue() {
        format!("was due by {due}")
    } else {
        format!("due by {due}")
    };
    format!(
        "re-test {} for {} after {} {place} on {}, {when} ({})",
        d.state,
        d.function,
        changes.join(", "),
        format_day(day_of(d.asked_at_ns)),
        d.cite
    )
}

/// Hold `verdict` to the open re-tests whose finding is not accepted, by
/// `setting`; the reasons it adds.
pub(crate) fn hold(
    verdict: Verdict,
    open: &[OpenRetest],
    setting: RetestSetting,
) -> (Verdict, Vec<String>) {
    if setting == RetestSetting::Off {
        return (verdict, Vec::new());
    }
    let reasons: Vec<String> = open
        .iter()
        .filter(|o| o.suppression.is_none())
        .map(|o| retest_reason(&o.due))
        .collect();
    if reasons.is_empty() {
        return (verdict, reasons);
    }
    let held = match (setting, verdict) {
        (RetestSetting::Fail, _) => Verdict::Fail,
        (_, Verdict::Pass) => Verdict::Warn,
        (_, held) => held,
    };
    (held, reasons)
}

/// Where the re-tests of the target stand: `overdue` or `asked` when one
/// is open, else `unknown` when a function's versions are not known, else
/// `none`.
fn retest_state(open: &[OpenRetest], unknown: &[Value]) -> &'static str {
    if open.iter().any(|o| o.due.overdue()) {
        return "overdue";
    }
    if !open.is_empty() {
        return "asked";
    }
    if !unknown.is_empty() {
        return "unknown";
    }
    "none"
}

/// What the gate reads of the DORA score for one target.
struct DoraView {
    functions: Vec<Value>,
    dora: Value,
    open: Vec<RetestDue>,
    unknown: Vec<Value>,
    preview: Option<Value>,
}

/// The legal entity behind a target: the first whose functions the target
/// maps to, else the first one loaded with no function behind the target.
fn entity_of(entities: Vec<Loaded>, target: &str) -> Option<(Loaded, Vec<usize>)> {
    let mut first = None;
    for loaded in entities {
        let functions = dora_gate::functions_of(&loaded.inputs, target);
        if !functions.is_empty() {
            return Some((loaded, functions));
        }
        if first.is_none() {
            first = Some(loaded);
        }
    }
    first.map(|loaded| (loaded, Vec::new()))
}

/// The DORA rows of `functions` with their evidence status, and how many
/// rows hold each status.
fn dora_rows(
    matrix: &Matrix<'_>,
    functions: &[usize],
) -> (Vec<Value>, BTreeMap<&'static str, u64>) {
    let params = matrix.ctx.params;
    let mut rows = Vec::new();
    let mut counts: BTreeMap<&'static str, u64> = BTreeMap::new();
    for row in &matrix.rows {
        let expected = status::expected_rank(row.req, matrix);
        for cell in row.among(functions) {
            let cell_status = status::cell_status(cell, params);
            *counts.entry(cell_status.as_str()).or_default() += 1;
            rows.push(json!({
                "id": row.req.id,
                "cite": row.req.cite,
                "function": matrix.ctx.inputs.functions[cell.function].id,
                "status": cell_status.as_str(),
                "status_text": cell_status.words(status::holds_evidence(cell)),
                "expected": status::rank_name(expected),
                "gap": cell_status.rank().map(|rank| expected.saturating_sub(rank)),
                "reason": cell.cell.reason,
            }));
        }
    }
    (rows, counts)
}

/// A version of a service deployed in an environment, seen in the
/// telemetry or recorded.
struct Deployed {
    version: String,
    environment: Option<String>,
    at_ns: i64,
}

/// The version of `service` deployed last as of `as_of_ns` among `envs`
/// (every one when empty): the latest of the versions the sightings
/// rollup saw deployed in a named environment and the changes recorded.
fn deployed(
    reader: &Reader,
    service: &str,
    envs: &[String],
    as_of_ns: i64,
) -> Result<Option<Deployed>, String> {
    let sightings = reader
        .version_sightings(service)
        .map_err(|e| e.to_string())?;
    let seen = sightings
        .into_iter()
        .filter(|s| {
            s.environment
                .as_ref()
                .is_some_and(|e| envs.is_empty() || envs.contains(e))
        })
        .map(|s| Deployed {
            version: s.version,
            environment: s.environment,
            at_ns: s.last_deployed_ns,
        });
    let filter = ChangeFilter {
        service: Some(service.to_owned()),
        envs: envs.to_vec(),
        from_ns: None,
        to_ns: Some(as_of_ns),
    };
    let recorded = reader
        .service_changes(&filter, 1)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|c| Deployed {
            version: c.version,
            environment: c.environment,
            at_ns: c.changed_at_ns,
        });
    Ok(seen
        .chain(recorded)
        .max_by(|a, b| (a.at_ns, &a.version).cmp(&(b.at_ns, &b.version))))
}

/// Read the DORA score of the legal entity behind `target` for the gate,
/// over every environment of `request`: a test in staging answers a
/// change of the version it recorded in prod. `env`, the environment the
/// query names, narrows the open re-tests (keeping those of changes that
/// name no environment) and the version a preview compares with; `version`
/// is the version to preview.
fn dora_view(
    reader: &Reader,
    request: Request<'_>,
    params: &HouseParams,
    target: &str,
    env: Option<&str>,
    version: Option<&str>,
) -> Result<DoraView, String> {
    let entities = retest::load_entities(reader, request, params)?;
    let Some((loaded, functions)) = entity_of(entities, target) else {
        return Ok(DoraView {
            functions: Vec::new(),
            dora: json!({"lei": null, "profile": null, "registry_version": REQUIREMENTS_VERSION,
                         "rows": [], "counts": {}}),
            open: Vec::new(),
            unknown: Vec::new(),
            preview: None,
        });
    };
    let inputs = &loaded.inputs;
    let matrix = Matrix::build(inputs, params);
    let behind: BTreeSet<&str> = functions
        .iter()
        .map(|i| inputs.functions[*i].id.as_str())
        .collect();
    let open = dora_gate::open_retests(&matrix.ctx)
        .iter()
        .filter(|o| behind.contains(o.function.id.as_str()))
        .filter(|o| env.is_none() || o.retest.environment.is_none() || o.retest.environment == env)
        .map(retest::due)
        .collect();
    let unknown = dora_gate::unknown_retests(inputs)
        .into_iter()
        .filter(|(f, _)| behind.contains(f.id.as_str()))
        .map(|(f, reason)| json!({"function": f.id, "reason": reason}))
        .collect();
    let (rows, counts) = dora_rows(&matrix, &functions);
    let preview = match version {
        None => None,
        Some(version) => {
            let named: Vec<String> = env.map(str::to_owned).into_iter().collect();
            let envs = if named.is_empty() {
                request.envs
            } else {
                &named
            };
            let now = deployed(reader, target, envs, request.as_of_ns)?;
            let previous = now.as_ref().map(|d| d.version.as_str());
            let environment = now.as_ref().and_then(|d| d.environment.as_deref()).or(env);
            let p = dora_gate::preview(&matrix.ctx, &functions, target, version, previous);
            Some(json!({
                "version": version,
                "previous": previous,
                "environment": environment,
                "substantive": p.substantive,
                "rows": p.rows,
            }))
        }
    };
    Ok(DoraView {
        functions: functions
            .iter()
            .map(|i| &inputs.functions[*i])
            .map(|f| json!({"id": f.id, "name": f.name, "tier": f.tier.as_str()}))
            .collect(),
        dora: json!({
            "lei": loaded.entity.lei,
            "profile": inputs.entity.profile.as_str(),
            "registry_version": REQUIREMENTS_VERSION,
            "rows": rows,
            "counts": counts,
        }),
        open,
        unknown,
        preview,
    })
}

/// `GET /api/gate/{target}?min_score=&max_age_days=&env=&retest=&version=`.
pub(crate) async fn gate(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(target): Path<String>,
    Query(q): Query<GateQuery>,
) -> Result<Json<Value>, ApiError> {
    let thresholds = Thresholds::from_query(&q)?;
    let setting = RetestSetting::parse(q.retest.as_deref())?;
    let version = preview_version(q.version.as_deref())?;
    let envs: Vec<String> = match q.env.clone() {
        Some(env) => {
            if !principal.env_allowed(&env) {
                return Err(forbidden(format!(
                    "environment {env} is outside the principal's scopes"
                )));
            }
            vec![env]
        }
        None => principal.env_scopes.clone(),
    };
    let as_of_ns = now_ns();
    let org = state.org();
    let runtime = state.score_runtime();
    let params = runtime.params();
    let workloads = runtime.workloads().map_err(internal)?;
    let proof_days = runtime.proof_days();
    let name = target.clone();
    let env = q.env;
    let scopes = principal.env_scopes.clone();
    let (card, view, suppressions): (Scorecard, DoraView, Vec<Suppression>) =
        with_reader(&state.db_path, move |reader| {
            let card =
                tumult_compliance::scoring::compute_scoped(reader, &org, as_of_ns, None, &envs)?;
            let request = Request {
                envs: &scopes,
                lei: None,
                profile: None,
                as_of_ns,
                workloads: &workloads,
                proof_days,
            };
            let view = dora_view(
                reader,
                request,
                &params,
                &name,
                env.as_deref(),
                version.as_deref(),
            )?;
            Ok((card, view, risks::suppressions(reader)?))
        })
        .await?;
    let Some(t) = card.targets.iter().find(|t| t.target == target) else {
        return Err(not_found(format!("no evidence for target {target}")));
    };
    let experiments: Vec<&ExperimentScore> = card
        .experiments
        .iter()
        .filter(|e| e.target.as_deref() == Some(target.as_str()))
        .collect();
    let (verdict, mut reasons) = verdict(t.score, &experiments, as_of_ns, thresholds);
    let open: Vec<OpenRetest> = view
        .open
        .into_iter()
        .map(|due| OpenRetest::new(due, &suppressions, as_of_ns))
        .collect();
    let (verdict, held) = hold(verdict, &open, setting);
    reasons.extend(held);
    let latest = experiments
        .iter()
        .filter(|e| e.last_run_ns.is_some())
        .max_by_key(|e| e.last_run_ns);
    let body = json!({
        "target": target,
        "score": t.score,
        "band": t.band,
        "verdict": verdict,
        "reasons": reasons,
        "thresholds": thresholds,
        "as_of_ns": as_of_ns,
        "evidence": {
            "runs": t.runs,
            "last_run_id": latest.and_then(|e| e.evidence_id.clone()),
            "last_run_at_ns": t.last_run_ns,
            "last_outcome": latest.and_then(|e| e.last_outcome.clone()),
            "experiments": serde_json::to_value(&experiments).map_err(|e| internal(e.to_string()))?,
        },
        "functions": view.functions,
        "dora": view.dora,
        "retest": {
            "setting": setting,
            "state": retest_state(&open, &view.unknown),
            "open": open,
            "unknown": view.unknown,
            "preview": view.preview,
        },
    });
    Ok(Json(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_risk::ChangeSeen;

    fn exp(name: &str, state: RunState, score: u32, last_run_ns: Option<i64>) -> ExperimentScore {
        ExperimentScore {
            name: name.into(),
            target: Some("db".into()),
            environment: Some("demo".into()),
            evidence_id: Some(format!("run-{name}")),
            score,
            state,
            band: "good".into(),
            last_run_ns,
            last_outcome: None,
            severity: None,
            runs: 1,
            origin: "automated".into(),
            journal_only: false,
        }
    }

    const T: Thresholds = Thresholds {
        min_score: 70.0,
        max_age_days: 30,
    };

    #[test]
    fn passes_when_fresh_and_clean() {
        let e = exp("a", RunState::Passed, 100, Some(1_000));
        let (v, reasons) = verdict(100.0, &[&e], 2_000, T);
        assert_eq!(v, Verdict::Pass);
        assert!(reasons.is_empty());
    }

    #[test]
    fn fails_below_floor_and_on_no_evidence() {
        let e = exp("a", RunState::Passed, 100, Some(1_000));
        let (v, reasons) = verdict(60.0, &[&e], 2_000, T);
        assert_eq!(v, Verdict::Fail);
        assert!(reasons[0].contains("below"));

        let (v, reasons) = verdict(0.0, &[], 2_000, T);
        assert_eq!(v, Verdict::Fail);
        assert!(reasons.iter().any(|r| r.contains("no run evidence")));
    }

    #[test]
    fn warns_on_failed_experiment_and_stale_evidence() {
        let ok = exp("a", RunState::Passed, 100, Some(1_000));
        let bad = exp("b", RunState::Failed, 50, Some(1_500));
        let (v, reasons) = verdict(75.0, &[&ok, &bad], 2_000, T);
        assert_eq!(v, Verdict::Warn);
        assert!(reasons[0].contains("b"));

        let old = exp("a", RunState::Stale, 75, Some(0));
        let (v, reasons) = verdict(75.0, &[&old], 31 * DAY_NS, T);
        assert_eq!(v, Verdict::Warn);
        assert!(reasons[0].contains("stale"));
    }

    #[test]
    fn fail_outranks_warn() {
        let bad = exp("b", RunState::Failed, 50, Some(0));
        let (v, reasons) = verdict(50.0, &[&bad], 31 * DAY_NS, T);
        assert_eq!(v, Verdict::Fail);
        assert_eq!(reasons.len(), 3);
    }

    /// 2026-12-04T00:00:00Z.
    const DAY_4: i64 = 20_791 * DAY_NS;

    /// The re-test that payments-api 1.5.0 asked for in prod on
    /// 2026-12-04, due 30 days later, in `state`.
    fn retest(state: &str) -> OpenRetest {
        let due = RetestDue {
            function: "cif-0001".into(),
            tier: "critical".into(),
            requirement: "dora.art11.6.a.change".into(),
            cite: "Art. 11(6)(a), substantive changes".into(),
            environment: Some("prod".into()),
            kinds: vec!["dr".into(), "chaos".into()],
            changes: vec![ChangeSeen {
                id: "c-1".into(),
                service: "payments-api".into(),
                version: "1.5.0".into(),
                previous: Some("1.4.2".into()),
                at_ns: DAY_4,
                origin: "observed".into(),
                reference: None,
            }],
            asked_at_ns: DAY_4,
            due_at_ns: DAY_4 + 30 * DAY_NS,
            state: state.into(),
        };
        OpenRetest::new(due, &[], DAY_4)
    }

    #[test]
    fn an_open_retest_warns_or_fails_by_the_setting_and_never_lifts_a_verdict() {
        let open = [retest("asked")];
        let asked = "re-test asked for cif-0001 after payments-api 1.5.0 in prod on \
                     2026-12-04, due by 2027-01-03 (Art. 11(6)(a), substantive changes)";

        assert_eq!(
            hold(Verdict::Pass, &open, RetestSetting::Off),
            (Verdict::Pass, vec![])
        );
        assert_eq!(
            hold(Verdict::Pass, &open, RetestSetting::Warn),
            (Verdict::Warn, vec![asked.to_owned()])
        );
        assert_eq!(
            hold(Verdict::Fail, &open, RetestSetting::Warn).0,
            Verdict::Fail
        );
        assert_eq!(
            hold(Verdict::Pass, &open, RetestSetting::Fail),
            (Verdict::Fail, vec![asked.to_owned()])
        );
        assert_eq!(
            hold(Verdict::Pass, &[], RetestSetting::Fail),
            (Verdict::Pass, vec![])
        );
        let overdue = hold(Verdict::Pass, &[retest("overdue")], RetestSetting::Warn).1;
        assert_eq!(
            overdue,
            [
                "re-test overdue for cif-0001 after payments-api 1.5.0 in prod on \
              2026-12-04, was due by 2027-01-03 (Art. 11(6)(a), substantive changes)"
            ]
        );
    }

    #[test]
    fn an_accepted_retest_holds_no_verdict_until_its_acceptance_ends() {
        let accepted = |expires_at_ns| Suppression {
            risk_id: tumult_risk::rules::retest_id(&retest("asked").due),
            reason: "booked".into(),
            actor: "ops".into(),
            at_ns: DAY_4,
            expires_at_ns,
        };
        let due = retest("asked").due;
        let quiet = OpenRetest::new(due.clone(), &[accepted(Some(DAY_4 + 1))], DAY_4);
        let ended = OpenRetest::new(due.clone(), &[accepted(Some(DAY_4))], DAY_4);
        let other = Suppression {
            risk_id: "r_other".into(),
            ..accepted(None)
        };
        let unrelated = OpenRetest::new(due, &[other], DAY_4);

        assert_eq!(
            hold(Verdict::Pass, &[quiet], RetestSetting::Fail),
            (Verdict::Pass, vec![])
        );
        for open in [ended, unrelated] {
            assert_eq!(open.suppression, None);
            assert_eq!(
                hold(Verdict::Pass, &[open], RetestSetting::Fail).0,
                Verdict::Fail
            );
        }
    }

    #[test]
    fn the_retest_state_is_the_worst_open_one_else_unknown_else_none() {
        let unknown = [json!({"function": "cif-0002", "reason": "no version"})];
        assert_eq!(
            retest_state(&[retest("asked"), retest("overdue")], &unknown),
            "overdue"
        );
        assert_eq!(retest_state(&[retest("asked")], &unknown), "asked");
        assert_eq!(retest_state(&[], &unknown), "unknown");
        assert_eq!(retest_state(&[], &[]), "none");
    }

    #[test]
    fn a_retest_setting_and_a_version_to_preview_are_checked() {
        assert_eq!(RetestSetting::parse(None).unwrap(), RetestSetting::Warn);
        assert_eq!(
            RetestSetting::parse(Some("off")).unwrap(),
            RetestSetting::Off
        );
        assert_eq!(
            RetestSetting::parse(Some("fail")).unwrap(),
            RetestSetting::Fail
        );
        assert!(RetestSetting::parse(Some("Warn")).is_err());
        assert_eq!(
            preview_version(Some(" 1.6.0 ")).unwrap().as_deref(),
            Some("1.6.0")
        );
        assert_eq!(preview_version(Some("  ")).unwrap(), None);
        assert!(preview_version(Some("1.\n0")).is_err());
    }
}
