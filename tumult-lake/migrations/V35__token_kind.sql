-- Step 35: a token is for the HTTP API or for MCP. A token for MCP names
-- its user to the MCP server and opens no route of the API, and a token for
-- the API does not name anyone to MCP. Each token stored before this step
-- is a token for the API, as it was. Like the DDL of step 26, the statement
-- is IF NOT EXISTS.
ALTER TABLE tokens ADD COLUMN IF NOT EXISTS kind VARCHAR DEFAULT 'api';
