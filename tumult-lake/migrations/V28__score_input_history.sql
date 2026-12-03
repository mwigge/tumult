-- Step 28, DORA gap G11: keep the inputs of the score. The function
-- register is written again on every sync, so each version of it is kept,
-- and each set of house parameters. Each stored day names the register
-- version, the parameters hash and the requirement registry version it
-- was scored with. A day stored before this step reads NULL there. No key
-- and no index, like the other tables that receive writes. Each statement
-- is IF NOT EXISTS, like the DDL of step 26.
CREATE TABLE IF NOT EXISTS ict_register_history (
    version BIGINT NOT NULL,
    content_hash VARCHAR NOT NULL,
    register_json VARCHAR NOT NULL,
    recorded_at_ns BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS house_params_history (
    params_hash VARCHAR NOT NULL,
    params_json VARCHAR NOT NULL,
    recorded_at_ns BIGINT NOT NULL
);

ALTER TABLE requirement_status_daily ADD COLUMN IF NOT EXISTS register_version BIGINT;
ALTER TABLE requirement_status_daily ADD COLUMN IF NOT EXISTS params_hash VARCHAR;
ALTER TABLE requirement_status_daily ADD COLUMN IF NOT EXISTS registry_version VARCHAR;
ALTER TABLE maturity_daily ADD COLUMN IF NOT EXISTS register_version BIGINT;
ALTER TABLE maturity_daily ADD COLUMN IF NOT EXISTS params_hash VARCHAR;
ALTER TABLE maturity_daily ADD COLUMN IF NOT EXISTS registry_version VARCHAR;
