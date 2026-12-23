//! Dispatch bodies for the tools that ask the daemon for a run: the dry
//! run, the request, and where the run stands. A file of the workspace is
//! read here and goes to the daemon as text, with the token of the caller.
//! Without a daemon the dry run is the check of `tumult run --dry-run` on
//! this machine, and there is nothing to ask for a run.

use rmcp::model::CallToolRequestParams;

use crate::facts::{self, Answer, Definition, Facts, Refused, Seen, Wanted};
use crate::handler::schema::{DryRunTool, RunStatusTool, SubmitRunTool};
use crate::handler::{CallToolError, TumultHandler};
use crate::tools;

use super::parse_args;

/// The longest name of a request, in characters.
const MAX_KEY_CHARS: usize = 128;

/// Whether `tool` asks the daemon for a run, or about one.
pub(super) fn is_one(tool: &str) -> bool {
    matches!(
        tool,
        "tumult_dry_run" | "tumult_submit_run" | "tumult_run_status"
    )
}

/// What a call asks, its arguments checked.
pub(super) enum Request {
    DryRun(DryRunTool),
    Submit(SubmitRunTool),
    Status(String),
}

impl Request {
    /// What the call `params` asks.
    ///
    /// # Errors
    ///
    /// Returns [`CallToolError`] for an argument the tool does not take.
    pub(super) fn of(params: &CallToolRequestParams) -> Result<Self, CallToolError> {
        match params.name.as_ref() {
            "tumult_dry_run" => parse_args(params).map(Self::DryRun),
            "tumult_submit_run" => {
                let args: SubmitRunTool = parse_args(params)?;
                check_key(&args.request_key)?;
                Ok(Self::Submit(args))
            }
            "tumult_run_status" => {
                let args: RunStatusTool = parse_args(params)?;
                Ok(Self::Status(args.run_id))
            }
            other => Err(CallToolError::unknown_tool(other)),
        }
    }

    /// The answer of the daemon behind `facts`, or for a dry run without one
    /// the check on this machine.
    pub(super) async fn answer(
        &self,
        handler: &TumultHandler,
        facts: &Facts<'_>,
    ) -> Result<Answer, Refused> {
        match self {
            Self::DryRun(args) if facts.of_a_daemon() => {
                facts::dry_run(facts, &wanted(handler, args)?).await
            }
            Self::DryRun(args) => {
                tokio::task::block_in_place(|| check_here(handler, args)).map(facts::checked_here)
            }
            Self::Submit(args) => {
                let run = Wanted {
                    definition: definition(
                        handler,
                        args.experiment_path.as_deref(),
                        args.registry_id.as_deref(),
                    )?,
                    environment: args.environment.clone(),
                    target: args.target.clone(),
                    vars: args.vars.clone(),
                };
                let seen = Seen {
                    execution_hash: args.execution_hash.clone(),
                    request_key: args.request_key.clone(),
                };
                facts::submit(facts, &run, &seen).await
            }
            Self::Status(id) => facts::run_status(facts, id).await,
        }
    }
}

/// Refuse a name of a request that names nothing, or is too long.
fn check_key(key: &str) -> Result<(), CallToolError> {
    if (1..=MAX_KEY_CHARS).contains(&key.trim().chars().count()) {
        return Ok(());
    }
    Err(CallToolError::invalid_arguments(
        "request_key",
        Some(format!("request_key has 1 to {MAX_KEY_CHARS} characters")),
    ))
}

fn refused(reason: &str) -> Refused {
    Refused::Request(reason.to_string())
}

/// The run the dry run `args` asks about, for a daemon.
fn wanted(handler: &TumultHandler, args: &DryRunTool) -> Result<Wanted, Refused> {
    if args.slo_paths.is_some() {
        return Err(refused(
            "slo_paths is for a check without a daemon: this daemon has its own SLOs",
        ));
    }
    let Some(environment) = args.environment.clone() else {
        return Err(refused(
            "environment is needed: the daemon says the risk tier and the approver for it",
        ));
    };
    let definition = definition(
        handler,
        args.experiment_path.as_deref(),
        args.registry_id.as_deref(),
    )?;
    Ok(Wanted {
        definition,
        environment,
        target: args.target.clone(),
        vars: args.vars.clone(),
    })
}

/// The file of the workspace that a call names `path`. The refusal names no
/// folder of the host.
fn in_workspace(handler: &TumultHandler, path: &str) -> Result<String, Refused> {
    handler.resolve_path(path).map_err(|error| {
        tracing::info!(
            name: "mcp.request.path_refused",
            target: tumult_otel::logging::SERVICE_ONLY,
            { reason = %error },
            "a call names a file outside the workspace, or one that is not there"
        );
        Refused::Request(format!("{path} is not a file of the workspace"))
    })
}

/// The definition a call names: a file of the workspace, or one the daemon
/// has.
fn definition(
    handler: &TumultHandler,
    path: Option<&str>,
    registry_id: Option<&str>,
) -> Result<Definition, Refused> {
    match (path, registry_id) {
        (Some(path), None) => {
            let resolved = in_workspace(handler, path)?;
            tools::read_definition(&resolved, path)
                .map(Definition::File)
                .map_err(|e| Refused::Request(e.to_string()))
        }
        (None, Some(id)) => Ok(Definition::Registered(id.to_string())),
        _ => Err(refused("name one of experiment_path and registry_id")),
    }
}

/// The dry run `args` on this machine: what it says, or why the plan may
/// not run here.
fn check_here(
    handler: &TumultHandler,
    args: &DryRunTool,
) -> Result<Result<String, String>, Refused> {
    let Some(path) = args.experiment_path.as_deref() else {
        return Err(refused(
            "experiment_path is needed: this server has no daemon that has a registry_id",
        ));
    };
    // Nothing here judges these, so an answer would seem to hold for them.
    for (name, given) in [
        ("registry_id", args.registry_id.is_some()),
        ("environment", args.environment.is_some()),
        ("target", args.target.is_some()),
    ] {
        if given {
            return Err(refused(&format!(
                "{name} is for a daemon, and this server has none: leave it out to check the \
                 file alone, or set TUMULT_DAEMON_URL"
            )));
        }
    }
    let path = in_workspace(handler, path)?;
    let slo_paths = args
        .slo_paths
        .iter()
        .flatten()
        .map(|path| in_workspace(handler, path))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(
        tools::dry_run(&path, &args.vars, &slo_paths, &handler.tool_policy()).map_err(
            |e| match e {
                crate::error::ToolError::Validation(said) => said,
                other => other.to_string(),
            },
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tool that waits for the daemon holds no place of the tools that
    /// work in this process, and every other tool takes one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn requests_and_facts_take_no_place_of_the_other_tools() {
        use crate::handler::test_support::stub_runtime;
        let handler =
            TumultHandler::with_auth(std::env::temp_dir(), crate::handler::McpAuth::none());
        let places = u32::try_from(crate::handler::MAX_CONCURRENT_TOOL_CALLS).unwrap();
        let _all = handler.semaphore.acquire_many(places).await.unwrap();
        for (tool, answers) in [
            ("tumult_dry_run", true),
            ("tumult_risks", true),
            ("tumult_whoami", false),
        ] {
            // An argument no tool takes: the call ends at once, once it may go.
            let mut params = CallToolRequestParams::new(tool);
            let wrong = serde_json::json!({ "no_tool_takes_this": true });
            params.arguments = wrong.as_object().cloned();
            let call = handler.handle_call_tool_request(params, stub_runtime());
            let done = tokio::time::timeout(std::time::Duration::from_millis(500), call).await;
            assert_eq!(done.is_ok(), answers, "{tool}");
        }
    }

    #[test]
    fn a_request_key_names_something_and_is_not_too_long() {
        for key in ["a", &"k".repeat(MAX_KEY_CHARS)] {
            assert!(check_key(key).is_ok(), "{key}");
        }
        for key in ["", "  ", &"k".repeat(MAX_KEY_CHARS + 1)] {
            assert!(check_key(key).is_err(), "{key:?}");
        }
    }
}
