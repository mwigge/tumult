//! The statements of the service level objectives (`slo.rs`).

/// The newest version of an SLO: its number, its content hash and its
/// status.
pub(crate) const NEWEST_VERSION: &str = "SELECT version, content_hash, status \
    FROM slo_definitions WHERE slo_id = ? ORDER BY version DESC LIMIT 1";

pub(crate) const INSERT_VERSION: &str = "INSERT INTO slo_definitions (slo_id, version, \
    status, spec_json, content_hash, created_by, created_at_ns) \
    VALUES (?, ?, ?, ?, ?, ?, ?)";

/// Every version of an SLO, oldest first.
pub(crate) const VERSIONS: &str = "SELECT version, status, spec_json, created_by, \
    created_at_ns FROM slo_definitions WHERE slo_id = ? ORDER BY version";

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![NEWEST_VERSION, INSERT_VERSION, VERSIONS]
}
