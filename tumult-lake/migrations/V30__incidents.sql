-- DORA gap G8: the incidents a financial entity imports, from files of
-- tumult.incidents/v1. Each import is kept, each report of an incident is a
-- version, and each link of an incident to a function, service, workload
-- or test is a row. Nothing is changed or deleted: the view incident_latest
-- reads the newest version of each incident. No key and no index, like the
-- other tables that receive writes. Each statement is IF NOT EXISTS, like
-- the DDL of step 26.
CREATE TABLE IF NOT EXISTS incident_imports (
    import_id VARCHAR NOT NULL,
    lei VARCHAR NOT NULL,
    source_format VARCHAR NOT NULL,
    file_sha256 VARCHAR NOT NULL,
    period_from DATE NOT NULL,
    period_to DATE NOT NULL,
    imported_by VARCHAR NOT NULL,
    imported_at_ns BIGINT NOT NULL,
    incident_count BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS incident_versions (
    lei VARCHAR NOT NULL,
    incident_ref VARCHAR NOT NULL,
    authority_ref VARCHAR,
    stage VARCHAR NOT NULL,
    submitted_at_ns BIGINT NOT NULL,
    content_sha256 VARCHAR NOT NULL,
    fields_json VARCHAR NOT NULL,
    records_json VARCHAR NOT NULL,
    source VARCHAR NOT NULL,
    import_id VARCHAR NOT NULL,
    recorded_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS incident_links (
    lei VARCHAR NOT NULL,
    incident_ref VARCHAR NOT NULL,
    kind VARCHAR NOT NULL,
    target VARCHAR NOT NULL,
    added_by VARCHAR NOT NULL,
    added_at_ns BIGINT NOT NULL,
    import_id VARCHAR
);
