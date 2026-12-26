//! What came of each draft: its candidate, its runs, the risks they left
//! open and the re-test. So "did we test this, and what came of it?" has one
//! answer, from either end.
//!
//! `GET /api/backlog` (Viewer) lists the drafts of the environments the
//! caller sees, the newest first. A draft, a candidate, a run or a risk picks
//! the rows it belongs to. Nothing is stored for it: a draft names its
//! candidate and its definition, a run its definition, and a risk the runs it
//! rests on. The page of a draft, a run and a list of candidates read the
//! same rows.

use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::{run_state, Reader, StoredDraft};
use tumult_risk::Risk;

use crate::auth::Principal;
use crate::error::{bad_request, ApiError};
use crate::sql_util::{bound_rows, with_reader};
use crate::ApiState;

/// The rows of a page when a caller names no number, and at most.
const ROWS: usize = 20;
const MOST_ROWS: usize = 100;

/// The longest id or name that picks a row.
const MAX_NAME_CHARS: usize = 200;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BacklogQuery {
    env: Option<String>,
    limit: Option<usize>,
    /// The system a draft is for.
    target: Option<String>,
    draft: Option<String>,
    candidate: Option<String>,
    /// A run, by its own id or by that of its evidence.
    run: Option<String>,
    risk: Option<String>,
}

/// One draft with all its versions, one or more.
struct Drafted(Vec<StoredDraft>);

impl Drafted {
    /// The version that was asked for last: what the draft is now.
    fn now(&self) -> &StoredDraft {
        tumult_lake::asked_last(&self.0).unwrap_or(&self.0[0])
    }
}

/// One run of a version of a draft.
#[derive(Debug, Clone)]
pub(crate) struct RunOfADraft {
    id: String,
    version: i64,
    state: String,
    /// Whether a guard ended it. The state of such a run is `aborted`, as that
    /// of a run that a person stopped, and its evidence says `halted`.
    halted: bool,
    experiment_id: Option<String>,
    queued_at_ns: i64,
    ended_at_ns: Option<i64>,
}

impl RunOfADraft {
    /// Whether the run held, or `None` while it goes on and when it proves
    /// nothing.
    fn held(&self) -> Option<bool> {
        // The target did not stay healthy, or was not back in time.
        if self.halted {
            return Some(false);
        }
        match self.state.as_str() {
            run_state::PASSED => Some(true),
            run_state::DEVIATED | run_state::FAILED => Some(false),
            _ => None,
        }
    }
}

/// `GET /api/backlog`: see the module docs.
pub(crate) async fn backlog(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<BacklogQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = query.limit.unwrap_or(ROWS);
    if !(1..=MOST_ROWS).contains(&limit) {
        return Err(bad_request(format!("limit is 1 to {MOST_ROWS}")));
    }
    let names = [
        &query.target,
        &query.draft,
        &query.candidate,
        &query.run,
        &query.risk,
    ];
    if names
        .into_iter()
        .flatten()
        .any(|name| name.chars().count() > MAX_NAME_CHARS)
    {
        return Err(bad_request("a name is too long"));
    }
    let envs = crate::handlers::risks::envs_for(&principal, query.env.clone())?;
    let mut found = drafts_with_runs(&state, envs).await?;
    found.retain(|(drafted, runs)| picked(&query, drafted, runs));
    let risks = open_risks(&state, &principal, &found).await?;
    let mut rows: Vec<Value> = found
        .iter()
        .map(|(drafted, runs)| row_of(drafted, runs, &risks))
        .collect();
    if let Some(risk) = &query.risk {
        rows.retain(|row| {
            row["came_of_it"]["risks"]
                .as_array()
                .is_some_and(|risks| risks.iter().any(|one| one["id"] == json!(risk)))
        });
    }
    let total = rows.len();
    rows.truncate(limit);
    Ok(Json(json!({ "total": total, "drafts": rows })))
}

/// Whether `query` asks for the draft `drafted` with its `runs`.
fn picked(query: &BacklogQuery, drafted: &Drafted, runs: &[RunOfADraft]) -> bool {
    let now = drafted.now();
    let is = |asked: &Option<String>, value: &str| asked.as_deref().is_none_or(|a| a == value);
    let of_the_run = query.run.as_deref().is_none_or(|asked| {
        runs.iter()
            .any(|run| run.id == asked || run.experiment_id.as_deref() == Some(asked))
    });
    is(&query.draft, &now.id)
        && is(&query.candidate, &now.candidate)
        && query
            .target
            .as_deref()
            .is_none_or(|asked| target_of(now).as_deref() == Some(asked))
        && of_the_run
}

/// The system the draft is for.
fn target_of(draft: &StoredDraft) -> Option<String> {
    let experiment = tumult_core::engine::parse_experiment(&draft.definition_toon).ok()?;
    Some(experiment.target?.system)
}

/// The drafts of the environments `envs`, which the caller sees, the newest
/// first, each with its runs, the oldest first.
async fn drafts_with_runs(
    state: &ApiState,
    envs: Vec<String>,
) -> Result<Vec<(Drafted, Vec<RunOfADraft>)>, ApiError> {
    with_reader(&state.db_path, move |reader| {
        let mut drafts: Vec<Drafted> = Vec::new();
        for version in reader.drafts_in(&envs).map_err(|e| e.to_string())? {
            match drafts.iter_mut().find(|d| d.0[0].id == version.id) {
                Some(drafted) => drafted.0.push(version),
                None => drafts.push(Drafted(vec![version])),
            }
        }
        let runs = runs_of(reader)?;
        Ok(drafts
            .into_iter()
            .map(|drafted| {
                let runs = runs_among(&runs, &drafted.0);
                (drafted, runs)
            })
            .collect())
    })
    .await
}

/// The runs of `versions` in `runs`, the oldest first: those of their text in
/// the environment of the draft. A run elsewhere says nothing of it, and who
/// sees the draft may not see that run.
fn runs_among(runs: &RunsByText, versions: &[StoredDraft]) -> Vec<RunOfADraft> {
    let mut found: Vec<RunOfADraft> = versions
        .iter()
        .flat_map(|version| {
            let there = (version.content_hash.clone(), version.environment.clone());
            let of_it = runs.get(&there).into_iter().flatten();
            of_it.map(|run| RunOfADraft {
                version: version.version,
                ..run.clone()
            })
        })
        .collect();
    found.sort_by(|a, b| (a.queued_at_ns, &a.id).cmp(&(b.queued_at_ns, &b.id)));
    found
}

/// Runs by the hash of their text and the environment they ran in.
type RunsByText = BTreeMap<(String, String), Vec<RunOfADraft>>;

/// Every run of the text of a draft in every environment. Nothing leaves this
/// module but by [`runs_among`].
fn runs_of(reader: &Reader) -> Result<RunsByText, String> {
    let mut runs = RunsByText::new();
    for row in reader
        .query_json_rows(&runs_sql())
        .map_err(|e| e.to_string())?
    {
        let text = |key: &str| row[key].as_str().map(str::to_string);
        let run = RunOfADraft {
            id: text("id").unwrap_or_default(),
            version: 0,
            state: text("state").unwrap_or_default(),
            halted: text("evidence").is_some_and(|status| status.eq_ignore_ascii_case("halted")),
            experiment_id: text("experiment_id"),
            queued_at_ns: row["queued_at_ns"].as_i64().unwrap_or_default(),
            ended_at_ns: row["ended_at_ns"].as_i64(),
        };
        // A run that names no environment is in that of no draft.
        if let (Some(hash), Some(environment)) = (text("content_hash"), text("environment")) {
            runs.entry((hash, environment)).or_default().push(run);
        }
    }
    Ok(runs)
}

/// The runs of the text of a draft, each with its environment: of the draft
/// itself, and of a file that someone registered with the same text.
fn runs_sql() -> String {
    format!(
        "SELECT r.id, g.content_hash, {} AS environment, r.state, r.experiment_id, \
             (SELECT any_value(x.status) FROM experiments x \
                 WHERE x.experiment_id = r.experiment_id) AS evidence, \
             r.queued_at_ns, r.ended_at_ns \
         FROM runs r INNER JOIN run_registry g ON g.id = r.registry_id {} \
         WHERE EXISTS (SELECT 1 FROM experiment_drafts d \
             INNER JOIN run_registry t ON t.id = d.registry_id \
             WHERE t.content_hash = g.content_hash)",
        tumult_lake::run_environment_sql("r", "e"),
        crate::auth::scopes::run_telemetry_join()
    )
}

/// The open risks `principal` sees, when a run of `found` could be behind
/// one: the scan reads the whole lake.
async fn open_risks(
    state: &ApiState,
    principal: &Principal,
    found: &[(Drafted, Vec<RunOfADraft>)],
) -> Result<Vec<Risk>, ApiError> {
    let ran = |runs: &[RunOfADraft]| runs.iter().any(|run| run.experiment_id.is_some());
    if !found.iter().any(|(_, runs)| ran(runs)) {
        return Ok(Vec::new());
    }
    let (_, report) = crate::handlers::risks::scan_for(state, principal, None).await?;
    Ok(report.risks)
}

/// A draft and what came of it.
fn row_of(drafted: &Drafted, runs: &[RunOfADraft], risks: &[Risk]) -> Value {
    let now = drafted.now();
    json!({
        "draft": now.id,
        "version": now.version,
        "name": now.name,
        "kind": now.kind,
        "environment": now.environment,
        "target": target_of(now),
        "candidate": now.candidate,
        "drafted_by": now.drafted_by,
        "drafted_at_ns": now.drafted_at_ns,
        "came_of_it": came_of(runs, risks),
    })
}

/// The runs, the open risks that rest on them, the re-test of the last one
/// that failed, and all of it in a sentence.
fn came_of(runs: &[RunOfADraft], risks: &[Risk]) -> Value {
    let evidence: Vec<&str> = runs
        .iter()
        .filter_map(|run| run.experiment_id.as_deref())
        .collect();
    let open: Vec<Value> = risks
        .iter()
        .filter(|risk| {
            risk.evidence
                .iter()
                .any(|row| evidence.contains(&row.as_str()))
        })
        .map(|risk| {
            json!({
                "id": risk.id,
                "rule": risk.rule,
                "severity": risk.severity,
                "title": risk.title,
            })
        })
        .collect();
    let rows: Vec<Value> = runs
        .iter()
        .map(|run| {
            json!({
                "run_id": run.id,
                "version": run.version,
                "state": run.state,
                "experiment_id": run.experiment_id,
                "queued_at_ns": run.queued_at_ns,
                "ended_at_ns": run.ended_at_ns,
            })
        })
        .collect();
    json!({
        "runs": rows,
        "risks": open,
        "retest": retest_of(runs),
        "says": in_a_sentence(runs),
    })
}

/// The last run that broke something, and the first run after it that came
/// to a verdict; `null` when none broke anything.
fn retest_of(runs: &[RunOfADraft]) -> Value {
    let Some(at) = runs.iter().rposition(|run| run.held() == Some(false)) else {
        return Value::Null;
    };
    let after = runs[at + 1..].iter().find(|run| run.held().is_some());
    json!({
        "of_run": runs[at].id,
        "state": if after.is_some() { "held" } else { "due" },
        "by_run": after.map(|run| &run.id),
    })
}

fn in_a_sentence(runs: &[RunOfADraft]) -> String {
    let Some(last) = runs.last() else {
        return "No run was asked for yet, so it is not tested.".to_string();
    };
    let Some(judged) = runs.iter().rev().find(|run| run.held().is_some()) else {
        return format!(
            "It is not tested: its last run is {}, and no run came to a verdict.",
            last.state
        );
    };
    // A failed run is one whose own steps did not work: it broke nothing.
    let shows_nothing = |run: &RunOfADraft| run.state == "failed";
    let broke_before = runs
        .iter()
        .any(|run| run.held() == Some(false) && !shows_nothing(run));
    match judged.held() {
        Some(true) if broke_before => {
            format!("It broke before, and held again in the run {}.", judged.id)
        }
        Some(true) => format!("Tested: it held in the run {}.", judged.id),
        _ if shows_nothing(judged) => format!(
            "The run {} shows nothing: a step of it did not do what the plan says. Look at the \
             step on the page of the run, then run it again.",
            judged.id
        ),
        _ => format!(
            "Tested: it broke in the run {}, which ended {}. No run since shows a fix.",
            judged.id,
            if judged.halted {
                "halted"
            } else {
                &judged.state
            }
        ),
    }
}

/// What came of the draft with the versions `versions`, for its page.
pub(crate) async fn of_the_draft(
    state: &ApiState,
    principal: &Principal,
    versions: &[StoredDraft],
) -> Result<Value, ApiError> {
    let runs = with_reader(&state.db_path, runs_of).await?;
    let found = [(Drafted(versions.to_vec()), runs_among(&runs, versions))];
    let risks = open_risks(state, principal, &found).await?;
    Ok(came_of(&found[0].1, &risks))
}

/// The draft, and its version, that a run of the definition `registry_id`
/// is of; `null` when it is of none that `principal` sees. Users can have a
/// draft each with one text: it is that of `requester`, who asked for the run,
/// else the oldest.
pub(crate) fn draft_of_a_run(
    reader: &Reader,
    principal: &Principal,
    registry_id: &str,
    requester: Option<&str>,
) -> Result<Value, String> {
    let drafts = reader
        .drafts_of_definition(registry_id)
        .map_err(|e| e.to_string())?;
    // The first of the smallest: the drafts come the oldest first.
    let seen = drafts
        .iter()
        .filter(|draft| principal.env_allowed(&draft.environment))
        .min_by_key(|draft| Some(draft.drafted_by.as_str()) != requester);
    Ok(seen.map_or(
        Value::Null,
        |draft| json!({ "id": draft.id, "version": draft.version }),
    ))
}

/// [`draft_of_a_run`] for the run whose evidence is `experiment_id`.
pub(crate) fn draft_of_evidence(
    reader: &Reader,
    principal: &Principal,
    experiment_id: &str,
) -> Result<Value, String> {
    let rows = bound_rows(reader, &run_sql(experiment_id))?;
    let named = |key: &str| rows.first().and_then(|row| row[key].as_str());
    let (Some(run), Some(registry_id)) = (named("id"), named("registry_id")) else {
        return Ok(Value::Null);
    };
    let people = reader.run_people(run).map_err(|e| e.to_string())?;
    draft_of_a_run(
        reader,
        principal,
        registry_id,
        people.requested_by.as_deref(),
    )
}

/// The run whose evidence is `experiment_id`, with its definition.
fn run_sql(experiment_id: &str) -> Bound {
    let mut binds = Binds::new();
    let sql = format!(
        "SELECT r.id, r.registry_id FROM runs r WHERE r.experiment_id = {} LIMIT 1",
        binds.text(experiment_id)
    );
    Bound { sql, binds }
}

/// The drafts made of each candidate in the environments `envs`, by the
/// id of the candidate, the newest first, each with what came of it.
pub(crate) async fn by_candidate(
    state: &ApiState,
    envs: Vec<String>,
) -> Result<BTreeMap<String, Vec<Value>>, ApiError> {
    let mut drafts: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for (drafted, runs) in drafts_with_runs(state, envs).await? {
        let now = drafted.now();
        drafts
            .entry(now.candidate.clone())
            .or_default()
            .push(json!({ "id": now.id, "says": in_a_sentence(&runs) }));
    }
    Ok(drafts)
}

/// The statements of the backlog, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![runs_sql(), run_sql("run-1"),]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `r0`, `r1` and so on that are in `states`.
    fn runs(states: &[&str]) -> Vec<RunOfADraft> {
        (0..)
            .zip(states)
            .map(|(n, state)| RunOfADraft {
                id: format!("r{n}"),
                version: 1,
                state: (*state).to_string(),
                halted: *state == "halted",
                experiment_id: Some(format!("e{n}")),
                queued_at_ns: n,
                ended_at_ns: Some(n + 1),
            })
            .collect()
    }

    #[test]
    fn a_sentence_says_if_it_was_tested_and_what_came_of_it() {
        for (states, said) in [
            (&[][..], "No run was asked for yet, so it is not tested."),
            (
                &["pending_approval"],
                "It is not tested: its last run is pending_approval, and no run came to a verdict.",
            ),
            (
                &["aborted", "rejected"],
                "It is not tested: its last run is rejected, and no run came to a verdict.",
            ),
            (&["passed"], "Tested: it held in the run r0."),
            (&["passed", "running"], "Tested: it held in the run r0."),
            (
                &["deviated"],
                "Tested: it broke in the run r0, which ended deviated. No run since shows a fix.",
            ),
            (
                &["passed", "failed", "aborted"],
                "The run r1 shows nothing: a step of it did not do what the plan says. Look at the \
                 step on the page of the run, then run it again.",
            ),
            (
                &["passed", "halted"],
                "Tested: it broke in the run r1, which ended halted. No run since shows a fix.",
            ),
            (
                &["deviated", "passed"],
                "It broke before, and held again in the run r1.",
            ),
            (
                &["failed", "passed"],
                "Tested: it held in the run r1.",
            ),
        ] {
            assert_eq!(in_a_sentence(&runs(states)), said, "{states:?}");
        }
    }

    #[test]
    fn a_retest_is_the_first_verdict_after_the_last_run_that_broke_something() {
        for (states, expected) in [
            (&[][..], Value::Null),
            (&["passed", "aborted"], Value::Null),
            (
                &["failed"],
                json!({"of_run": "r0", "state": "due", "by_run": null}),
            ),
            (
                &["failed", "running", "aborted"],
                json!({"of_run": "r0", "state": "due", "by_run": null}),
            ),
            (
                &["failed", "aborted", "passed", "passed"],
                json!({"of_run": "r0", "state": "held", "by_run": "r2"}),
            ),
            (
                &["failed", "passed", "deviated"],
                json!({"of_run": "r2", "state": "due", "by_run": null}),
            ),
        ] {
            assert_eq!(retest_of(&runs(states)), expected, "{states:?}");
        }
    }
}
