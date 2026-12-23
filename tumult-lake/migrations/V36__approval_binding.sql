-- Step 36: an approval binds the tools of its plan, and a run names its
-- people. approval_requests.tools is a JSON object of each tool the plan
-- uses and its digest, NULL on a request stored before this step: its next
-- approval stores it. approval_requests.binding counts what the request was
-- bound to: 1 when it was made, and one more each time a change bound it
-- again. The experiments columns name who asked for a run of
-- the daemon, who approved it and who broke the glass, NULL on every other
-- run and on the rows stored before this step. Like the DDL of step 26,
-- each statement is IF NOT EXISTS.
ALTER TABLE approval_requests ADD COLUMN IF NOT EXISTS tools JSON;
ALTER TABLE approval_requests ADD COLUMN IF NOT EXISTS binding BIGINT DEFAULT 1;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS requested_by VARCHAR;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS approved_by VARCHAR;
ALTER TABLE experiments ADD COLUMN IF NOT EXISTS break_glass_by VARCHAR;
