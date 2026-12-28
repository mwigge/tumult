-- Step 41: what a person confirmed of the text about an incident, such as a
-- post-mortem. symptom is the name of a row of the table of symptoms of the
-- generator, and words_json the words of that table that the text held, as
-- a JSON list, empty when the person named the symptom without a text. The
-- text itself is never kept: text_sha256 says which one it was, NULL without
-- one. An incident has each symptom once. No key and no index, like the
-- other tables that receive writes. The statement is IF NOT EXISTS, like
-- the DDL of step 26.
CREATE TABLE IF NOT EXISTS incident_causes (
    lei VARCHAR NOT NULL,
    incident_ref VARCHAR NOT NULL,
    symptom VARCHAR NOT NULL,
    words_json VARCHAR NOT NULL,
    text_sha256 VARCHAR,
    confirmed_by VARCHAR NOT NULL,
    confirmed_at_ns BIGINT NOT NULL
);
