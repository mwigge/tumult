//! The facts Tumult holds, read for an agent.
//!
//! One source answers every tool and resource of this module, the reads of
//! [`tumult_api::mcp_reads`]:
//!
//! - With `TUMULT_DAEMON_URL`, the daemon answers, asked with the token of
//!   the caller. The daemon keeps the answer to the role and the
//!   environments of that user.
//! - Without it, the local lake answers, through the same handlers in this
//!   process.
//!
//! A caller also asks the daemon for a run ([`requests`]) or for a draft of
//! an experiment ([`drafts`]): no other thing is written, each with the token
//! of the caller, and never without a daemon.
//!
//! What comes back is text from journals, telemetry and the tools Tumult
//! reads. It is cleaned here, in one place, before anything reads it (see [`clean`]), and no answer
//! leaves over [`answer::MAX_ANSWER_BYTES`]. Every read of one call ends
//! by one deadline, [`CALL_TIME`] after the call came.

pub(crate) mod answer;
mod backlog;
mod catalog;
mod clean;
mod drafts;
mod due;
mod evidence;
mod gamedays;
pub(crate) mod places;
mod requests;
mod risks;
mod runs;
mod source;
mod starmap;
mod texts;

pub(crate) use answer::{from_the_definition, Answer};
pub(crate) use backlog::{backlog, Tested};
pub(crate) use catalog::{fault_catalog, faults_of, tool_policy};
pub(crate) use clean::clean_text;
pub(crate) use drafts::{draft, run_of, stored_draft, suggestions, DraftedRun, OfADraft};
pub(crate) use due::{dr_due, due};
pub(crate) use evidence::{evidence, Asked};
pub(crate) use gamedays::{gameday_board, gameday_scoreboard};
pub(crate) use requests::{dry_run, run_status, submit, Definition, Seen, Wanted};
pub(crate) use risks::{risk, risks};
pub(crate) use runs::{compare, latest_runs, run_findings, LatestRuns};
pub(crate) use source::{Facts, Refused, Source, CALL_TIME};
pub(crate) use starmap::star_node;
pub(crate) use texts::{dr_test, evidence_text, gameday};

use serde_json::{json, Value};

/// The answer of a check on this machine, with the lines `said` when the
/// plan may run here, else why it may not.
///
/// `warnings` is what a daemon would refuse the run for. A run on this
/// machine is one of the person who started the server, as `tumult run` is,
/// so here it stops nothing.
pub(crate) fn checked_here(said: Result<crate::tools::LookedAt, String>) -> Answer {
    let (plan, lacks, refusals) = match said {
        Ok(looked) => (looked.plan, looked.lacks, Vec::new()),
        Err(reason) => (
            String::new(),
            Vec::new(),
            reason.lines().map(clean_text).collect(),
        ),
    };
    let warnings: Vec<Value> = lacks
        .iter()
        .map(|lack| json!({ "rule": lack.rule, "reason": clean_text(&lack.reason) }))
        .collect();
    let plan: Vec<String> = plan.lines().map(clean_text).collect();
    Answer::new(json!({
        "allowed": refusals.is_empty(),
        "refusals": refusals,
        "warnings": warnings,
        "judged_by": "this machine, as tumult run --dry-run: this server has no daemon",
        "plan": plan,
    }))
}

/// The field `key` of `row`, or `null`.
fn field(row: &Value, key: &str) -> Value {
    row.get(key).cloned().unwrap_or(Value::Null)
}

/// An object with the fields `keys` of `row`, each `null` when it has none.
fn fields(row: &Value, keys: &[&str]) -> Value {
    keys.iter()
        .map(|key| ((*key).to_string(), field(row, key)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// The rows of the list `key` of `body`.
fn rows<'a>(body: &'a Value, key: &str) -> &'a [Value] {
    body.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The text `key` of `row`.
fn text<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    row.get(key).and_then(Value::as_str)
}
