-- Step 34: run_slo_impacts keeps the test advice band each SLO had when
-- the run started (room, care, protect or freeze), so the evidence says why
-- the test ran then. NULL when the run could not read the budget of the
-- SLO, and on the rows stored before this step. Like the DDL of step 26,
-- the statement is IF NOT EXISTS.
ALTER TABLE run_slo_impacts ADD COLUMN IF NOT EXISTS band_at_start VARCHAR;
