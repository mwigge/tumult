//! Who may approve a gated run, whether anyone can, and what to do when no
//! one can. The approve endpoint asks it of the one who approves
//! ([`lack`]). The approval queue, the run detail and the dry run carry it
//! as `cannot_approve`, so no page offers **Approve** for a run that no
//! approval can release.
//!
//! One approval releases a run, before its request expires. It comes from a
//! person who did not ask for the run, who has the role its tier needs
//! ([`approver_role`]) and who may act in its environment. A run without an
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
use std::path::Path;

use serde_json::{json, Value};
use tumult_auth::Role;
use tumult_core::types::Experiment;
use tumult_ingest::approvals::Tier;
use tumult_lake::approvals::APPROVALS_REQUIRED;
use tumult_lake::{run_state, Reader};

use crate::auth::Principal;
use crate::sql_util::now_ns;

/// Who asks for a run while sign-in is off, as the run queue records it.
pub(crate) const OPEN_REQUESTER: &str = "synthetic";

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
        Self {
            username: principal.username.clone(),
            role: principal.role,
            scopes: principal.env_scopes.clone(),
        }
    }
}

/// The approval request the rule reads: one that waits, or the one a dry
/// run would make.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Request<'a> {
    pub(crate) tier: &'a str,
    pub(crate) env: &'a str,
    /// Whether the execution has a binding. Only a tier T3 run may have
    /// none.
    pub(crate) bound: bool,
    pub(crate) requested_by: &'a str,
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

    /// Whether the gate of tier T3 checks it: each run an admin approves.
    pub(crate) fn gated(&self) -> bool {
        approver_role(self.tier) == Role::Admin
    }
}

/// What a person lacks to approve a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lack {
    /// They asked for the run themselves.
    Distance,
    /// The role that approves its tier.
    Role,
    /// Access to its environment.
    Environment,
    /// Access to every environment, to bind an unbound plan to one.
    EveryEnvironment,
}

/// What `approver` lacks to approve `request`, or `None` when they may.
pub(crate) fn lack(approver: &Approver, request: &Request<'_>) -> Option<Lack> {
    if approver.username == request.requested_by {
        return Some(Lack::Distance);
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
        Blocker::Approvers => (
            "approvers",
            format!(
                "No one can approve this run. {} There is no such user. An administrator can \
                 give one more user that role and access, or use break-glass.",
                wanted(request)
            ),
        ),
    };
    json!({"reason": reason, "hint": hint})
}

/// The approval that releases `request`, in plain words.
fn wanted(request: &Request<'_>) -> String {
    let env = request.env;
    if approver_role(request.tier) == Role::Approver {
        return format!(
            "It needs one approval from an approver who did not ask for it and may act in \
             environment {env:?}."
        );
    }
    let access = if request.bound {
        format!("environment {env:?}")
    } else {
        format!("every environment: the run has no execution binding for environment {env:?}")
    };
    format!(
        "It is tier {}, so it needs one approval from a user with the admin role who did not ask \
         for it and may act in {access}.",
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
/// `bound` reads whether the execution has a binding.
pub(crate) fn for_request(
    tier: Tier,
    env: &str,
    requested_by: &str,
    broken_policy: bool,
    approvers: &[Approver],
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
        expires_at_ns: None,
        break_glass: false,
    };
    blocker(&request, now_ns(), broken_policy, approvers)
        .map_or(Value::Null, |found| hint(found, &request))
}

/// The stored approval `request` of a run as the rule reads it.
pub(crate) fn stored<'a>(
    reader: &Reader,
    db_path: &Path,
    sources: &tumult_ingest::runs::ServerSources,
    request: &'a Value,
) -> Request<'a> {
    let tier = request["tier"].as_str().unwrap_or_default();
    Request {
        tier,
        env: request["env"].as_str().unwrap_or_default(),
        bound: is_bound(tier, || execution_bound(reader, db_path, sources, request)),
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

/// The `cannot_approve` of the stored approval `request` of a run that
/// waits for approval: `null` when an approval can still release the run.
fn for_pending(
    reader: &Reader,
    db_path: &Path,
    sources: &tumult_ingest::runs::ServerSources,
    request: &Value,
    broken_policy: bool,
    approvers: &[Approver],
) -> Value {
    let pending = stored(reader, db_path, sources, request);
    blocker(&pending, now_ns(), broken_policy, approvers)
        .map_or(Value::Null, |found| hint(found, &pending))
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

/// Describe the approval `request` of `run` for its reader, and answer its
/// `cannot_approve`: `null` unless the run waits for approval.
///
/// # Errors
/// Returns an error if a read of the lake fails.
pub(crate) fn for_run(
    reader: &Reader,
    db_path: &Path,
    sources: &tumult_ingest::runs::ServerSources,
    run: &Value,
    request: Option<&mut Value>,
    broken_policy: bool,
) -> Result<Value, String> {
    let Some(request) = request else {
        return Ok(Value::Null);
    };
    let waiting = run["state"] == run_state::PENDING_APPROVAL;
    describe(request, waiting);
    if !waiting {
        return Ok(Value::Null);
    }
    let approvers = approvers(reader)?;
    Ok(for_pending(
        reader,
        db_path,
        sources,
        request,
        broken_policy,
        &approvers,
    ))
}

/// Describe each row of the approval queue for its reader, with its
/// `cannot_approve`.
///
/// # Errors
/// Returns an error if a read of the lake fails.
pub(crate) fn annotate_queue(
    reader: &Reader,
    db_path: &Path,
    sources: &tumult_ingest::runs::ServerSources,
    rows: &mut [Value],
    broken_policy: bool,
) -> Result<(), String> {
    if rows.is_empty() {
        return Ok(());
    }
    let approvers = approvers(reader)?;
    for row in rows {
        describe(row, true);
        row["cannot_approve"] =
            for_pending(reader, db_path, sources, row, broken_policy, &approvers);
    }
    Ok(())
}

/// Whether the execution of the run of the stored approval `request` has a
/// binding for the environment and the target of the request.
fn execution_bound(
    reader: &Reader,
    db_path: &Path,
    sources: &tumult_ingest::runs::ServerSources,
    request: &Value,
) -> Result<bool, String> {
    let run_id = request["run_id"].as_str().unwrap_or_default();
    let run = reader
        .run_get(run_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("run {run_id} is missing"))?;
    let (experiment, injected) = plan(reader, &run, sources)?;
    tumult_ingest::execution_policy::is_bound(
        db_path,
        &experiment,
        &injected,
        request["env"].as_str().unwrap_or_default(),
        request["target"].as_str(),
    )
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
    sources: &tumult_ingest::runs::ServerSources,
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

    /// A bound run that dave asked for in `dev`.
    fn request(tier: &str) -> Request<'_> {
        Request {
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

    #[test]
    fn no_one_approves_the_run_they_asked_for() {
        assert_eq!(
            lack(&admin("dave", &[]), &request("T1")),
            Some(Lack::Distance)
        );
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
        assert!(text.contains("no execution binding"), "{text}");
    }

    #[test]
    fn a_dry_run_of_a_tier_t0_run_has_no_hint() {
        assert_eq!(
            for_request(Tier::T0, "dev", "dave", false, &[], unread),
            Value::Null
        );
        let found = for_request(Tier::T1, "dev", "dave", false, &[], unread);
        assert_eq!(found["reason"], "approvers");
    }

    #[test]
    fn a_dry_run_reads_whether_a_tier_t3_run_is_bound() {
        let people = [admin("root", &["dev"])];
        let ask = |bound: Result<bool, String>| {
            for_request(Tier::T3, "dev", "dave", false, &people, || bound)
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
        assert_eq!(
            approvers(&reader),
            Ok(vec![admin(&Principal::synthetic().username, &[])])
        );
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
        let found = for_pending(
            &reader,
            &path,
            &no_sources(),
            &stored_request("T3"),
            false,
            &people,
        );
        let text = found["hint"].as_str().unwrap_or_default();
        assert!(text.contains("no execution binding"), "{found}");
    }

    #[test]
    fn a_waiting_run_reads_its_expiry_and_its_break_glass_from_the_store() {
        let (dir, store) = lake();
        let reader = store.read_only().expect("a reader");
        let path = dir.path().join("lake.duckdb");
        let people = [approver("bob", &[])];
        let found = |request: &Value, broken| {
            for_pending(&reader, &path, &no_sources(), request, broken, &people)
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
        let request = stored_request("T3");
        let path = dir.path().join("lake.duckdb");
        let people = [admin("root", &["dev"])];
        // No bindings file is next to the lake: the run resolves, unbound.
        let found = for_pending(&reader, &path, &no_sources(), &request, false, &people);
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
        let found = for_pending(&reader, &path, &no_sources(), &request, false, &people);
        assert_eq!(found, Value::Null);
    }
}
