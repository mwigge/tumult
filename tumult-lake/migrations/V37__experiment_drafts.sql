-- Step 37: the drafts of experiments. A draft is a definition of
-- run_registry with the kind 'draft', which has the text and its hash and an
-- id of its own: a file with the same text is another row. A row here says
-- that a version was asked for: the first row of a version made it, and a
-- later row with the same version asks for its text again, so the newest row
-- of a draft names the version that was asked for last. It says who asked for it, through which
-- client, for which environment, from which candidate and why. drafted_by_id
-- is the id of the user, client the name the client of an agent gave itself,
-- NULL when no agent asked. reasons_json is what the generator said of the
-- candidate when the version was made. A row is never changed or removed. No
-- key and no index, like the other tables that receive writes. The statement
-- is IF NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS experiment_drafts (
    id VARCHAR NOT NULL,
    version BIGINT NOT NULL,
    kind VARCHAR NOT NULL,
    registry_id VARCHAR NOT NULL,
    environment VARCHAR NOT NULL,
    candidate VARCHAR NOT NULL,
    drafted_by VARCHAR NOT NULL,
    drafted_by_id VARCHAR NOT NULL,
    client VARCHAR,
    reasons_json VARCHAR NOT NULL,
    drafted_at_ns BIGINT NOT NULL
);
