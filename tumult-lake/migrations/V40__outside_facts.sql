-- Step 40: what the connectors read from the tools a team already uses, such
-- as SigNoz. source is the name of the connector in the file of the
-- operator, and environment the one that file gives it. A row is what one
-- source saw: nothing here is declared, and what two sources saw is never
-- added up. first_seen_ns and last_seen_ns are the times the source saw it,
-- by the end of the window that Tumult asked for. confirmed_ns is when Tumult
-- last asked and it was there. The rates are those of the last window, NULL
-- when the source gives none. server_kind is 'service' or 'peer', NULL when
-- the source does not say. A row of outside_series_hourly is one complete
-- UTC hour of one series. connector_feeds is how far each connector has read
-- each feed, so a restart goes on where it was, and connector_runs the runs
-- it told its tool of. alert_events.connector is the connector that found
-- the alert in its tool, and confirmed_ns when it last did, both NULL when
-- only a message told of the alert. The names are texts of others, kept
-- short and without control characters. No key and no index, like the other
-- tables that receive writes. The statements are IF NOT EXISTS, like the
-- DDL of step 26.
CREATE TABLE IF NOT EXISTS outside_services (
    source VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    service VARCHAR NOT NULL,
    remote_id VARCHAR,
    calls_per_s DOUBLE,
    error_share DOUBLE,
    p99_ns DOUBLE,
    first_seen_ns BIGINT NOT NULL,
    last_seen_ns BIGINT NOT NULL,
    confirmed_ns BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS outside_calls (
    source VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    client VARCHAR NOT NULL,
    server VARCHAR NOT NULL,
    server_kind VARCHAR,
    calls_per_s DOUBLE,
    error_share DOUBLE,
    p99_ns DOUBLE,
    first_seen_ns BIGINT NOT NULL,
    last_seen_ns BIGINT NOT NULL,
    confirmed_ns BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS outside_series_hourly (
    source VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    service VARCHAR NOT NULL,
    series VARCHAR NOT NULL,
    hour_ns BIGINT NOT NULL,
    low DOUBLE NOT NULL,
    mean DOUBLE NOT NULL,
    high DOUBLE NOT NULL,
    points BIGINT NOT NULL,
    confirmed_ns BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS connector_feeds (
    connector VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    feed VARCHAR NOT NULL,
    read_to_ns BIGINT,
    last_try_ns BIGINT NOT NULL,
    last_good_ns BIGINT,
    next_try_ns BIGINT NOT NULL,
    failures BIGINT NOT NULL,
    problem VARCHAR,
    note VARCHAR,
    facts BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS connector_runs (
    connector VARCHAR NOT NULL,
    run_id VARCHAR NOT NULL,
    sent_at_ns BIGINT NOT NULL
);
ALTER TABLE alert_events ADD COLUMN IF NOT EXISTS connector VARCHAR;
ALTER TABLE alert_events ADD COLUMN IF NOT EXISTS confirmed_ns BIGINT;
