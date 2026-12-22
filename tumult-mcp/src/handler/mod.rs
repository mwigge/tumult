//! MCP handler — routes tool calls to implementations.

mod auth;
mod call_error;
mod caller;
mod dispatch;
mod enact;
mod executor;
mod facts;
mod output_schema;
mod prompts;
mod rate_limit;
mod resources;
mod schema;
mod sender;
mod service;
#[cfg(test)]
pub(crate) mod test_support;

pub use auth::{host_is_loopback, McpAuth, Role};
pub(crate) use caller::{client_name, Caller, User};
pub use executor::ProcessExecutor;
pub(crate) use rate_limit::{AtOnce, Held, RateLimiter};
pub use schema::*;

pub(crate) use sender::bearer_token;

use rmcp::model::RequestMetaObject;

use call_error::CallToolError;
use sender::Sender;

use crate::tools;

// ── MCP Handler ───────────────────────────────────────────────

/// Maximum concurrent tool calls allowed.
pub(crate) const MAX_CONCURRENT_TOOL_CALLS: usize = 10;

/// The options of `tumult_run_experiment` that take a safeguard away, and
/// whether the server allows them: the rollback strategy `never` leaves a
/// fault in place, and `no_ingest` a run with no record in the store.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RunOptions {
    pub(crate) never: bool,
    pub(crate) no_ingest: bool,
}

impl RunOptions {
    /// Every option: the server speaks to one local client over stdio.
    const ALL: Self = Self {
        never: true,
        no_ingest: true,
    };
}

/// MCP request handler: lists the tool surface and dispatches `tools/call`
/// requests to the per-family dispatch bodies, enforcing rate limiting,
/// bearer-token auth, role gating, and a concurrency cap along the way.
pub struct TumultHandler {
    /// Semaphore limiting concurrent tool execution.
    pub(crate) semaphore: tokio::sync::Semaphore,
    /// Base directory for file operations (path traversal prevention).
    pub(crate) workspace_root: std::path::PathBuf,
    /// Bearer token authentication configuration.
    pub(crate) auth: McpAuth,
    /// The options that take a safeguard away from a run, as far as this
    /// server allows them to its callers.
    pub(crate) run_options: RunOptions,
    /// Server-wide enactment ledger: at most one fault-injection enactment
    /// runs at a time, and the autopilot gate sees the in-flight count.
    pub(crate) enact_lock: enact::EnactLock,
    /// Per-client token-bucket rate limiter.
    pub(crate) rate_limiter: rate_limit::RateLimiter,
    /// Who reads the tool policy of a run: the system file, then the file
    /// of the operator. It is set when the server starts; no call names
    /// it.
    pub(crate) tool_policy: tumult_core::tool_policy::Reader,
    /// Where the facts of the analyst tools and of the resources come from.
    pub(crate) facts: crate::facts::Source,
    /// The places of the calls that wait for the facts, apart from those
    /// of the other tools.
    pub(crate) facts_places: facts::FactsPlaces,
}

impl Default for TumultHandler {
    fn default() -> Self {
        Self {
            semaphore: tokio::sync::Semaphore::new(MAX_CONCURRENT_TOOL_CALLS),
            workspace_root: std::env::current_dir().unwrap_or_else(|_| "/".into()),
            auth: McpAuth::from_env(),
            run_options: RunOptions::ALL,
            enact_lock: enact::EnactLock::new(),
            rate_limiter: rate_limit::RateLimiter::from_env(),
            tool_policy: tumult_core::tool_policy::Reader::Service { operator: None },
            facts: crate::facts::Source::Lake,
            facts_places: facts::FactsPlaces::default(),
        }
    }
}

impl TumultHandler {
    /// Create a handler with a specific workspace root for path validation.
    #[must_use]
    pub fn with_workspace_root(workspace_root: std::path::PathBuf) -> Self {
        Self {
            semaphore: tokio::sync::Semaphore::new(MAX_CONCURRENT_TOOL_CALLS),
            workspace_root,
            auth: McpAuth::from_env(),
            run_options: RunOptions::ALL,
            enact_lock: enact::EnactLock::new(),
            rate_limiter: rate_limit::RateLimiter::from_env(),
            tool_policy: tumult_core::tool_policy::Reader::Service { operator: None },
            facts: crate::facts::Source::Lake,
            facts_places: facts::FactsPlaces::default(),
        }
    }

    /// Create a handler with a specific workspace root and authentication config.
    #[must_use]
    pub fn with_auth(workspace_root: std::path::PathBuf, auth: McpAuth) -> Self {
        Self {
            semaphore: tokio::sync::Semaphore::new(MAX_CONCURRENT_TOOL_CALLS),
            workspace_root,
            auth,
            run_options: RunOptions::ALL,
            enact_lock: enact::EnactLock::new(),
            rate_limiter: rate_limit::RateLimiter::from_env(),
            tool_policy: tumult_core::tool_policy::Reader::Service { operator: None },
            facts: crate::facts::Source::Lake,
            facts_places: facts::FactsPlaces::default(),
        }
    }

    /// Judge each run under the tool policy file of the operator at
    /// `operator`, after the system file.
    #[must_use]
    pub fn with_tool_policy(mut self, operator: Option<std::path::PathBuf>) -> Self {
        self.tool_policy = tumult_core::tool_policy::Reader::Service { operator };
        self
    }

    /// The tool policy of one run, taken when the run starts: an edit of
    /// the file holds from the next run on. The workspace of the server is
    /// a folder of Tumult to it: no secret folder holds it or lies in it.
    pub(crate) fn tool_policy(&self) -> tumult_exec::TakenPolicy {
        tumult_exec::take_policy(&self.tool_policy).map(|policy| {
            std::sync::Arc::new(
                std::sync::Arc::unwrap_or_clone(policy).with_own_folder(&self.workspace_root),
            )
        })
    }

    /// Replace the rate limiter (tests need deterministic buckets, not the
    /// environment's).
    #[cfg(test)]
    pub(crate) fn set_rate_limiter(&mut self, limiter: rate_limit::RateLimiter) {
        self.rate_limiter = limiter;
    }

    /// Validate and resolve a user-supplied file path against the workspace root.
    ///
    /// # Errors
    ///
    /// Returns `CallToolError` if the path escapes the workspace root or
    /// the resolved path contains non-UTF-8 characters.
    fn resolve_path(&self, user_path: &str) -> std::result::Result<String, CallToolError> {
        let resolved = tools::safe_resolve_path(&self.workspace_root, user_path)
            .map_err(|e| CallToolError::invalid_arguments("path", Some(e.to_string())))?;
        resolved
            .to_str()
            .map(std::string::ToString::to_string)
            .ok_or_else(|| {
                CallToolError::invalid_arguments(
                    "path",
                    Some(format!(
                        "path contains non-UTF-8 characters: {}",
                        resolved.display()
                    )),
                )
            })
    }

    /// Each of `user_paths` resolved as [`Self::resolve_path`] resolves one.
    fn resolve_paths(
        &self,
        user_paths: &[String],
    ) -> std::result::Result<Vec<String>, CallToolError> {
        user_paths
            .iter()
            .map(|path| self.resolve_path(path))
            .collect()
    }

    /// Return the workspace root as a UTF-8 string.
    ///
    /// # Errors
    ///
    /// Returns `CallToolError` when the workspace root path contains non-UTF-8 characters.
    fn workspace_root_str(&self) -> std::result::Result<String, CallToolError> {
        self.workspace_root
            .to_str()
            .map(std::string::ToString::to_string)
            .ok_or_else(|| {
                CallToolError::invalid_arguments(
                    "workspace_root",
                    Some(format!(
                        "workspace root path contains non-UTF-8 characters: {}",
                        self.workspace_root.display()
                    )),
                )
            })
    }

    /// Who the caller of a request is. Over HTTP the transport found it
    /// out already, from the header of the request. Over stdio it is the
    /// role of the token of the request, or full access for a server
    /// without tokens.
    ///
    /// # Errors
    ///
    /// Returns the text of the refusal when the server has tokens and the
    /// request does not carry one of them.
    fn caller_of(
        &self,
        meta: Option<&RequestMetaObject>,
        sender: &Sender,
    ) -> std::result::Result<Caller, String> {
        if let Some(caller) = &sender.caller {
            return Ok(caller.clone());
        }
        self.role_of(meta, sender)
            .map(|role| role.map_or(Caller::Open, Caller::Terminal))
    }

    /// Who the caller of a request is: the role of its token, or `None` for a
    /// server without tokens, where every caller has full access.
    ///
    /// Every request is asked, and only for what it carries itself. A session
    /// says nothing about a caller.
    ///
    /// # Errors
    ///
    /// Returns the text of the refusal when the server has tokens and the
    /// request does not carry one of them.
    fn role_of(
        &self,
        meta: Option<&RequestMetaObject>,
        sender: &Sender,
    ) -> std::result::Result<Option<Role>, String> {
        self.auth
            .authenticate(authorization(meta, sender))
            .map_err(|e| format!("Unauthorized: {e}"))
    }
}

/// The `Authorization` value of a request, from the two supported channels.
/// An explicit `_meta.authorization` always wins: a client over stdio has no
/// headers to send. Otherwise it is the header of the request over HTTP.
fn authorization<'a>(meta: Option<&'a RequestMetaObject>, sender: &'a Sender) -> Option<&'a str> {
    meta.and_then(|meta| meta.0.get("authorization"))
        .and_then(serde_json::Value::as_str)
        .or(sender.authorization.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_handler_allows_full_concurrency_from_a_workspace_root() {
        let handler = TumultHandler::default();
        assert_eq!(
            handler.semaphore.available_permits(),
            MAX_CONCURRENT_TOOL_CALLS
        );
        assert!(
            !handler.workspace_root.as_os_str().is_empty(),
            "the default workspace root falls back to the current directory"
        );
    }

    #[test]
    fn resolve_path_accepts_contained_files_and_rejects_escapes() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("inside.toon"), "x").unwrap();
        let handler = TumultHandler::with_auth(tmp.path().to_path_buf(), McpAuth::none());

        let resolved = handler.resolve_path("inside.toon").unwrap();
        assert!(resolved.ends_with("inside.toon"), "{resolved}");
        assert_eq!(
            handler.workspace_root_str().unwrap(),
            tmp.path().to_str().unwrap()
        );

        let err = handler
            .resolve_path("../escape.toon")
            .expect_err("a path outside the workspace must be rejected");
        assert!(err.to_string().contains("path"), "got: {err}");

        let err = handler
            .resolve_path("no-such-file.toon")
            .expect_err("a non-existent file cannot be canonicalized");
        assert!(err.to_string().contains("path"), "got: {err}");
    }

    #[test]
    fn the_token_of_a_request_is_the_one_in_its_meta_else_the_one_in_its_header() {
        use crate::handler::test_support::{
            meta_with_authorization, stub_runtime, stub_runtime_with_bearer,
        };

        let meta = meta_with_authorization("Bearer meta-tok");
        let http = stub_runtime_with_bearer("http-tok");
        assert_eq!(authorization(Some(&meta), &http), Some("Bearer meta-tok"));
        assert_eq!(
            authorization(Some(&RequestMetaObject::default()), &http),
            Some("Bearer http-tok")
        );
        assert_eq!(authorization(None, &http), Some("Bearer http-tok"));
        // A request over stdio carries no header at all.
        assert_eq!(authorization(None, &stub_runtime()), None);
    }
}
