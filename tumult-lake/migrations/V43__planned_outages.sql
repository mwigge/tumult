-- Step 43: a run keeps what each guard with back_within_s measured of the
-- outage it waited for. experiments.planned_outages is a JSON list of
-- {guard, allowed_s, down_after_s, back_after_s}, in seconds from the start of
-- the method; back_after_s is left out for a target that was not seen back.
-- NULL on a run without such an outage and on the rows stored before this step.
-- Like the DDL of step 26, the statement is IF NOT EXISTS.
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS planned_outages VARCHAR;
