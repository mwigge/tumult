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

use crate::error::{Refusal, StoreError};
use crate::sql;
use crate::{Reader, Writer};

/// The approvals that release a gated run or verify a manual record: one,
/// from another person than the one who asked for the run or wrote the
/// record. A new request stores it as `quorum_required`. Versions before
/// 3.1.2 stored 2 for tier T3. Such a request is released by one approval
/// too, and keeps what it stored, so a report shows how an old run was
/// approved.
pub const APPROVALS_REQUIRED: i64 = 1;

/// `approval_decisions.decision` values.
pub mod decision {
    pub const APPROVED: &str = "approved";
    pub const REJECTED: &str = "rejected";
}

/// The exact content an approval approves: the definition source, the
/// template params, the target environment, and the optional target
/// selector (ADR-013).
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
    /// Returns an error if any row or audit event cannot be persisted.
    pub fn insert_gated_run_by_agent(
        &self,
        run: &crate::NewRun,
        req: &ApprovalRequest,
        detail: Option<&str>,
        context: Option<&str>,
        agent: Option<&str>,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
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
                req.expires_at_ns
            ],
        )?;
        Ok(())
    }

    /// Record one approver's decision. Enforces the code-level invariants the
    /// index-free schema cannot: one decision per (run, approver), and
    /// segregation of duties — the approver never equals the requester.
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
        if request["requested_by"].as_str() == Some(dec.approver.as_str()) {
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
            sql::approvals::COUNT_PENDING_RUN,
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

impl Reader {
    /// The approval request for a run, or `None` (T0 runs have none).
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn approval_request(&self, run_id: &str) -> Result<Option<serde_json::Value>, StoreError> {
        let rows = self.query_json_rows_bound(sql::approvals::REQUEST, &[run_id])?;
        Ok(rows.into_iter().next())
    }

    /// All decisions on a run, oldest first.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn approval_decisions(&self, run_id: &str) -> Result<Vec<serde_json::Value>, StoreError> {
        self.query_json_rows_bound(sql::approvals::DECISIONS, &[run_id])
    }

    /// The approval queue: `pending_approval` runs joined with their request,
    /// definition name, and the count of approvals collected so far.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn approvals_queue(&self) -> Result<Vec<serde_json::Value>, StoreError> {
        self.query_json_rows(sql::approvals::QUEUE)
    }

    /// Every approval request with its run's definition name and decision
    /// count, newest first — the R2 evidence pack's approval-chain source.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn approvals_list(&self, limit: u32) -> Result<Vec<serde_json::Value>, StoreError> {
        self.query_json_rows(&sql::approvals::requests(limit))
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
