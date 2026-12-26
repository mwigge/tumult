//! The statements of the runs, their registry and their audit trail
//! (`runs.rs`).

use crate::run_state;

pub(crate) const INSERT_RUN: &str =
    "INSERT INTO runs (id, registry_id, state, params_json, queued_at_ns) \
    VALUES (?,?,?,CAST(? AS JSON),?)";

/// Count the run `?`: the table has no key.
pub(crate) const COUNT_RUN: &str = "SELECT COUNT(*) FROM runs WHERE id = ?";

pub(crate) const SET_GAMEDAY: &str = "UPDATE runs SET gameday_id = ? WHERE id = ?";

/// A run that ended before it came to the lake: a campaign of
/// `tumult gameday run` or one of its runs (`gameday_import.rs`).
pub(crate) const INSERT_IMPORTED_RUN: &str = "INSERT INTO runs \
    (id, registry_id, state, params_json, experiment_id, queued_at_ns, started_at_ns, \
    ended_at_ns, gameday_id) VALUES (?, ?, ?, CAST(? AS JSON), ?, ?, ?, ?, ?)";

pub(crate) const INSERT_DEFINITION: &str = "INSERT INTO run_registry \
    (id, name, definition_toon, content_hash, registered_at_ns, registered_by) \
    VALUES (?,?,?,?,?,?)";

pub(crate) const INSERT_GAMEDAY_DEFINITION: &str = "INSERT INTO run_registry \
    (id, name, definition_toon, content_hash, registered_at_ns, registered_by, kind) \
    VALUES (?,?,?,?,?,?,'gameday')";

pub(crate) const INSERT_EXECUTION_PIN: &str =
    "INSERT INTO run_execution_pins (run_id, execution_hash) VALUES (?, ?)";

/// Move the run `?` to the state `?`, unless it has ended. A run enters
/// `queued` only from `pending_approval`.
pub(crate) fn set_state() -> String {
    format!(
        "UPDATE runs SET state = ? WHERE id = ? AND state NOT IN ({}) \
         AND (? <> 'queued' OR state = 'pending_approval')",
        state_list(&run_state::TERMINAL)
    )
}

/// Mark the run `?` started in the state `?`, from a state it starts from.
pub(crate) fn mark_started() -> String {
    format!(
        "UPDATE runs SET state = ?, started_at_ns = ?, \
         experiment_id = COALESCE(?, experiment_id) WHERE id = ? AND state IN ({})",
        state_list(&run_state::STARTABLE)
    )
}

pub(crate) const CLAIM: &str =
    "UPDATE runs SET state = 'validating' WHERE id = ? AND state = 'queued'";

/// Count the runs of this daemon whose evidence has the id `?`. A run that
/// `tumult gameday run` ran came in with its campaign and is none.
pub(crate) const COUNT_OWN_EVIDENCE: &str = "SELECT COUNT(*) FROM runs r \
    WHERE r.experiment_id = ? AND NOT EXISTS (SELECT 1 FROM run_audit a \
    WHERE a.run_id = r.id AND a.event = 'imported')";

/// Let the run `?` wait for an approval again. It has run no step.
pub(crate) const WAIT_AGAIN: &str = "UPDATE runs SET state = 'pending_approval' \
    WHERE id = ? AND started_at_ns IS NULL \
    AND state IN ('pending_approval', 'queued', 'validating')";

pub(crate) const DROP_EXECUTION_PIN: &str = "DELETE FROM run_execution_pins WHERE run_id = ?";

pub(crate) const BEGIN_EXECUTION: &str =
    "UPDATE runs SET state = 'running', started_at_ns = ?, experiment_id = ? \
    WHERE id = ? AND state = 'validating'";

/// Use the approval of the run `?` that binds the pin `?` with the number
/// `?`: a break-glass, or an approval that stands and is in time.
pub(crate) const CONSUME_PINNED_APPROVAL: &str = "UPDATE approval_requests SET consumed_at_ns = ? WHERE run_id = ? AND pin_hash = ? AND binding = ? AND consumed_at_ns IS NULL \
    AND (break_glass = TRUE OR (expires_at_ns >= ? AND EXISTS (SELECT 1 FROM approval_decisions d \
    WHERE d.run_id = approval_requests.run_id AND d.decision = 'approved')))";

pub(crate) const INSERT_RECOVERY_PLAN: &str =
    "INSERT INTO run_recovery_plans (run_id, plan_json) VALUES (?, CAST(? AS JSON))";

/// Write the recovery plan `?` of the run `?` again.
pub(crate) const UPDATE_RECOVERY_PLAN: &str =
    "UPDATE run_recovery_plans SET plan_json = CAST(? AS JSON) WHERE run_id = ?";

/// Lay `?` over the recovery plan of the run `?`.
pub(crate) const PATCH_RECOVERY_PLAN: &str = "UPDATE run_recovery_plans \
    SET plan_json = json_merge_patch(plan_json, CAST(? AS JSON)) WHERE run_id = ?";

/// Stop the run `?` at `?`, from a state a stop request moves it from.
pub(crate) fn request_stop() -> String {
    format!(
        "UPDATE runs SET state = CASE WHEN started_at_ns IS NULL THEN 'aborted' ELSE 'stopping' END, ended_at_ns = CASE WHEN started_at_ns IS NULL THEN ? ELSE ended_at_ns END, rollback_status = CASE WHEN started_at_ns IS NULL THEN 'not_needed' ELSE rollback_status END, error = CASE WHEN started_at_ns IS NULL THEN 'cancelled before start' ELSE error END WHERE id = ? AND state IN ({})",
        state_list(&run_state::STOPPABLE)
    )
}

pub(crate) const STATE: &str = "SELECT state FROM runs WHERE id = ?";

/// Record the failure `?` of the run `?` at `?`, from a state a failure
/// moves it from.
pub(crate) fn fail() -> String {
    format!(
        "UPDATE runs SET state = CASE WHEN started_at_ns IS NULL THEN 'failed' ELSE 'rollback_pending' END, error = ?, ended_at_ns = CASE WHEN started_at_ns IS NULL THEN ? ELSE ended_at_ns END WHERE id = ? AND state IN ({})",
        state_list(&run_state::FAILABLE)
    )
}

pub(crate) const FINISH: &str = "UPDATE runs SET state = ?, ended_at_ns = ?, \
    experiment_id = COALESCE(?, experiment_id), rollback_status = ?, error = ? \
    WHERE id = ? AND (NOT ? OR state = 'pending_approval')";

pub(crate) const LAST_AUDIT_HASH: &str =
    "SELECT new_hash FROM run_audit WHERE run_id = ? ORDER BY at_ns DESC, rowid DESC LIMIT 1";

pub(crate) const INSERT_AUDIT: &str =
    "INSERT INTO run_audit (run_id, at_ns, event, detail, actor, prev_hash, new_hash) \
    VALUES (?,?,?,?,?,?,?)";

pub(crate) const EXECUTION_HASH: &str =
    "SELECT execution_hash FROM run_execution_pins WHERE run_id = ?";

/// The states `states`, a set of `run_state`, as the list of an `IN`. Each
/// is taken only from a fixed set, so it is written as text.
fn state_list(states: &[&str]) -> String {
    states
        .iter()
        .map(|s| format!("'{s}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The active campaign of the gameday definition `?`.
pub(crate) fn active_campaign() -> String {
    let states = state_list(&run_state::ACTIVE);
    format!(
        "SELECT r.id FROM runs r \
         WHERE r.registry_id = ? AND r.gameday_id IS NULL \
           AND r.state IN ({states}) LIMIT 1"
    )
}

/// The registry definition `?`.
pub(crate) const DEFINITION: &str = "SELECT * FROM run_registry WHERE id = ?";

/// The first registry definition with the content hash `?`. A draft with the
/// same text is another row: its text is no file.
pub(crate) const DEFINITION_BY_HASH: &str = "SELECT * FROM run_registry \
    WHERE content_hash = ? AND kind IS DISTINCT FROM 'draft' ORDER BY registered_at_ns LIMIT 1";

/// The registered experiment files, newest first, without their source.
pub(crate) fn files(limit: u32) -> String {
    format!(
        "SELECT id, name, content_hash, registered_at_ns, registered_by \
         FROM run_registry WHERE kind IS NULL ORDER BY registered_at_ns DESC LIMIT {limit}"
    )
}

/// The runs, newest first; in the state `?` when `in_state`.
pub(crate) fn runs(in_state: bool, limit: u32) -> String {
    let filter = if in_state { "WHERE r.state = ?" } else { "" };
    format!(
        "SELECT r.*, g.name AS definition_name FROM runs r \
         LEFT JOIN run_registry g ON g.id = r.registry_id \
         {filter} ORDER BY r.queued_at_ns DESC LIMIT {limit}"
    )
}

/// The run `?` with the name of its definition.
pub(crate) const RUN: &str = "SELECT r.*, g.name AS definition_name FROM runs r \
    LEFT JOIN run_registry g ON g.id = r.registry_id \
    WHERE r.id = ?";

/// The audit trail of the run `?`, oldest first.
pub(crate) const AUDIT_TRAIL: &str = "SELECT * FROM run_audit WHERE run_id = ? ORDER BY at_ns";

/// The active runs with their definitions, but for gameday campaigns.
pub(crate) fn active_runs() -> String {
    let states = state_list(&run_state::ACTIVE);
    format!(
        "SELECT r.*, g.name AS definition_name, g.definition_toon, p.plan_json AS recovery_plan_json FROM runs r \
         JOIN run_registry g ON g.id = r.registry_id \
         LEFT JOIN run_recovery_plans p ON p.run_id = r.id \
         WHERE r.state IN ({states}) AND g.kind IS DISTINCT FROM 'gameday' \
         ORDER BY r.queued_at_ns"
    )
}

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        INSERT_RUN,
        COUNT_RUN,
        SET_GAMEDAY,
        INSERT_IMPORTED_RUN,
        INSERT_DEFINITION,
        INSERT_GAMEDAY_DEFINITION,
        INSERT_EXECUTION_PIN,
        set_state(),
        mark_started(),
        CLAIM,
        COUNT_OWN_EVIDENCE,
        WAIT_AGAIN,
        DROP_EXECUTION_PIN,
        BEGIN_EXECUTION,
        CONSUME_PINNED_APPROVAL,
        INSERT_RECOVERY_PLAN,
        UPDATE_RECOVERY_PLAN,
        PATCH_RECOVERY_PLAN,
        request_stop(),
        STATE,
        fail(),
        FINISH,
        LAST_AUDIT_HASH,
        INSERT_AUDIT,
        EXECUTION_HASH,
        active_campaign(),
        DEFINITION,
        DEFINITION_BY_HASH,
        files(50),
        runs(true, 50),
        runs(false, 50),
        RUN,
        AUDIT_TRAIL,
        active_runs()
    ]
}
