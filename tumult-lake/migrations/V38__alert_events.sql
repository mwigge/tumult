-- Step 38: the alerts that other tools sent, such as Alertmanager and
-- Grafana, and the one environment of a token that may send them. One row
-- is one alert from its start to its end: a repeat, or the word that it
-- ended, moves last_seen_ns and notices of its row, and an alert that fires
-- again has another start and so another row. id is a hash of the source,
-- the environment, the fingerprint and the start, which is the key. These
-- rows are no report to an authority: the incident_* tables hold those.
-- summary and sent_json are text of others, kept short and without control
-- characters. The run an alert was noticed in is not stored: a read works
-- it out, since a run can reach the lake after its alert. No key and no
-- index, like the other tables that receive writes. The statements are IF
-- NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS alert_events (
    id VARCHAR NOT NULL,
    source VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    fingerprint VARCHAR NOT NULL,
    name VARCHAR NOT NULL,
    service VARCHAR,
    severity VARCHAR,
    summary VARCHAR,
    started_at_ns BIGINT NOT NULL,
    resolved_at_ns BIGINT,
    first_seen_ns BIGINT NOT NULL,
    last_seen_ns BIGINT NOT NULL,
    notices BIGINT NOT NULL,
    sent_json VARCHAR NOT NULL
);
ALTER TABLE tokens ADD COLUMN IF NOT EXISTS environment VARCHAR;
