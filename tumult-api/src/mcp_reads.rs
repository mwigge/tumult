//! The facts an agent reads over MCP: the routes a token for MCP opens to
//! read, and the same routes answered in this process.
//!
//! With a daemon, the MCP server asks these routes with the token of its
//! caller, so the role and the environments of that user hold. Without one,
//! on the machine of the person who started it, it reads the local lake
//! through [`read`]: the same handlers, so the same lake gives the same
//! answer.

use std::path::PathBuf;

use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use serde_json::Value;
use tower_service::Service as _;
use tumult_auth::Role;

use crate::auth::{template_of, Principal};
use crate::ApiState;

/// The routes a token for MCP opens to read, each by its path template.
/// Every one is a `GET` that a viewer may call, keeps its answer to the
/// environments of the caller, and changes nothing.
pub const READS: &[&str] = &[
    "/api/dora/{article}",
    "/api/dr",
    "/api/experiments",
    "/api/experiments/{id}",
    "/api/gamedays/board",
    "/api/gamedays/{id}/scoreboard",
    "/api/risks",
    "/api/slos",
    "/api/slos/{id}/runs",
    "/api/starmap",
];

/// The largest answer [`read`] gives, in bytes.
pub const MAX_ANSWER_BYTES: usize = 16 * 1024 * 1024;

/// Whether a request to `method` and `path` is one of [`READS`]: the route
/// that takes it is, not only a path that looks like it.
pub(crate) fn opens(method: &str, path: &str) -> bool {
    method == "GET" && template_of(method, path).is_some_and(|route| READS.contains(&route))
}

/// The status and the JSON body of `GET path_and_query` over the lake at
/// `lake`, as the daemon answers a caller with `role` in every environment.
/// Only the routes of [`READS`] are answered. The settings are those of
/// the daemon, from the environment of this process.
///
/// # Errors
///
/// Returns why there is no answer: the path is not one of [`READS`], or the
/// answer is no JSON or over [`MAX_ANSWER_BYTES`]. The reason holds nothing
/// of the lake.
pub async fn read(
    lake: PathBuf,
    role: Role,
    path_and_query: &str,
) -> Result<(StatusCode, Value), String> {
    let path = path_and_query
        .split_once('?')
        .map_or(path_and_query, |(path, _)| path);
    if !opens("GET", path) {
        return Err(format!("{path} is not a route that MCP reads"));
    }
    // The metrics folder is read by routes that are not in the list.
    let state = ApiState::from_env_parts(lake, PathBuf::new(), None, None, false);
    let mut request = Request::builder()
        .uri(path_and_query)
        .body(Body::empty())
        .map_err(|e| format!("the path is not one of a request: {e}"))?;
    request.extensions_mut().insert(Principal {
        role,
        ..Principal::synthetic()
    });
    // A router is always ready, and never fails.
    let answer = crate::routes()
        .with_state(state)
        .call(request)
        .await
        .unwrap_or_else(|never| match never {});
    let status = answer.status();
    let body = axum::body::to_bytes(answer.into_body(), MAX_ANSWER_BYTES)
        .await
        .map_err(|e| format!("the answer is not read: {e}"))?;
    let body = serde_json::from_slice(&body).map_err(|e| format!("the answer is no JSON: {e}"))?;
    Ok((status, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::ROUTE_TABLE;

    #[test]
    fn each_read_is_a_route_a_viewer_may_call_and_no_other_route_opens() {
        let mut opened = Vec::new();
        for (method, template, role) in ROUTE_TABLE {
            // A real path of the route: `{id}` is one segment.
            let path = template.replace('{', "x").replace('}', "x");
            if opens(method, &path) {
                assert_eq!((*method, *role), ("GET", Role::Viewer), "{template}");
                opened.push(*template);
            }
        }
        opened.sort_unstable();
        assert_eq!(opened, READS);
        // The board of the GameDays is a route of its own beside `{id}`.
        assert!(!opens("GET", "/api/gamedays/some-id"));
        assert!(!opens("GET", "/api/experiments/windows"));
        assert!(!opens("GET", "/api/experiments/some-id/more"));
        assert!(!opens("DELETE", "/api/experiments"));
    }

    #[tokio::test]
    async fn a_route_that_is_no_read_of_mcp_is_not_answered_in_this_process() {
        for path in ["/api/users", "/api/incidents", "/api/runs?limit=1"] {
            let refused = read(PathBuf::from("none.duckdb"), Role::Admin, path).await;
            assert!(
                refused
                    .as_ref()
                    .is_err_and(|why| why.contains("not a route that MCP reads")),
                "{path}: {refused:?}"
            );
        }
    }
}
