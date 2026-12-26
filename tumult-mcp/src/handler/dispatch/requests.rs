//! Dispatch bodies for the tools that ask the daemon for a run or a draft:
//! the draft, the dry run, the request, and where the run stands. A file of the workspace is
//! read here and goes to the daemon as text, with the token of the caller.
//! Without a daemon the dry run is the check of `tumult run --dry-run` on
//! this machine, and there is nothing to ask for a run.

use rmcp::model::CallToolRequestParams;

use crate::facts::{self, Answer, Definition, DraftedRun, Facts, Refused, Seen, Wanted};
use crate::handler::schema::{DraftExperimentTool, DryRunTool, RunStatusTool, SubmitRunTool};
use crate::handler::{CallToolError, TumultHandler};
use crate::tools;

use super::parse_args;

/// The longest name of a request, in characters.
const MAX_KEY_CHARS: usize = 128;

/// Whether `tool` asks the daemon for a run or a draft, or about one.
pub(super) fn is_one(tool: &str) -> bool {
    matches!(
        tool,
        "tumult_dry_run" | "tumult_submit_run" | "tumult_run_status" | "tumult_draft_experiment"
    )
}

/// What a call asks, its arguments checked.
pub(super) enum Request {
    DryRun(DryRunTool),
    Submit(SubmitRunTool),
    Status(String),
    Draft(DraftExperimentTool),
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
            "tumult_draft_experiment" => parse_args(params).map(Self::Draft),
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
                facts::dry_run(facts, &wanted(handler, facts, args).await?).await
            }
            Self::DryRun(args) => {
                tokio::task::block_in_place(|| check_here(handler, args)).map(facts::checked_here)
            }
            Self::Submit(args) => {
                let named = Named {
                    path: args.experiment_path.as_deref(),
                    registry_id: args.registry_id.as_deref(),
                    draft: args.draft.as_deref(),
                    version: args.version,
                };
                if named.draft.is_none() && args.environment.is_none() {
                    return Err(refused(NEEDS_AN_ENVIRONMENT));
                }
                let (definition, drafted) = named.definition(handler, facts).await?;
                let (draft, its_environment, its_target) = of_a_draft(drafted);
                let run = Wanted {
                    definition,
                    environment: args
                        .environment
                        .clone()
                        .or(its_environment)
                        .unwrap_or_default(),
                    target: args.target.clone().or(its_target),
                    vars: args.vars.clone(),
                    draft,
                };
                let seen = Seen {
                    execution_hash: args.execution_hash.clone(),
                    request_key: args.request_key.clone(),
                };
                facts::submit(facts, &run, &seen).await
            }
            Self::Status(id) => facts::run_status(facts, id).await,
            Self::Draft(args) => facts::draft(facts, &args.candidate, &args.values).await,
        }
    }
}

/// Refuse a name of a request that names nothing, or is too long.
fn check_key(key: &str) -> Result<(), CallToolError> {
    if (1..=MAX_KEY_CHARS).contains(&key.trim().chars().count()) {
        return Ok(());
    }
    Err(CallToolError::invalid_arguments(format!(
        "request_key has 1 to {MAX_KEY_CHARS} characters"
    )))
}

fn refused(reason: &str) -> Refused {
    Refused::Request(reason.to_string())
}

/// Why a run of a file or a registered definition is not judged without one.
const NEEDS_AN_ENVIRONMENT: &str =
    "environment is needed: the daemon says the risk tier and the approver for it. Only a draft \
     has one of its own";

/// The draft that `drafted` is, with the one environment it is for and its
/// target. The daemon refuses it for another environment.
fn of_a_draft(
    drafted: Option<DraftedRun>,
) -> (Option<facts::OfADraft>, Option<String>, Option<String>) {
    drafted.map_or((None, None, None), |run| {
        (Some(run.draft), Some(run.environment), run.target)
    })
}

/// The run the dry run `args` asks about, for a daemon.
async fn wanted(
    handler: &TumultHandler,
    facts: &Facts<'_>,
    args: &DryRunTool,
) -> Result<Wanted, Refused> {
    if args.slo_paths.is_some() {
        return Err(refused(
            "slo_paths is for a check without a daemon: this daemon has its own SLOs",
        ));
    }
    let named = Named {
        path: args.experiment_path.as_deref(),
        registry_id: args.registry_id.as_deref(),
        draft: args.draft.as_deref(),
        version: args.version,
    };
    if named.draft.is_none() && args.environment.is_none() {
        return Err(refused(NEEDS_AN_ENVIRONMENT));
    }
    let (definition, drafted) = named.definition(handler, facts).await?;
    // A draft is for one environment and one target.
    let (draft, its_environment, its_target) = of_a_draft(drafted);
    Ok(Wanted {
        definition,
        environment: args
            .environment
            .clone()
            .or(its_environment)
            .unwrap_or_default(),
        target: args.target.clone().or(its_target),
        vars: args.vars.clone(),
        draft,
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

/// What a call names of an experiment.
struct Named<'a> {
    path: Option<&'a str>,
    registry_id: Option<&'a str>,
    draft: Option<&'a str>,
    version: Option<i64>,
}

impl Named<'_> {
    /// The definition: a file of the workspace, one the daemon has, or a
    /// version of a draft, with what that runs as.
    async fn definition(
        &self,
        handler: &TumultHandler,
        facts: &Facts<'_>,
    ) -> Result<(Definition, Option<DraftedRun>), Refused> {
        if self.version.is_some() && self.draft.is_none() {
            return Err(refused("version is of a draft: name the draft too"));
        }
        match (self.path, self.registry_id, self.draft) {
            (Some(path), None, None) => {
                let resolved = in_workspace(handler, path)?;
                tools::read_definition(&resolved, path)
                    .map(|toon| (Definition::File(toon), None))
                    .map_err(|e| Refused::Request(e.to_string()))
            }
            (None, Some(id), None) => Ok((Definition::Registered(id.to_string()), None)),
            (None, None, Some(id)) => {
                let run = facts::run_of(facts, id, self.version).await?;
                let definition = Definition::Registered(run.registry_id.clone());
                Ok((definition, Some(run)))
            }
            _ => Err(refused(
                "name one of experiment_path, registry_id and draft",
            )),
        }
    }
}

/// The dry run `args` on this machine: what it says, or why the plan may
/// not run here.
fn check_here(
    handler: &TumultHandler,
    args: &DryRunTool,
) -> Result<Result<tools::LookedAt, String>, Refused> {
    let Some(path) = args.experiment_path.as_deref() else {
        return Err(refused(
            "experiment_path is needed: this server has no daemon that has a registry_id or a \
             draft",
        ));
    };
    // Nothing here judges these, so an answer would seem to hold for them.
    for (name, given) in [
        ("registry_id", args.registry_id.is_some()),
        ("draft", args.draft.is_some()),
        ("version", args.version.is_some()),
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
