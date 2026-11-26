-- Step 27. A lake first made by 2.19.0 to 2.22.0 (DuckDB 1.5) keeps the
-- default of approval_requests.break_glass as CAST('f' AS BOOLEAN). The value
-- is the same, but the catalog differs from a new lake. Write it again.
ALTER TABLE approval_requests ALTER COLUMN break_glass SET DEFAULT FALSE;
