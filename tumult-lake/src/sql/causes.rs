//! The statements of the confirmed causes of incidents (`causes.rs`).

/// Whether an incident has the symptom `$3`.
pub(crate) const CAUSE_KEPT: &str = "
SELECT count(*) > 0 FROM incident_causes
WHERE lei = $1 AND incident_ref = $2 AND symptom = $3
";

pub(crate) const INSERT_CAUSE: &str = "
INSERT INTO incident_causes (
    lei, incident_ref, symptom, words_json, text_sha256, confirmed_by,
    confirmed_at_ns
)
VALUES (?, ?, ?, ?, ?, ?, ?)
";

pub(crate) const DELETE_CAUSE: &str =
    "DELETE FROM incident_causes WHERE lei = $1 AND incident_ref = $2 AND symptom = $3";

/// The causes of an incident in the order they were confirmed.
pub(crate) const CAUSES: &str = "
SELECT
    symptom,
    words_json,
    text_sha256,
    confirmed_by,
    confirmed_at_ns
FROM incident_causes
WHERE lei = $1 AND incident_ref = $2
ORDER BY confirmed_at_ns ASC, symptom ASC
";

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![CAUSE_KEPT, INSERT_CAUSE, DELETE_CAUSE, CAUSES]
}
