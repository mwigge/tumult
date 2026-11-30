//! Run reads: the list (`GET /api/runs`), one run with its audit trail and
//! approval chain (`GET /api/runs/{id}`), and the audit hash-chain check
//! (`GET /api/runs/{id}/audit/verify`).

use crate::error::ApiError;
use axum::extract::{Path, Query, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::run_state;

use crate::auth::Principal;
use crate::error::{bad_request, not_found};
use crate::sql_util::{bound_rows, with_reader};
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

/// `AND <column> = $n`, with the value bound in `binds`, or nothing
/// without a value.
fn equals_clause(column: &str, value: Option<&str>, binds: &mut Binds) -> String {
    value.map_or(String::new(), |v| {
        format!("AND {column} = {}", binds.text(v))
    })
}

/// `GET /api/runs?state=&limit=&gameday_id=&registry_id=` — runs, newest
/// first (limit defaults to 100, capped at 500). `gameday_id` keeps the
/// children of one campaign, `registry_id` the runs of one definition (for
/// a GameDay, its campaigns). Runs whose experiment's environment is outside
/// the principal's scopes are hidden, including queued runs. Durable request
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
    let scopes = principal.env_scopes.clone();
    let rows = with_reader(&state.db_path, move |reader| {
        if scopes.is_empty() && gameday_filter.is_none() && registry_filter.is_none() {
            return reader
                .runs(state_filter.as_deref(), limit)
                .map_err(|e| e.to_string());
        }
        let filters = [
            ("r.state", state_filter.as_deref()),
            ("r.gameday_id", gameday_filter.as_deref()),
            ("r.registry_id", registry_filter.as_deref()),
        ];
        bound_rows(reader, &runs_sql(&scopes, filters, limit))
    })
    .await?;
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

/// `GET /api/runs/{id}` — one run plus its audit trail (oldest first) and
/// its approval chain: `approval.request` (the pinned request with its
/// `approved_count`, `null` for T0 runs that never gate) and
/// `approval.decisions` (oldest first).
/// Runs in an environment outside the principal's scopes 404 (same rule as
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
        let decisions = reader
            .approval_decisions(&lookup)
            .map_err(|e| e.to_string())?;
        let request = with_approved_count(request, &decisions);
        Ok(run.map(|run| {
            json!({
                "run": run,
                "audit": audit,
                "approval": {"request": request, "decisions": decisions},
            })
        }))
    })
    .await?;
    match body {
        Some(body) => Ok(Json(body)),
        None => Err(not_found(format!("unknown run id {id:?}"))),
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
        None => Err(not_found(format!("unknown run id {id:?}"))),
    }
}

/// The runs in the environments `scopes` whose columns hold the values of
/// `filters`, each a column and its value when there is one, newest first.
fn runs_sql(scopes: &[String], filters: [(&str, Option<&str>); 3], limit: u32) -> Bound {
    let mut binds = Binds::new();
    // The `experiments` analytics table has no env column; spans do.
    let scope_clause = if scopes.is_empty() {
        String::from("TRUE")
    } else {
        crate::auth::scopes::run_scope_sql(scopes, &mut binds)
    };
    let [state_clause, gameday_clause, registry_clause] =
        filters.map(|(column, value)| equals_clause(column, value, &mut binds));
    let sql = format!(
        "SELECT r.*, g.name AS definition_name FROM runs r \
         LEFT JOIN run_registry g ON g.id = r.registry_id \
         LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env \
                    FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id \
         WHERE {scope_clause} {state_clause} {gameday_clause} {registry_clause} \
         ORDER BY r.queued_at_ns DESC LIMIT {limit}"
    );
    Bound { sql, binds }
}

/// The run `id` with the name of its definition, when it is in the
/// environments `scopes`.
fn run_sql(id: &str, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let id = binds.text(id);
    let scope_predicate = crate::auth::scopes::run_scope_sql(scopes, &mut binds);
    let sql = format!(
        "SELECT r.*, g.name AS definition_name FROM runs r \
         LEFT JOIN run_registry g ON g.id = r.registry_id \
         LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env \
                    FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id \
         WHERE r.id = {id} \
           AND ({scope_predicate})"
    );
    Bound { sql, binds }
}

/// The id of the run `id`, when it is in the environments `scopes`.
fn run_id_sql(id: &str, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let id = binds.text(id);
    let scope_predicate = crate::auth::scopes::run_scope_sql(scopes, &mut binds);
    let sql = format!(
        "SELECT r.id FROM runs r \
         LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env \
                    FROM spans GROUP BY 1) e ON e.experiment_id = r.experiment_id \
         WHERE r.id = {id} \
           AND ({scope_predicate})"
    );
    Bound { sql, binds }
}

/// The statements of the run readers, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let filters = [
        ("r.state", Some("running")),
        ("r.gameday_id", Some("run-0")),
        ("r.registry_id", None),
    ];
    let prod = vec!["prod".to_string()];
    tumult_test_utils::sql_statements![
        runs_sql(&[], filters, 100),
        runs_sql(&prod, filters, 100),
        run_sql("run-1", &prod),
        run_id_sql("run-1", &prod),
    ]
}
