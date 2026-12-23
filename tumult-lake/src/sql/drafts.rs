//! The statements of the drafts of experiments (`drafts.rs`).

/// The kind of a draft in `run_registry`.
pub(crate) const INSERT_DRAFT_DEFINITION: &str = "INSERT INTO run_registry \
    (id, name, definition_toon, content_hash, registered_at_ns, registered_by, kind) \
    VALUES (?,?,?,?,?,?,'draft')";

pub(crate) const INSERT_DRAFT: &str = "INSERT INTO experiment_drafts \
    (id, version, kind, registry_id, environment, candidate, drafted_by, drafted_by_id, client, \
    reasons_json, drafted_at_ns) VALUES (?,?,?,?,?,?,?,?,?,?,?)";

/// How many versions the user `?` made since `?`.
pub(crate) const COUNT_DRAFTS_SINCE: &str = "SELECT count(*) FROM experiment_drafts \
    WHERE drafted_by_id = ? AND drafted_at_ns > ?";

/// The versions of the draft `?`, the newest first, each with its text and
/// when it was asked for last. A version has a row for each time.
pub(crate) const VERSIONS: &str = "SELECT d.*, r.name, r.content_hash, r.definition_toon, \
        max(d.drafted_at_ns) OVER (PARTITION BY d.id, d.version) AS asked_at_ns \
    FROM experiment_drafts AS d \
    INNER JOIN run_registry AS r ON d.registry_id = r.id \
    WHERE d.id = ? \
    QUALIFY row_number() OVER (PARTITION BY d.id, d.version ORDER BY d.drafted_at_ns) = 1 \
    ORDER BY d.version DESC";

/// The versions of the drafts of the environments `$1`, of every one when it
/// is NULL, the one asked for last first.
pub(crate) const IN_ENVIRONMENTS: &str = "SELECT d.*, r.name, r.content_hash, r.definition_toon, \
        max(d.drafted_at_ns) OVER (PARTITION BY d.id, d.version) AS asked_at_ns \
    FROM experiment_drafts AS d \
    INNER JOIN run_registry AS r ON d.registry_id = r.id \
    WHERE $1 IS NULL OR list_contains(CAST($1 AS VARCHAR[]), d.environment) \
    QUALIFY row_number() OVER (PARTITION BY d.id, d.version ORDER BY d.drafted_at_ns) = 1 \
    ORDER BY asked_at_ns DESC, d.id, d.version DESC";

/// The drafts with the text of the definition `?`, the oldest first.
pub(crate) const OF_DEFINITION: &str = "SELECT d.*, r.name, r.content_hash, r.definition_toon, \
        max(d.drafted_at_ns) OVER (PARTITION BY d.id, d.version) AS asked_at_ns \
    FROM experiment_drafts AS d \
    INNER JOIN run_registry AS r ON d.registry_id = r.id \
    WHERE r.content_hash = (SELECT k.content_hash FROM run_registry AS k WHERE k.id = ? LIMIT 1) \
    QUALIFY row_number() OVER (PARTITION BY d.id, d.version ORDER BY d.drafted_at_ns) = 1 \
    ORDER BY d.drafted_at_ns, d.id";

/// The environment and a draft of each definition that is only a draft.
pub(crate) const DRAFT_DEFINITIONS: &str = "SELECT \
        d.registry_id, \
        min(d.environment) AS environment, \
        min_by(d.version, d.drafted_at_ns) AS version, \
        min_by(d.id, d.drafted_at_ns) AS id \
    FROM experiment_drafts AS d \
    INNER JOIN run_registry AS r ON d.registry_id = r.id \
    WHERE r.kind = 'draft' \
    GROUP BY d.registry_id";

/// The newest `?` drafts of the environments `$1`, of every one when it is
/// NULL, as the registry lists them.
pub(crate) fn listed(limit: u32) -> String {
    format!(
        "SELECT r.id, r.name, r.content_hash, r.registered_at_ns, r.registered_by, \
            min(d.environment) AS environment, \
            min_by(d.version, d.drafted_at_ns) AS version, min_by(d.id, d.drafted_at_ns) AS draft \
        FROM run_registry AS r \
        INNER JOIN experiment_drafts AS d ON r.id = d.registry_id \
        WHERE r.kind = 'draft' \
            AND ($1 IS NULL OR list_contains(CAST($1 AS VARCHAR[]), d.environment)) \
        GROUP BY r.id, r.name, r.content_hash, r.registered_at_ns, r.registered_by \
        ORDER BY r.registered_at_ns DESC LIMIT {limit}"
    )
}

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        INSERT_DRAFT_DEFINITION,
        INSERT_DRAFT,
        COUNT_DRAFTS_SINCE,
        VERSIONS,
        IN_ENVIRONMENTS,
        OF_DEFINITION,
        DRAFT_DEFINITIONS,
        listed(500),
    ]
}
