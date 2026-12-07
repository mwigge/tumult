//! The statements of the recorded service changes (`changes.rs`).

pub(crate) const INSERT_CHANGE: &str = "INSERT INTO service_changes (
       id, service_name, environment, service_version, previous_version,
       changed_at_ns, source, reference, substantive, recorded_by, recorded_at_ns
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";

/// The changes of `$1` (a service, or NULL for every one), in `$2` (a JSON
/// list of environments, or NULL for every one and none), that went live
/// from `$3` to `$4` (both included, NULL for no bound), the change that
/// went live last first, at most `$5` of them.
pub(crate) const CHANGES: &str = "SELECT
       id,
       service_name AS service,
       environment,
       service_version AS version,
       previous_version,
       changed_at_ns,
       source,
       reference,
       substantive,
       recorded_by,
       recorded_at_ns
    FROM service_changes
    WHERE (CAST($1 AS VARCHAR) IS NULL OR service_name = CAST($1 AS VARCHAR))
      AND ($2 IS NULL OR list_contains(
           from_json(CAST($2 AS VARCHAR), '[\"VARCHAR\"]'), environment))
      AND (CAST($3 AS BIGINT) IS NULL OR changed_at_ns >= CAST($3 AS BIGINT))
      AND (CAST($4 AS BIGINT) IS NULL OR changed_at_ns <= CAST($4 AS BIGINT))
    ORDER BY changed_at_ns DESC, recorded_at_ns DESC, id ASC
    LIMIT $5";

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![INSERT_CHANGE, CHANGES]
}
