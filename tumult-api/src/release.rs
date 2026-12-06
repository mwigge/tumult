//! Whether the approval queue can ever release a gated run, and what to do
//! when it cannot. The approval queue, the run detail and the dry run carry
//! this rule as `cannot_approve`, so no page offers **Approve** for a run
//! that no approval can release.
//!
//! The queue releases a run once its quorum of approvals is in before its
//! request expires (`RunQueue::dispatch_approved`). An approval counts when
//! it comes from an approver or an admin who may act in the environment of
//! the run, who did not ask for the run and who did not approve it before.
//! A tier T3 approval also needs the autopilot gate to answer Enact, which
//! it never does without a policy ([`crate::approvals`]). So no approval
//! can release a run when:
//!
//! - its request expired;
//! - it is tier T3 and the daemon has no autopilot policy;
//! - fewer people may approve it than the approvals it still needs.
//!
//! Break-glass by an admin can still start such a run. A hint names no one
//! and counts no users: it shows a reader nothing they could not read
//! before.

use std::collections::HashMap;
use std::path::Path;

use serde_json::{json, Value};
use tumult_auth::Role;
use tumult_ingest::approvals::Tier;
use tumult_lake::approvals::decision;
use tumult_lake::{run_state, Reader};

use crate::auth::Principal;
use crate::sql_util::now_ns;

/// Who asks for a run while sign-in is off, as the run queue records it.
pub(crate) const OPEN_REQUESTER: &str = "synthetic";

/// A person who may approve runs, with the environments they may act in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Approver {
    pub(crate) username: String,
    /// Empty: every environment.
    pub(crate) scopes: Vec<String>,
}

impl Approver {
    fn may_act_in(&self, env: &str) -> bool {
        self.scopes.is_empty() || self.scopes.iter().any(|scope| scope == env)
    }
}

/// The approval request the rule reads: one that waits, or the one a dry
/// run would make.
#[derive(Debug)]
pub(crate) struct Request<'a> {
    pub(crate) tier: &'a str,
    pub(crate) env: &'a str,
    pub(crate) quorum: i64,
    pub(crate) requested_by: &'a str,
    /// Who approved it so far.
    pub(crate) approved_by: &'a [String],
    /// When it expires; `None` before it is made.
    pub(crate) expires_at_ns: Option<i64>,
    /// An admin broke the glass: the queue starts the run without approvals.
    pub(crate) break_glass: bool,
}

impl Request<'_> {
    /// The approvals it still needs.
    fn needed(&self) -> usize {
        usize::try_from(self.quorum)
            .unwrap_or(0)
            .saturating_sub(self.approved_by.len())
    }
}

/// Why no approval can release a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Blocker {
    /// The request expired.
    Expired,
    /// Tier T3 for want of an execution binding, and no autopilot policy.
    Unbound,
    /// Tier T3 and no autopilot policy.
    NoPolicy,
    /// Fewer people may approve the run than the approvals it still needs.
    Approvers,
}

/// When a hint is read: before the run is asked for, or while it waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    Request,
    Pending,
}

/// Why no approval can release `request` at `now_ns`, or `None` when one
/// can. `policy` says whether the daemon has an autopilot policy; `bound`
/// says whether the execution has a binding, and is asked only for a tier
/// T3 request without a policy.
pub(crate) fn blocker(
    request: &Request<'_>,
    now_ns: i64,
    policy: bool,
    approvers: &[Approver],
    bound: impl FnOnce() -> bool,
) -> Option<Blocker> {
    if request.break_glass {
        return None;
    }
    if request.expires_at_ns.is_some_and(|at| now_ns > at) {
        return Some(Blocker::Expired);
    }
    if request.tier == Tier::T3.as_str() && !policy {
        return Some(if bound() {
            Blocker::NoPolicy
        } else {
            Blocker::Unbound
        });
    }
    let able = approvers
        .iter()
        .filter(|approver| may_approve(approver, request))
        .count();
    (able < request.needed()).then_some(Blocker::Approvers)
}

/// Whether `approver` may still approve `request`: not its requester, no
/// approval of it yet, and allowed in its environment.
fn may_approve(approver: &Approver, request: &Request<'_>) -> bool {
    approver.username != request.requested_by
        && !request.approved_by.contains(&approver.username)
        && approver.may_act_in(request.env)
}

/// The `cannot_approve` answer for `blocker`: a reason a client can act on,
/// and a hint in plain words that says what to do.
pub(crate) fn hint(blocker: Blocker, request: &Request<'_>, stage: Stage) -> Value {
    let env = request.env;
    let (reason, hint) = match blocker {
        Blocker::Expired => (
            "expired",
            "No one can approve this run: its approval request expired. Start the run again to \
             ask for approval again."
                .to_string(),
        ),
        Blocker::Unbound => {
            let next = match stage {
                Stage::Pending => {
                    "An administrator can add the binding; then reject this request and start \
                     the run again."
                }
                Stage::Request => {
                    "Ask an administrator to add the binding before you start the run."
                }
            };
            (
                "execution_binding",
                format!(
                    "No one can approve this run. It has no execution binding for environment \
                     {env:?}, so it is tier T3, and tier T3 needs an autopilot policy, which \
                     this daemon does not have. {next} An administrator can also use \
                     break-glass."
                ),
            )
        }
        Blocker::NoPolicy => (
            "autopilot_policy",
            "No one can approve this run. It is tier T3, and tier T3 needs an autopilot policy \
             (KRONIKA_AUTOPILOT_POLICY), which this daemon does not have. An administrator can \
             configure one, or use break-glass."
                .to_string(),
        ),
        Blocker::Approvers => {
            let needed = request.needed();
            let approvals = if needed == 1 { "approval" } else { "approvals" };
            (
                "approvers",
                format!(
                    "No one can complete the approval of this run. It needs {needed} more \
                     {approvals} from approvers who did not ask for it and may act in \
                     environment {env:?}, and not enough of them exist. An administrator can \
                     give the approver role to more users, or use break-glass."
                ),
            )
        }
    };
    json!({"reason": reason, "hint": hint})
}

/// The people who may approve runs: each enabled user with the approver or
/// the admin role, with their environments. While sign-in is off, every
/// approval comes from the one open identity.
///
/// # Errors
/// Returns an error if a read of the lake fails.
pub(crate) fn approvers(reader: &Reader) -> Result<Vec<Approver>, String> {
    if !reader.real_users_exist().map_err(|e| e.to_string())? {
        return Ok(vec![Approver {
            username: Principal::synthetic().username,
            scopes: Vec::new(),
        }]);
    }
    let mut out = Vec::new();
    for user in reader.list_users().map_err(|e| e.to_string())? {
        if user.disabled || Role::parse(&user.role).is_none_or(|role| role < Role::Approver) {
            continue;
        }
        let scopes = reader
            .user_env_scopes(&user.id)
            .map_err(|e| e.to_string())?;
        out.push(Approver {
            username: user.username,
            scopes,
        });
    }
    Ok(out)
}

/// The `cannot_approve` of the request a run of the tier `tier` would make
/// in `env`, asked for by `requested_by`: `null` when an approval could
/// release it, and always `null` for a tier T0 run, which never waits.
pub(crate) fn for_request(
    tier: Tier,
    env: &str,
    requested_by: &str,
    policy: bool,
    approvers: &[Approver],
    bound: impl FnOnce() -> bool,
) -> Value {
    if tier == Tier::T0 {
        return Value::Null;
    }
    let request = Request {
        tier: tier.as_str(),
        env,
        quorum: tier.quorum_required(),
        requested_by,
        approved_by: &[],
        expires_at_ns: None,
        break_glass: false,
    };
    blocker(&request, now_ns(), policy, approvers, bound)
        .map_or(Value::Null, |found| hint(found, &request, Stage::Request))
}

/// The `cannot_approve` of the stored approval `request` of a run that
/// waits for approval, with its `decisions`: `null` when an approval can
/// still release the run.
pub(crate) fn for_pending(
    reader: &Reader,
    db_path: &Path,
    request: &Value,
    decisions: &[Value],
    policy: bool,
    approvers: &[Approver],
) -> Value {
    let approved_by: Vec<String> = decisions
        .iter()
        .filter(|d| d["decision"] == decision::APPROVED)
        .filter_map(|d| d["approver"].as_str().map(str::to_string))
        .collect();
    let pending = Request {
        tier: request["tier"].as_str().unwrap_or_default(),
        env: request["env"].as_str().unwrap_or_default(),
        quorum: request["quorum_required"].as_i64().unwrap_or(1),
        requested_by: request["requested_by"].as_str().unwrap_or_default(),
        approved_by: &approved_by,
        expires_at_ns: Some(request["expires_at_ns"].as_i64().unwrap_or(0)),
        break_glass: request["break_glass"].as_bool().unwrap_or(false),
    };
    let bound = || bound_or_logged(execution_bound(reader, db_path, request));
    blocker(&pending, now_ns(), policy, approvers, bound)
        .map_or(Value::Null, |found| hint(found, &pending, Stage::Pending))
}

/// The `cannot_approve` of the run detail of `run`, with its approval
/// `request` and `decisions`: `null` unless the run waits for approval.
///
/// # Errors
/// Returns an error if a read of the lake fails.
pub(crate) fn for_run(
    reader: &Reader,
    db_path: &Path,
    run: &Value,
    request: Option<&Value>,
    decisions: &[Value],
    policy: bool,
) -> Result<Value, String> {
    let waiting = run["state"] == run_state::PENDING_APPROVAL;
    let Some(request) = request.filter(|_| waiting) else {
        return Ok(Value::Null);
    };
    let approvers = approvers(reader)?;
    Ok(for_pending(
        reader, db_path, request, decisions, policy, &approvers,
    ))
}

/// Add `cannot_approve` to each row of the approval queue.
///
/// # Errors
/// Returns an error if a read of the lake fails.
pub(crate) fn annotate_queue(
    reader: &Reader,
    db_path: &Path,
    rows: &mut [Value],
    policy: bool,
) -> Result<(), String> {
    if rows.is_empty() {
        return Ok(());
    }
    let approvers = approvers(reader)?;
    for row in rows {
        let decisions = reader
            .approval_decisions(row["run_id"].as_str().unwrap_or_default())
            .map_err(|e| e.to_string())?;
        row["cannot_approve"] = for_pending(reader, db_path, row, &decisions, policy, &approvers);
    }
    Ok(())
}

/// Whether an execution has a binding, as `bound` says. When that cannot
/// be told, the failure is logged and the execution counts as bound: the
/// hint then names the missing policy, which a tier T3 run lacks either
/// way.
pub(crate) fn bound_or_logged(bound: Result<bool, String>) -> bool {
    bound.unwrap_or_else(|error| {
        tracing::warn!(
            "error.message" = %error,
            "cannot tell whether an execution has a binding"
        );
        true
    })
}

/// Whether the execution of the run of the stored approval `request` has a
/// binding for the environment and the target of the request.
fn execution_bound(reader: &Reader, db_path: &Path, request: &Value) -> Result<bool, String> {
    let run_id = request["run_id"].as_str().unwrap_or_default();
    let run = reader
        .run_get(run_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("run {run_id} is missing"))?;
    let definition = reader
        .registry_definition(run["registry_id"].as_str().unwrap_or_default())
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("the definition of run {run_id} is missing"))?;
    let (experiment, injected) =
        crate::runs::prepare_for_api(&definition.definition_toon, &run_vars(&run))?;
    tumult_ingest::execution_policy::is_bound(
        db_path,
        &experiment,
        &injected,
        request["env"].as_str().unwrap_or_default(),
        request["target"].as_str(),
    )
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

    fn approver(name: &str, scopes: &[&str]) -> Approver {
        Approver {
            username: name.into(),
            scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    fn request<'a>(tier: &'a str, quorum: i64, approved_by: &'a [String]) -> Request<'a> {
        Request {
            tier,
            env: "dev",
            quorum,
            requested_by: "dave",
            approved_by,
            expires_at_ns: Some(10 * HOUR_NS),
            break_glass: false,
        }
    }

    /// `bound` for a request the rule must decide without it.
    fn unread() -> bool {
        panic!("the binding is read only for tier T3 without a policy")
    }

    #[test]
    fn a_run_another_approver_may_approve_can_be_released() {
        let found = blocker(
            &request("T1", 1, &[]),
            0,
            false,
            &[approver("bob", &[])],
            unread,
        );
        assert_eq!(found, None);
    }

    #[test]
    fn a_request_that_expired_cannot_be_released() {
        let people = [approver("bob", &[])];
        let ask = request("T1", 1, &[]);
        assert_eq!(blocker(&ask, 10 * HOUR_NS, false, &people, unread), None);
        assert_eq!(
            blocker(&ask, 10 * HOUR_NS + 1, false, &people, unread),
            Some(Blocker::Expired)
        );
    }

    #[test]
    fn a_run_an_admin_broke_the_glass_for_is_released_by_the_queue() {
        let ask = Request {
            break_glass: true,
            ..request("T3", 2, &[])
        };
        assert_eq!(blocker(&ask, 11 * HOUR_NS, false, &[], unread), None);
    }

    #[test]
    fn tier_t3_without_a_policy_cannot_be_released_and_says_whether_it_is_bound() {
        let people = [approver("bob", &[]), approver("carol", &[])];
        let ask = request("T3", 2, &[]);
        assert_eq!(
            blocker(&ask, 0, false, &people, || false),
            Some(Blocker::Unbound)
        );
        assert_eq!(
            blocker(&ask, 0, false, &people, || true),
            Some(Blocker::NoPolicy)
        );
        assert_eq!(blocker(&ask, 0, true, &people, unread), None);
    }

    #[test]
    fn the_requester_does_not_count_as_an_approver() {
        let people = [approver("dave", &[])];
        assert_eq!(
            blocker(&request("T1", 1, &[]), 0, false, &people, unread),
            Some(Blocker::Approvers)
        );
    }

    #[test]
    fn an_approver_who_approved_already_does_not_count_again() {
        let approved = ["bob".to_string()];
        let ask = request("T3", 2, &approved);
        let only_bob = [approver("bob", &[]), approver("dave", &[])];
        assert_eq!(
            blocker(&ask, 0, true, &only_bob, unread),
            Some(Blocker::Approvers)
        );
        let with_carol = [approver("bob", &[]), approver("carol", &[])];
        assert_eq!(blocker(&ask, 0, true, &with_carol, unread), None);
    }

    #[test]
    fn an_approver_counts_only_in_the_environments_they_may_act_in() {
        let ask = request("T1", 1, &[]);
        let staging = [approver("bob", &["staging"])];
        assert_eq!(
            blocker(&ask, 0, false, &staging, unread),
            Some(Blocker::Approvers)
        );
        let dev = [approver("bob", &["staging", "dev"])];
        assert_eq!(blocker(&ask, 0, false, &dev, unread), None);
    }

    #[test]
    fn a_request_with_its_quorum_in_needs_no_more_approvers() {
        let approved = ["bob".to_string(), "carol".to_string()];
        assert_eq!(
            blocker(&request("T3", 2, &approved), 0, true, &[], unread),
            None
        );
    }

    #[test]
    fn each_hint_names_its_reason_and_what_to_do() {
        let ask = request("T3", 2, &[]);
        let expired = hint(Blocker::Expired, &ask, Stage::Pending);
        assert_eq!(expired["reason"], "expired");
        assert!(expired["hint"]
            .as_str()
            .unwrap()
            .contains("Start the run again"));

        let policy = hint(Blocker::NoPolicy, &ask, Stage::Pending);
        assert_eq!(policy["reason"], "autopilot_policy");
        assert!(policy["hint"]
            .as_str()
            .unwrap()
            .contains("KRONIKA_AUTOPILOT_POLICY"));

        let pending = hint(Blocker::Unbound, &ask, Stage::Pending);
        assert_eq!(pending["reason"], "execution_binding");
        let text = pending["hint"].as_str().unwrap();
        assert!(text.contains("environment \"dev\""), "{text}");
        assert!(text.contains("reject this request"), "{text}");

        let before = hint(Blocker::Unbound, &ask, Stage::Request);
        let text = before["hint"].as_str().unwrap();
        assert!(text.contains("before you start the run"), "{text}");
        assert!(!text.contains("reject this request"), "{text}");
    }

    #[test]
    fn the_approvers_hint_counts_the_approvals_still_needed() {
        let approved = ["bob".to_string()];
        let one = hint(
            Blocker::Approvers,
            &request("T3", 2, &approved),
            Stage::Pending,
        );
        assert_eq!(one["reason"], "approvers");
        assert!(one["hint"]
            .as_str()
            .unwrap()
            .contains("needs 1 more approval from"));
        let two = hint(Blocker::Approvers, &request("T3", 2, &[]), Stage::Pending);
        assert!(two["hint"]
            .as_str()
            .unwrap()
            .contains("needs 2 more approvals from"));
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
            Ok(vec![approver(&Principal::synthetic().username, &[])])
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
            vec![approver("anna", &["staging"]), approver("root", &[])]
        );
    }

    #[test]
    fn a_waiting_run_whose_binding_cannot_be_told_names_the_missing_policy() {
        let (dir, store) = lake();
        let reader = store.read_only().expect("a reader");
        let request = json!({
            "run_id": "run-gone", "tier": "T3", "env": "dev", "quorum_required": 2,
            "requested_by": "dave", "expires_at_ns": i64::MAX, "break_glass": false,
        });
        let path = dir.path().join("lake.duckdb");
        let found = for_pending(&reader, &path, &request, &[], false, &[]);
        assert_eq!(found["reason"], "autopilot_policy", "{found}");
    }

    #[test]
    fn a_waiting_run_reads_its_approvals_and_its_expiry_from_the_store() {
        let (dir, store) = lake();
        let writer = store.writer().expect("a writer");
        writer
            .insert_run(&NewRun {
                id: "run-1".into(),
                registry_id: "reg-1".into(),
                params_json: None,
                queued_at_ns: 0,
                actor: None,
            })
            .expect("a run");
        drop(writer);
        let reader = store.read_only().expect("a reader");
        let path = dir.path().join("lake.duckdb");
        let people = [approver("bob", &[]), approver("carol", &[])];
        let decisions = [json!({"approver": "bob", "decision": "approved"})];
        let mut request = json!({
            "run_id": "run-1", "tier": "T1", "env": "dev", "quorum_required": 2,
            "requested_by": "dave", "expires_at_ns": i64::MAX, "break_glass": false,
        });
        assert_eq!(
            for_pending(&reader, &path, &request, &decisions, false, &people),
            Value::Null
        );
        let rejected = [json!({"approver": "carol", "decision": "rejected"})];
        let found = for_pending(
            &reader,
            &path,
            &request,
            &rejected,
            false,
            &[people[0].clone()],
        );
        assert_eq!(found["reason"], "approvers", "{found}");
        request["expires_at_ns"] = json!(1);
        let found = for_pending(&reader, &path, &request, &decisions, false, &people);
        assert_eq!(found["reason"], "expired", "{found}");
        request["break_glass"] = json!(true);
        let found = for_pending(&reader, &path, &request, &decisions, false, &people);
        assert_eq!(found, Value::Null);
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
        let request = json!({
            "run_id": "run-1", "tier": "T3", "env": "dev", "quorum_required": 2,
            "requested_by": "dave", "expires_at_ns": i64::MAX, "break_glass": false,
        });
        let path = dir.path().join("lake.duckdb");
        // No bindings file is next to the lake: the run resolves, unbound.
        let found = for_pending(&reader, &path, &request, &[], false, &[]);
        assert_eq!(found["reason"], "execution_binding", "{found}");

        // A binding of the run as it was asked for, on db-1, binds it.
        let vars = HashMap::from([("host".to_string(), "db-1".to_string())]);
        let (experiment, injected) = tumult_ingest::prepare_run(HOST_TOON, &vars).expect("a run");
        let hash = tumult_ingest::execution_policy::execution_hash(&experiment, &injected)
            .expect("a fingerprint");
        let bindings = json!([{"sha256": hash, "env": "dev", "target": null}]);
        std::fs::write(
            path.with_extension("execution-bindings.json"),
            bindings.to_string(),
        )
        .expect("a bindings file");
        let found = for_pending(&reader, &path, &request, &[], false, &[]);
        assert_eq!(found["reason"], "autopilot_policy", "{found}");
    }
}
