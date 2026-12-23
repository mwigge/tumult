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

/// The versions of the draft `?`, the newest first, each with its text.
pub(crate) const VERSIONS: &str = "SELECT d.*, r.name, r.content_hash, r.definition_toon \
    FROM experiment_drafts AS d \
    INNER JOIN run_registry AS r ON d.registry_id = r.id \
    WHERE d.id = ? \
    ORDER BY d.version DESC";

/// The versions of the drafts of the environments `$1`, of every one when it
/// is NULL, the newest first.
pub(crate) const IN_ENVIRONMENTS: &str = "SELECT d.*, r.name, r.content_hash, r.definition_toon \
    FROM experiment_drafts AS d \
    INNER JOIN run_registry AS r ON d.registry_id = r.id \
    WHERE $1 IS NULL OR list_contains(CAST($1 AS VARCHAR[]), d.environment) \
    ORDER BY d.drafted_at_ns DESC, d.id, d.version DESC";

/// The drafts of the definition `?`, the oldest first.
pub(crate) const OF_DEFINITION: &str = "SELECT d.*, r.name, r.content_hash, r.definition_toon \
    FROM experiment_drafts AS d \
    INNER JOIN run_registry AS r ON d.registry_id = r.id \
    WHERE d.registry_id = ? \
    ORDER BY d.drafted_at_ns, d.id";

/// The environment and a draft of each definition that is only a draft.
pub(crate) const DRAFT_DEFINITIONS: &str = "SELECT \
        d.registry_id, \
        min(d.environment) AS environment, \
        min_by(d.id, d.drafted_at_ns) AS id \
    FROM experiment_drafts AS d \
    INNER JOIN run_registry AS r ON d.registry_id = r.id \
    WHERE r.kind = 'draft' \
    GROUP BY d.registry_id";

/// A person registered the definition `?`: it is a draft no more.
pub(crate) const REGISTER_DRAFT: &str =
    "UPDATE run_registry SET kind = NULL WHERE id = ? AND kind = 'draft'";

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
        REGISTER_DRAFT,
    ]
}
