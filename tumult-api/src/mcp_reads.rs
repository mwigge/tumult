//! The facts an agent reads over MCP: the routes a token for MCP opens to
//! read, and the same routes answered in this process.
//!
//! With a daemon, the MCP server asks these routes with the token of its
//! caller, so the role and the environments of that user hold. Without one,
//! on the machine of the person who started it, it reads the local lake
//! through [`read`]: the same handlers, so the same lake gives the same
//! answer.

use std::path::PathBuf;

use axum::body::{Body, HttpBody as _};
use axum::extract::Request;
use axum::http::StatusCode;
use serde_json::Value;
use tower_service::Service as _;
use tumult_lake::{AnalyticsError, AnalyticsStore, CURRENT_SCHEMA_VERSION};

use crate::auth::{template_of, Principal};
use crate::ApiState;

/// The routes a token for MCP opens to read, each by its path template.
/// Every one is a `GET` that a viewer may call, keeps its answer to the
/// environments of the caller, says the same to an agent of every role, and
/// changes nothing.
pub const READS: &[&str] = &[
    "/api/backlog",
    "/api/candidates",
    "/api/dora/{article}",
    "/api/dr",
    "/api/drafts/{id}",
    "/api/experiments",
    "/api/experiments/{id}",
    "/api/gamedays/board",
    "/api/gamedays/{id}/scoreboard",
    "/api/risks",
    "/api/runs/{id}",
    "/api/slos",
    "/api/slos/{id}/runs",
    "/api/starmap",
];

/// The largest answer [`read`] gives, in bytes.
pub const MAX_ANSWER_BYTES: usize = 16_777_216;

/// The most runs `GET /api/experiments` gives, the newest.
pub const MAX_LISTED_RUNS: u64 = crate::handlers::experiments::LIST_LIMIT;

/// The most steps, objectives and SLOs the evidence of a run holds.
pub const MAX_RUN_ROWS: usize = crate::handlers::evidence::MAX_ROWS;

/// The most probe samples the evidence of a run holds.
pub const MAX_PROBE_SAMPLES: usize = crate::handlers::evidence::MAX_PROBE_SAMPLES;

/// The most values of load windows the evidence of a run holds.
pub const MAX_WINDOW_VALUES: usize = crate::handlers::evidence::MAX_WINDOW_VALUES;

/// Why [`read`] gives no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Unread {
    /// The answer is over [`MAX_ANSWER_BYTES`].
    TooLarge,
    /// The path is not one of [`READS`], or the answer is no JSON. The
    /// reason holds nothing of the lake.
    Failed(String),
}

/// How a lake stands to this build.
#[derive(Debug, PartialEq, Eq)]
pub enum LakeState {
    /// It can be read.
    Ready,
    /// An older release wrote it last: its schema, which this build brings
    /// up to date only when it opens the lake for writing.
    Older(i64),
    /// A later build wrote it: its schema.
    Newer(i64),
    /// Another process holds it in a way that keeps readers out.
    Held,
    /// It can not be read. The log says why.
    Broken,
}

/// How the lake at `lake` stands to this build. Nothing is written.
pub async fn state_of(lake: PathBuf) -> LakeState {
    let read =
        move || AnalyticsStore::open_read_only(&lake).and_then(|store| store.schema_version());
    let version = match tokio::task::spawn_blocking(read).await {
        Ok(Ok(version)) => version,
        Ok(Err(AnalyticsError::StoreLocked { .. })) => return LakeState::Held,
        Ok(Err(error)) => {
            tracing::error!(name: "api.lake.unread", { error.message = %error }, "the lake can not be read");
            return LakeState::Broken;
        }
        Err(error) => {
            tracing::error!(name: "api.lake.unread", { error.message = %error }, "the read of the lake failed");
            return LakeState::Broken;
        }
    };
    match version.cmp(&CURRENT_SCHEMA_VERSION) {
        std::cmp::Ordering::Less => LakeState::Older(version),
        std::cmp::Ordering::Equal => LakeState::Ready,
        std::cmp::Ordering::Greater => LakeState::Newer(version),
    }
}

/// Whether a request to `method` and `path` is one of [`READS`]: the route
/// that takes it is, not only a path that looks like it.
pub(crate) fn opens(method: &str, path: &str) -> bool {
    method == "GET" && template_of(method, path).is_some_and(|route| READS.contains(&route))
}

/// The status and the JSON body of `GET path_and_query` over the lake at
/// `lake`, as the daemon answers a caller who may see every environment.
/// Only the routes of [`READS`] are answered. The settings are those of
/// the daemon, from the environment of this process.
///
/// # Errors
///
/// Returns [`Unread`] when there is no answer.
pub async fn read(lake: PathBuf, path_and_query: &str) -> Result<(StatusCode, Value), Unread> {
    let path = path_and_query
        .split_once('?')
        .map_or(path_and_query, |(path, _)| path);
    if !opens("GET", path) {
        return Err(Unread::Failed(format!(
            "{path} is not a route that MCP reads"
        )));
    }
    // The metrics folder is read by routes that are not in the list.
    let state = ApiState::from_env_parts(lake, PathBuf::new(), None, None, false);
    let mut request = Request::builder()
        .uri(path_and_query)
        .body(Body::empty())
        .map_err(|e| Unread::Failed(format!("the path is not one of a request: {e}")))?;
    request.extensions_mut().insert(Principal::synthetic());
    // A router is always ready, and never fails.
    let answer = crate::routes()
        .with_state(state)
        .call(request)
        .await
        .unwrap_or_else(|never| match never {});
    let status = answer.status();
    let body = answer.into_body();
    // A handler of this process has its whole answer ready.
    if too_large(body.size_hint().lower()) {
        return Err(Unread::TooLarge);
    }
    let body = axum::body::to_bytes(body, MAX_ANSWER_BYTES)
        .await
        .map_err(|e| Unread::Failed(format!("the answer is not read: {e}")))?;
    let body = serde_json::from_slice(&body)
        .map_err(|e| Unread::Failed(format!("the answer is no JSON: {e}")))?;
    Ok((status, body))
}

/// Whether an answer of `bytes` is over [`MAX_ANSWER_BYTES`].
fn too_large(bytes: u64) -> bool {
    bytes > MAX_ANSWER_BYTES as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::ROUTE_TABLE;
    use tumult_auth::Role;

    #[test]
    fn each_read_is_a_route_a_viewer_may_call_and_no_other_route_opens() {
        let mut opened = Vec::new();
        for (method, template, role) in ROUTE_TABLE {
            // A real path of the route: `{id}` is one segment.
            let path = template.replace(['{', '}'], "x");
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

    #[test]
    fn an_answer_may_be_as_large_as_the_most_and_no_larger() {
        assert!(!too_large(16_777_216));
        assert!(too_large(16_777_217));
    }

    #[tokio::test]
    async fn a_lake_says_how_it_stands_to_this_build() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lake.duckdb");
        assert_eq!(state_of(path.clone()).await, LakeState::Broken, "no lake");
        drop(tumult_lake::Store::open(&path).unwrap());
        assert_eq!(state_of(path.clone()).await, LakeState::Ready);
        let store = AnalyticsStore::open(&path).unwrap();
        store
            .__connection()
            .execute_batch("UPDATE schema_meta SET value = 999")
            .unwrap();
        drop(store);
        let newer = state_of(path).await;
        assert!(matches!(newer, LakeState::Newer(999)), "{newer:?}");
    }

    #[tokio::test]
    async fn a_route_that_is_no_read_of_mcp_is_not_answered_in_this_process() {
        for path in ["/api/users", "/api/incidents", "/api/runs?limit=1"] {
            let refused = read(PathBuf::from("none.duckdb"), path).await;
            assert!(
                matches!(&refused, Err(Unread::Failed(why)) if why.contains("not a route that MCP reads")),
                "{path}: {refused:?}"
            );
        }
    }
}
