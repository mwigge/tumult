-- DORA gap G19: the changes of a service that a person or a CI job
-- records, so that a later rule can say when a critical or important
-- function needs a test after a change. One row per recorded change; a
-- row is never changed or removed. A change seen in telemetry is not
-- copied here: the sightings rollup keeps it. The environment is NULL when
-- the change names none, as in the rollup. `substantive` is what the
-- recorder declares, NULL when the house rule decides. No key and no
-- index, like the other tables that receive writes: a service changes a
-- few times a day, so a read by service and time scans a small table. The
-- statement is IF NOT EXISTS, like the DDL of the steps before it.
CREATE TABLE IF NOT EXISTS service_changes (
    id VARCHAR NOT NULL,
    service_name VARCHAR NOT NULL,
    environment VARCHAR,
    service_version VARCHAR NOT NULL,
    previous_version VARCHAR,
    changed_at_ns BIGINT NOT NULL,
    source VARCHAR NOT NULL,
    reference VARCHAR,
    substantive BOOLEAN,
    recorded_by VARCHAR NOT NULL,
    recorded_at_ns BIGINT NOT NULL
);
