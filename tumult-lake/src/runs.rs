//! Daemon-run storage (schema v5): the `run_registry` of validated `.toon`
//! definitions, the `runs` state machine, and the append-only `run_audit`
//! trail.
//!
//! All mutations go through [`Writer`] (the daemon's single-writer channel
//! rides them, like every other write); reads go through [`Reader`] and back
//! the `/api/runs*` endpoints and startup orphan reconciliation.

use duckdb::params;
use serde::{Deserialize, Serialize};

use crate::error::StoreError;
use crate::sql;
use crate::{Reader, Writer};

/// Run states (`runs.state`). The happy path is
/// `queued → validating → running → passed|deviated|failed|aborted`;
/// `stopping` is the e-stop transition, `orphaned` / `rollback_pending`
/// the crash-recovery states. T10 adds `pending_approval` as a value-level
/// addition — no schema change required.
pub mod run_state {
    pub const QUEUED: &str = "queued";
    pub const VALIDATING: &str = "validating";
    pub const RUNNING: &str = "running";
    pub const STOPPING: &str = "stopping";
    pub const PASSED: &str = "passed";
    pub const DEVIATED: &str = "deviated";
    pub const FAILED: &str = "failed";
    pub const ABORTED: &str = "aborted";
    pub const ORPHANED: &str = "orphaned";
    pub const ROLLBACK_PENDING: &str = "rollback_pending";
    /// T10: gated runs wait here until one person approves them.
    pub const PENDING_APPROVAL: &str = "pending_approval";
    /// T10 terminal: an approver rejected the request.
    pub const REJECTED: &str = "rejected";
    /// T10 terminal: the approval TTL lapsed before dispatch.
    pub const EXPIRED: &str = "expired";

    /// States in which a run from a previous process lifetime is an orphan:
    /// the daemon owning it is gone (only one daemon owns the store).
    /// `pending_approval` is deliberately NOT active — no execution is in
    /// flight, nothing to roll back, and the request survives the restart
    /// (an approval after restart dispatches from the stored request row).
    pub const ACTIVE: [&str; 6] = [
        QUEUED,
        VALIDATING,
        RUNNING,
        STOPPING,
        ORPHANED,
        ROLLBACK_PENDING,
    ];

    /// Terminal states (a run in one of these can never transition again).
    pub const TERMINAL: [&str; 6] = [PASSED, DEVIATED, FAILED, ABORTED, REJECTED, EXPIRED];

    /// States a run is marked started from: it has not run a step yet.
    pub const STARTABLE: [&str; 2] = [QUEUED, VALIDATING];

    /// States a stop request moves a run from: a run that has not started
    /// is aborted, one that runs is stopping. A run that waits for its
    /// approval is aborted too.
    pub const STOPPABLE: [&str; 5] = [QUEUED, VALIDATING, RUNNING, STOPPING, PENDING_APPROVAL];

    /// States a failure of the daemon moves a run from: a run that has not
    /// started has failed, one that ran waits for its rollback.
    pub const FAILABLE: [&str; 4] = [QUEUED, VALIDATING, RUNNING, STOPPING];

    /// The state a run ends in, by the status of its journal.
    #[must_use]
    pub fn of_status(status: &tumult_core::types::ExperimentStatus) -> &'static str {
        use tumult_core::types::ExperimentStatus;
        match status {
            ExperimentStatus::Completed => PASSED,
            ExperimentStatus::Deviated => DEVIATED,
            ExperimentStatus::Failed => FAILED,
            ExperimentStatus::Aborted
            | ExperimentStatus::Interrupted
            | ExperimentStatus::Halted => ABORTED,
        }
    }

    /// The outcome of a GameDay campaign whose steps ended in `states`: a
    /// failed or orphaned step fails the campaign; else it passed when the
    /// share of the steps that passed meets `pass_threshold`, and deviated
    /// when it does not.
    #[must_use]
    pub fn campaign_outcome(states: &[&str], pass_threshold: f64) -> &'static str {
        if states.iter().any(|s| matches!(*s, FAILED | ORPHANED)) {
            return FAILED;
        }
        let passed = states.iter().filter(|s| **s == PASSED).count();
        #[allow(clippy::cast_precision_loss)]
        let fraction = passed as f64 / states.len().max(1) as f64;
        if fraction >= pass_threshold {
            PASSED
        } else {
            DEVIATED
        }
    }
}

/// `runs.rollback_status` values.
pub mod rollback_status {
    pub const NOT_NEEDED: &str = "not_needed";
    pub const COMPLETED: &str = "completed";
    pub const FAILED: &str = "failed";
}

/// A validated experiment definition in `run_registry`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisteredDefinition {
    pub id: String,
    pub name: String,
    pub definition_toon: String,
    pub content_hash: String,
    pub registered_at_ns: i64,
    pub registered_by: Option<String>,
}

/// A run record at enqueue time (`runs`).
#[derive(Debug, Clone)]
pub struct NewRun {
    pub id: String,
    pub registry_id: String,
    pub params_json: Option<String>,
    pub queued_at_ns: i64,
    /// The authenticated identity that enqueued the run (schema v6
    /// `run_audit.actor`); `None` when unauthenticated/system.
    pub actor: Option<String>,
}

pub(crate) fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64)
}

impl Writer {
    /// Link a run to its parent campaign (`runs.gameday_id`, schema v12).
    ///
    /// # Errors
    /// Returns an error if the update fails.
    pub fn set_run_gameday(&self, run_id: &str, gameday_id: &str) -> Result<(), StoreError> {
        self.conn
            .execute(sql::runs::SET_GAMEDAY, params![gameday_id, run_id])?;
        Ok(())
    }

    /// The active campaign parent for one gameday definition, if any
    /// (`runs.gameday_id IS NULL` in any genuinely-active state). Called on
    /// the single-writer path so `POST /api/gamedays/{id}/runs` checks and
    /// inserts atomically — two concurrent launches cannot both win.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn active_gameday_campaign(
        &self,
        registry_id: &str,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        Ok(self
            .query_json_rows_bound(&sql::runs::active_campaign(), &[registry_id])?
            .into_iter()
            .next())
    }

    /// Insert a registry definition (callers dedup by `content_hash` first).
    ///
    /// # Errors
    /// Returns an error if the row fails to insert.
    pub fn register_definition(&self, def: &RegisteredDefinition) -> Result<(), StoreError> {
        self.conn.execute(
            sql::runs::INSERT_DEFINITION,
            params![
                def.id,
                def.name,
                def.definition_toon,
                def.content_hash,
                def.registered_at_ns,
                def.registered_by
            ],
        )?;
        Ok(())
    }

    /// Register a GameDay definition (`kind = 'gameday'`): the stored
    /// `definition_toon` is the JSON envelope with the campaign TOON and the
    /// resolved experiment registry ids (see `tumult_api::gamedays`).
    ///
    /// # Errors
    /// Returns an error if the row fails to insert.
    pub fn register_gameday_definition(
        &self,
        def: &RegisteredDefinition,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            sql::runs::INSERT_GAMEDAY_DEFINITION,
            params![
                def.id,
                def.name,
                def.definition_toon,
                def.content_hash,
                def.registered_at_ns,
                def.registered_by
            ],
        )?;
        Ok(())
    }

    /// Enqueue a run (state `queued`) and record the `enqueued` audit event.
    ///
    /// # Errors
    /// Returns an error if the rows fail to insert.
    pub fn insert_run(&self, run: &NewRun) -> Result<(), StoreError> {
        self.insert_run_with_context(run, None)
    }

    /// Enqueue a run and its immutable environment/fingerprint in one transaction.
    ///
    /// # Errors
    /// Returns an error if any row or audit event cannot be persisted.
    pub fn insert_run_with_context(
        &self,
        run: &NewRun,
        context: Option<&str>,
    ) -> Result<(), StoreError> {
        self.insert_run_by_agent(run, context, None)
    }

    /// Enqueue a run, its context and, for a run asked for through an
    /// agent, the `through_agent` audit event, all in one transaction.
    /// `agent` is the detail of that event. When any row fails, no row is
    /// kept.
    ///
    /// # Errors
    /// Returns [`crate::Refusal::AlreadyAsked`] for a run the lake has, and
    /// an error if any row or audit event cannot be persisted.
    pub fn insert_run_by_agent(
        &self,
        run: &NewRun,
        context: Option<&str>,
        agent: Option<&str>,
    ) -> Result<(), StoreError> {
        self.insert_allowed_run(run, context, agent, None)
    }

    /// As [`Self::insert_run_by_agent`], for a run that starts with no
    /// approval because its test is allowed. `allowed` says who allowed it,
    /// where and when: the detail of the `allowed_test` audit event, in the
    /// same transaction.
    ///
    /// # Errors
    /// See [`Self::insert_run_by_agent`].
    pub fn insert_allowed_run(
        &self,
        run: &NewRun,
        context: Option<&str>,
        agent: Option<&str>,
        allowed: Option<&str>,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            self.require_new_run(&run.id)?;
            self.conn.execute(
                sql::runs::INSERT_RUN,
                params![
                    run.id,
                    run.registry_id,
                    run_state::QUEUED,
                    run.params_json,
                    run.queued_at_ns
                ],
            )?;
            self.insert_run_audit(&run.id, "enqueued", None, run.actor.as_deref())?;
            self.insert_run_extras(&run.id, context, agent, run.actor.as_deref())?;
            if let Some(allowed) = allowed {
                self.insert_run_audit(
                    &run.id,
                    crate::approvals::ALLOWED_TEST,
                    Some(allowed),
                    run.actor.as_deref(),
                )?;
            }
            Ok(())
        })
    }

    /// Refuse a second run with the id `run_id`. Caller owns the enclosing
    /// transaction.
    pub(crate) fn require_new_run(&self, run_id: &str) -> Result<(), StoreError> {
        let known: i64 = self
            .conn
            .query_row(sql::runs::COUNT_RUN, params![run_id], |row| row.get(0))?;
        if known == 0 {
            return Ok(());
        }
        Err(StoreError::Refused {
            reason: crate::Refusal::AlreadyAsked {
                run_id: run_id.to_string(),
            },
        })
    }

    /// The context and the agent of a new run. Caller owns the enclosing
    /// transaction.
    pub(crate) fn insert_run_extras(
        &self,
        run_id: &str,
        context: Option<&str>,
        agent: Option<&str>,
        actor: Option<&str>,
    ) -> Result<(), StoreError> {
        if let Some(context) = context {
            self.insert_run_context(run_id, context, actor)?;
        }
        if let Some(agent) = agent {
            self.insert_run_audit(run_id, "through_agent", Some(agent), actor)?;
        }
        Ok(())
    }

    /// Persist the private credential verifier separately from the public,
    /// hash-chained environment context. Caller owns the enclosing transaction.
    pub(crate) fn insert_run_context(
        &self,
        run_id: &str,
        context: &str,
        actor: Option<&str>,
    ) -> Result<(), StoreError> {
        let mut context: serde_json::Value = serde_json::from_str(context)?;
        let fields = context
            .as_object_mut()
            .ok_or_else(|| StoreError::Internal("execution context must be an object".into()))?;
        if let Some(hash) = fields.remove("execution_hash") {
            let hash = hash.as_str().ok_or_else(|| {
                StoreError::Internal("execution fingerprint must be a string".into())
            })?;
            self.conn
                .execute(sql::runs::INSERT_EXECUTION_PIN, params![run_id, hash])?;
        }
        self.insert_run_audit(
            run_id,
            "requested_context",
            Some(&serde_json::to_string(&context)?),
            actor,
        )
    }

    /// Transition a run to `state` (no timestamp side effects) and record an
    /// audit event named after the state.
    ///
    /// # Errors
    /// Returns an error if the update fails.
    pub fn set_run_state(&self, run_id: &str, state: &str) -> Result<(), StoreError> {
        self.set_run_state_with(run_id, state, None, None, None)
    }

    /// Like [`Self::set_run_state`] with an explicit audit event + detail
    /// (e.g. `stop_requested`, `orphan_detected`) and the authenticated
    /// identity behind the transition (`actor`; `None` for system events).
    ///
    /// # Errors
    /// Returns an error if the update fails.
    pub fn set_run_state_with(
        &self,
        run_id: &str,
        state: &str,
        audit_event: Option<&str>,
        audit_detail: Option<&str>,
        actor: Option<&str>,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let changed = self
                .conn
                .execute(&sql::runs::set_state(), params![state, run_id, state])?;
            require_transition(changed, run_id)?;
            self.insert_run_audit(run_id, audit_event.unwrap_or(state), audit_detail, actor)
        })
    }

    /// Mark a run `running` and stamp `started_at_ns`. `experiment_id` (the
    /// journal's id, linking the run's OTLP telemetry) is known only after
    /// execution begins, so callers pass `None` here and supply it to
    /// [`Self::finish_run`]; `COALESCE` keeps whichever arrives first.
    ///
    /// # Errors
    /// Returns an error if the update fails.
    pub fn mark_run_started(
        &self,
        run_id: &str,
        experiment_id: Option<&str>,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let changed = self.conn.execute(
                &sql::runs::mark_started(),
                params![run_state::RUNNING, now_ns(), experiment_id, run_id],
            )?;
            require_transition(changed, run_id)?;
            self.insert_run_audit(run_id, "started", experiment_id, None)
        })
    }

    /// Claim a queued run for validation without resurrecting a stopped run.
    ///
    /// # Errors
    /// Returns an error if the run is no longer queued or persistence fails.
    pub fn claim_run(&self, run_id: &str) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let changed = self.conn.execute(sql::runs::CLAIM, params![run_id])?;
            require_transition(changed, run_id)?;
            self.insert_run_audit(run_id, "validating", None, None)
        })
    }

    /// Atomically persist cleanup bindings, consume approval and mark execution
    /// started. No provider may run unless this transaction commits.
    /// `experiment_id` is the id the evidence of the run gets: from here on
    /// no import may bring a journal with it.
    ///
    /// # Errors
    /// Returns an error for cancellation, an approval that expired, was used,
    /// was voided or binds something else than `approval`, or store failure.
    pub fn begin_run_execution(
        &self,
        run_id: &str,
        plan_json: &str,
        approval: Option<&crate::BoundTo>,
        experiment_id: Option<&str>,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let now = now_ns();
            let changed = self.conn.execute(
                sql::runs::BEGIN_EXECUTION,
                params![now, experiment_id, run_id],
            )?;
            require_transition(changed, run_id)?;
            if let Some(crate::BoundTo { pin, binding }) = approval {
                let changed = self.conn.execute(
                    sql::runs::CONSUME_PINNED_APPROVAL,
                    params![now, run_id, pin, binding, now],
                )?;
                require_transition(changed, run_id)?;
                self.insert_run_audit(run_id, "consumed", Some(pin), None)?;
            }
            self.conn
                .execute(sql::runs::INSERT_RECOVERY_PLAN, params![run_id, plan_json])?;
            self.insert_run_audit(run_id, "started", None, None)
        })
    }

    /// Store `plan_json` as the recovery plan of the run `run_id`, in place
    /// of the one it has. A run of an early version has none.
    ///
    /// # Errors
    /// Returns an error if the write fails.
    pub fn store_recovery_plan(&self, run_id: &str, plan_json: &str) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let changed = self
                .conn
                .execute(sql::runs::UPDATE_RECOVERY_PLAN, params![plan_json, run_id])?;
            if changed == 0 {
                self.conn
                    .execute(sql::runs::INSERT_RECOVERY_PLAN, params![run_id, plan_json])?;
            }
            Ok(())
        })
    }

    /// Mark in the recovery plan of the run `run_id` that `claims` claims of the
    /// run count for its next look: one that is gone does not tell then.
    ///
    /// # Errors
    /// Returns an error if the write fails.
    pub fn mark_claims_open(&self, run_id: &str, claims: usize) -> Result<(), StoreError> {
        let patch = format!(r#"{{"traces":{{"open_claims":{claims}}}}}"#);
        self.conn
            .execute(sql::runs::PATCH_RECOVERY_PLAN, params![patch, run_id])?;
        Ok(())
    }

    /// Durably stop a run, checking its current state on the single writer.
    ///
    /// # Errors
    /// Returns an error if the run ended before the stop was persisted.
    pub fn request_run_stop(&self, run_id: &str, actor: Option<&str>) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let changed = self
                .conn
                .execute(&sql::runs::request_stop(), params![now_ns(), run_id])?;
            require_transition(changed, run_id)?;
            self.insert_run_audit(run_id, "stop_requested", None, actor)?;
            let state: String = self
                .conn
                .query_row(sql::runs::STATE, params![run_id], |row| row.get(0))?;
            self.insert_run_audit(run_id, &state, None, actor)
        })
    }

    /// Record failure without overwriting a cancellation. Started runs remain
    /// eligible for restart cleanup instead of losing their fault ownership.
    ///
    /// # Errors
    /// Returns an error if persistence fails.
    pub fn fail_run(&self, run_id: &str, error: &str) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let changed = self
                .conn
                .execute(&sql::runs::fail(), params![error, now_ns(), run_id])?;
            if changed == 0 {
                return Ok(());
            }
            self.insert_run_audit(run_id, "execution_failed", Some(error), None)
        })
    }

    /// Terminally finish a run: stamps `ended_at_ns`, links the journal's
    /// `experiment_id` when supplied, records the rollback outcome and/or
    /// error, and audits the terminal state.
    ///
    /// # Errors
    /// Returns an error if the update fails.
    pub fn finish_run(
        &self,
        run_id: &str,
        state: &str,
        experiment_id: Option<&str>,
        rollback_status: Option<&str>,
        error: Option<&str>,
    ) -> Result<(), StoreError> {
        self.finish_run_by(run_id, state, experiment_id, rollback_status, error, None)
    }

    /// [`Writer::finish_run`], with the terminal audit event naming
    /// `actor`: the person who ended the run, as an approver who rejects
    /// it. The run gets one terminal event either way.
    ///
    /// # Errors
    /// Returns an error if the update fails.
    pub fn finish_run_by(
        &self,
        run_id: &str,
        state: &str,
        experiment_id: Option<&str>,
        rollback_status: Option<&str>,
        error: Option<&str>,
        actor: Option<&str>,
    ) -> Result<(), StoreError> {
        crate::with_tx(&self.conn, || {
            let pending_only = matches!(state, run_state::REJECTED | run_state::EXPIRED);
            let changed = self.conn.execute(
                sql::runs::FINISH,
                params![
                    state,
                    now_ns(),
                    experiment_id,
                    rollback_status,
                    error,
                    run_id,
                    pending_only
                ],
            )?;
            require_transition(changed, run_id)?;
            self.insert_run_audit(run_id, state, error, actor)
        })
    }

    /// Append one event to a run's audit trail. `actor` is the authenticated
    /// session identity behind the event (schema v6); `None` for system
    /// events. Every event is a link in the run's hash chain (schema v7):
    /// `new_hash` covers the event content plus the previous link's hash, so
    /// rewriting history breaks the chain — see
    /// [`Reader::verify_run_audit_chain`](crate::Reader::verify_run_audit_chain).
    ///
    /// # Errors
    /// Returns an error if the row fails to insert.
    pub fn insert_run_audit(
        &self,
        run_id: &str,
        event: &str,
        detail: Option<&str>,
        actor: Option<&str>,
    ) -> Result<(), StoreError> {
        let at_ns = now_ns();
        let prev_hash: Option<String> =
            match self
                .conn
                .query_row(sql::runs::LAST_AUDIT_HASH, params![run_id], |row| {
                    row.get::<_, Option<String>>(0)
                }) {
                Ok(hash) => hash,
                Err(duckdb::Error::QueryReturnedNoRows) => None,
                Err(error) => return Err(error.into()),
            };
        let new_hash = crate::approvals::audit_chain_hash(
            run_id,
            at_ns,
            event,
            detail,
            actor,
            prev_hash.as_deref(),
        );
        self.conn.execute(
            sql::runs::INSERT_AUDIT,
            params![run_id, at_ns, event, detail, actor, prev_hash, new_hash],
        )?;
        Ok(())
    }
}

impl Reader {
    /// Private dispatch verifier; never include in public audit or portable exports.
    ///
    /// # Errors
    /// Returns an error when the private lookup fails.
    pub fn run_execution_hash(&self, run_id: &str) -> Result<Option<String>, StoreError> {
        match self
            .conn
            .query_row(sql::runs::EXECUTION_HASH, params![run_id], |row| row.get(0))
        {
            Ok(hash) => Ok(Some(hash)),
            Err(duckdb::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Fetch a registry definition by id (includes the `.toon` source).
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn registry_definition(
        &self,
        id: &str,
    ) -> Result<Option<RegisteredDefinition>, StoreError> {
        let rows = self.query_json_rows_bound(sql::runs::DEFINITION, &[id])?;
        Ok(rows.first().map(row_to_definition))
    }

    /// Fetch a registry definition by content hash (registration dedup).
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn registry_by_hash(
        &self,
        content_hash: &str,
    ) -> Result<Option<RegisteredDefinition>, StoreError> {
        let rows = self.query_json_rows_bound(sql::runs::DEFINITION_BY_HASH, &[content_hash])?;
        Ok(rows.first().map(row_to_definition))
    }

    /// What the run queue can run, newest first (metadata only; the `.toon`
    /// source comes from [`Self::registry_definition`]): at most `limit`
    /// files, and beside them at most `limit` drafts of the environments
    /// `envs`, of every one when there are none in the list. A draft has its
    /// `draft`, with the `id` and the `environment`; a file has `null`.
    ///
    /// # Errors
    /// Returns an error if a query fails.
    pub fn runnable_definitions(
        &self,
        limit: u32,
        envs: &[String],
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        let mut rows = self.query_json_rows(&sql::runs::files(limit))?;
        for row in &mut rows {
            row["draft"] = serde_json::Value::Null;
        }
        rows.extend(self.listed_drafts(limit, envs)?);
        rows.sort_by_key(|row| std::cmp::Reverse(row["registered_at_ns"].as_i64()));
        Ok(rows)
    }

    /// List runs, newest first; `state` filters to one state.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn runs(
        &self,
        state: Option<&str>,
        limit: u32,
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        let Some(state) = state else {
            return self.query_json_rows(&sql::runs::runs(false, limit));
        };
        self.query_json_rows_bound(&sql::runs::runs(true, limit), &[state])
    }

    /// One run by id (joined with its definition name), or `None`.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn run_get(&self, id: &str) -> Result<Option<serde_json::Value>, StoreError> {
        let rows = self.query_json_rows_bound(sql::runs::RUN, &[id])?;
        Ok(rows.into_iter().next())
    }

    /// A run's audit trail, oldest first.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn run_audit_trail(&self, id: &str) -> Result<Vec<serde_json::Value>, StoreError> {
        self.query_json_rows_bound(sql::runs::AUDIT_TRAIL, &[id])
    }

    /// Active-state runs joined with their definitions — the orphan
    /// reconciliation input at daemon startup. GameDay campaign parents
    /// (`run_registry.kind = 'gameday'`) are excluded: they own no fault
    /// execution, so the orphan sweep's rollback would be nonsense — the
    /// gameday supervisor resumes a recovered `queued`/`running` parent on
    /// its next tick.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn active_runs(&self) -> Result<Vec<serde_json::Value>, StoreError> {
        self.query_json_rows(&sql::runs::active_runs())
    }
}

/// Map a `run_registry` JSON row to the typed definition.
pub(crate) fn row_to_definition(v: &serde_json::Value) -> RegisteredDefinition {
    RegisteredDefinition {
        id: v["id"].as_str().unwrap_or_default().to_string(),
        name: v["name"].as_str().unwrap_or_default().to_string(),
        definition_toon: v["definition_toon"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        content_hash: v["content_hash"].as_str().unwrap_or_default().to_string(),
        registered_at_ns: v["registered_at_ns"].as_i64().unwrap_or(0),
        registered_by: v["registered_by"].as_str().map(str::to_string),
    }
}

pub(crate) fn require_transition(changed: usize, run_id: &str) -> Result<(), StoreError> {
    if changed != 1 {
        return Err(StoreError::TransitionRefused {
            run_id: run_id.to_string(),
        });
    }
    Ok(())
}
