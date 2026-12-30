//! The statements of the alerts other tools sent (`alerts.rs`).

/// Note one more notice of the alert that started in the millisecond from
/// `$5` and has the id `$6`: its end (NULL while it fires), when the notice
/// came, and what the source says of it now. A row that a connector made of
/// the same alert, with the environment `$7` and the fingerprint `$8`, is
/// that alert.
pub(crate) const NOTE_ALERT: &str = "
UPDATE alert_events SET
    resolved_at_ns = $1,
    last_seen_ns = greatest(last_seen_ns, $2),
    notices = notices + 1,
    summary = $3,
    sent_json = $4
WHERE
    started_at_ns BETWEEN $5 AND $5 + 999999
    AND (
        id = $6
        OR (connector IS NOT NULL AND environment = $7 AND fingerprint = $8)
    )
";

pub(crate) const INSERT_ALERT: &str = "
INSERT INTO alert_events (
    id, source, environment, fingerprint, name, service, severity, summary,
    started_at_ns, resolved_at_ns, first_seen_ns, last_seen_ns, notices,
    sent_json
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?)
";

/// When the last notice came in the environments `$1`, a JSON list, or NULL
/// for every one. What a connector found is no notice.
pub(crate) const LAST_NOTICE: &str = "
SELECT max(last_seen_ns) AS last_ns FROM alert_events
WHERE
    notices > 0
    AND (
        $1 IS NULL
        OR list_contains(from_json(CAST($1 AS VARCHAR), '[\"VARCHAR\"]'), environment)
    )
";

/// The CTEs of the runs of Tumult and their faults, for a query of what came
/// during a run: `tests` is one row for each run that names its target. The
/// fault is the first action of the method, by the journal of the run or
/// else by its trace, and the start of the run when neither says.
macro_rules! run_faults {
    () => {
        "
journal_faults AS (
    SELECT
        experiment_id,
        min(started_at_ns) AS at_ns
    FROM activity_results
    WHERE phase = 'method' AND activity_type = 'action'
    GROUP BY experiment_id
),

trace_faults AS (
    SELECT
        trace_id,
        min(ts_ns) AS at_ns
    FROM spans
    WHERE span_name = 'resilience.action'
    GROUP BY trace_id
),

tests AS (
    SELECT
        r.experiment_id,
        r.experiment_name,
        r.target_system,
        r.target_environment,
        coalesce(j.at_ns, t.at_ns, r.ts_ns) AS fault_at_ns,
        r.ts_ns + r.duration_ns AS ended_at_ns
    FROM run_roots AS r
    LEFT JOIN journal_faults AS j ON r.experiment_id = j.experiment_id
    LEFT JOIN trace_faults AS t ON r.trace_id = t.trace_id
    WHERE r.experiment_id IS NOT NULL AND r.target_system IS NOT NULL
)"
    };
}
pub(crate) use run_faults;

/// Each alert with its state, `told`: `past` once it ended, and else `open`,
/// or `unknown` when only a connector told of it and that one is not in `$9`:
/// the connectors that read alerts now, a JSON list of the name and the
/// environment of each, or NULL when they are not known. A message can still
/// end an alert that one came for.
///
/// The alerts that the parameters `$1` to `$5` keep, `kept`, and the run
/// each was noticed in, `noticed`: the first part of [`ALERTS`], which says
/// what they mean, and of [`ALERTS_BY_NAME`].
macro_rules! kept_and_noticed {
    () => {
        concat!(
            "
WITH told AS (
    SELECT
        *,
        CASE
            WHEN resolved_at_ns IS NOT NULL THEN 'past'
            WHEN notices > 0 OR CAST($9 AS VARCHAR) IS NULL THEN 'open'
            WHEN
                list_contains(
                    from_json(CAST($9 AS VARCHAR), '[[\"VARCHAR\"]]'), [connector, environment]
                )
                THEN 'open'
            ELSE 'unknown'
        END AS state
    FROM alert_events
),

kept AS (
    SELECT * FROM told
    WHERE
        (
            $1 IS NULL
            OR list_contains(
                from_json(CAST($1 AS VARCHAR), '[\"VARCHAR\"]'), environment
            )
        )
        AND (
            CAST($2 AS BOOLEAN) IS NULL
            OR (state = 'open') = CAST($2 AS BOOLEAN)
        )
        AND (CAST($3 AS VARCHAR) IS NULL OR source = CAST($3 AS VARCHAR))
        AND (CAST($4 AS VARCHAR) IS NULL OR service = CAST($4 AS VARCHAR))
        AND (
            CAST($5 AS BIGINT) IS NULL
            OR started_at_ns >= CAST($5 AS BIGINT)
            OR state = 'open'
        )
),

",
            run_faults!(),
            ",

noticed AS (
    SELECT
        k.id,
        t.experiment_id AS run_id,
        t.experiment_name AS run_name,
        k.started_at_ns - t.fault_at_ns AS detected_after_ns
    FROM kept AS k
    INNER JOIN tests AS t
        ON
            k.service = t.target_system
            AND k.environment = t.target_environment
            AND k.started_at_ns >= t.fault_at_ns
            AND k.started_at_ns <= t.ended_at_ns + CAST($7 AS BIGINT)
    QUALIFY
        row_number() OVER (
            PARTITION BY k.id
            ORDER BY t.fault_at_ns DESC, t.experiment_id ASC
        ) = 1
)
"
        )
    };
}

/// The alerts, the one that started last first, at most `$8` of them, each
/// with the run it was noticed in. A NULL parameter keeps every alert: the
/// environments `$1` (a JSON list), whether it is open `$2`, the source
/// `$3`, the service `$4`, the time `$5` it started at or after unless it
/// is open, and the run `$6`.
///
/// An alert was noticed in a run on its service, in its environment, when
/// it started after the fault of the run and no more than `$7` ns after the
/// end of the run. Of two such runs it is the one whose fault came last.
/// The fault is the first action of the method, by the journal of the run
/// or else by its trace, and the start of the run when neither says.
pub(crate) const ALERTS: &str = concat!(
    kept_and_noticed!(),
    "
SELECT
    k.*,
    n.run_id,
    n.run_name,
    n.detected_after_ns
FROM kept AS k
LEFT JOIN noticed AS n ON k.id = n.id
WHERE CAST($6 AS VARCHAR) IS NULL OR n.run_id = CAST($6 AS VARCHAR)
ORDER BY k.started_at_ns DESC, k.id ASC
LIMIT $8
"
);

/// The alerts that were noticed in no run, by what they are about: for each
/// environment, service, name and label `tumult_symptom`, how many alerts,
/// how many of them are open, and when the first and the last started. The
/// parameters `$1` to `$5`, `$7` and `$9` are those of [`ALERTS`]. One that is
/// `unknown` does not count. Only the ones that started within `$6` ns before the newest one count, so the answer
/// reads no clock. The one that started last comes first, at most `$8` names
/// of one service.
pub(crate) const ALERTS_BY_NAME: &str = concat!(
    kept_and_noticed!(),
    "
SELECT
    k.environment,
    k.service,
    k.name,
    k.sent_json ->> '$.labels.tumult_symptom' AS symptom,
    count(*) AS alerts,
    count(*) FILTER (WHERE k.state = 'open') AS open,
    min(k.started_at_ns) AS first_started_at_ns,
    max(k.started_at_ns) AS last_started_at_ns,
    max(k.first_seen_ns) AS newest_seen_ns
FROM kept AS k
LEFT JOIN noticed AS n ON k.id = n.id
WHERE
    n.id IS NULL
    AND k.service IS NOT NULL
    AND k.state <> 'unknown'
    AND k.started_at_ns > (
        SELECT max(l.started_at_ns) FROM kept AS l
        WHERE l.state <> 'unknown'
    ) - CAST($6 AS BIGINT)
GROUP BY k.environment, k.service, k.name, symptom
QUALIFY
    row_number() OVER (
        PARTITION BY k.environment, k.service
        ORDER BY last_started_at_ns DESC, k.name ASC, symptom ASC
    ) <= $8
ORDER BY last_started_at_ns DESC, k.environment ASC, k.service ASC, k.name ASC, symptom ASC
"
);

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        NOTE_ALERT,
        INSERT_ALERT,
        LAST_NOTICE,
        ALERTS,
        ALERTS_BY_NAME
    ]
}
