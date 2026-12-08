-- DORA gap G9: the register of information a financial entity imports, from
-- an EBA report package or its table files. Each import is kept with the
-- rows of the four templates Tumult reads: B_06.01 functions, B_05.01
-- providers, B_02.02 the services that support each function, and B_07.01
-- the assessment of each service. Each row keeps the raw EBA codes and its
-- line in the file. Cost columns and notice periods are not kept, and the
-- personal data of a provider that is a person is dropped or kept as a
-- hash (redacted is true). Nothing is changed or deleted. No key and no
-- index, like the other tables that receive writes. Each statement is IF
-- NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS roi_imports (
    import_id VARCHAR NOT NULL,
    lei VARCHAR NOT NULL,
    scope VARCHAR,
    ref_date DATE,
    module VARCHAR,
    file_name VARCHAR NOT NULL,
    file_sha256 VARCHAR NOT NULL,
    imported_by VARCHAR NOT NULL,
    imported_at_ns BIGINT NOT NULL,
    function_rows BIGINT NOT NULL,
    provider_rows BIGINT NOT NULL,
    service_link_rows BIGINT NOT NULL,
    assessment_rows BIGINT NOT NULL,
    warnings_json VARCHAR NOT NULL
);

-- B_06.01, columns c0010 to c0100.
CREATE TABLE IF NOT EXISTS roi_functions (
    import_id VARCHAR NOT NULL,
    line BIGINT NOT NULL,
    function_code VARCHAR,
    activity VARCHAR,
    function_name VARCHAR,
    lei VARCHAR,
    criticality VARCHAR,
    reasons VARCHAR,
    assessed_on DATE,
    rto_hours BIGINT,
    rpo_hours BIGINT,
    impact VARCHAR,
    redacted BOOLEAN NOT NULL
);

-- B_05.01, columns c0010 to c0080, c0110 and c0120.
CREATE TABLE IF NOT EXISTS roi_providers (
    import_id VARCHAR NOT NULL,
    line BIGINT NOT NULL,
    provider_code VARCHAR,
    code_type VARCHAR,
    other_code VARCHAR,
    other_code_type VARCHAR,
    legal_name VARCHAR,
    latin_name VARCHAR,
    person_type VARCHAR,
    hq_country VARCHAR,
    parent_code VARCHAR,
    parent_code_type VARCHAR,
    redacted BOOLEAN NOT NULL
);

-- B_02.02, columns c0010 to c0090 and c0130 to c0180.
CREATE TABLE IF NOT EXISTS roi_service_links (
    import_id VARCHAR NOT NULL,
    line BIGINT NOT NULL,
    contract_ref VARCHAR,
    entity_lei VARCHAR,
    provider_code VARCHAR,
    provider_code_type VARCHAR,
    function_code VARCHAR,
    service_type VARCHAR,
    starts_on DATE,
    ends_on DATE,
    termination_reason VARCHAR,
    provision_country VARCHAR,
    stores_data VARCHAR,
    storage_country VARCHAR,
    processing_country VARCHAR,
    sensitiveness VARCHAR,
    reliance VARCHAR,
    redacted BOOLEAN NOT NULL
);

-- B_07.01, columns c0010 to c0120.
CREATE TABLE IF NOT EXISTS roi_assessments (
    import_id VARCHAR NOT NULL,
    line BIGINT NOT NULL,
    contract_ref VARCHAR,
    provider_code VARCHAR,
    provider_code_type VARCHAR,
    service_type VARCHAR,
    substitutability VARCHAR,
    substitutability_reason VARCHAR,
    last_audit_on DATE,
    exit_plan VARCHAR,
    reintegration VARCHAR,
    discontinuing_impact VARCHAR,
    alternatives VARCHAR,
    alternatives_text VARCHAR,
    redacted BOOLEAN NOT NULL
);
