-- Step 29: the service level objectives a team defines. slo_definitions
-- keeps every version of each SLO, named by slo_id and version: a save that
-- changes the SLO or its status adds a version, so a stored day or run can
-- name the version it was judged by. spec_json is the SLO as Tumult checks
-- it, and content_hash the SHA-256 of that text. slo_daily keeps the good
-- and the valid events of an SLO version on a day in an environment, so a
-- window adds up days and does not depend on how long spans stay.
-- run_slo_impacts keeps what a run did to each SLO it checked.
-- nfr_verdicts.slo_id names the SLO an objective came from, NULL on the
-- rows stored before this step. No key and no index, like the other tables
-- that receive writes: the writer numbers the versions. Each statement is
-- IF NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS slo_definitions (
    slo_id VARCHAR NOT NULL,
    version BIGINT NOT NULL,
    status VARCHAR NOT NULL,
    spec_json VARCHAR NOT NULL,
    content_hash VARCHAR NOT NULL,
    created_by VARCHAR NOT NULL,
    created_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS slo_daily (
    slo_id VARCHAR NOT NULL,
    slo_version BIGINT NOT NULL,
    as_of DATE NOT NULL,
    environment VARCHAR,
    good BIGINT NOT NULL,
    valid BIGINT NOT NULL,
    computed_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS run_slo_impacts (
    experiment_id VARCHAR NOT NULL,
    slo_id VARCHAR NOT NULL,
    bad_events BIGINT,
    budget_burned DOUBLE,
    downtime_seen_s DOUBLE,
    projected_downtime_s DOUBLE,
    rts_json VARCHAR
);

ALTER TABLE nfr_verdicts ADD COLUMN IF NOT EXISTS slo_id VARCHAR;
