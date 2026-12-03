//! Resource authorization shared by run reads, controls, approvals and events.
use super::Principal;
use crate::error::ApiError;
use crate::{
    error::not_found,
    sql_util::{bound_rows, with_reader},
    ApiState,
};
use sea_query::{Expr, JoinType, SelectStatement};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::query;

/// Predicate for a query with runs aliased `r` and the telemetry join
/// [`run_telemetry_join`] aliased `e`: the environment of the run, by the
/// rule of [`tumult_lake::run_environment_sql`], is one of `scopes`.
/// Durable request context takes precedence over telemetry supplied by clients.
/// Legacy runs with no known environment fail closed for scoped principals.
/// The names of `scopes` are bound in `binds`.
pub(crate) fn run_scope_sql(scopes: &[String], binds: &mut Binds) -> String {
    let env = tumult_lake::run_environment_sql("r", "e");
    tumult_lake::scope::in_list(&env, scopes, binds).unwrap_or_else(|| "TRUE".into())
}

/// The join that [`run_scope_sql`] reads the telemetry of a run `r` from.
pub(crate) fn run_telemetry_join() -> String {
    tumult_lake::run_telemetry_join_sql("r", "e")
}

/// Keep the runs `r` of the statement `select`, built at run time, to the
/// environments `scopes`: it joins the telemetry of the runs as `e`, as
/// [`run_telemetry_join`] does, and keeps the rows of [`run_scope_sql`].
/// Nothing for every environment.
pub(crate) fn scope_runs(select: &mut SelectStatement, scopes: &[String]) {
    if scopes.is_empty() {
        return;
    }
    let mut binds = Binds::new();
    let sql = run_scope_sql(scopes, &mut binds);
    select
        .join(
            JoinType::LeftJoin,
            query::table(Expr::cust(tumult_lake::RUN_TELEMETRY_SQL), "e"),
            Expr::cust(tumult_lake::run_telemetry_on_sql("r", "e")),
        )
        .and_where(query::fragment(Bound { sql, binds }));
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
    let sql = format!(
        "SELECT r.id FROM runs r {} WHERE r.id = {id} AND ({predicate})",
        run_telemetry_join()
    );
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
