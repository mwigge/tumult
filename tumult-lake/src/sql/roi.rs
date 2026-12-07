//! The statements of the imported register of information (`roi.rs`).

/// The first import of a file for a legal entity, if the lake keeps one.
pub(crate) const IMPORT_KEPT: &str = "
SELECT import_id FROM roi_imports
WHERE lei = ? AND file_sha256 = ?
ORDER BY imported_at_ns, rowid
LIMIT 1
";

pub(crate) const INSERT_IMPORT: &str = "
INSERT INTO roi_imports (
    import_id, lei, scope, ref_date, module, file_name, file_sha256,
    imported_by, imported_at_ns, function_rows, provider_rows,
    service_link_rows, assessment_rows, warnings_json
)
VALUES (?, ?, ?, CAST(? AS DATE), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
";

pub(crate) const INSERT_FUNCTION: &str = "
INSERT INTO roi_functions (
    import_id, line, function_code, activity, function_name, lei,
    criticality, reasons, assessed_on, rto_hours, rpo_hours, impact, redacted
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, CAST(? AS DATE), ?, ?, ?, ?)
";

pub(crate) const INSERT_PROVIDER: &str = "
INSERT INTO roi_providers (
    import_id, line, provider_code, code_type, other_code, other_code_type,
    legal_name, latin_name, person_type, hq_country, parent_code,
    parent_code_type, redacted
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
";

pub(crate) const INSERT_SERVICE_LINK: &str = "
INSERT INTO roi_service_links (
    import_id, line, contract_ref, entity_lei, provider_code,
    provider_code_type, function_code, service_type, starts_on, ends_on,
    termination_reason, provision_country, stores_data, storage_country,
    processing_country, sensitiveness, reliance, redacted
)
VALUES (
    ?, ?, ?, ?, ?, ?, ?, ?, CAST(? AS DATE), CAST(? AS DATE), ?, ?, ?, ?, ?,
    ?, ?, ?
)
";

pub(crate) const INSERT_ASSESSMENT: &str = "
INSERT INTO roi_assessments (
    import_id, line, contract_ref, provider_code, provider_code_type,
    service_type, substitutability, substitutability_reason, last_audit_on,
    exit_plan, reintegration, discontinuing_impact, alternatives,
    alternatives_text, redacted
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, CAST(? AS DATE), ?, ?, ?, ?, ?, ?)
";

/// The imports of one legal entity, or of every one when the LEI is NULL,
/// oldest first.
pub(crate) const IMPORTS: &str = "
SELECT
    import_id,
    lei,
    scope,
    CAST(ref_date AS VARCHAR) AS ref_date,
    module,
    file_name,
    file_sha256,
    imported_by,
    imported_at_ns,
    function_rows,
    provider_rows,
    service_link_rows,
    assessment_rows,
    warnings_json
FROM roi_imports
WHERE lei = coalesce(CAST(? AS VARCHAR), lei)
ORDER BY imported_at_ns, rowid
";

pub(crate) const FUNCTIONS: &str = "
SELECT
    line,
    function_code,
    activity,
    function_name,
    lei,
    criticality,
    reasons,
    CAST(assessed_on AS VARCHAR) AS assessed_on,
    rto_hours,
    rpo_hours,
    impact,
    redacted
FROM roi_functions
WHERE import_id = ?
ORDER BY line, rowid
";

pub(crate) const PROVIDERS: &str = "
SELECT
    line,
    provider_code,
    code_type,
    other_code,
    other_code_type,
    legal_name,
    latin_name,
    person_type,
    hq_country,
    parent_code,
    parent_code_type,
    redacted
FROM roi_providers
WHERE import_id = ?
ORDER BY line, rowid
";

pub(crate) const SERVICE_LINKS: &str = "
SELECT
    line,
    contract_ref,
    entity_lei,
    provider_code,
    provider_code_type,
    function_code,
    service_type,
    CAST(starts_on AS VARCHAR) AS starts_on,
    CAST(ends_on AS VARCHAR) AS ends_on,
    termination_reason,
    provision_country,
    stores_data,
    storage_country,
    processing_country,
    sensitiveness,
    reliance,
    redacted
FROM roi_service_links
WHERE import_id = ?
ORDER BY line, rowid
";

pub(crate) const ASSESSMENTS: &str = "
SELECT
    line,
    contract_ref,
    provider_code,
    provider_code_type,
    service_type,
    substitutability,
    substitutability_reason,
    CAST(last_audit_on AS VARCHAR) AS last_audit_on,
    exit_plan,
    reintegration,
    discontinuing_impact,
    alternatives,
    alternatives_text,
    redacted
FROM roi_assessments
WHERE import_id = ?
ORDER BY line, rowid
";

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        IMPORT_KEPT,
        INSERT_IMPORT,
        INSERT_FUNCTION,
        INSERT_PROVIDER,
        INSERT_SERVICE_LINK,
        INSERT_ASSESSMENT,
        IMPORTS,
        FUNCTIONS,
        PROVIDERS,
        SERVICE_LINKS,
        ASSESSMENTS
    ]
}
