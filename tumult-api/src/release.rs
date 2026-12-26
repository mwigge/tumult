//! Who may approve a gated run, whether anyone can, and what to do when no
//! one can. The approve endpoint asks it of the one who approves
//! ([`lack`]). The approval queue, the run detail and the dry run carry it
//! as `cannot_approve`, so no page offers **Approve** for a run that no
//! approval can release.
//!
//! One approval releases a run, before its request expires. It comes from a
//! person who has the role its tier needs ([`approver_role`]) and who may
//! act in its environment. The person who asked for the run may give it
//! only outside production, as [`tumult_ingest::own_run`] decides from what
//! is stored; else it is another person. A run without an
//! execution binding is tier T3, and its environment is only what the
//! request says. Its approval is what binds the plan to that environment,
//! so it comes from an admin who may act in every environment.
//!
//! So no approval can release a run when:
//!
//! - its request expired;
//! - it is tier T3 and the autopilot policy the daemon is told to use did
//!   not load: the limits in it are not known;
//! - no such person exists.
//!
//! Break-glass by an admin can still start such a run. A hint names no one
//! and counts no users: it shows a reader nothing they could not read
//! before.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use tumult_auth::Role;
use tumult_core::types::{Experiment, RunPeople};
use tumult_ingest::approvals::Tier;
use tumult_ingest::own_run::{place_of, Asked, Place};
use tumult_ingest::runs::ServerSources;
use tumult_lake::approvals::APPROVALS_REQUIRED;
use tumult_lake::{run_state, Reader};

use crate::auth::Principal;
use crate::sql_util::now_ns;

/// Who asks for a run while sign-in is off, as the run queue records it.
pub(crate) const OPEN_REQUESTER: &str = RunPeople::OPEN_REQUESTER;

/// What the rule reads of the daemon.
#[derive(Clone)]
pub(crate) struct Daemon {
    pub(crate) db_path: Arc<PathBuf>,
    pub(crate) sources: ServerSources,
    /// Where the operator says that it runs.
    pub(crate) environment: Option<String>,
    /// It is told to use an autopilot policy that did not load.
    pub(crate) broken_policy: bool,
}

/// The role that approves a run of the tier `tier`: an approver for T1 and
/// T2, an admin for T3 and for a tier this version does not know.
pub(crate) fn approver_role(tier: &str) -> Role {
    if tier == Tier::T1.as_str() || tier == Tier::T2.as_str() {
        return Role::Approver;
    }
    Role::Admin
}

/// A person who may approve runs, with the environments they may act in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Approver {
    pub(crate) username: String,
    pub(crate) role: Role,
    /// Empty: every environment.
    pub(crate) scopes: Vec<String>,
}

impl From<&Principal> for Approver {
    fn from(principal: &Principal) -> Self {
        // While sign-in is off there is one identity, and it asked.
        let username = principal.actor();
        Self {
            username: username.unwrap_or_else(|| OPEN_REQUESTER.into()),
            role: principal.role,
            scopes: principal.env_scopes.clone(),
        }
    }
}

/// The approval request the rule reads: one that waits, or the one a dry
/// run would make.
#[derive(Debug, Clone)]
pub(crate) struct Request<'a> {
    pub(crate) tier: &'a str,
    pub(crate) env: &'a str,
    /// Whether the execution has a binding. Only a tier T3 run may have
    /// none.
    pub(crate) bound: bool,
    pub(crate) requested_by: &'a str,
    /// Where the run goes: whether its requester may approve it.
    pub(crate) place: Place,
    /// When it expires; `None` before it is made.
    pub(crate) expires_at_ns: Option<i64>,
    /// An admin broke the glass: the queue starts the run without an
    /// approval.
    pub(crate) break_glass: bool,
}

impl Request<'_> {
    /// Whether the request expired before `now_ns`.
    pub(crate) fn expired(&self, now_ns: i64) -> bool {
        self.expires_at_ns.is_some_and(|at| now_ns > at)
    }

    /// Whether the person `username` asked for the run.
    pub(crate) fn asked_by(&self, username: &str) -> bool {
        RunPeople::is_one_person(Some(self.requested_by), Some(username))
    }

    /// Whether another person has to approve it, and nobody knows who asked:
    /// it was asked for while sign-in was off.
    pub(crate) fn nobody_known_asked(&self) -> bool {
        self.requested_by == OPEN_REQUESTER && self.place != Place::NotProduction
    }

    /// Whether the gate of tier T3 checks it: each run an admin approves.
    pub(crate) fn gated(&self) -> bool {
        approver_role(self.tier) == Role::Admin
    }
}

/// What a person lacks to approve a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lack {
    /// They asked for the run themselves, and it is in production or may
    /// be.
    Distance,
    /// A requester that is known: the run was asked for while sign-in was
    /// off, so no one is known to be another person.
    Requester,
    /// The role that approves its tier.
    Role,
    /// Access to its environment.
    Environment,
    /// Access to every environment, to bind an unbound plan to one.
    EveryEnvironment,
}

/// What `approver` lacks to approve `request`, or `None` when they may.
pub(crate) fn lack(approver: &Approver, request: &Request<'_>) -> Option<Lack> {
    if request.asked_by(&approver.username) && request.place != Place::NotProduction {
        return Some(Lack::Distance);
    }
    if request.nobody_known_asked() {
        return Some(Lack::Requester);
    }
    if approver.role < approver_role(request.tier) {
        return Some(Lack::Role);
    }
    if approver.scopes.is_empty() {
        return None;
    }
    if !approver.scopes.iter().any(|scope| scope == request.env) {
        return Some(Lack::Environment);
    }
    (!request.bound).then_some(Lack::EveryEnvironment)
}

/// Why no approval can release a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Blocker {
    /// The request expired.
    Expired,
    /// Tier T3, and the autopilot policy of the daemon did not load.
    BrokenPolicy,
    /// Nobody knows who asked, and another person has to approve it.
    Requester,
    /// No one may approve the run.
    Approvers,
}

/// Why no approval can release `request` at `now_ns`, or `None` when one
/// can. `broken_policy` says whether the daemon was told to use an autopilot
/// policy that did not load.
pub(crate) fn blocker(
    request: &Request<'_>,
    now_ns: i64,
    broken_policy: bool,
    approvers: &[Approver],
) -> Option<Blocker> {
    if request.break_glass {
        return None;
    }
    if request.expired(now_ns) {
        return Some(Blocker::Expired);
    }
    if request.gated() && broken_policy {
        return Some(Blocker::BrokenPolicy);
    }
    let signed_in = approvers.iter().any(|one| one.username != OPEN_REQUESTER);
    if signed_in && request.nobody_known_asked() {
        return Some(Blocker::Requester);
    }
    let someone = approvers.iter().any(|one| lack(one, request).is_none());
    (!someone).then_some(Blocker::Approvers)
}

/// Why a policy that did not load holds a tier T3 run.
pub(crate) const BROKEN_POLICY: &str =
    "the autopilot policy that KRONIKA_AUTOPILOT_POLICY names did not load, so its limits for \
     tier T3 are not known";

/// The `cannot_approve` answer for `blocker`: a reason a client can act on,
/// and a hint in plain words that says what to do.
pub(crate) fn hint(blocker: Blocker, request: &Request<'_>) -> Value {
    let (reason, hint) = match blocker {
        Blocker::Expired => (
            "expired",
            "No one can approve this run: its approval request expired. Start the run again to \
             ask for approval again."
                .to_string(),
        ),
        Blocker::BrokenPolicy => (
            "autopilot_policy",
            format!(
                "No one can approve this run: {BROKEN_POLICY}. An administrator can mend the \
                 file and restart the daemon, or use break-glass."
            ),
        ),
        Blocker::Requester => (
            "requester_unknown",
            request.place.needs_a_known_requester().unwrap_or_default(),
        ),
        Blocker::Approvers => (
            "approvers",
            format!(
                "No one can approve this run. {} There is no such user. An administrator can \
                 give one more user that role and access, or use break-glass.{}",
                wanted(request),
                how_to_say_it(request),
            ),
        ),
    };
    json!({"reason": reason, "hint": hint})
}

/// On a server that no operator said anything of: how to say it.
fn how_to_say_it(request: &Request<'_>) -> String {
    if request.place == Place::Unsaid {
        return format!(" {}", Place::HOW_TO_SAY_IT);
    }
    String::new()
}

/// The approval that releases `request`, in plain words.
fn wanted(request: &Request<'_>) -> String {
    let env = request.env;
    let another = if request.place == Place::NotProduction {
        "who"
    } else {
        "who did not ask for it and"
    };
    if approver_role(request.tier) == Role::Approver {
        return format!(
            "It needs one approval from an approver {another} may act in environment {env:?}."
        );
    }
    let access = if request.bound {
        format!("environment {env:?}")
    } else {
        format!("every environment, because no admin bound its plan to environment {env:?}")
    };
    format!(
        "It is tier {}, so it needs one approval from a user with the admin role {another} may \
         act in {access}.",
        request.tier
    )
}

/// The people who may approve runs: each enabled user with the approver or
/// the admin role, with their environments. While sign-in is off, every
/// approval comes from the one open identity.
///
/// # Errors
/// Returns an error if a read of the lake fails.
pub(crate) fn approvers(reader: &Reader) -> Result<Vec<Approver>, String> {
    if !reader.real_users_exist().map_err(|e| e.to_string())? {
        return Ok(vec![Approver::from(&Principal::synthetic())]);
    }
    let mut out = Vec::new();
    for user in reader.list_users().map_err(|e| e.to_string())? {
        let Some(role) = Role::parse(&user.role).filter(|role| *role >= Role::Approver) else {
            continue;
        };
        if user.disabled {
            continue;
        }
        let scopes = reader
            .user_env_scopes(&user.id)
            .map_err(|e| e.to_string())?;
        out.push(Approver {
            username: user.username,
            role,
            scopes,
        });
    }
    Ok(out)
}

/// The `cannot_approve` of the request a run of the tier `tier` would make
/// in `env`, asked for by `requested_by`: `null` when an approval could
/// release it, and always `null` for a tier T0 run, which never waits.
/// `bound` reads whether the execution has a binding, and `place` where the
/// run goes.
pub(crate) fn for_request(
    tier: Tier,
    env: &str,
    requested_by: &str,
    broken_policy: bool,
    approvers: &[Approver],
    place: Place,
    bound: impl FnOnce() -> Result<bool, String>,
) -> Value {
    if tier == Tier::T0 {
        return Value::Null;
    }
    let request = Request {
        tier: tier.as_str(),
        env,
        bound: is_bound(tier.as_str(), bound),
        requested_by,
        place,
        expires_at_ns: None,
        break_glass: false,
    };
    blocker(&request, now_ns(), broken_policy, approvers)
        .map_or(Value::Null, |found| hint(found, &request))
}

/// The stored approval `request` of a run as the rule reads it.
pub(crate) fn stored<'a>(reader: &Reader, daemon: &Daemon, request: &'a Value) -> Request<'a> {
    let tier = request["tier"].as_str().unwrap_or_default();
    let env = request["env"].as_str().unwrap_or_default();
    let target = request["target"].as_str();
    let plan = plan_of_request(reader, &daemon.sources, request);
    if let Err(error) = &plan {
        tracing::warn!("error.message" = %error, "cannot read the plan of a waiting run");
    }
    let place = place_of(
        &daemon.db_path,
        &Asked {
            env,
            target,
            plan: plan.as_ref().ok().map(|(plan, injected)| (plan, injected)),
            daemon: daemon.environment.as_deref(),
        },
    );
    let bound = || {
        let (experiment, injected) = plan?;
        let db_path = &daemon.db_path;
        tumult_ingest::execution_policy::is_bound(db_path, &experiment, &injected, env, target)
    };
    Request {
        tier,
        env,
        bound: is_bound(tier, bound),
        place,
        requested_by: request["requested_by"].as_str().unwrap_or_default(),
        expires_at_ns: Some(request["expires_at_ns"].as_i64().unwrap_or(0)),
        break_glass: request["break_glass"].as_bool().unwrap_or(false),
    }
}

/// Whether the execution of a run of the tier `tier` has a binding. A tier
/// under T3 has one, or it would be T3. When it cannot be told, the failure
/// is logged and the execution counts as unbound, which asks for more of
/// the one who approves.
fn is_bound(tier: &str, bound: impl FnOnce() -> Result<bool, String>) -> bool {
    if approver_role(tier) == Role::Approver {
        return true;
    }
    bound().unwrap_or_else(|error| {
        tracing::warn!(
            "error.message" = %error,
            "cannot tell whether an execution has a binding"
        );
        false
    })
}

/// Tell `username` what the stored approval `request` of a run that waits
/// asks for: `asked_by_you`, `needs_another_person`, why its requester may
/// not approve it or `null`, and `daemon_environment`, where the operator
/// says that the daemon runs. Answers its `cannot_approve`: `null` when an
/// approval can still release the run.
fn for_pending(
    reader: &Reader,
    daemon: &Daemon,
    request: &mut Value,
    username: &str,
    approvers: &[Approver],
) -> Value {
    let (told, blocked) = {
        let pending = stored(reader, daemon, request);
        let told = [
            ("asked_by_you", json!(pending.asked_by(username))),
            (
                "needs_another_person",
                json!(pending.place.needs_another_person()),
            ),
            ("daemon_environment", json!(daemon.environment)),
        ];
        let blocked = blocker(&pending, now_ns(), daemon.broken_policy, approvers)
            .map_or(Value::Null, |found| hint(found, &pending));
        (told, blocked)
    };
    for (name, value) in told {
        request[name] = value;
    }
    blocked
}

/// Say in the stored approval `request` of a run which role approves it. A
/// run that waits needs one approval, whatever an older version stored with
/// it; a run that ended keeps what it was asked.
fn describe(request: &mut Value, waiting: bool) {
    let role = approver_role(request["tier"].as_str().unwrap_or_default());
    request["approver_role"] = json!(role.as_str());
    if waiting {
        request["quorum_required"] = json!(APPROVALS_REQUIRED);
    }
}

/// Whether the one who asked for the run named its environment, from its
/// audit trail `audit`. A run of an older version keeps no word of it.
fn env_stated(audit: &[Value]) -> bool {
    let context = audit
        .iter()
        .find(|event| event["event"] == "requested_context")
        .and_then(|event| event["detail"].as_str())
        .and_then(|detail| serde_json::from_str::<Value>(detail).ok());
    context.is_none_or(|context| context["env_stated"] != false)
}

/// Describe the approval `request` of `run`, with the audit trail `audit`,
/// for its reader `username`, and answer its `cannot_approve`: `null`
/// unless the run waits for approval.
///
/// # Errors
/// Returns an error if a read of the lake fails.
pub(crate) fn for_run(
    reader: &Reader,
    daemon: &Daemon,
    (run, audit): (&Value, &[Value]),
    request: Option<&mut Value>,
    username: &str,
) -> Result<Value, String> {
    let Some(request) = request else {
        return Ok(Value::Null);
    };
    let waiting = run["state"] == run_state::PENDING_APPROVAL;
    describe(request, waiting);
    request["env_stated"] = json!(env_stated(audit));
    if !waiting {
        return Ok(Value::Null);
    }
    let approvers = approvers(reader)?;
    Ok(for_pending(reader, daemon, request, username, &approvers))
}

/// Describe each row of the approval queue for `username`, with its
/// `cannot_approve`.
///
/// # Errors
/// Returns an error if a read of the lake fails.
pub(crate) fn annotate_queue(
    reader: &Reader,
    daemon: &Daemon,
    rows: &mut [Value],
    username: &str,
) -> Result<(), String> {
    if rows.is_empty() {
        return Ok(());
    }
    let approvers = approvers(reader)?;
    for row in rows {
        describe(row, true);
        let run_id = row["run_id"].as_str().unwrap_or_default();
        let audit = reader.run_audit_trail(run_id).map_err(|e| e.to_string())?;
        row["env_stated"] = json!(env_stated(&audit));
        row["cannot_approve"] = for_pending(reader, daemon, row, username, &approvers);
    }
    Ok(())
}

/// The [`plan`] of the run of the stored approval `request`.
fn plan_of_request(
    reader: &Reader,
    sources: &ServerSources,
    request: &Value,
) -> Result<(Experiment, HashMap<String, String>), String> {
    let run_id = request["run_id"].as_str().unwrap_or_default();
    let run = reader
        .run_get(run_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("run {run_id} is missing"))?;
    plan(reader, &run, sources)
}

/// The plan of `run` from its pinned inputs (the registered definition and
/// the stored vars), as dispatch resolves them again, with the values its
/// secrets and configuration resolved to.
///
/// # Errors
/// Returns an error if the definition is missing or no longer resolves.
pub(crate) fn plan(
    reader: &Reader,
    run: &Value,
    sources: &ServerSources,
) -> Result<(Experiment, HashMap<String, String>), String> {
    let registry_id = run["registry_id"].as_str().unwrap_or_default();
    let definition = reader
        .registry_definition(registry_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("the definition {registry_id} is missing"))?;
    crate::runs::prepare_for_api(sources, &definition.definition_toon, &run_vars(run))
}

/// The vars a run was asked for with, from its `params_json`.
fn run_vars(run: &Value) -> HashMap<String, String> {
    run["params_json"]
        .as_object()
        .map(|params| {
            params
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_lake::{NewRun, Store, UserRow};

    const HOUR_NS: i64 = 3_600 * 1_000_000_000;

    fn person(name: &str, role: Role, scopes: &[&str]) -> Approver {
        Approver {
            username: name.into(),
            role,
            scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    fn approver(name: &str, scopes: &[&str]) -> Approver {
        person(name, Role::Approver, scopes)
    }

    fn admin(name: &str, scopes: &[&str]) -> Approver {
        person(name, Role::Admin, scopes)
    }

    /// A bound run in production that dave asked for, in an environment
    /// that only the operator knows to be production.
    fn request(tier: &str) -> Request<'_> {
        Request {
            place: Place::Production("The operator says so.".into()),
            tier,
            env: "dev",
            bound: true,
            requested_by: "dave",
            expires_at_ns: Some(10 * HOUR_NS),
            break_glass: false,
        }
    }

    fn unbound() -> Request<'static> {
        Request {
            bound: false,
            ..request("T3")
        }
    }

    /// A binding the rule must not read.
    fn unread() -> Result<bool, String> {
        panic!("the binding is read only for tier T3")
    }

    #[test]
    fn an_approver_approves_tier_t1_and_t2_and_an_admin_every_tier() {
        for tier in ["T1", "T2"] {
            assert_eq!(approver_role(tier), Role::Approver, "{tier}");
            assert_eq!(lack(&approver("bob", &[]), &request(tier)), None, "{tier}");
            assert_eq!(lack(&admin("root", &[]), &request(tier)), None, "{tier}");
        }
        assert_eq!(approver_role("T3"), Role::Admin);
        assert_eq!(
            lack(&approver("bob", &[]), &request("T3")),
            Some(Lack::Role)
        );
        assert_eq!(lack(&admin("root", &[]), &request("T3")), None);
    }

    #[test]
    fn a_tier_this_version_does_not_know_is_handled_as_tier_t3() {
        for tier in ["T4", "t1", ""] {
            assert_eq!(approver_role(tier), Role::Admin, "{tier:?}");
            assert_eq!(
                blocker(&request(tier), 0, true, &[admin("root", &[])]),
                Some(Blocker::BrokenPolicy),
                "{tier:?}"
            );
        }
    }

    /// [`request`] outside production.
    fn elsewhere(tier: &str) -> Request<'_> {
        Request {
            place: Place::NotProduction,
            ..request(tier)
        }
    }

    #[test]
    fn a_person_approves_the_run_they_asked_for_only_outside_production() {
        let dave = admin("dave", &[]);
        let unsaid = Request {
            place: Place::Unsaid,
            ..request("T1")
        };
        assert_eq!(lack(&dave, &request("T1")), Some(Lack::Distance));
        assert_eq!(lack(&dave, &unsaid), Some(Lack::Distance));
        assert_eq!(lack(&dave, &elsewhere("T3")), None);
        // They need the role and the environment of any approver.
        let dave = approver("dave", &["staging"]);
        assert_eq!(lack(&dave, &elsewhere("T3")), Some(Lack::Role));
        assert_eq!(lack(&dave, &elsewhere("T1")), Some(Lack::Environment));
    }

    #[test]
    fn a_hint_asks_for_another_person_only_where_one_is_needed() {
        let who = "who did not ask for it";
        for tier in ["T1", "T3"] {
            assert!(wanted(&request(tier)).contains(who), "{tier}");
            assert!(!wanted(&elsewhere(tier)).contains(who), "{tier}");
        }
        let unsaid = Request {
            place: Place::Unsaid,
            ..request("T1")
        };
        let (_, text) = told(Blocker::Approvers, &unsaid);
        assert!(text.contains("TUMULT_ENVIRONMENT=dev"), "{text}");
        let (_, text) = told(Blocker::Approvers, &request("T1"));
        assert!(!text.contains("TUMULT_ENVIRONMENT"), "{text}");
    }

    #[test]
    fn a_person_approves_only_in_the_environments_they_may_act_in() {
        let staging = approver("bob", &["staging"]);
        assert_eq!(lack(&staging, &request("T1")), Some(Lack::Environment));
        let dev = approver("bob", &["staging", "dev"]);
        assert_eq!(lack(&dev, &request("T1")), None);
        let dev = admin("root", &["dev"]);
        assert_eq!(lack(&dev, &request("T3")), None);
    }

    #[test]
    fn an_unbound_run_is_bound_only_by_an_admin_of_every_environment() {
        assert_eq!(
            lack(&admin("root", &["dev"]), &unbound()),
            Some(Lack::EveryEnvironment)
        );
        assert_eq!(lack(&admin("root", &[]), &unbound()), None);
    }

    #[test]
    fn a_run_is_blocked_until_one_person_may_approve_it() {
        let dave = admin("dave", &[]);
        let alone = [dave.clone(), approver("bob", &[])];
        assert_eq!(
            blocker(&request("T3"), 0, false, &alone),
            Some(Blocker::Approvers)
        );
        assert_eq!(blocker(&request("T1"), 0, false, &alone), None);
        let two_admins = [dave, admin("root", &[])];
        assert_eq!(blocker(&request("T3"), 0, false, &two_admins), None);
    }

    #[test]
    fn a_request_that_expired_cannot_be_released() {
        let people = [approver("bob", &[])];
        let ask = request("T1");
        assert_eq!(blocker(&ask, 10 * HOUR_NS, false, &people), None);
        assert_eq!(
            blocker(&ask, 10 * HOUR_NS + 1, false, &people),
            Some(Blocker::Expired)
        );
    }

    #[test]
    fn a_run_an_admin_broke_the_glass_for_is_released_by_the_queue() {
        let ask = Request {
            break_glass: true,
            ..request("T3")
        };
        assert_eq!(blocker(&ask, 11 * HOUR_NS, true, &[]), None);
    }

    #[test]
    fn a_policy_that_did_not_load_blocks_tier_t3_only() {
        let people = [admin("root", &[])];
        assert_eq!(
            blocker(&request("T3"), 0, true, &people),
            Some(Blocker::BrokenPolicy)
        );
        assert_eq!(blocker(&request("T2"), 0, true, &people), None);
    }

    /// The reason and the text of a hint.
    fn told(blocker: Blocker, request: &Request<'_>) -> (String, String) {
        let hint = hint(blocker, request);
        let text = |key: &str| hint[key].as_str().unwrap().to_string();
        (text("reason"), text("hint"))
    }

    #[test]
    fn each_hint_names_its_reason_and_what_to_do() {
        let (reason, text) = told(Blocker::Expired, &request("T3"));
        assert_eq!(reason, "expired");
        assert!(text.contains("Start the run again"), "{text}");

        let (reason, text) = told(Blocker::BrokenPolicy, &request("T3"));
        assert_eq!(reason, "autopilot_policy");
        assert!(text.contains("KRONIKA_AUTOPILOT_POLICY"), "{text}");

        let (reason, text) = told(Blocker::Approvers, &request("T3"));
        assert_eq!(reason, "approvers");
        assert!(text.contains("break-glass"), "{text}");
    }

    #[test]
    fn the_approvers_hint_says_who_has_to_approve_the_run() {
        let (_, text) = told(Blocker::Approvers, &request("T2"));
        assert!(
            text.contains("one approval from an approver who did not ask for it"),
            "{text}"
        );
        assert!(text.contains("environment \"dev\""), "{text}");

        let (_, text) = told(Blocker::Approvers, &request("T3"));
        assert!(text.contains("one approval from a user with the admin role"));
        assert!(text.contains("may act in environment \"dev\""), "{text}");

        let (_, text) = told(Blocker::Approvers, &unbound());
        assert!(text.contains("may act in every environment"), "{text}");
        assert!(text.contains("no admin bound its plan"), "{text}");
    }

    #[test]
    fn a_dry_run_of_a_tier_t0_run_has_no_hint() {
        assert_eq!(
            for_request(Tier::T0, "dev", "dave", false, &[], Place::Unsaid, unread),
            Value::Null
        );
        let found = for_request(Tier::T1, "dev", "dave", false, &[], Place::Unsaid, unread);
        assert_eq!(found["reason"], "approvers");
    }

    #[test]
    fn a_dry_run_reads_whether_a_tier_t3_run_is_bound() {
        let people = [admin("root", &["dev"])];
        let ask = |bound: Result<bool, String>| {
            for_request(
                Tier::T3,
                "dev",
                "dave",
                false,
                &people,
                Place::Unsaid,
                || bound,
            )
        };
        assert_eq!(ask(Ok(true)), Value::Null);
        assert_eq!(ask(Ok(false))["reason"], "approvers");
        // When it cannot be told, the run counts as unbound.
        assert_eq!(ask(Err("no file".into()))["reason"], "approvers");
    }

    #[test]
    fn a_reader_sees_the_role_that_approves_and_one_approval_while_the_run_waits() {
        let stored = json!({"tier": "T3", "quorum_required": 2});
        let mut waiting = stored.clone();
        describe(&mut waiting, true);
        assert_eq!(
            waiting,
            json!({"tier": "T3", "quorum_required": 1, "approver_role": "admin"})
        );
        let mut ended = stored;
        describe(&mut ended, false);
        assert_eq!(
            ended,
            json!({"tier": "T3", "quorum_required": 2, "approver_role": "admin"})
        );
    }

    fn lake() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("a directory");
        let store = Store::open(&dir.path().join("lake.duckdb")).expect("a store");
        (dir, store)
    }

    fn user(name: &str, role: &str, disabled: bool) -> UserRow {
        UserRow {
            id: format!("u-{name}"),
            username: name.into(),
            password_hash: "!".into(),
            role: role.into(),
            must_change: false,
            disabled,
            created_at_ns: 0,
        }
    }

    #[test]
    fn with_sign_in_off_the_open_identity_is_the_one_approver() {
        let (_dir, store) = lake();
        let reader = store.read_only().expect("a reader");
        assert_eq!(approvers(&reader), Ok(vec![admin(OPEN_REQUESTER, &[])]));
    }

    #[test]
    fn the_approvers_are_the_enabled_approvers_and_admins_with_their_scopes() {
        let (_dir, store) = lake();
        let writer = store.writer().expect("a writer");
        for row in [
            user("root", "admin", false),
            user("anna", "approver", false),
            user("olga", "operator", false),
            user("vicky", "viewer", false),
            user("gone", "approver", true),
        ] {
            writer.create_user(&row).expect("a user");
        }
        writer
            .set_user_env_scopes("u-anna", &["staging".to_string()])
            .expect("scopes");
        drop(writer);
        let reader = store.read_only().expect("a reader");
        let mut found = approvers(&reader).expect("the approvers");
        found.sort_by(|a, b| a.username.cmp(&b.username));
        assert_eq!(
            found,
            vec![approver("anna", &["staging"]), admin("root", &[])]
        );
    }

    /// What the runs of a daemon without a tool policy file read of the
    /// host: nothing.
    fn no_sources() -> tumult_ingest::runs::ServerSources {
        tumult_ingest::runs::no_server_sources()
    }

    /// A daemon on the lake at `db_path` of which the operator says nothing.
    fn daemon(db_path: &std::path::Path, broken_policy: bool) -> Daemon {
        Daemon {
            db_path: Arc::new(db_path.to_path_buf()),
            sources: no_sources(),
            environment: None,
            broken_policy,
        }
    }

    /// The approval request of run-1 in `dev`, as the lake gives it.
    fn stored_request(tier: &str) -> Value {
        json!({
            "run_id": "run-1", "tier": tier, "env": "dev", "quorum_required": 2,
            "requested_by": "dave", "expires_at_ns": i64::MAX, "break_glass": false,
        })
    }

    #[test]
    fn a_waiting_run_whose_binding_cannot_be_told_counts_as_unbound() {
        let (dir, store) = lake();
        let reader = store.read_only().expect("a reader");
        let path = dir.path().join("lake.duckdb");
        let people = [admin("root", &["dev"])];
        let mut request = stored_request("T3");
        let found = for_pending(
            &reader,
            &daemon(&path, false),
            &mut request,
            "root",
            &people,
        );
        let text = found["hint"].as_str().unwrap_or_default();
        assert!(text.contains("no admin bound its plan"), "{found}");
    }

    #[test]
    fn a_waiting_run_reads_its_expiry_and_its_break_glass_from_the_store() {
        let (dir, store) = lake();
        let reader = store.read_only().expect("a reader");
        let path = dir.path().join("lake.duckdb");
        let people = [approver("bob", &[])];
        let found = |request: &Value, broken| {
            let mut request = request.clone();
            for_pending(
                &reader,
                &daemon(&path, broken),
                &mut request,
                "bob",
                &people,
            )
        };
        let mut request = stored_request("T1");
        assert_eq!(found(&request, false), Value::Null);
        request["requested_by"] = json!("bob");
        assert_eq!(found(&request, false)["reason"], "approvers");
        request["expires_at_ns"] = json!(1);
        assert_eq!(found(&request, false)["reason"], "expired");
        request["break_glass"] = json!(true);
        assert_eq!(found(&request, false), Value::Null);
        let found = found(&stored_request("T3"), true);
        assert_eq!(found["reason"], "autopilot_policy", "{found}");
    }

    /// A fault on the host a run names in its vars.
    const HOST_TOON: &str = r#"
title: a fault on one host
method[1]:
  - name: break-host
    activity_type: action
    provider:
      type: process
      path: echo
      arguments[1]: "${host}"
"#;

    #[test]
    fn a_waiting_run_is_resolved_with_the_vars_it_was_asked_with() {
        let (dir, store) = lake();
        let writer = store.writer().expect("a writer");
        writer
            .register_definition(&tumult_lake::RegisteredDefinition {
                id: "reg-1".into(),
                name: "a fault on one host".into(),
                definition_toon: HOST_TOON.into(),
                content_hash: "hash-1".into(),
                registered_at_ns: 0,
                registered_by: None,
            })
            .expect("a definition");
        writer
            .insert_run(&NewRun {
                id: "run-1".into(),
                registry_id: "reg-1".into(),
                params_json: Some(r#"{"host": "db-1"}"#.into()),
                queued_at_ns: 0,
                actor: None,
            })
            .expect("a run");
        drop(writer);
        let reader = store.read_only().expect("a reader");
        let mut request = stored_request("T3");
        let path = dir.path().join("lake.duckdb");
        let daemon = daemon(&path, false);
        let people = [admin("root", &["dev"])];
        // No bindings file is next to the lake: the run resolves, unbound.
        let found = for_pending(&reader, &daemon, &mut request, "dave", &people);
        assert_eq!(request["asked_by_you"], true, "{request}");
        assert!(request["needs_another_person"].is_string(), "{request}");
        assert_eq!(request["daemon_environment"], Value::Null, "{request}");
        assert_eq!(found["reason"], "approvers", "{found}");

        // A binding of the run as it was asked for, on db-1, binds it.
        let vars = HashMap::from([("host".to_string(), "db-1".to_string())]);
        let (experiment, injected) =
            tumult_ingest::prepare_run(HOST_TOON, &vars, &tumult_ingest::runs::no_server_sources())
                .expect("a run");
        let hash = tumult_ingest::execution_policy::execution_hash(&experiment, &injected)
            .expect("a fingerprint");
        let bindings = json!([{"sha256": hash, "env": "dev", "target": null}]);
        std::fs::write(
            path.with_extension("execution-bindings.json"),
            bindings.to_string(),
        )
        .expect("a bindings file");
        let found = for_pending(&reader, &daemon, &mut request, "root", &people);
        assert_eq!(found, Value::Null);
        assert_eq!(request["asked_by_you"], false, "{request}");
        assert_eq!(request["needs_another_person"], Value::Null, "{request}");
    }
}
