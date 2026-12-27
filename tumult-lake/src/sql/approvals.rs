//! The statements of the approvals of gated runs (`approvals.rs`).

pub(crate) const INSERT_REQUEST: &str =
    "INSERT INTO approval_requests (run_id, tier, pin_hash, env, target, \
    quorum_required, requested_by, requested_at_ns, expires_at_ns, tools) \
    VALUES (?,?,?,?,?,?,?,?,?,CAST(? AS JSON))";

pub(crate) const INSERT_DECISION: &str =
    "INSERT INTO approval_decisions (run_id, approver, decision, note, decided_at_ns) \
    VALUES (?,?,?,?,?)";

/// Count the run `?` when it is in the state `?`.
pub(crate) const COUNT_IN_STATE: &str = "SELECT COUNT(*) FROM runs WHERE id = ? AND state = ?";

pub(crate) const CONSUME: &str = "UPDATE approval_requests SET consumed_at_ns = ? WHERE run_id = ?";

pub(crate) const BREAK_GLASS: &str =
    "UPDATE approval_requests SET break_glass = TRUE, break_glass_by = ?, \
    break_glass_justification = ? WHERE run_id = ?";

pub(crate) const QUEUE: &str = "SELECT r.id AS run_id, r.state, r.queued_at_ns, r.params_json, \
    g.name AS definition_name, q.* EXCLUDE (run_id), \
    (SELECT COUNT(*) FROM approval_decisions d \
    WHERE d.run_id = r.id AND d.decision = 'approved') AS approved_count, \
    (SELECT any_value(s.name) FROM run_schedules s WHERE s.last_run_id = r.id) AS schedule_name \
    FROM runs r \
    JOIN approval_requests q ON q.run_id = r.id \
    LEFT JOIN run_registry g ON g.id = r.registry_id \
    WHERE r.state = 'pending_approval' \
    ORDER BY q.requested_at_ns";

/// The requester of the approval of the run `?`, and where it goes.
pub(crate) const REQUESTER: &str =
    "SELECT requested_by, env FROM approval_requests WHERE run_id = ?";

/// The decision on the run `?` of the approver `?` that still counts.
pub(crate) const DECISION_OF: &str = "SELECT approver FROM approval_decisions \
    WHERE run_id = ? AND approver = ? AND decision <> 'voided'";

/// Void the approvals of the run `?`: what they bound changed.
pub(crate) const VOID_APPROVALS: &str = "UPDATE approval_decisions SET decision = 'voided' \
    WHERE run_id = ? AND decision = 'approved'";

/// Count the request of the run `?` with the pin `?` and the binding number
/// `?`.
pub(crate) const COUNT_BOUND: &str = "SELECT COUNT(*) FROM approval_requests \
    WHERE run_id = ? AND pin_hash = ? AND binding = ?";

/// Count the approvals of the run `?` that stand at `?`: given, not void,
/// and in the time of the request, on a run no one rejected.
pub(crate) const COUNT_STANDING: &str = "SELECT COUNT(*) FROM approval_decisions d \
    JOIN approval_requests q ON q.run_id = d.run_id \
    WHERE d.run_id = ? AND d.decision = 'approved' AND q.expires_at_ns >= ? \
    AND NOT EXISTS (SELECT 1 FROM approval_decisions r \
    WHERE r.run_id = d.run_id AND r.decision = 'rejected')";

/// Bind the request of a run to what its plan is now, unless it was used or
/// bound anew in the meantime. A break-glass start of the old plan is
/// void too. The number of the binding goes up.
pub(crate) const BIND_AGAIN: &str = "UPDATE approval_requests SET pin_hash = ?, \
    tools = CAST(? AS JSON), tier = ?, binding = binding + 1, break_glass = FALSE, break_glass_by = NULL, \
    break_glass_justification = NULL \
    WHERE run_id = ? AND pin_hash = ? AND binding = ? AND consumed_at_ns IS NULL";

/// Bind the files that changed to a request whose glass is broken: it stays
/// broken. The number of the binding goes up.
pub(crate) const BIND_FILES: &str = "UPDATE approval_requests SET pin_hash = ?, \
    tools = CAST(? AS JSON), binding = binding + 1 \
    WHERE run_id = ? AND pin_hash = ? AND binding = ? AND break_glass = TRUE \
    AND consumed_at_ns IS NULL";

/// Bind the tools of a request that was stored before schema v36.
pub(crate) const BIND_TOOLS: &str = "UPDATE approval_requests SET pin_hash = ?, \
    tools = CAST(? AS JSON), binding = binding + 1 \
    WHERE run_id = ? AND pin_hash = ? AND tools IS NULL AND consumed_at_ns IS NULL";

/// Who asked for the run `?`: the actor of its first event.
pub(crate) const ASKED_BY: &str = "SELECT actor FROM run_audit \
    WHERE run_id = ? AND event IN ('requested', 'enqueued') ORDER BY at_ns LIMIT 1";

/// Why the run `?` needed no approval.
pub(crate) const ALLOWED: &str = "SELECT detail FROM run_audit \
    WHERE run_id = ? AND event = 'allowed_test' ORDER BY at_ns LIMIT 1";

/// The runs that started because their test is allowed, newest first: those
/// of `envs`, or of every environment when it is empty, that started from the
/// first `?` to the second one. Each name of `envs` is one more `?` after them.
pub(crate) fn allowed_runs(limit: u32, envs: usize) -> String {
    let scope = if envs == 0 {
        String::new()
    } else {
        let names = vec!["?"; envs].join(", ");
        format!(" AND json_extract_string(c.detail, '$.env') IN ({names})")
    };
    format!(
        "SELECT r.id AS run_id, g.name AS definition_name, r.started_at_ns AS started_at_ns, \
         r.state AS run_state, a.detail AS allowed, \
         json_extract_string(c.detail, '$.env') AS env \
         FROM run_audit a \
         JOIN runs r ON r.id = a.run_id \
         LEFT JOIN run_registry g ON g.id = r.registry_id \
         LEFT JOIN run_audit c ON c.run_id = a.run_id AND c.event = 'requested_context' \
         WHERE a.event = 'allowed_test' AND r.started_at_ns BETWEEN CAST(? AS BIGINT) AND CAST(? AS BIGINT){scope} \
         ORDER BY r.started_at_ns DESC, r.id LIMIT {limit}"
    )
}

/// The approval request of the run `?`.
pub(crate) const REQUEST: &str = "SELECT * FROM approval_requests WHERE run_id = ?";

/// The decisions on the run `?`, oldest first.
pub(crate) const DECISIONS: &str =
    "SELECT * FROM approval_decisions WHERE run_id = ? ORDER BY decided_at_ns";

/// The approval requests with their counts of decisions and the people who
/// approved each, in the order they did, newest first.
pub(crate) fn requests(limit: u32) -> String {
    format!(
        "SELECT q.*, g.name AS definition_name, r.state AS run_state, \
         (SELECT COUNT(*) FROM approval_decisions d \
           WHERE d.run_id = q.run_id AND d.decision = 'approved') AS approved_count, \
         (SELECT COUNT(*) FROM approval_decisions d \
           WHERE d.run_id = q.run_id AND d.decision = 'rejected') AS rejected_count, \
         (SELECT list(d.approver ORDER BY d.decided_at_ns) FROM approval_decisions d \
           WHERE d.run_id = q.run_id AND d.decision = 'approved') AS approvers \
         FROM approval_requests q \
         LEFT JOIN runs r ON r.id = q.run_id \
         LEFT JOIN run_registry g ON g.id = r.registry_id \
         ORDER BY q.requested_at_ns DESC LIMIT {limit}"
    )
}

/// The runs that still wait for an approval that expired before `now_ns`.
pub(crate) fn expired_pending(now_ns: i64) -> String {
    format!(
        "SELECT r.id AS run_id FROM runs r \
         JOIN approval_requests q ON q.run_id = r.id \
         WHERE r.state = 'pending_approval' AND q.expires_at_ns < {now_ns}"
    )
}

/// The links of the audit chain of the run `?`, in order.
pub(crate) const AUDIT_CHAIN: &str =
    "SELECT at_ns, event, detail, actor, prev_hash, new_hash FROM run_audit \
    WHERE run_id = ? ORDER BY at_ns, rowid";

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        INSERT_REQUEST,
        INSERT_DECISION,
        COUNT_IN_STATE,
        CONSUME,
        BREAK_GLASS,
        QUEUE,
        REQUESTER,
        DECISION_OF,
        COUNT_BOUND,
        COUNT_STANDING,
        VOID_APPROVALS,
        BIND_AGAIN,
        BIND_FILES,
        BIND_TOOLS,
        ASKED_BY,
        ALLOWED,
        allowed_runs(50, 0),
        allowed_runs(50, 2),
        REQUEST,
        DECISIONS,
        requests(50),
        expired_pending(1_774_980_000_000_000_000),
        AUDIT_CHAIN
    ]
}
