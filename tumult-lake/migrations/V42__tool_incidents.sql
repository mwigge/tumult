-- Step 42: the incidents that a connector reads from an incident tool, such
-- as PagerDuty, are rows of incident_versions too. lei is then 'tool:' and
-- the name of the connector, which is no LEI, so no score of DORA reads
-- them, and source is the kind of the tool. Such an incident is no report to
-- an authority: its stage is 'none', it has one row, and an update of the
-- tool changes that row. environment is the one of the connector, and
-- tool_json what the tool says of the incident beside its text: its status,
-- its severity, its times, its services and its page. text_asked_ns is when
-- Tumult last asked for its post-mortem, NULL before the first time. All
-- three are NULL for a report to an authority.
--
-- The title and the post-mortem are in incident_texts, one row for each
-- incident that has a text, because not everybody may read them: no SQL of
-- a caller reads that table. No key and no index, like the other tables of
-- the incidents. The statements are IF NOT EXISTS, like the DDL of step 26.
ALTER TABLE incident_versions ADD COLUMN IF NOT EXISTS environment VARCHAR;
ALTER TABLE incident_versions ADD COLUMN IF NOT EXISTS tool_json VARCHAR;
ALTER TABLE incident_versions ADD COLUMN IF NOT EXISTS text_asked_ns BIGINT;

CREATE TABLE IF NOT EXISTS incident_texts (
    lei VARCHAR NOT NULL,
    incident_ref VARCHAR NOT NULL,
    title VARCHAR NOT NULL,
    post_mortem VARCHAR
);
