//! `GET /api/topology` — service/target call graph. A compatibility view:
//! the Star Map (`GET /api/starmap`) is the full graph, and nodes here
//! carry the ids it uses (`svc:<service>`, `sys:<environment>/<system>`,
//! or `cmp:<environment>/<system>/<component>` when the resource names a
//! component), with the same escaping of `/`, `|` and `%` in a segment.
//!
//! A span names its target through the promoted `target_system` column
//! or, when that is missing, through the `resilience.target.name` span
//! attribute the runner puts on action and probe spans. The second kind
//! carries no environment and becomes `sys:-/<name>`.
//!
//! The graph is always bounded in time: without a `range` it covers the
//! last seven days.
//!
//! `GET /api/topology/suggest?range=` is the proposal of `tumult topology
//! suggest`: what one source declares, `?source=` or `file`, with each
//! call between services of the window that no source declares, as a
//! topology TOML for a person to review. A suggestion is never evidence:
//! nothing is stored, and an edge is declared only once a person imports
//! the file.
//!
//! `POST /api/topology` is `tumult topology import` for a daemon that
//! runs: the body is a topology TOML, checked with the parser of the
//! command, and a valid one replaces what its source declared, `?source=`
//! or `file`, through the daemon's one writer. The next Star Map shows its
//! services and their `depends_on` edges. Nothing changes when the body is
//! refused. It needs the Admin role and no environment scopes, since a
//! declared service belongs to every environment.
//!
//! `GET /api/topology/sources` says who declared what, as `tumult topology
//! list` does, and `DELETE /api/topology/sources/{source}` takes away what
//! one source declared, as `tumult topology remove` does. The auth
//! middleware refuses both to a scoped principal, for the same reason.

use std::sync::{Arc, Mutex};

use crate::error::{bad_request, forbidden, not_found, unavailable, ApiError};
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_graph::topology::{no_such_source, BadSource, TopologySource};
use tumult_lake::bind::Binds;
use tumult_lake::scope;

use crate::auth::Principal;
use crate::sql_util::{
    env_segment_sql, env_trace_exists, id_segment_sql, internal, invalid_range, w, windows,
    with_reader, PARENT_LOOKBACK_NS,
};
use crate::ApiState;

// ---------------------------------------------------------------------------
// GET /api/topology

#[derive(Deserialize)]
pub(crate) struct TopologyParams {
    range: Option<String>,
}

/// The source of an import or of a suggestion.
#[derive(Deserialize)]
pub(crate) struct SourceParams {
    source: Option<String>,
    /// The window of a suggestion.
    range: Option<String>,
}

impl SourceParams {
    /// The source asked for: `file` when the request names none.
    fn source(&self) -> Result<TopologySource, ApiError> {
        self.source
            .as_deref()
            .map_or_else(|| Ok(TopologySource::default()), |name| named_source(name))
    }
}

/// The source `name`, or the refusal of a text that is no name of one.
fn named_source(name: &str) -> Result<TopologySource, ApiError> {
    name.parse()
        .map_err(|e: BadSource| bad_request(e.to_string()))
}

/// The window used when the request names none.
const DEFAULT_RANGE: &str = "7d";
/// The component a resource declares inside its target system. A
/// component needs a system to belong to.
const COMPONENT: &str = "CASE WHEN NULLIF(target_system, '') IS NOT NULL \
     THEN NULLIF(resource_attrs['resilience.target.component'], '') END";
/// The system a span targets: the naming contract's promoted column, else
/// the runner's per-span target attribute.
const TARGET_NAME: &str = "COALESCE(NULLIF(target_system, ''), \
     NULLIF(span_attrs['resilience.target.name'], ''))";

/// SQL for a service's Star Map id.
fn service_id_sql(column: &str) -> String {
    format!("'svc:' || {}", id_segment_sql(column))
}

/// SQL for a target's Star Map id: the component when one is declared,
/// else the system, both under the environment (`-` when there is none).
fn target_id_sql() -> String {
    let env = env_segment_sql("target_environment");
    let system = id_segment_sql(TARGET_NAME);
    let component = id_segment_sql(COMPONENT);
    format!(
        "CASE WHEN {COMPONENT} IS NOT NULL \
         THEN 'cmp:' || {env} || '/' || {system} || '/' || {component} \
         ELSE 'sys:' || {env} || '/' || {system} END"
    )
}

pub(crate) async fn topology(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<TopologyParams>,
) -> Result<Json<Value>, ApiError> {
    let bad = |msg: String| -> ApiError {
        (StatusCode::BAD_REQUEST, Json(json!({"error": msg})))
            .into_response()
            .into()
    };
    let range = params.range.as_deref().unwrap_or(DEFAULT_RANGE);
    let Some((cur, _)) = windows(range) else {
        return Err(bad(invalid_range(range)));
    };
    // A statement reads one of the two windows, and the values of that one.
    let (mut binds, mut cbinds) = (Binds::new(), Binds::new());
    let window = window_sql(cur, &principal.env_scopes, &mut binds);
    let cwindow = call_window_sql(cur, &principal.env_scopes, &mut cbinds);
    let body = with_reader(&state.db_path, move |reader| {
        let query = |sql: &str, binds: &Binds| {
            reader
                .query_json_rows_bound(sql, binds.params())
                .map_err(|e| e.to_string())
        };
        // Nodes: one per service and one per tumult target, with health
        // aggregates over their spans.
        let mut nodes = query(&service_nodes_sql(&window), &binds)?;
        nodes.extend(query(&target_nodes_sql(&window), &binds)?);

        // Edges: parent→child service hops (a differing span name keeps
        // intra-service calls visible as self-loops), plus service→target
        // calls from the target attribute.
        let mut edges = query(&service_edges_sql(&cwindow), &cbinds)?;
        edges.extend(query(&target_edges_sql(&window), &binds)?);

        // Busiest first, capped at 100 nodes; edges to trimmed nodes drop.
        nodes
            .sort_by_key(|n| std::cmp::Reverse(n.get("runs").and_then(Value::as_u64).unwrap_or(0)));
        nodes.truncate(100);
        let nodes: Vec<Value> = nodes
            .into_iter()
            .filter_map(|n| {
                let id = n.get("id").and_then(Value::as_str)?;
                let name = n.get("name").and_then(Value::as_str)?;
                let kind = n.get("type").and_then(Value::as_str)?;
                Some(json!({
                    "id": id,
                    "name": name,
                    "type": kind,
                    "runs": n.get("runs").cloned().unwrap_or(Value::Null),
                    "errors": n.get("errors").cloned().unwrap_or(Value::Null),
                    "avg_duration_ns": n.get("avg_duration_ns").cloned().unwrap_or(Value::Null),
                }))
            })
            .collect();
        let ids: std::collections::HashSet<&str> = nodes
            .iter()
            .filter_map(|n| n.get("id").and_then(Value::as_str))
            .collect();
        let edges: Vec<Value> = edges
            .into_iter()
            .filter(|e| {
                let from = e.get("from_id").and_then(Value::as_str).unwrap_or("");
                let to = e.get("to_id").and_then(Value::as_str).unwrap_or("");
                ids.contains(from) && ids.contains(to)
            })
            .collect();
        Ok(json!({"nodes": nodes, "edges": edges}))
    })
    .await?;
    Ok(Json(body))
}

// ---------------------------------------------------------------------------
// GET /api/topology/suggest

/// The media type of a topology TOML.
const TOML_TYPE: &str = "application/toml";

/// The suggested topology of the window `range` (default the last seven
/// days), as [`tumult_lake::Reader::suggest_topology`] writes it. Calls
/// count only in the environments of the principal; the auth middleware
/// refuses a scoped principal, because the declared topology belongs to
/// no environment.
pub(crate) async fn suggest(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<SourceParams>,
) -> Result<Response, ApiError> {
    let source = params.source()?;
    let range = params.range.unwrap_or_else(|| DEFAULT_RANGE.to_string());
    let Some(((from_ns, to_ns), _)) = windows(&range) else {
        return Err(bad_request(invalid_range(&range)));
    };
    let envs = principal.env_scopes;
    let text = with_reader(&state.db_path, move |reader| {
        reader
            .suggest_topology(&source, &range, from_ns, to_ns, &envs)
            .map_err(|e| e.to_string())
    })
    .await?;
    Ok(([(CONTENT_TYPE, TOML_TYPE)], text).into_response())
}

/// The window `cur` in the environments `scopes`, bound in `binds`, as
/// the conditions to append to a query of spans. Scoped principals see
/// only the graph of their own environments.
fn window_sql(cur: (i64, i64), scopes: &[String], binds: &mut Binds) -> String {
    let mut window = format!(" AND {}", w(cur.0, cur.1));
    window.push_str(&scope::and(env_trace_exists("spans", scopes, binds)));
    window
}

/// [`window_sql`] for a query that joins child spans `c` to their parents
/// `p`. Edge queries join spans to itself: qualify the window there, and
/// bound the parent side too so the join never scans the whole table.
fn call_window_sql(cur: (i64, i64), scopes: &[String], binds: &mut Binds) -> String {
    let mut cwindow = format!(
        " AND c.ts_ns >= {} AND c.ts_ns < {to} AND p.ts_ns >= {} AND p.ts_ns < {to}",
        cur.0,
        cur.0 - PARENT_LOOKBACK_NS,
        to = cur.1,
    );
    cwindow.push_str(&scope::and(env_trace_exists("c", scopes, binds)));
    cwindow
}

/// One node per service, with health aggregates over its spans in
/// `window`.
fn service_nodes_sql(window: &str) -> String {
    let svc = service_id_sql("service_name");
    format!(
        "SELECT {svc} AS id, service_name AS name, 'service' AS type, \
         COUNT(*) AS runs, COUNT(*) FILTER (WHERE status_code = 'Error') AS errors, \
         AVG(duration_ns) AS avg_duration_ns \
         FROM spans WHERE service_name <> ''{window} GROUP BY 1, 2"
    )
}

/// One node per tumult target, with health aggregates over its spans in
/// `window`.
fn target_nodes_sql(window: &str) -> String {
    let target_id = target_id_sql();
    format!(
        "SELECT {target_id} AS id, COALESCE({COMPONENT}, {TARGET_NAME}) AS name, \
         'target' AS type, COUNT(*) AS runs, \
         COUNT(*) FILTER (WHERE status_code = 'Error') AS errors, \
         AVG(duration_ns) AS avg_duration_ns \
         FROM spans WHERE {TARGET_NAME} IS NOT NULL{window} GROUP BY 1, 2"
    )
}

/// The parent to child service hops in `cwindow`. A differing span name
/// keeps intra-service calls visible as self-loops.
fn service_edges_sql(cwindow: &str) -> String {
    let (psvc, csvc) = (
        service_id_sql("p.service_name"),
        service_id_sql("c.service_name"),
    );
    format!(
        "SELECT {psvc} AS from_id, {csvc} AS to_id, \
         COUNT(*) AS weight \
         FROM spans c JOIN spans p ON c.parent_span_id = p.span_id \
         WHERE (p.service_name <> c.service_name OR p.span_name <> c.span_name){cwindow} \
         GROUP BY 1, 2"
    )
}

/// The service to target calls in `window`, from the target attribute.
fn target_edges_sql(window: &str) -> String {
    let svc = service_id_sql("service_name");
    let target_id = target_id_sql();
    format!(
        "SELECT {svc} AS from_id, {target_id} AS to_id, \
         COUNT(*) AS weight \
         FROM spans WHERE {TARGET_NAME} IS NOT NULL AND service_name <> ''{window} \
         GROUP BY 1, 2"
    )
}

/// The statements of the topology, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let cur = (1_774_900_000_000_000_000, 1_774_986_400_000_000_000);
    let prod = ["prod".to_string()];
    let window = window_sql(cur, &prod, &mut Binds::new());
    let cwindow = call_window_sql(cur, &prod, &mut Binds::new());
    let open = window_sql(cur, &[], &mut Binds::new());
    let copen = call_window_sql(cur, &[], &mut Binds::new());
    tumult_test_utils::sql_statements![
        service_nodes_sql(&window),
        target_nodes_sql(&window),
        service_edges_sql(&cwindow),
        target_edges_sql(&window),
        service_edges_sql(&copen),
        target_nodes_sql(&open),
    ]
}

// ---------------------------------------------------------------------------
// POST /api/topology

const SCOPED: &str = "a declared topology belongs to every environment: \
     it needs a principal with no environment scopes";
const NOT_WIRED: &str = "topology import is not wired (no ingest handle)";

/// The answer to a body that was not read whole. One that is too large
/// gets the words of the parser, as the command says them.
fn not_read(rejection: BytesRejection) -> ApiError {
    let answer = rejection.into_response();
    if answer.status() != StatusCode::PAYLOAD_TOO_LARGE {
        return answer.into();
    }
    let error = tumult_graph::TopologyError::TooLarge.to_string();
    (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({"error": error})))
        .into_response()
        .into()
}

/// Run `write` on the daemon's one writer and give what it returned.
async fn on_the_writer<T: Send + 'static>(
    state: &ApiState,
    write: impl FnOnce(&tumult_lake::Writer) -> Result<T, tumult_lake::StoreError> + Send + 'static,
) -> Result<T, ApiError> {
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(NOT_WIRED));
    };
    // The closure always succeeds so the channel ack stays clean; the
    // outcome of the write travels in `slot`.
    let slot = Arc::new(Mutex::new(None));
    let written = Arc::clone(&slot);
    ingest
        .write(tumult_ingest::Batch::Exec(Box::new(
            move |writer: &tumult_lake::Writer| {
                *written.lock().unwrap_or_else(|e| e.into_inner()) = Some(write(writer));
                Ok(())
            },
        )))
        .await
        .map_err(|e| internal(e.to_string()))?;
    let outcome = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    outcome
        .ok_or_else(|| internal("the change of the topology did not run".into()))?
        .map_err(|e| internal(e.to_string()))
}

/// Check the topology TOML in the body and put it in place of what its
/// source declared: see the module docs. Answers the source, the counts of
/// services and dependencies, and the ids of the services.
pub(crate) async fn import(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<SourceParams>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, ApiError> {
    if !principal.env_scopes.is_empty() {
        return Err(forbidden(SCOPED));
    }
    let source = params.source()?;
    let body = body.map_err(not_read)?;
    let doc = tumult_graph::topology_from_bytes(&body).map_err(|e| bad_request(e.to_string()))?;
    let delta = tumult_graph::topology_delta(&doc);
    let mut service_ids: Vec<String> = delta.nodes.iter().map(|n| n.id.clone()).collect();
    service_ids.sort();
    let (services, dependencies) = (delta.nodes.len(), delta.edges.len());

    let of = source.clone();
    on_the_writer(&state, move |writer| writer.import_topology(&of, &doc)).await?;
    // The declared services and edges are new on the Star Map.
    state.starmap_cache.clear();
    tracing::info!(
        name: "topology.imported",
        {
            user.name = %principal.username,
            resilience.topology.source = %source,
            resilience.topology.services = services,
            resilience.topology.dependencies = dependencies,
        },
        "declared topology of a source replaced"
    );
    Ok(Json(json!({
        "source": source.as_str(),
        "services": services,
        "dependencies": dependencies,
        "service_ids": service_ids,
    })))
}

// ---------------------------------------------------------------------------
// GET /api/topology/sources, DELETE /api/topology/sources/{source}

/// Who declared what: each source, and each service and dependency with the
/// sources that declare it.
pub(crate) async fn sources(
    State(state): State<ApiState>,
) -> Result<Json<tumult_graph::topology::DeclaredTopology>, ApiError> {
    let declared = with_reader(&state.db_path, |reader| {
        reader.topology_declarations().map_err(|e| e.to_string())
    })
    .await?;
    Ok(Json(declared.report()))
}

/// Take away what the source `name` declared. A service that another source
/// declares stays. Answers what is gone, or 404 with the sources there are.
pub(crate) async fn remove(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let source = named_source(&name)?;
    let of = source.clone();
    let (removed, left) = on_the_writer(&state, move |writer| {
        let removed = writer.remove_topology(&of)?;
        Ok((removed, writer.topology_declarations()?.sources()))
    })
    .await?;
    let Some(removed) = removed else {
        return Err(not_found(no_such_source(&source, &left)));
    };
    state.starmap_cache.clear();
    tracing::info!(
        name: "topology.removed",
        {
            user.name = %principal.username,
            resilience.topology.source = %source,
            resilience.topology.services = removed.services,
            resilience.topology.dependencies = removed.dependencies,
        },
        "declared topology of a source taken away"
    );
    Ok(Json(json!({
        "source": source.as_str(),
        "services": removed.services,
        "dependencies": removed.dependencies,
    })))
}
