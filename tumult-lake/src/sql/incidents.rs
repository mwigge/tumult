//! The statements of the imported incidents (`incidents.rs`).

pub(crate) const INSERT_IMPORT: &str = "
INSERT INTO incident_imports (
    import_id, lei, source_format, file_sha256, period_from, period_to,
    imported_by, imported_at_ns, incident_count
)
VALUES (?, ?, ?, ?, CAST(? AS DATE), CAST(? AS DATE), ?, ?, ?)
";

/// Whether the lake keeps any version of an incident.
pub(crate) const INCIDENT_KEPT: &str = "
SELECT count(*) > 0 FROM incident_versions
WHERE lei = ? AND incident_ref = ?
";

/// Whether the lake keeps a version of an incident with this stage and
/// content.
pub(crate) const VERSION_KEPT: &str = "
SELECT count(*) > 0 FROM incident_versions
WHERE lei = ? AND incident_ref = ? AND stage = ? AND content_sha256 = ?
";

pub(crate) const INSERT_VERSION: &str = "
INSERT INTO incident_versions (
    lei, incident_ref, authority_ref, stage, submitted_at_ns, content_sha256,
    fields_json, records_json, source, import_id, recorded_at_ns,
    submitted_at_given
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
";

/// Whether the lake keeps a link of an incident.
pub(crate) const LINK_KEPT: &str = "
SELECT count(*) > 0 FROM incident_links
WHERE lei = ? AND incident_ref = ? AND kind = ? AND target = ?
";

pub(crate) const INSERT_LINK: &str = "
INSERT INTO incident_links (
    lei, incident_ref, kind, target, added_by, added_at_ns, import_id
)
VALUES (?, ?, ?, ?, ?, ?, ?)
";

/// Remove a link of an incident.
pub(crate) const DELETE_LINK: &str = "
DELETE FROM incident_links
WHERE lei = ? AND incident_ref = ? AND kind = ? AND target = ?
";

/// The imports of a legal entity, oldest first.
pub(crate) const IMPORTS: &str = "
SELECT
    import_id,
    source_format,
    file_sha256,
    CAST(period_from AS VARCHAR) AS period_from,
    CAST(period_to AS VARCHAR) AS period_to,
    imported_by,
    imported_at_ns,
    incident_count
FROM incident_imports
WHERE lei = ?
ORDER BY imported_at_ns, rowid
";

/// The versions of the incidents of a legal entity, by incident, then in
/// the order they were submitted and stored.
pub(crate) const VERSIONS: &str = "
SELECT
    incident_ref,
    authority_ref,
    stage,
    submitted_at_ns,
    content_sha256,
    fields_json,
    records_json,
    source,
    import_id,
    recorded_at_ns,
    coalesce(submitted_at_given, TRUE) AS submitted_at_given
FROM incident_versions
WHERE lei = ?
ORDER BY incident_ref, submitted_at_ns, recorded_at_ns, rowid
";

/// The links of the incidents of a legal entity, by incident, then in the
/// order they were added.
pub(crate) const LINKS: &str = "
SELECT
    incident_ref,
    kind,
    target,
    added_by,
    added_at_ns,
    import_id
FROM incident_links
WHERE lei = ?
ORDER BY incident_ref, added_at_ns, rowid
";

/// The newest version of each incident of a legal entity.
pub(crate) const LATEST: &str = "
SELECT
    incident_ref,
    stage,
    major,
    submitted_at_ns,
    versions,
    fields_json,
    records_json
FROM incident_latest
WHERE lei = ?
ORDER BY incident_ref
";

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        INSERT_IMPORT,
        INCIDENT_KEPT,
        VERSION_KEPT,
        INSERT_VERSION,
        LINK_KEPT,
        INSERT_LINK,
        DELETE_LINK,
        IMPORTS,
        VERSIONS,
        LINKS,
        LATEST
    ]
}
