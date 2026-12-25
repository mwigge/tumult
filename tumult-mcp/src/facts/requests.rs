//! A run a caller asks the daemon for: what the daemon says to it before it
//! starts, the request, and where it stands.
//!
//! The daemon judges, with the token of the caller. Nothing here approves,
//! rejects or stops a run, or breaks the glass.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::answer::{from_the_definition, Answer, Empty};
use super::drafts::OfADraft;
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
    /// The version of a draft that it is.
    pub(crate) draft: Option<OfADraft>,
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

/// The registry id of the definition `toon` of `wanted`, which the daemon
/// then has, or what the daemon says when it does not take the file.
async fn registered(
    facts: &Facts<'_>,
    wanted: &Wanted,
    toon: &str,
) -> Result<Result<String, Value>, Refused> {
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
    let id = match &wanted.definition {
        Definition::Registered(id) => id.clone(),
        Definition::File(toon) => match registered(facts, wanted, toon).await? {
            Ok(id) => id,
            Err(said) => return Ok(not_taken(&said)),
        },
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
            "load",
            "scope",
        ],
    );
    if let Some(draft) = &wanted.draft {
        told["draft"] = json!(draft);
    }
    Ok(with_refusals(told))
}

/// The answer for a definition the daemon does not take.
fn not_taken(said: &Value) -> Answer {
    with_refusals(json!({ "allowed": false, "refusals": refusals_in(said) }))
}

/// Why the daemon does not take a definition, each with its rule.
pub(super) fn refusals_in(said: &Value) -> Vec<Value> {
    match said["refusals"].as_array() {
        Some(refusals) => refusals.clone(),
        None => vec![json!({ "rule": "definition", "reason": field(said, "error") })],
    }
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
    let asked = asked_for(facts, wanted, seen).await?;
    let Some(run_id) = text(&asked, "run_id").filter(|id| !id.is_empty()) else {
        let no_run = "the daemon answered and named no run".to_string();
        return Err(maybe_asked(Refused::Source(no_run)));
    };
    // The request stands, whatever becomes of the look at it.
    let mut told = if let Ok(run) = stored(facts, run_id).await {
        state_of(facts, &run)
    } else {
        let state = text(&asked, "state").unwrap_or_default();
        // A new request that is queued at once waits for no one.
        let at_once = state == "queued" && asked["already_asked"] != true;
        json!({
            "run_id": run_id,
            "state": state,
            "means": meaning_of(state, !at_once),
            "page": page_of(facts, run_id),
        })
    };
    told["already_asked"] = json!(asked["already_asked"] == true);
    Ok(Answer::new(told))
}

/// What the daemon answers to the request for the run `wanted`.
///
/// The request goes first, under the id its definition has, and the file is
/// checked only when the daemon does not have it: so a caller that lost an
/// answer gets the run of its key, whatever became of the file since.
async fn asked_for(facts: &Facts<'_>, wanted: &Wanted, seen: &Seen) -> Result<Value, Refused> {
    let request = |id: &str| {
        let mut body = wanted.body(id);
        body["execution_hash"] = json!(seen.execution_hash);
        body["request_key"] = json!(seen.request_key);
        body
    };
    let toon = match &wanted.definition {
        Definition::Registered(id) => {
            let asked = facts.post(&["runs"], &request(id)).await;
            return asked.map_err(maybe_asked);
        }
        Definition::File(toon) => toon,
    };
    let id = tumult_lake::definition_id(&tumult_lake::definition_hash(toon));
    let asked = facts.post_or_missing(&["runs"], &request(&id)).await;
    if let Some(asked) = asked.map_err(maybe_asked)? {
        return Ok(asked);
    }
    match registered(facts, wanted, toon).await? {
        Ok(id) => {
            let asked = facts.post(&["runs"], &request(&id)).await;
            asked.map_err(maybe_asked)
        }
        Err(said) => {
            let why = text(&said, "error").unwrap_or("the daemon does not take the definition");
            Err(Refused::Request(from_the_definition(why)))
        }
    }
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
    Ok(Answer::new(state_of(facts, &run))
        .with_links(evidence)
        .with_links(super::drafts::link_to(&run["run"]["draft"])))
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
            "allowed",
            "error",
            "registry_id",
            "draft",
            "experiment_id",
            "queued_at_ns",
            "started_at_ns",
            "ended_at_ns",
        ],
    );
    told["run_id"] = field(run, "id");
    told["means"] = json!(meaning_of(state, !request.is_null()));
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
    // A daemon of an older version does not say it: another person.
    let own_may = request.get("needs_another_person") == Some(&Value::Null);
    let who = if own_may {
        "on its page in Krönika. It is not for production, so with that role it may be the \
         person who asked"
    } else {
        "who did not ask for the run, on its page in Krönika"
    };
    told["who"] = json!(format!(
        "a person with the role {role} {who}. An agent can not approve"
    ));
    told
}

/// What the state `state` of a run means for one who waits for it.
/// `approval` is whether a person approves it: no one is asked for a run
/// that only measures.
fn meaning_of(state: &str, approval: bool) -> String {
    let means = state_means(state);
    if approval {
        return means.to_string();
    }
    if matches!(state, "queued" | "validating") {
        return "it is queued and starts on its own. It needs no approval: nobody approves it"
            .to_string();
    }
    format!("{means}. It needed no approval: nobody approved it")
}

fn state_means(state: &str) -> &'static str {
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
        "rejected" => {
            "a person refused it; no step ran. To ask again, choose a new request_key: the old \
             one names this run"
        }
        "expired" => {
            "no one approved it in time; no step ran. To ask again, choose a new request_key: \
             the old one names this run"
        }
        _ => "it ended. To run it again, ask with a new request_key: the old one names this run",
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
            let said = meaning_of(state, true);
            assert!(!said.starts_with("it ended."), "{state}: {said}");
            assert!(!said.contains("request_key"), "{state}: {said}");
        }
        for state in TERMINAL {
            let said = meaning_of(state, true);
            let never_ran = ["rejected", "expired"].contains(&state);
            assert_eq!(said.contains("no step ran"), never_ran, "{state}");
            assert_eq!(said.starts_with("it ended."), !never_ran, "{state}");
            // The old key gives this run for ever.
            assert!(said.contains("a new request_key"), "{state}: {said}");
        }
    }

    #[test]
    fn a_run_that_no_one_approves_says_so_in_each_state() {
        use tumult_lake::run_state::{ACTIVE, TERMINAL};
        for state in ACTIVE.into_iter().chain(TERMINAL) {
            let said = meaning_of(state, false);
            assert!(said.contains("nobody approve"), "{state}: {said}");
            assert!(!said.contains("pending_approval"), "{state}: {said}");
            assert!(!meaning_of(state, true).contains("nobody approve"));
        }
        let queued = meaning_of("queued", false);
        assert!(queued.starts_with("it is queued and starts on its own"));
        assert_eq!(queued, meaning_of("validating", false));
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
