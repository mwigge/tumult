//! The statements of the incidents that a connector reads from an incident
//! tool (`tool_incidents.rs`).

use super::alerts::run_faults;

/// What the lake keeps of an incident, by its owner and its reference.
pub(crate) const KEPT: &str = "
SELECT
    v.environment,
    v.fields_json,
    v.tool_json,
    t.title,
    t.post_mortem
FROM incident_versions AS v
LEFT JOIN incident_texts AS t
    ON v.lei = t.lei AND v.incident_ref = t.incident_ref
WHERE v.lei = ? AND v.incident_ref = ?
";

/// The incidents of the owner `$1` that its tool did not take back and that
/// a whole list from `$3` on has: the ones that were changed since, or, when
/// `$2` is true, the open ones and the ones that were over since.
pub(crate) const IN_THE_READ: &str = "
SELECT
    incident_ref,
    tool_json,
    submitted_at_ns
FROM incident_versions
WHERE
    lei = $1
    AND tool_json ->> '$.status' IN ('open', 'over')
    AND CASE
        WHEN NOT $2 THEN submitted_at_ns >= $3
        WHEN tool_json ->> '$.status' = 'open' THEN TRUE
        ELSE coalesce(CAST(tool_json ->> '$.ended_at_ns' AS BIGINT), submitted_at_ns) >= $3
    END
ORDER BY incident_ref ASC
";

pub(crate) const INSERT_TEXT: &str = "
INSERT INTO incident_texts (lei, incident_ref, title, post_mortem)
VALUES (?, ?, ?, ?)
";

pub(crate) const DELETE_TEXT: &str = "
DELETE FROM incident_texts
WHERE lei = ? AND incident_ref = ?
";

/// The earliest time of an incident of the owner `$1` that has a text: when
/// it was over, or when its tool last changed it, whichever came first.
pub(crate) const OLDEST_TEXT: &str = "
SELECT
    min(
        least(
            v.submitted_at_ns,
            coalesce(CAST(v.tool_json ->> '$.ended_at_ns' AS BIGINT), v.submitted_at_ns)
        )
    ) AS oldest_ns
FROM incident_texts AS t
INNER JOIN incident_versions AS v
    ON t.lei = v.lei AND t.incident_ref = v.incident_ref
WHERE t.lei = $1
";

pub(crate) const INSERT: &str = "
INSERT INTO incident_versions (
    lei, incident_ref, authority_ref, stage, submitted_at_ns, content_sha256,
    fields_json, records_json, source, import_id, recorded_at_ns, environment,
    tool_json
)
VALUES (?, ?, NULL, 'none', ?, ?, ?, '[]', ?, ?, ?, ?, ?)
";

/// Change the row of an incident to what its tool says now. When Tumult
/// first saw it stays.
pub(crate) const UPDATE: &str = "
UPDATE incident_versions SET
    submitted_at_ns = ?,
    content_sha256 = ?,
    fields_json = ?,
    import_id = ?,
    environment = ?,
    tool_json = ?
WHERE lei = ? AND incident_ref = ?
";

/// Note when Tumult asked for the post-mortem of an incident.
pub(crate) const NOTE_ASKED: &str = "
UPDATE incident_versions SET text_asked_ns = ?
WHERE lei = ? AND incident_ref = ?
";

/// Remove the link to a service that a connector made. One that a person
/// made names no import, and stays.
pub(crate) const DELETE_SERVICE_LINK: &str = "
DELETE FROM incident_links
WHERE
    lei = ?
    AND incident_ref = ?
    AND kind = 'service'
    AND target = ?
    AND import_id IS NOT NULL
";

/// The incidents of tools, the one that started last first, at most `$3`:
/// all of them, or the one of the owner `$1` with the reference `$2`.
pub(crate) const INCIDENTS: &str = "
SELECT
    v.lei AS owner,
    v.incident_ref AS reference,
    v.source,
    v.environment,
    v.tool_json,
    t.title,
    t.post_mortem,
    v.submitted_at_ns AS changed_at_ns,
    v.recorded_at_ns AS first_seen_ns
FROM incident_versions AS v
LEFT JOIN incident_texts AS t
    ON v.lei = t.lei AND v.incident_ref = t.incident_ref
WHERE
    v.tool_json IS NOT NULL
    AND (
        CAST($1 AS VARCHAR) IS NULL
        OR (v.lei = CAST($1 AS VARCHAR) AND v.incident_ref = CAST($2 AS VARCHAR))
    )
ORDER BY
    CAST(v.tool_json ->> '$.started_at_ns' AS BIGINT) DESC,
    v.lei ASC,
    v.incident_ref ASC
LIMIT $3
";

/// The incidents of the owner `$1` that are over, whose post-mortem Tumult
/// never asked for or asked for before `$3`, and that their tool changed
/// since `$2`: the one that waits longest first, at most `$4`.
pub(crate) const TEXTS_TO_ASK: &str = "
SELECT incident_ref AS reference
FROM incident_versions
WHERE
    tool_json ->> '$.status' = 'over'
    AND lei = $1
    AND submitted_at_ns >= $2
    AND coalesce(text_asked_ns, 0) < $3
ORDER BY coalesce(text_asked_ns, 0) ASC, submitted_at_ns DESC, incident_ref ASC
LIMIT $4
";

/// The incidents of tools in the environments `$1`, a JSON list, or NULL for
/// every one, for each service that they are linked to. One that a run of
/// Tumult was near is left out, by the rule of an alert: it started after the
/// fault of a run on its service, and no more than `$3` ns after the end of
/// the run. So is one that its tool took back, and an open one whose owner is
/// not in `$5` with its environment: the owners that read incidents now, a
/// JSON list of pairs, or NULL when they are not known. Only the ones that started
/// within `$2` ns before the newest one count, so the answer reads no clock.
/// The one that started last comes first, at most `$4` of one service.
pub(crate) const INCIDENTS_BY_SERVICE: &str = concat!(
    "
WITH kept AS (
    SELECT
        v.environment,
        l.target AS service,
        v.lei AS owner,
        v.incident_ref AS reference,
        x.title,
        v.tool_json ->> '$.status' = 'open' AS open,
        CAST(v.tool_json ->> '$.started_at_ns' AS BIGINT) AS started_at_ns,
        v.recorded_at_ns AS first_seen_ns
    FROM incident_versions AS v
    INNER JOIN incident_links AS l
        ON v.lei = l.lei AND v.incident_ref = l.incident_ref AND l.kind = 'service'
    LEFT JOIN incident_texts AS x
        ON v.lei = x.lei AND v.incident_ref = x.incident_ref
    WHERE
        (
            v.tool_json ->> '$.status' = 'over'
            OR (
                v.tool_json ->> '$.status' = 'open'
                AND (
                    CAST($5 AS VARCHAR) IS NULL
                    OR list_contains(
                        from_json(CAST($5 AS VARCHAR), '[[\"VARCHAR\"]]'),
                        [v.lei, v.environment]
                    )
                )
            )
        )
        AND (
            $1 IS NULL
            OR list_contains(
                from_json(CAST($1 AS VARCHAR), '[\"VARCHAR\"]'), v.environment
            )
        )
),
",
    run_faults!(),
    "
SELECT
    k.environment,
    k.service,
    k.owner,
    k.reference,
    k.title,
    k.open,
    k.started_at_ns,
    k.first_seen_ns
FROM kept AS k
WHERE
    k.started_at_ns > (SELECT max(l.started_at_ns) FROM kept AS l) - CAST($2 AS BIGINT)
    AND NOT EXISTS (
        SELECT 1 FROM tests AS t
        WHERE
            k.service = t.target_system
            AND k.environment = t.target_environment
            AND k.started_at_ns >= t.fault_at_ns
            AND k.started_at_ns <= t.ended_at_ns + CAST($3 AS BIGINT)
    )
QUALIFY
    row_number() OVER (
        PARTITION BY k.environment, k.service
        ORDER BY k.started_at_ns DESC, k.owner ASC, k.reference ASC
    ) <= $4
ORDER BY k.started_at_ns DESC, k.environment ASC, k.service ASC, k.owner ASC, k.reference ASC
"
);

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        KEPT,
        IN_THE_READ,
        INSERT_TEXT,
        DELETE_TEXT,
        OLDEST_TEXT,
        INSERT,
        UPDATE,
        NOTE_ASKED,
        DELETE_SERVICE_LINK,
        INCIDENTS,
        TEXTS_TO_ASK,
        INCIDENTS_BY_SERVICE
    ]
}
