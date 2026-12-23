//! A run a caller asks the daemon for: what the daemon says to it before it
//! starts, the request, and where it stands.
//!
//! The daemon judges, with the token of the caller. Nothing here approves,
//! rejects or stops a run, or breaks the glass.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::answer::{Answer, Empty};
use super::places::Place;
use super::{field, fields, text, Facts, Refused};

/// The definition a caller asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Definition {
    /// The text of a file of the workspace.
    File(String),
    /// One the daemon has, by its registry id.
    Registered(String),
}

/// The run a caller asks for, or asks about.
#[derive(Debug, Clone)]
pub(crate) struct Wanted {
    pub(crate) definition: Definition,
    pub(crate) environment: String,
    pub(crate) target: Option<String>,
    pub(crate) vars: BTreeMap<String, String>,
}

/// What a request for a run names beside the run.
#[derive(Debug, Clone)]
pub(crate) struct Seen {
    /// The plan the caller read, as the dry run named it.
    pub(crate) execution_hash: String,
    /// The name of the request: the same one asks once.
    pub(crate) request_key: String,
}

impl Wanted {
    /// The body of a question about the run of the definition `registry_id`.
    fn body(&self, registry_id: &str) -> Value {
        json!({
            "registry_id": registry_id,
            "vars": self.vars,
            "env": self.environment,
            "target": self.target,
        })
    }
}

/// The definition of `wanted` on the daemon, or what the daemon says when
/// it does not take the file.
async fn registered(facts: &Facts<'_>, wanted: &Wanted) -> Result<Result<String, Value>, Refused> {
    let toon = match &wanted.definition {
        Definition::Registered(id) => return Ok(Ok(id.clone())),
        Definition::File(toon) => toon,
    };
    let body = json!({ "toon": toon, "vars": wanted.vars });
    let said = facts.post(&["runs", "validate"], &body).await?;
    Ok(match text(&said, "registry_id") {
        Some(id) => Ok(id.to_string()),
        None => Err(said),
    })
}

/// What the daemon says to the run `wanted`, with nothing started.
///
/// # Errors
///
/// Returns [`Refused`] when the daemon gives no answer. A plan it would not
/// run is an answer.
pub(crate) async fn dry_run(facts: &Facts<'_>, wanted: &Wanted) -> Result<Answer, Refused> {
    let id = match registered(facts, wanted).await? {
        Ok(id) => id,
        Err(said) => return Ok(not_taken(&said)),
    };
    let said = facts.post(&["runs", "dry-run"], &wanted.body(&id)).await?;
    if said["valid"] == false {
        return Ok(not_taken(&said));
    }
    let mut told = fields(
        &said,
        &[
            "allowed",
            "refusals",
            "tier",
            "needs_approval",
            "approver_role",
            "tools",
            "registry_id",
            "execution_hash",
        ],
    );
    told["cannot_approve"] = field(&said["execution_context"], "cannot_approve");
    told["plan"] = fields(
        &said["plan"],
        &[
            "title",
            "description",
            "hypothesis",
            "method",
            "rollbacks",
            "guards",
            "scope",
        ],
    );
    Ok(with_refusals(told))
}

/// The answer for a definition the daemon does not take.
fn not_taken(said: &Value) -> Answer {
    let refusals = match said["refusals"].as_array() {
        Some(refusals) => refusals.clone(),
        None => vec![json!({ "rule": "definition", "reason": field(said, "error") })],
    };
    with_refusals(json!({ "allowed": false, "refusals": refusals }))
}

/// `told` as an answer that says what no refusal means.
fn with_refusals(told: Value) -> Answer {
    Answer::new(told).with_empty("refusals", || {
        Empty::None("the daemon would take this plan now".to_string())
    })
}

/// Ask the daemon for the run `wanted`, whose plan the caller has `seen`.
///
/// # Errors
///
/// Returns [`Refused`] when the daemon does not take the request: the plan
/// is not the one that was seen, a rule refuses it, or the user may not ask.
pub(crate) async fn submit(
    facts: &Facts<'_>,
    wanted: &Wanted,
    seen: &Seen,
) -> Result<Answer, Refused> {
    let id = match registered(facts, wanted).await? {
        Ok(id) => id,
        Err(said) => {
            let why = text(&said, "error").unwrap_or("the daemon does not take the definition");
            return Err(Refused::Request(why.to_string()));
        }
    };
    let mut body = wanted.body(&id);
    body["execution_hash"] = json!(seen.execution_hash);
    body["request_key"] = json!(seen.request_key);
    let asked = facts.post(&["runs"], &body).await.map_err(maybe_asked)?;
    let run_id = text(&asked, "run_id").unwrap_or_default();
    // The request stands, whatever becomes of the look at it.
    let mut told = match stored(facts, run_id).await {
        Ok(run) => state_of(facts, &run),
        Err(_) => json!({
            "run_id": run_id,
            "state": field(&asked, "state"),
            "page": page_of(facts, run_id),
        }),
    };
    told["already_asked"] = json!(asked["already_asked"] == true);
    Ok(Answer::new(told))
}

/// A request with no clear answer: the daemon may have taken it.
fn maybe_asked(refused: Refused) -> Refused {
    if matches!(refused, Refused::Request(_)) {
        return refused;
    }
    Refused::Source(format!(
        "{}. The run may be asked for already. Call again with the same request_key: it asks once",
        refused.told()
    ))
}

/// Where the run `id` stands.
///
/// # Errors
///
/// Returns [`Refused`] when there is no such run the caller may see.
pub(crate) async fn run_status(facts: &Facts<'_>, id: &str) -> Result<Answer, Refused> {
    let run = stored(facts, id).await?;
    let evidence = text(&run["run"], "experiment_id")
        .filter(|_| run["run"]["ended_at_ns"].is_number())
        .map(|id| Place::Run(id.to_string()));
    Ok(Answer::new(state_of(facts, &run)).with_links(evidence))
}

async fn stored(facts: &Facts<'_>, id: &str) -> Result<Value, Refused> {
    facts.get(&["runs", id], &[]).await
}

/// The page of the run `id` in Krönika.
fn page_of(facts: &Facts<'_>, id: &str) -> String {
    facts.page(&format!("/runs/{}", super::places::escaped(id)))
}

/// What a caller has to know of `stored`, a run as the daemon gives it.
fn state_of(facts: &Facts<'_>, stored: &Value) -> Value {
    let run = &stored["run"];
    let request = &stored["approval"]["request"];
    let state = text(run, "state").unwrap_or_default();
    let mut told = fields(
        run,
        &[
            "state",
            "requested_by",
            "approved_by",
            "break_glass_by",
            "error",
            "registry_id",
            "experiment_id",
            "queued_at_ns",
            "started_at_ns",
            "ended_at_ns",
        ],
    );
    told["run_id"] = field(run, "id");
    told["means"] = json!(meaning_of(state));
    told["page"] = json!(page_of(facts, text(run, "id").unwrap_or_default()));
    told["approval"] = approval_of(request, &stored["approval"]["cannot_approve"], state);
    told["trail"] = super::rows(stored, "audit")
        .iter()
        .map(|event| fields(event, &["at_ns", "event", "actor", "detail"]))
        .collect();
    told
}

/// The approval of a run in the state `state`: what it binds, and who gives
/// it while the run waits; `null` for a run that needs none.
fn approval_of(request: &Value, cannot_approve: &Value, state: &str) -> Value {
    if request.is_null() {
        return Value::Null;
    }
    let mut told = fields(
        request,
        &[
            "tier",
            "env",
            "target",
            "approver_role",
            "expires_at_ns",
            "tools",
        ],
    );
    told["pin"] = field(request, "pin_hash");
    told["binding"] = field(request, "binding");
    if state != "pending_approval" {
        return told;
    }
    told["cannot_approve"] = cannot_approve.clone();
    let role = text(request, "approver_role").unwrap_or("admin");
    told["who"] = json!(format!(
        "a person with the role {role} who did not ask for the run, on its page in Krönika. An \
         agent can not approve"
    ));
    told
}

/// What the state `state` of a run means for one who waits for it.
fn meaning_of(state: &str) -> &'static str {
    match state {
        "pending_approval" => "it waits for a person to approve it; no step ran",
        "queued" | "validating" => {
            "it is about to start. It can go back to pending_approval, when the plan, a tool or a \
             file changed after the approval"
        }
        "running" => "its steps run now",
        "stopping" => "a person stopped it; its rollbacks run",
        "rollback_pending" => "it ended and its rollback did not: a person has to retry it",
        "orphaned" => "the daemon ended while it ran: its rollback comes first",
        "rejected" => "a person refused it; no step ran",
        "expired" => "no one approved it in time; no step ran. Ask for it again",
        _ => "it ended",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_without_a_clear_answer_says_to_use_the_same_key() {
        let told = maybe_asked(Refused::Late).told();
        assert!(told.contains("the same request_key"), "{told}");
        let refused = Refused::Request("no".into());
        assert_eq!(maybe_asked(refused), Refused::Request("no".into()));
    }

    #[test]
    fn every_state_of_a_run_that_did_not_end_has_a_meaning_of_its_own() {
        use tumult_lake::run_state::{ACTIVE, PENDING_APPROVAL, TERMINAL};
        for state in ACTIVE.into_iter().chain([PENDING_APPROVAL]) {
            assert_ne!(meaning_of(state), "it ended", "{state}");
        }
        for state in TERMINAL {
            let said = meaning_of(state);
            let never_ran = ["rejected", "expired"].contains(&state);
            assert_eq!(said.contains("no step ran"), never_ran, "{state}");
            assert_eq!(said == "it ended", !never_ran, "{state}");
        }
    }

    #[test]
    fn an_approval_says_who_gives_it_only_while_the_run_waits() {
        let none = approval_of(&Value::Null, &Value::Null, "running");
        assert_eq!(none, Value::Null, "a run that needs none");
        let request = json!({ "approver_role": "approver", "pin_hash": "p", "binding": 2 });
        let hint = json!({ "reason": "expired" });

        let waits = approval_of(&request, &hint, "pending_approval");
        let ended = approval_of(&request, &hint, "passed");

        assert!(
            waits["who"]
                .as_str()
                .is_some_and(|who| who.contains("role approver")),
            "{waits}"
        );
        assert_eq!(waits["cannot_approve"], hint);
        assert_eq!((&ended["pin"], &ended["binding"]), (&json!("p"), &json!(2)));
        assert_eq!(ended.get("who"), None, "{ended}");
        assert_eq!(ended.get("cannot_approve"), None, "{ended}");
    }
}
