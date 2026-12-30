//! Run reads: the list (`GET /api/runs`), one run with its audit trail and
//! approval chain (`GET /api/runs/{id}`), and the audit hash-chain check
//! (`GET /api/runs/{id}/audit/verify`).

use std::borrow::Cow;

use crate::error::ApiError;
use axum::extract::{Path, Query, State};
use axum::{Extension, Json};
use sea_query::{Expr, ExprTrait, JoinType, Order};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::query::Built;
use tumult_lake::run_state;

use crate::auth::Principal;
use crate::error::{bad_request, not_found};
use crate::sql_util::{bound_rows, built_rows, internal, with_reader};
use crate::ApiState;

/// Every valid `runs.state` value (active + terminal), for `?state=`.
const STATES: &[&str] = &[
    run_state::QUEUED,
    run_state::VALIDATING,
    run_state::RUNNING,
    run_state::STOPPING,
    run_state::PASSED,
    run_state::DEVIATED,
    run_state::FAILED,
    run_state::ABORTED,
    run_state::ORPHANED,
    run_state::ROLLBACK_PENDING,
    run_state::PENDING_APPROVAL,
    run_state::REJECTED,
    run_state::EXPIRED,
];

#[derive(Debug, Deserialize)]
pub struct ListParams {
    state: Option<String>,
    limit: Option<u32>,
    /// Campaign children of one parent run (schema v12 `runs.gameday_id`).
    gameday_id: Option<String>,
    /// Runs of one registered definition; for a GameDay, its campaigns.
    registry_id: Option<String>,
}

/// An id filter of the list: none when empty, a 400 when longer than 100
/// characters.
fn id_filter(value: Option<String>, what: &str) -> Result<Option<String>, ApiError> {
    let value = value.filter(|s| !s.is_empty());
    if value.as_deref().is_some_and(|id| id.chars().count() > 100) {
        return Err(bad_request(format!("{what} id too long")));
    }
    Ok(value)
}

/// `GET /api/runs?state=&limit=&gameday_id=&registry_id=` — runs, newest
/// first (limit defaults to 100, capped at 500). `gameday_id` keeps the
/// children of one campaign, `registry_id` the runs of one definition (for
/// a GameDay, its campaigns). Runs whose experiment's environment is outside
/// the principal's scopes are hidden, including queued runs. Each has who asked
/// for it (`requested_by`). Durable request
/// context takes precedence over telemetry; unknown legacy scope fails closed.
pub async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<ListParams>,
) -> Result<Json<Value>, ApiError> {
    if let Some(state) = params.state.as_deref().filter(|s| !s.is_empty()) {
        if !STATES.contains(&state) {
            return Err(bad_request(format!(
                "invalid state {state:?}; expected one of {}",
                STATES.join(", ")
            )));
        }
    }
    let limit = params.limit.unwrap_or(100).clamp(1, 500);
    let state_filter = params.state.filter(|s| !s.is_empty());
    let gameday_filter = id_filter(params.gameday_id, "gameday")?;
    let registry_filter = id_filter(params.registry_id, "registry")?;
    let filters = [
        ("state", state_filter.as_deref()),
        ("gameday_id", gameday_filter.as_deref()),
        ("registry_id", registry_filter.as_deref()),
    ];
    let stmt = runs_sql(&principal.env_scopes, filters, limit)?;
    let rows = with_reader(&state.db_path, move |reader| built_rows(reader, &stmt)).await?;
    Ok(Json(json!({"count": rows.len(), "runs": rows})))
}

/// The approval request of a run with the number of approvals it has so
/// far, as a row of the approval queue has it.
fn with_approved_count(request: Option<Value>, decisions: &[Value]) -> Option<Value> {
    let mut request = request?;
    let approved = decisions
        .iter()
        .filter(|decision| decision["decision"] == "approved")
        .count();
    request["approved_count"] = json!(approved);
    Some(request)
}

/// What is known of the approver of a run, or why it has none. A run of an
/// allowed test that `did_not_start` needs no approval, and says no more.
fn note_of(people: &tumult_core::types::RunPeople, did_not_start: bool) -> Option<String> {
    match &people.allowed {
        Some(allowed) if did_not_start => Some(format!("needs no approval: {allowed}")),
        _ => people.approval_in_words().map(Cow::into_owned),
    }
}

/// `GET /api/runs/{id}` — one run with who asked for it (`requested_by`),
/// who approved it (`approved_by`), whether that is the same person
/// (`approved_by_requester`: no other person looked at it), the admin who started it without an
/// approval (`break_glass_by`), who allowed its test when it needed no
/// approval (`allowed`), the `draft` it is a run of or `null`, plus
/// its audit trail (oldest first) and
/// its approval chain: `approval.request` (the pinned request with its
/// `approved_count` and `approver_role`, `null` for T0 runs that never gate),
/// `approval.decisions` (oldest first), `approval.note`: what is known of
/// the approver when no other person is known to have approved it, or why
/// the run needed no approval, and `approval.cannot_approve`: why
/// no approval can release the waiting run, or `null` (the rule of
/// `crate::release`).
/// `operator_steps` has a line for each step of the run that is under an
/// entry of the operator, written before its first step, and is `null` for a
/// run that keeps no record of them: it started no step, or is of an earlier
/// version. Runs in an environment outside the principal's scopes 404 (same rule as
/// the list, including runs that have not produced telemetry yet).
pub async fn detail(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if id.chars().count() > 100 {
        return Err(bad_request("run id too long"));
    }
    let scopes = principal.env_scopes.clone();
    let lookup = id.clone();
    let daemon = state.daemon();
    let username = crate::release::Approver::from(&principal).username;
    let body = with_reader(&state.db_path, move |reader| {
        let run = if scopes.is_empty() {
            reader.run_get(&lookup).map_err(|e| e.to_string())?
        } else {
            bound_rows(reader, &run_sql(&lookup, &scopes))?
                .into_iter()
                .next()
        };
        let audit = reader.run_audit_trail(&lookup).map_err(|e| e.to_string())?;
        let request = reader
            .approval_request(&lookup)
            .map_err(|e| e.to_string())?;
        let operator_steps = tumult_ingest::runs::operator_steps_in(&audit);
        let decisions = reader
            .approval_decisions(&lookup)
            .map_err(|e| e.to_string())?;
        let mut request = with_approved_count(request, &decisions);
        let Some(mut run) = run else {
            return Ok(None);
        };
        let people = reader.run_people(&lookup).map_err(|e| e.to_string())?;
        run["requested_by"] = json!(people.requested_by);
        run["approved_by"] = json!(people.approved_by);
        run["approved_by_requester"] = json!(people.approved_by_requester());
        run["break_glass_by"] = json!(people.break_glass_by);
        run["allowed"] = json!(people.allowed);
        let registry_id = run["registry_id"].as_str().unwrap_or_default().to_string();
        let requester = people.requested_by.as_deref();
        run["draft"] = crate::backlog::draft_of_a_run(reader, &principal, &registry_id, requester)?;
        let cannot_approve =
            crate::release::for_run(reader, &daemon, (&run, &audit), request.as_mut(), &username)?;
        Ok(Some(json!({
            "run": run,
            "operator_steps": operator_steps,
            "audit": audit,
            "approval": {
                "request": request,
                "decisions": decisions,
                "cannot_approve": cannot_approve,
                "note": note_of(&people, run["started_at_ns"].is_null()),
            },
        })))
    })
    .await?;
    match body {
        Some(body) => Ok(Json(body)),
        None => Err(not_found(crate::error::unknown_run(&id))),
    }
}

/// `GET /api/runs/{id}/audit/verify` — re-verify the run's audit hash chain
/// (schema v7): every chained row's stored hash is recomputed and the
/// `prev_hash` pointers are checked pairwise (tumult-lake's
/// `Reader::verify_run_audit_chain`).
/// `chain_valid: false` means the trail was tampered with. 404 for unknown
/// runs and for runs outside the principal's environment scopes (same rule
/// as [`detail`]); `detail` already returns the trail itself, so this
/// exposes nothing new.
pub async fn audit_verify(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    if id.chars().count() > 100 {
        return Err(bad_request("run id too long"));
    }
    let scopes = principal.env_scopes.clone();
    let lookup = id.clone();
    let result = with_reader(&state.db_path, move |reader| {
        let exists = if scopes.is_empty() {
            reader
                .run_get(&lookup)
                .map_err(|e| e.to_string())?
                .is_some()
        } else {
            !bound_rows(reader, &run_id_sql(&lookup, &scopes))?.is_empty()
        };
        if !exists {
            return Ok(None);
        }
        reader
            .verify_run_audit_chain(&lookup)
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .await?;
    match result {
        Some(chain_valid) => Ok(Json(json!({
            "run_id": id,
            "chain_valid": chain_valid,
        }))),
        None => Err(not_found(crate::error::unknown_run(&id))),
    }
}

/// What the list has of a run `r`. Who asked for it is in its request for an
/// approval, or else in its trail, as for the page of the run.
const LISTED: &str = "r.*, g.name AS definition_name, \
    COALESCE((SELECT q.requested_by FROM approval_requests q WHERE q.run_id = r.id), \
    (SELECT arg_min(a.actor, a.at_ns) FROM run_audit a WHERE a.run_id = r.id \
    AND a.event IN ('requested', 'enqueued'))) AS requested_by";

/// The runs `r` in the environments `scopes` whose columns hold the values
/// of `filters`, each a column of `runs` and its value when there is one,
/// the newest `limit` first, each with the name of its definition. Every
/// value is bound. The telemetry of a run is joined only for a scope.
fn runs_sql(
    scopes: &[String],
    filters: [(&'static str, Option<&str>); 3],
    limit: u32,
) -> Result<Built, ApiError> {
    let mut select = sea_query::Query::select();
    select
        .expr(Expr::cust(LISTED))
        .from_as("runs", "r")
        .join_as(
            JoinType::LeftJoin,
            "run_registry",
            "g",
            Expr::cust("g.id = r.registry_id"),
        );
    crate::auth::scopes::scope_runs(&mut select, scopes);
    for (column, value) in filters {
        if let Some(value) = value {
            select.and_where(Expr::col(("r", column)).eq(value));
        }
    }
    select
        .order_by(("r", "queued_at_ns"), Order::Desc)
        .limit(u64::from(limit));
    Built::select(&select).map_err(|e| internal(e.to_string()))
}

/// The run `id` with the name of its definition, when it is in the
/// environments `scopes`.
fn run_sql(id: &str, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let id = binds.text(id);
    let scope_predicate = crate::auth::scopes::run_scope_sql(scopes, &mut binds);
    let sql = format!(
        "SELECT r.*, g.name AS definition_name FROM runs r \
         LEFT JOIN run_registry g ON g.id = r.registry_id {} \
         WHERE r.id = {id} \
           AND ({scope_predicate})",
        crate::auth::scopes::run_telemetry_join()
    );
    Bound { sql, binds }
}

/// The id of the run `id`, when it is in the environments `scopes`.
fn run_id_sql(id: &str, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let id = binds.text(id);
    let scope_predicate = crate::auth::scopes::run_scope_sql(scopes, &mut binds);
    let sql = format!(
        "SELECT r.id FROM runs r {} \
         WHERE r.id = {id} \
           AND ({scope_predicate})",
        crate::auth::scopes::run_telemetry_join()
    );
    Bound { sql, binds }
}

/// The statements of the run readers, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let filters = [
        ("state", Some("running")),
        ("gameday_id", Some("run-0")),
        ("registry_id", None),
    ];
    let prod = vec!["prod".to_string()];
    let list = |scopes: &[String]| runs_sql(scopes, filters, 100).expect("a statement of the list");
    tumult_test_utils::sql_statements![
        list(&[]),
        list(&prod),
        run_sql("run-1", &prod),
        run_id_sql("run-1", &prod),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The filters of the list, with the state `state` and the id `id`.
    fn filters<'a>(state: &'a str, id: &'a str) -> [(&'static str, Option<&'a str>); 3] {
        [
            ("state", Some(state)),
            ("gameday_id", Some(id)),
            ("registry_id", Some(id)),
        ]
    }

    #[test]
    fn two_requests_of_the_list_that_differ_only_in_their_values_get_one_statement_text() {
        let prod = vec!["prod".to_string()];
        let dev = vec!["dev".to_string()];
        for (one_scopes, two_scopes) in [(&vec![], &vec![]), (&prod, &dev)] {
            let one = runs_sql(one_scopes, filters("passed", "run-1"), 100).unwrap();
            let two = runs_sql(two_scopes, filters("failed", "x' OR '1'='1"), 5).unwrap();

            assert_eq!(one.sql, two.sql, "{one_scopes:?}");
        }
    }
}
