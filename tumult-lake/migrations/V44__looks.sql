-- Step 44: a run keeps where each of its checks looked from. experiments.looks
-- is a JSON list of {step, layer, by}: layer is black, grey, white or none, and
-- is left out for a check that does not say it; by is step when the author of
-- the test said it. An empty list is a run whose checks did not run. NULL on
-- the rows stored before this step and on a run of an older Tumult.
-- Like the DDL of step 26, the statement is IF NOT EXISTS.
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS looks VARCHAR;
