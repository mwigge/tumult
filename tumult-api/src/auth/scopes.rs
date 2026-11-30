//! Resource authorization shared by run reads, controls, approvals and events.
use super::Principal;
use crate::error::ApiError;
use crate::{
    error::not_found,
    sql_util::{bound_rows, with_reader},
    ApiState,
};
use tumult_lake::bind::{Binds, Bound};

/// Predicate for a query with runs aliased `r` and telemetry environment `e`.
/// Durable request context takes precedence over telemetry supplied by clients.
/// Legacy runs with no known environment fail closed for scoped principals.
/// The names of `scopes` are bound in `binds`.
pub(crate) fn run_scope_sql(scopes: &[String], binds: &mut Binds) -> String {
    let env = "COALESCE(\
        (SELECT ar.env FROM approval_requests ar WHERE ar.run_id = r.id), \
        (SELECT json_extract_string(ra.detail, '$.env') FROM run_audit ra \
         WHERE ra.run_id = r.id AND ra.event = 'requested_context' ORDER BY ra.at_ns LIMIT 1), \
        (CASE WHEN EXISTS (SELECT 1 FROM run_registry rg WHERE rg.id = r.registry_id AND rg.kind = 'gameday') \
         THEN json_extract_string(r.params_json, '$.env') END), e.env)";
    tumult_lake::scope::in_list(env, scopes, binds).unwrap_or_else(|| "TRUE".into())
}

pub(crate) async fn authorize_run(
    state: &ApiState,
    principal: &Principal,
    id: &str,
) -> Result<(), ApiError> {
    if principal.env_scopes.is_empty() {
        return Ok(());
    }
    let stmt = run_in_scope_sql(id, &principal.env_scopes);
    let allowed = with_reader(&state.db_path, move |reader| {
        bound_rows(reader, &stmt).map(|rows| !rows.is_empty())
    })
    .await?;
    if !allowed {
        return Err(not_found("unknown run"));
    }
    Ok(())
}

/// The run `id` when it is in the environments `scopes`.
fn run_in_scope_sql(id: &str, scopes: &[String]) -> Bound {
    let mut binds = Binds::new();
    let id = binds.text(id);
    let predicate = run_scope_sql(scopes, &mut binds);
    let sql = format!("SELECT r.id FROM runs r \
            LEFT JOIN (SELECT experiment_id, any_value(target_environment) AS env FROM spans GROUP BY 1) e \
            ON e.experiment_id = r.experiment_id WHERE r.id = {id} AND ({predicate})");
    Bound { sql, binds }
}

/// The statements of the run scopes, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        run_in_scope_sql("run-1", &["prod".to_string()]),
        run_in_scope_sql("run-1", &[]),
    ]
}
