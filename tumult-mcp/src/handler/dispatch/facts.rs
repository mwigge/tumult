//! Dispatch bodies for the tools that answer from the facts of Tumult: each
//! call is a question, read from its arguments, and an answer.

use rmcp::model::CallToolRequestParams;

use crate::error::ToolError;
use crate::facts::{self, Answer, Asked, Facts, LatestRuns, Refused, Tested};
use crate::handler::schema::{
    BacklogTool, CompareRunsTool, DraftTextTool, DueTool, EvidenceTool, RisksTool, RunFindingsTool,
    SuggestExperimentsTool, TextKind,
};
use crate::handler::CallToolError;

use super::{parse_args, ToolOutput};

/// How many risks `tumult_risks` gives when a call names no number, and at
/// most.
const RISKS: u64 = 20;
const MOST_RISKS: u64 = 100;

/// The same for the candidates of `tumult_suggest_experiments`.
const CANDIDATES: u64 = 10;
const MOST_CANDIDATES: u64 = 50;

/// Whether `tool` answers from the facts.
pub(super) fn is_one(tool: &str) -> bool {
    matches!(
        tool,
        "tumult_risks"
            | "tumult_due"
            | "tumult_run_findings"
            | "tumult_compare_runs"
            | "tumult_evidence"
            | "tumult_suggest_experiments"
            | "tumult_backlog"
            | "tumult_draft_text"
    )
}

/// What a call asks, its arguments checked.
pub(super) enum Question {
    /// The first of the risks of an environment.
    Risks(Option<String>, usize),
    Due(DueTool),
    /// One run.
    Run(String),
    /// The latest runs.
    Runs(RunFindingsTool),
    Compare(CompareRunsTool),
    Evidence(EvidenceTool),
    /// The first of the candidates of an environment.
    Suggest(Option<String>, usize),
    Backlog(BacklogTool),
    Text(DraftTextTool),
}

impl Question {
    /// What the call `params` asks.
    ///
    /// # Errors
    ///
    /// Returns [`CallToolError`] for an argument the tool does not take.
    pub(super) fn of(params: &CallToolRequestParams) -> Result<Self, CallToolError> {
        match params.name.as_ref() {
            "tumult_risks" => {
                let args: RisksTool = parse_args(params)?;
                let limit = limit_of(args.limit, RISKS, MOST_RISKS)?;
                Ok(Self::Risks(args.environment, limit))
            }
            "tumult_due" => parse_args(params).map(Self::Due),
            "tumult_run_findings" => runs_asked(parse_args(params)?),
            "tumult_compare_runs" => parse_args(params).map(Self::Compare),
            "tumult_evidence" => parse_args(params).map(Self::Evidence),
            "tumult_suggest_experiments" => {
                let args: SuggestExperimentsTool = parse_args(params)?;
                let limit = limit_of(args.limit, CANDIDATES, MOST_CANDIDATES)?;
                Ok(Self::Suggest(args.environment, limit))
            }
            "tumult_backlog" => parse_args(params).map(Self::Backlog),
            "tumult_draft_text" => text_asked(parse_args(params)?).map(Self::Text),
            other => Err(CallToolError::unknown_tool(other)),
        }
    }

    /// The answer from `facts`.
    pub(super) async fn answer(&self, facts: &Facts<'_>) -> Result<Answer, Refused> {
        match self {
            Self::Risks(environment, limit) => {
                facts::risks(facts, environment.as_deref(), *limit).await
            }
            Self::Suggest(environment, limit) => {
                facts::suggestions(facts, environment.as_deref(), *limit).await
            }
            Self::Backlog(args) => {
                let asked = Tested {
                    environment: args.environment.as_deref(),
                    target: args.target.as_deref(),
                    draft: args.draft.as_deref(),
                    candidate: args.candidate.as_deref(),
                    run: args.run.as_deref(),
                    risk: args.risk.as_deref(),
                };
                facts::backlog(facts, &asked).await
            }
            Self::Text(args) => text_of(facts, args).await,
            Self::Due(args) => facts::due(facts, args.environment.as_deref()).await,
            Self::Run(id) => facts::run_findings(facts, id).await,
            Self::Runs(args) => {
                let asked = LatestRuns {
                    outcome: args.outcome.as_deref(),
                    target: args.target.as_deref(),
                    environment: args.environment.as_deref(),
                };
                facts::latest_runs(facts, &asked).await
            }
            Self::Compare(args) => facts::compare(facts, &args.before, &args.after).await,
            Self::Evidence(args) => {
                let asked = Asked {
                    article: &args.article,
                    lei: args.lei.as_deref(),
                    function: args.function.as_deref(),
                    environment: args.environment.as_deref(),
                    year: args.year.as_deref(),
                };
                facts::evidence(facts, &asked).await
            }
        }
    }
}

/// The number of rows a call asks for with `limit`: 1 to `most`, and
/// `default` when it names none.
fn limit_of(limit: Option<u64>, default: u64, most: u64) -> Result<usize, CallToolError> {
    let limit = limit.unwrap_or(default);
    if !(1..=most).contains(&limit) {
        return Err(CallToolError::invalid_arguments(format!(
            "limit is {limit}, and it must be from 1 to {most}"
        )));
    }
    usize::try_from(limit).map_err(|e| CallToolError::invalid_arguments(e.to_string()))
}

/// `args`, when it names what its kind needs and nothing of another kind.
fn text_asked(args: DraftTextTool) -> Result<DraftTextTool, CallToolError> {
    let given = [
        ("target", args.target.is_some()),
        ("environment", args.environment.is_some()),
        ("drafts", args.drafts.is_some()),
        ("article", args.article.is_some()),
        ("function", args.function.is_some()),
    ];
    let (needs, takes): (&'static str, &[&str]) = match args.kind {
        TextKind::DrTest => ("target", &["target", "environment"]),
        TextKind::Gameday => ("drafts", &["drafts"]),
        TextKind::Evidence => ("article", &["article", "environment", "function"]),
    };
    for (name, is_there) in given {
        if name == needs && !is_there {
            let said = format!(
                "a text of this kind needs the argument `{name}`. Give it and call the tool again"
            );
            return Err(CallToolError::invalid_arguments(said));
        }
        if is_there && !takes.contains(&name) {
            let said = format!(
                "a text of this kind does not take `{name}`. It takes: {}",
                takes.join(", ")
            );
            return Err(CallToolError::invalid_arguments(said));
        }
    }
    Ok(args)
}

/// The draft text that `args` asks for.
async fn text_of(facts: &Facts<'_>, args: &DraftTextTool) -> Result<Answer, Refused> {
    let environment = args.environment.as_deref();
    match args.kind {
        TextKind::DrTest => {
            let target = args.target.as_deref().unwrap_or_default();
            facts::dr_test(facts, target, environment).await
        }
        TextKind::Gameday => {
            facts::gameday(facts, args.drafts.as_deref().unwrap_or_default()).await
        }
        TextKind::Evidence => {
            let asked = Asked {
                article: args.article.as_deref().unwrap_or_default(),
                function: args.function.as_deref(),
                environment,
                ..Asked::default()
            };
            facts::evidence_text(facts, &asked).await
        }
    }
}

/// One run when `args` names one, else the latest.
fn runs_asked(args: RunFindingsTool) -> Result<Question, CallToolError> {
    let filters = [&args.outcome, &args.target, &args.environment];
    if args.run_id.is_some() && filters.iter().any(|filter| filter.is_some()) {
        return Err(CallToolError::invalid_arguments(
            "run_id names one run, and outcome, target and environment look for many. Give run_id \
             alone, or leave it out",
        ));
    }
    Ok(match args.run_id {
        Some(id) => Question::Run(id),
        None => Question::Runs(args),
    })
}

/// `answer` as the result of a tool.
pub(super) fn output(answer: Result<Answer, Refused>) -> Result<ToolOutput, ToolError> {
    let (report, links) = answer?.into_report();
    Ok(ToolOutput::from(report).with_links(links))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_takes_what_its_kind_needs_and_nothing_of_another_kind() {
        let asked = |arguments: serde_json::Value| {
            let args = serde_json::from_value(arguments).expect("the arguments of the tool");
            text_asked(args).map_err(|refused| refused.to_string())
        };
        for good in [
            serde_json::json!({"kind": "dr_test", "target": "db", "environment": "prod"}),
            serde_json::json!({"kind": "gameday", "drafts": ["draft-1"]}),
            serde_json::json!({"kind": "evidence", "article": "25", "function": "f"}),
        ] {
            assert!(asked(good.clone()).is_ok(), "{good}");
        }
        for (wrong, said) in [
            (
                serde_json::json!({"kind": "dr_test"}),
                "needs the argument `target`",
            ),
            (
                serde_json::json!({"kind": "gameday"}),
                "needs the argument `drafts`",
            ),
            (
                serde_json::json!({"kind": "evidence"}),
                "needs the argument `article`",
            ),
            (
                serde_json::json!({"kind": "gameday", "drafts": [], "environment": "x"}),
                "does not take `environment`. It takes: drafts",
            ),
            (
                serde_json::json!({"kind": "evidence", "article": "25", "target": "db"}),
                "does not take `target`. It takes: ",
            ),
        ] {
            let refused = asked(wrong.clone()).expect_err("refused");
            assert!(refused.contains(said), "{wrong}: {refused}");
        }
    }

    /// A tool that is taken for one of the facts would run without a place
    /// of the other tools, and nothing would bound how many run at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_the_tools_with_an_answer_of_the_facts_take_a_place_of_the_facts() {
        let handler = crate::handler::TumultHandler::with_auth(
            std::env::temp_dir(),
            crate::handler::McpAuth::none(),
        );
        let listed = handler
            .handle_list_tools_request(None, crate::handler::test_support::stub_runtime())
            .await
            .expect("the tools are listed")
            .tools;
        let mut of_the_facts: Vec<&str> = listed
            .iter()
            .map(|tool| tool.name.as_ref())
            .filter(|name| is_one(name))
            .collect();
        of_the_facts.sort_unstable();
        assert_eq!(
            of_the_facts,
            [
                "tumult_backlog",
                "tumult_compare_runs",
                "tumult_draft_text",
                "tumult_due",
                "tumult_evidence",
                "tumult_risks",
                "tumult_run_findings",
                "tumult_suggest_experiments"
            ]
        );
    }
}
