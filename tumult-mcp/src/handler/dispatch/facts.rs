//! Dispatch bodies for the tools that answer from the facts of Tumult.

use rmcp::model::CallToolRequestParams;

use crate::error::ToolError;
use crate::facts::{self, Answer, Asked, Facts, LatestRuns, Refused};
use crate::handler::schema::{CompareRunsTool, DueTool, EvidenceTool, RisksTool, RunFindingsTool};
use crate::handler::CallToolError;

use super::{parse_args, Dispatched, ToolOutput};

/// How many risks `tumult_risks` gives when a call names no number, and at
/// most.
const RISKS: u64 = 20;
const MOST_RISKS: u64 = 100;

/// The facts the caller may read, or why it gets none.
type Allowed<'a> = Result<Facts<'a>, Refused>;

/// `answer` as the result of a tool.
fn output(answer: Result<Answer, Refused>) -> Result<ToolOutput, ToolError> {
    let (report, links) = answer?.into_report();
    Ok(ToolOutput::from(report).with_links(links))
}

/// Dispatch `tumult_risks`: `GET /api/risks` as it is, the first `limit`.
pub(super) async fn risks(params: &CallToolRequestParams, facts: Allowed<'_>) -> Dispatched {
    let args: RisksTool = parse_args(params)?;
    let limit = args.limit.unwrap_or(RISKS);
    if !(1..=MOST_RISKS).contains(&limit) {
        return Err(CallToolError::invalid_arguments(
            "limit",
            Some(format!("limit is 1 to {MOST_RISKS}")),
        ));
    }
    let limit = usize::try_from(limit)
        .map_err(|e| CallToolError::invalid_arguments("limit", Some(e.to_string())))?;
    Ok(output(match facts {
        Ok(facts) => facts::risks(&facts, args.environment.as_deref(), limit).await,
        Err(refused) => Err(refused),
    }))
}

/// Dispatch `tumult_due`: what is due now.
pub(super) async fn due(params: &CallToolRequestParams, facts: Allowed<'_>) -> Dispatched {
    let args: DueTool = parse_args(params)?;
    Ok(output(match facts {
        Ok(facts) => facts::due(&facts, args.environment.as_deref()).await,
        Err(refused) => Err(refused),
    }))
}

/// Dispatch `tumult_run_findings`: one run, or the latest ones.
pub(super) async fn run_findings(params: &CallToolRequestParams, facts: Allowed<'_>) -> Dispatched {
    let args: RunFindingsTool = parse_args(params)?;
    let asked = LatestRuns {
        outcome: args.outcome.as_deref(),
        target: args.target.as_deref(),
        environment: args.environment.as_deref(),
    };
    let Some(id) = &args.run_id else {
        return Ok(output(match facts {
            Ok(facts) => facts::latest_runs(&facts, &asked).await,
            Err(refused) => Err(refused),
        }));
    };
    if [asked.outcome, asked.target, asked.environment]
        .iter()
        .any(Option::is_some)
    {
        return Err(CallToolError::invalid_arguments(
            "run_id",
            Some("run_id names one run; outcome, target and environment filter the list".into()),
        ));
    }
    Ok(output(match facts {
        Ok(facts) => facts::run_findings(&facts, id).await,
        Err(refused) => Err(refused),
    }))
}

/// Dispatch `tumult_compare_runs`: what changed between two runs.
pub(super) async fn compare_runs(params: &CallToolRequestParams, facts: Allowed<'_>) -> Dispatched {
    let args: CompareRunsTool = parse_args(params)?;
    Ok(output(match facts {
        Ok(facts) => facts::compare(&facts, &args.before, &args.after).await,
        Err(refused) => Err(refused),
    }))
}

/// Dispatch `tumult_evidence`: the evidence for a DORA article.
pub(super) async fn evidence(params: &CallToolRequestParams, facts: Allowed<'_>) -> Dispatched {
    let args: EvidenceTool = parse_args(params)?;
    let asked = Asked {
        article: &args.article,
        lei: args.lei.as_deref(),
        function: args.function.as_deref(),
        environment: args.environment.as_deref(),
        year: args.year.as_deref(),
    };
    Ok(output(match facts {
        Ok(facts) => facts::evidence(&facts, &asked).await,
        Err(refused) => Err(refused),
    }))
}
