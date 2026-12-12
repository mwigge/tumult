#!/usr/bin/env bash
# First start of the primary only: the role the standby copies with, the
# role of the orders app and the orders table. The image entrypoint runs
# this once, after initdb, against a server that listens on its socket only.
# A standby gets all of it with its copy of the primary.
set -Eeuo pipefail

LAB_REPLICATION_PASSWORD="$(cat "${LAB_PG_REPLICATION_PASSWORD_FILE:?}")"
LAB_APP_PASSWORD="$(cat "${LAB_PG_APP_PASSWORD_FILE:?}")"
export LAB_REPLICATION_PASSWORD LAB_APP_PASSWORD

# The passwords reach psql through its environment, never its command line.
psql --no-psqlrc --set=ON_ERROR_STOP=1 --no-password \
    --username="${POSTGRES_USER:-postgres}" --dbname="${POSTGRES_DB:-orders}" <<'SQL'
\getenv replication_password LAB_REPLICATION_PASSWORD
\getenv app_password LAB_APP_PASSWORD
CREATE ROLE replicator WITH LOGIN REPLICATION PASSWORD :'replication_password';
CREATE ROLE orders_app WITH LOGIN PASSWORD :'app_password';
CREATE TABLE orders (
    seq bigint PRIMARY KEY,
    written_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
GRANT SELECT, INSERT ON orders TO orders_app;
SQL
