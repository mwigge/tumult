//! Approval storage (schema v7): `approval_requests` pins one run to exactly
//! one canonical content hash with a TTL; `approval_decisions` holds one row
//! per approver decision. T0 runs never gate and appear in neither table.
//! One approval releases a run ([`APPROVALS_REQUIRED`]).
//!
//! The same schema version extends `run_audit` with a per-run hash chain
//! (`prev_hash` / `new_hash`), making the trail tamper-evident like
//! `manual_experiment_audit`: every event hashes its own content plus the
//! previous link's hash, so rewriting or deleting an event breaks every
//! later link. Rows written before v7 carry NULL hashes and are treated as
//! legacy by [`Reader::verify_run_audit_chain`].
//!
//! Tier *classification* lives in `tumult_ingest::approvals` (it needs the
//! parsed experiment); this module stores the outcome.

use std::collections::BTreeMap;

use duckdb::params;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tumult_core::environment::{of_this_process, says_production};
use tumult_core::types::RunPeople;

use crate::error::{Refusal, StoreError};
use crate::sql;
use crate::{Reader, Writer};

/// The approvals that release a gated run or verify a manual record: one,
/// for a manual record from another person than the one who wrote it. The
/// one who asked for a run may approve it only outside production. A new request stores it as `quorum_required`. Versions before
/// 3.1.2 stored 2 for tier T3. Such a request is released by one approval
/// too, and keeps what it stored, so a report shows how an old run was
/// approved.
pub const APPROVALS_REQUIRED: i64 = 1;

/// `approval_decisions.decision` values.
pub mod decision {
    pub const APPROVED: &str = "approved";
    pub const REJECTED: &str = "rejected";
    /// An approval that no longer counts: the plan or a tool changed after
    /// it. The row keeps who gave it and when.
    pub const VOIDED: &str = "voided";
}

/// The exact content an approval approves: the definition source, the
/// template params, the target environment, the optional target selector
/// (ADR-013) and the tools the plan uses, each with its digest.
///
/// The pin covers the resolution *inputs*, not the resolved artifact:
/// `prepare_run` is a pure function of (`definition_toon`, `params`), so
/// pinning the inputs pins whatever the worker later resolves — while
/// avoiding the resolved `Experiment`'s nondeterministic serialization
/// (its `HashMap` fields iterate in random order). Any edit to any input
/// after approval changes the pin and the dispatch re-verification refuses.
#[derive(Serialize)]
pub struct CanonicalPin<'a> {
    pub definition_toon: &'a str,
    pub params: &'a BTreeMap<String, String>,
    pub env: &'a str,
    pub target: Option<&'a str>,
    /// `None` on a request stored before schema v36: it is left out of the
    /// text the pin covers, so the pin of such a request stays valid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<&'a BTreeMap<String, String>>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Lowercase SHA-256 hex of the canonical pin. `serde_json` serializes
/// struct fields in declaration order and [`BTreeMap`] keys sorted, so the
/// hash is deterministic across processes and map insertion orders.
#[must_use]
pub fn approval_pin(pin: &CanonicalPin<'_>) -> String {
    let json = serde_json::to_string(pin).unwrap_or_default();
    sha256_hex(json.as_bytes())
}

/// One link of the `run_audit` hash chain (schema v7). Fixed field order;
/// `None`s serialize as JSON nulls, so legacy-free rows hash deterministically.
#[derive(Serialize)]
struct AuditLink<'a> {
    run_id: &'a str,
    at_ns: i64,
    event: &'a str,
    detail: Option<&'a str>,
    actor: Option<&'a str>,
    prev_hash: Option<&'a str>,
}

/// The `new_hash` of one `run_audit` row: SHA-256 over the event content
/// and the previous link's hash (`None` for the first link of a run).
#[must_use]
pub fn audit_chain_hash(
    run_id: &str,
    at_ns: i64,
    event: &str,
    detail: Option<&str>,
    actor: Option<&str>,
    prev_hash: Option<&str>,
) -> String {
    let link = AuditLink {
        run_id,
        at_ns,
        event,
        detail,
        actor,
        prev_hash,
    };
    let json = serde_json::to_string(&link).unwrap_or_default();
    sha256_hex(json.as_bytes())
}

/// An approval request at insert time (`approval_requests`).
#[derive(Debug, Clone)]
pub struct ApprovalRequest {
    pub run_id: String,
    /// `T1` | `T2` | `T3` (T0 never gates).
    pub tier: String,
    pub pin_hash: String,
    pub env: String,
    pub target: Option<String>,
    /// [`APPROVALS_REQUIRED`].
    pub quorum_required: i64,
    pub requested_by: String,
    pub requested_at_ns: i64,
    pub expires_at_ns: i64,
    /// Each tool the plan uses and its digest. `None` stores no tools, as
    /// before schema v36.
    pub tools: Option<BTreeMap<String, String>>,
}

/// What a request binds, as the one who releases its run read it: the pin
/// and the number of the binding. The pin stays the same when a secret
/// changes; the number goes up with every new binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundTo {
    pub pin: String,
    pub binding: i64,
}

/// A release of a waiting run: what the person read, the tools a request
/// of an older version gets with it, and its audit event.
#[derive(Debug, Clone)]
pub struct Release {
    pub run_id: String,
    pub shown: BoundTo,
    /// The pin and the tools of a request stored before schema v36.
    pub missing_tools: Option<(String, BTreeMap<String, String>)>,
    /// Of a break-glass: the files of `process` arguments that changed
    /// since the request, which the run binds as they are now.
    pub files: Option<NewBinding>,
    /// Of a break-glass: a rule holds the run, so an approval on record can
    /// not start it.
    pub held: bool,
    /// The detail of the audit event.
    pub detail: Option<String>,
    pub actor: Option<String>,
}

/// What the request of a run that waits, or was about to start, binds from
/// now on: see [`Writer::bind_again`].
#[derive(Debug, Clone)]
pub struct NewBinding {
    pub run_id: String,
    /// What the request bound when it was read.
    pub old: BoundTo,
    pub pin_hash: String,
    pub tools: BTreeMap<String, String>,
    pub tier: String,
    /// The private fingerprint of the resolved plan.
    pub execution_hash: String,
    /// The audit event, and what changed in words.
    pub event: &'static str,
    pub detail: String,
    /// Who saw the change: the approver, or `None` for the worker.
    pub actor: Option<String>,
    /// The worker saw it, with the run in its hands. A person binds only a
    /// run that waits: another release may have queued it since they read.
    pub by_the_worker: bool,
}

impl NewBinding {
    /// The detail of the audit event of this binding, for `reason`.
    #[must_use]
    pub fn voided_for(&self, reason: &str) -> String {
        format!(
            "{reason}: pin {} is void, the request binds pin {}",
            self.old.pin, self.pin_hash
        )
    }

    /// What the request binds once this is stored.
    #[must_use]
    pub fn bound(&self) -> BoundTo {
        BoundTo {
            pin: self.pin_hash.clone(),
            binding: self.old.binding + 1,
        }
    }
}

/// One approver's decision (`approval_decisions`).
#[derive(Debug, Clone)]
pub struct ApprovalDecision {
    pub run_id: String,
    pub approver: String,
    /// [`decision::APPROVED`] | [`decision::REJECTED`].
    pub decision: String,
    pub note: Option<String>,
    pub decided_at_ns: i64,
    /// The daemon read the run and an operator says that it is not in
    /// production, so the person who asked for it may decide. `false` when
    /// that is not known.
    pub outside_production: bool,
}

impl ApprovalDecision {
    /// Whether the person who asked for a run in `env` may decide on it. The
    /// daemon decided it already; what this process knows itself is read
    /// once more, and a doubt refuses.
    fn requester_may_decide(&self, env: &str) -> bool {
        let own = of_this_process();
        self.outside_production
            && !says_production(env)
            && !own.is_some_and(|name| says_production(&name))
    }
}

/// Refuse a write that found no request with the binding that was read.
fn require_bound(found: usize) -> Result<(), StoreError> {
    if found == 1 {
        return Ok(());
    }
    Err(StoreError::Refused {
        reason: Refusal::BoundAgain,
    })
}

impl Writer {
    /// Persist a gated run: the run row in `pending_approval` state, its
    /// approval request, and the `requested` audit event (carrying tier,
    /// TTL and pin in `detail`), in one transaction. No work item is
    /// queued — dispatch happens via the approval flow (T10).
    ///
    /// # Errors
    /// Returns an error if any row fails to insert.
    pub fn insert_gated_run(
        &self,
        run: &crate::NewRun,
        req: &ApprovalRequest,
        detail: Option<&str>,
    ) -> Result<(), StoreError> {
        self.insert_gated_run_with_context(run, req, detail, None)
    }

    /// Persist a gated request and resolved execution fingerprint atomically.
    ///
    /// # Errors
    /// Returns an error if any request, run or audit write fails.
    pub fn insert_gated_run_with_context(
        &self,
        run: &crate::NewRun,
        req: &ApprovalRequest,
        detail: Option<&str>,
        context: Option<&str>,
    ) -> Result<(), StoreError> {
        self.insert_gated_run_by_agent(run, req, detail, context, None)
    }

    /// As [`Self::insert_gated_run_with_context`], with the
    /// `through_agent` audit event of a run asked for through an agent in
    /// the same transaction.
    ///
    /// # Errors
    /// Returns [`Refusal::AlreadyAsked`] for a run the lake has, and an error
    /// if any row or audit event cannot be persisted.
    pub fn insert_gated_run_by_agent(
        &self,
        run: &crate::NewRun,
        req: &ApprovalRequest,
        detail: Option<&str>,
        context: Option<&str>,
        agent: Option<&str>,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            self.require_new_run(&run.id)?;
            self.conn.execute(
                sql::runs::INSERT_RUN,
                params![
                    run.id,
                    run.registry_id,
                    crate::run_state::PENDING_APPROVAL,
                    run.params_json,
                    run.queued_at_ns
                ],
            )?;
            self.insert_approval_request(req)?;
            self.insert_run_audit(&run.id, "requested", detail, run.actor.as_deref())?;
            self.insert_run_extras(&run.id, context, agent, run.actor.as_deref())
        })
    }

    /// Record an approval request for a gated run.
    ///
    /// # Errors
    /// Returns an error if the row fails to insert.
    pub fn insert_approval_request(&self, req: &ApprovalRequest) -> Result<(), StoreError> {
        let tools = req.tools.as_ref().map(serde_json::to_string).transpose()?;
        self.conn.execute(
            sql::approvals::INSERT_REQUEST,
            params![
                req.run_id,
                req.tier,
                req.pin_hash,
                req.env,
                req.target,
                req.quorum_required,
                req.requested_by,
                req.requested_at_ns,
                req.expires_at_ns,
                tools
            ],
        )?;
        Ok(())
    }

    /// Record one approver's decision. Enforces the code-level invariants the
    /// index-free schema cannot: one decision per (run, approver), and in
    /// production, or when it is not known, never one of the requester.
    ///
    /// # Errors
    /// Returns [`StoreError::Refused`] on a duplicate decision or a
    /// self-approval attempt, and [`StoreError::NotFound`] when the run has
    /// no approval request.
    pub fn insert_approval_decision(&self, dec: &ApprovalDecision) -> Result<(), StoreError> {
        let request =
            crate::query_json_rows_bound(&self.conn, sql::approvals::REQUESTER, &[&dec.run_id])?;
        let Some(request) = request.first() else {
            return Err(StoreError::NotFound(format!(
                "no approval request for run {}",
                dec.run_id
            )));
        };
        let env = request["env"].as_str().unwrap_or_default();
        let asked_by = request["requested_by"].as_str();
        // Whoever asked while sign-in was off may be anyone, so no approval is
        // known to be one of another person.
        let nobody_known =
            dec.decision == decision::APPROVED && asked_by == Some(RunPeople::OPEN_REQUESTER);
        let may_have_asked =
            nobody_known || RunPeople::is_one_person(asked_by, Some(&dec.approver));
        if may_have_asked && !dec.requester_may_decide(env) {
            return Err(StoreError::Refused {
                reason: Refusal::SelfApproval {
                    approver: dec.approver.clone(),
                },
            });
        }
        let existing = crate::query_json_rows_bound(
            &self.conn,
            sql::approvals::DECISION_OF,
            &[&dec.run_id, &dec.approver],
        )?;
        if !existing.is_empty() {
            return Err(StoreError::Refused {
                reason: Refusal::AlreadyDecided {
                    approver: dec.approver.clone(),
                    run_id: dec.run_id.clone(),
                },
            });
        }
        self.conn.execute(
            sql::approvals::INSERT_DECISION,
            params![
                dec.run_id,
                dec.approver,
                dec.decision,
                dec.note,
                dec.decided_at_ns
            ],
        )?;
        Ok(())
    }

    /// Record a decision only while its run still awaits approval.
    /// Call on the serialized writer to prevent stale HTTP decisions.
    ///
    /// # Errors
    /// Returns an error for a non-pending run or an invalid decision.
    pub fn insert_pending_approval_decision(
        &self,
        dec: &ApprovalDecision,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            self.require_pending_approval(&dec.run_id)?;
            self.insert_approval_decision(dec)
        })
    }

    fn require_pending_approval(&self, run_id: &str) -> Result<(), StoreError> {
        let pending: i64 = self.conn.query_row(
            sql::approvals::COUNT_IN_STATE,
            params![run_id, crate::run_state::PENDING_APPROVAL],
            |row| row.get(0),
        )?;
        if pending != 1 {
            return Err(StoreError::Refused {
                reason: Refusal::NotAwaitingApproval,
            });
        }
        Ok(())
    }

    /// The plan or a tool of a run changed after it was asked for. Bind the
    /// request to what they are now, void every approval and break-glass
    /// of the run, and let it wait for a new approval, all in one
    /// transaction. The time the request ends stays.
    ///
    /// # Errors
    /// Returns [`StoreError::TransitionRefused`] when the run started or
    /// ended in the meantime, [`StoreError::Refused`] when it was bound anew,
    /// or does not wait any more for a person who binds it, and an error if
    /// a write fails.
    pub fn bind_again(&self, new: &NewBinding) -> Result<(), StoreError> {
        let tools = serde_json::to_string(&new.tools)?;
        crate::with_tx(&self.conn, || {
            if new.by_the_worker {
                let waits = self
                    .conn
                    .execute(sql::runs::WAIT_AGAIN, params![new.run_id])?;
                crate::runs::require_transition(waits, &new.run_id)?;
            } else {
                self.require_pending_approval(&new.run_id)?;
            }
            let BoundTo { pin, binding } = &new.old;
            let bound = self.conn.execute(
                sql::approvals::BIND_AGAIN,
                params![new.pin_hash, tools, new.tier, new.run_id, pin, binding],
            )?;
            require_bound(bound)?;
            self.conn
                .execute(sql::approvals::VOID_APPROVALS, params![new.run_id])?;
            // A request from before the fingerprints has none to replace.
            self.conn
                .execute(sql::runs::DROP_EXECUTION_PIN, params![new.run_id])?;
            self.conn.execute(
                sql::runs::INSERT_EXECUTION_PIN,
                params![new.run_id, new.execution_hash],
            )?;
            self.insert_run_audit(
                &new.run_id,
                new.event,
                Some(&new.detail),
                new.actor.as_deref(),
            )
        })
    }

    /// Approve a waiting run by `decision` and write the audit event, in one
    /// transaction with the check that the request still binds what the
    /// approver read. An approval of the same person on record stands.
    ///
    /// # Errors
    /// Returns [`StoreError::Refused`] when the run does not wait, when the
    /// request changed since it was read, or for a self-approval.
    pub fn approve_as_read(
        &self,
        decision: &ApprovalDecision,
        release: &Release,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            self.release_as_read(release)?;
            match self.insert_approval_decision(decision) {
                Err(StoreError::Refused {
                    reason: Refusal::AlreadyDecided { .. },
                }) => {}
                recorded => recorded?,
            }
            self.insert_run_audit(
                &release.run_id,
                "approved",
                release.detail.as_deref(),
                release.actor.as_deref(),
            )
        })
    }

    /// Let `by` start a waiting run without an approval, for
    /// `justification`, and write the audit event: as
    /// [`Self::approve_as_read`], in one transaction with its checks.
    ///
    /// # Errors
    /// As [`Self::approve_as_read`], and [`Refusal::ApprovalStands`] when an
    /// approval of the run stands and can start it: no rule holds the run,
    /// and no file changed since the request.
    pub fn break_glass_as_read(
        &self,
        by: &str,
        justification: &str,
        release: &Release,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            self.release_as_read(release)?;
            let run_id = &release.run_id;
            let standing = self.count(
                sql::approvals::COUNT_STANDING,
                params![run_id, crate::runs::now_ns()],
            )?;
            if standing > 0 && !release.held && release.files.is_none() {
                return Err(StoreError::Refused {
                    reason: Refusal::ApprovalStands {
                        run_id: run_id.clone(),
                    },
                });
            }
            self.mark_break_glass(run_id, by, justification)?;
            self.insert_run_audit(
                run_id,
                "overridden",
                release.detail.as_deref(),
                release.actor.as_deref(),
            )?;
            match &release.files {
                Some(files) => self.bind_files(files),
                None => Ok(()),
            }
        })
    }

    /// Bind the files of `process` arguments that changed to a run whose
    /// glass is broken, and keep the glass broken: see
    /// [`Self::bind_files_again`]. Caller owns the enclosing transaction.
    fn bind_files(&self, new: &NewBinding) -> Result<(), StoreError> {
        let BoundTo { pin, binding } = &new.old;
        let tools = serde_json::to_string(&new.tools)?;
        let bound = self.conn.execute(
            sql::approvals::BIND_FILES,
            params![new.pin_hash, tools, new.run_id, pin, binding],
        )?;
        require_bound(bound)?;
        self.conn
            .execute(sql::approvals::VOID_APPROVALS, params![new.run_id])?;
        let (detail, actor) = (Some(new.detail.as_str()), new.actor.as_deref());
        self.insert_run_audit(&new.run_id, "files_bound_again", detail, actor)
    }

    /// The files of `process` arguments changed after the glass of a run was
    /// broken. Bind them as they are now, write that to the audit trail and
    /// let the run go on: the request binds [`NewBinding::bound`] now.
    ///
    /// # Errors
    /// Returns [`StoreError::TransitionRefused`] when the worker does not
    /// have the run in its hands any more, as after a stop,
    /// [`StoreError::Refused`] when the request was used or bound anew in the
    /// meantime or its glass is not broken, and an error if a write fails.
    pub fn bind_files_again(&self, new: &NewBinding) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let validating = self.count(
                sql::approvals::COUNT_IN_STATE,
                params![new.run_id, crate::run_state::VALIDATING],
            )?;
            crate::runs::require_transition(
                usize::try_from(validating).unwrap_or_default(),
                &new.run_id,
            )?;
            self.bind_files(new)
        })
    }

    /// Queue the released run `run_id`, whose request binds `released`, and
    /// write the audit event, in one transaction with the check that it
    /// still binds that.
    ///
    /// # Errors
    /// Returns [`StoreError::TransitionRefused`] when the run does not wait
    /// any more, [`StoreError::Refused`] when its request was bound anew
    /// after the release was read, and an error if a write fails.
    pub fn queue_as_released(&self, run_id: &str, released: &BoundTo) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let queued = crate::run_state::QUEUED;
            let changed = self
                .conn
                .execute(&sql::runs::set_state(), params![queued, run_id, queued])?;
            crate::runs::require_transition(changed, run_id)?;
            self.require_bound_to(run_id, released)?;
            self.insert_run_audit(run_id, "dispatch_queued", None, None)
        })
    }

    /// Refuse a write when the request of the run `run_id` binds something
    /// else than `read`.
    fn require_bound_to(&self, run_id: &str, read: &BoundTo) -> Result<(), StoreError> {
        let bound = self.count(
            sql::approvals::COUNT_BOUND,
            params![run_id, read.pin, read.binding],
        )?;
        require_bound(usize::try_from(bound).unwrap_or_default())
    }

    /// Refuse a release of a run that does not wait, or whose request binds
    /// something else than what the person read; then give a request of an
    /// older version its tools. Caller owns the enclosing transaction.
    fn release_as_read(&self, release: &Release) -> Result<(), StoreError> {
        let Release { run_id, shown, .. } = release;
        self.require_pending_approval(run_id)?;
        self.require_bound_to(run_id, shown)?;
        let Some((pin, tools)) = &release.missing_tools else {
            return Ok(());
        };
        let tools = serde_json::to_string(tools)?;
        let given = self.conn.execute(
            sql::approvals::BIND_TOOLS,
            params![pin, tools, run_id, shown.pin],
        )?;
        crate::runs::require_transition(given, run_id)
    }

    /// Write the audit event `rollback_tools_changed` when a tool of `now`,
    /// the tools of the rollback of the run `run_id`, is not the one its
    /// request binds. A run whose request knows no tools gets none.
    ///
    /// # Errors
    /// Returns an error if a statement fails.
    pub fn note_tools_of_rollback(
        &self,
        run_id: &str,
        now: &BTreeMap<String, String>,
    ) -> Result<(), StoreError> {
        let stored = self.query_json_rows_bound(sql::approvals::REQUEST, &[run_id])?;
        let Some(bound) = stored.first().and_then(|row| row["tools"].as_object()) else {
            return Ok(());
        };
        let changed: Vec<&str> = now
            .iter()
            .filter(|(name, digest)| {
                bound.get(*name).and_then(serde_json::Value::as_str) != Some(digest.as_str())
            })
            .map(|(name, _)| name.as_str())
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        let detail = format!(
            "the rollback uses the tools of now; not as approved: {}",
            changed.join(", ")
        );
        self.insert_run_audit(run_id, "rollback_tools_changed", Some(&detail), None)
    }

    fn count(&self, sql: &str, params: impl duckdb::Params) -> Result<i64, StoreError> {
        Ok(self.conn.query_row(sql, params, |row| row.get(0))?)
    }

    /// Override only while the run still awaits approval.
    ///
    /// # Errors
    /// Returns an error for a non-pending run or a failed update.
    pub fn mark_pending_break_glass(
        &self,
        run_id: &str,
        by: &str,
        justification: &str,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            self.require_pending_approval(run_id)?;
            self.mark_break_glass(run_id, by, justification)
        })
    }

    /// Stamp the approval consumed — single-use: one dispatch consumes one
    /// approval, a second run needs a fresh approval (ADR-013).
    ///
    /// # Errors
    /// Returns an error if the update fails.
    pub fn consume_approval(&self, run_id: &str, consumed_at_ns: i64) -> Result<(), StoreError> {
        self.conn
            .execute(sql::approvals::CONSUME, params![consumed_at_ns, run_id])?;
        Ok(())
    }

    /// Mark the request overridden by break-glass (admin override with
    /// mandatory justification, ADR-013).
    ///
    /// # Errors
    /// Returns an error if the update fails.
    pub fn mark_break_glass(
        &self,
        run_id: &str,
        by: &str,
        justification: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            sql::approvals::BREAK_GLASS,
            params![by, justification, run_id],
        )?;
        Ok(())
    }
}

/// The approver the record of a request names, from its `requested_by` and
/// the `approvers` in the order they approved it.
#[must_use]
pub fn approver_that_counts(row: &serde_json::Value) -> Option<String> {
    let approvers: Vec<&str> = row["approvers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect();
    RunPeople::approver_that_counts(row["requested_by"].as_str(), &approvers).map(str::to_string)
}

/// The audit event of a run that starts with no approval because its test is
/// allowed. Its detail says who allowed it, where and when.
pub const ALLOWED_TEST: &str = "allowed_test";

impl Reader {
    /// The approval request for a run, or `None` (T0 runs have none).
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn approval_request(&self, run_id: &str) -> Result<Option<serde_json::Value>, StoreError> {
        let rows = self.query_json_rows_bound(sql::approvals::REQUEST, &[run_id])?;
        Ok(rows.into_iter().next())
    }

    /// Whether an approval of the run stands at `now_ns`: given, not void
    /// and in time.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn approval_stands(&self, run_id: &str, now_ns: i64) -> Result<bool, StoreError> {
        let count: i64 = self.conn.query_row(
            sql::approvals::COUNT_STANDING,
            params![run_id, now_ns],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// All decisions on a run, oldest first.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn approval_decisions(&self, run_id: &str) -> Result<Vec<serde_json::Value>, StoreError> {
        self.query_json_rows_bound(sql::approvals::DECISIONS, &[run_id])
    }

    /// Who asked for a run and who let it start: the requester, the one
    /// whose approval counts, and the admin who broke the glass. A run that
    /// asked for no approval names who asked, and why it needed none.
    ///
    /// # Errors
    /// Returns an error if a query fails.
    pub fn run_people(&self, run_id: &str) -> Result<RunPeople, StoreError> {
        let text = |value: &serde_json::Value| value.as_str().map(str::to_string);
        let Some(request) = self.approval_request(run_id)? else {
            let asked = self.query_json_rows_bound(sql::approvals::ASKED_BY, &[run_id])?;
            let allowed = self.query_json_rows_bound(sql::approvals::ALLOWED, &[run_id])?;
            return Ok(RunPeople {
                requested_by: asked.first().and_then(|row| text(&row["actor"])),
                allowed: allowed.first().and_then(|row| text(&row["detail"])),
                ..RunPeople::default()
            });
        };
        let break_glass_by = text(&request["break_glass_by"]);
        let decisions = self.approval_decisions(run_id)?;
        let rejected = |one: &serde_json::Value| one["decision"] == decision::REJECTED;
        // Break-glass starts a run without the approval, and a rejected run
        // never started.
        let released = break_glass_by.is_none() && !decisions.iter().any(rejected);
        let approvers: Vec<&str> = decisions
            .iter()
            .filter(|one| released && one["decision"] == decision::APPROVED)
            .filter_map(|one| one["approver"].as_str())
            .collect();
        let requested_by = text(&request["requested_by"]);
        let approved_by = RunPeople::approver_that_counts(requested_by.as_deref(), &approvers);
        Ok(RunPeople {
            approved_by: approved_by.map(str::to_string),
            requested_by,
            break_glass_by,
            allowed: None,
        })
    }

    /// The approval queue: `pending_approval` runs joined with their request,
    /// definition name, and the count of approvals collected so far.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn approvals_queue(&self) -> Result<Vec<serde_json::Value>, StoreError> {
        self.query_json_rows(sql::approvals::QUEUE)
    }

    /// The runs that started with no approval because their test is allowed,
    /// newest first, at most `limit`: those of `envs`, or of every
    /// environment when it is empty, that started from `from_ns` to
    /// `until_ns`. Each has `run_id`, `definition_name`, `env`,
    /// `started_at_ns`, `run_state`, and in `allowed` who allowed the test,
    /// where and when.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn allowed_runs(
        &self,
        limit: u32,
        envs: &[String],
        (from_ns, until_ns): (i64, i64),
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        let period = [from_ns.to_string(), until_ns.to_string()];
        let binds: Vec<&str> = period.iter().chain(envs).map(String::as_str).collect();
        self.query_json_rows_bound(&sql::approvals::allowed_runs(limit, envs.len()), &binds)
    }

    /// Every approval request with its run's definition name and decision
    /// count, newest first — the R2 evidence pack's approval-chain source.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn approvals_list(&self, limit: u32) -> Result<Vec<serde_json::Value>, StoreError> {
        let mut rows = self.query_json_rows(&sql::approvals::requests(limit))?;
        for row in &mut rows {
            let approved_by = approver_that_counts(row);
            row["approved_by"] = serde_json::json!(approved_by);
        }
        Ok(rows)
    }

    /// Gated runs whose approval TTL has lapsed (`now_ns` > `expires_at_ns`)
    /// and that are still waiting — the expiry sweeper's input.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn expired_pending_approvals(&self, now_ns: i64) -> Result<Vec<String>, StoreError> {
        let rows = self.query_json_rows(&sql::approvals::expired_pending(now_ns))?;
        Ok(rows
            .iter()
            .filter_map(|r| r["run_id"].as_str().map(str::to_string))
            .collect())
    }

    /// Re-verify a run's audit hash chain (schema v7). Legacy rows (NULL
    /// `new_hash`, written before v7) are skipped; the first chained row may
    /// legitimately have a NULL `prev_hash`. Returns `false` if any link's
    /// stored hash does not recompute, or a link's `prev_hash` does not equal
    /// the previous link's `new_hash` — i.e. the trail was tampered with.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn verify_run_audit_chain(&self, run_id: &str) -> Result<bool, StoreError> {
        let rows = self.query_json_rows_bound(sql::approvals::AUDIT_CHAIN, &[run_id])?;
        let mut expected_prev: Option<String> = None;
        for row in rows {
            let Some(new_hash) = row["new_hash"].as_str() else {
                continue; // legacy pre-v7 row
            };
            let prev_hash = row["prev_hash"].as_str();
            if prev_hash != expected_prev.as_deref() {
                return Ok(false);
            }
            let recomputed = audit_chain_hash(
                run_id,
                row["at_ns"].as_i64().unwrap_or(0),
                row["event"].as_str().unwrap_or_default(),
                row["detail"].as_str(),
                row["actor"].as_str(),
                prev_hash,
            );
            if recomputed != new_hash {
                return Ok(false);
            }
            expected_prev = Some(new_hash.to_string());
        }
        Ok(true)
    }
}
