#!/bin/sh
# Probe: the version of the server, as SELECT version() gives it
# Outputs: one line, such as "PostgreSQL 16.4 on x86_64-pc-linux-musl, ..."
# A failed query fails the probe with the message of psql.
#
# Environment variables:
#   TUMULT_PG_DATABASE  - Database to connect to (default: postgres)
#   TUMULT_PG_HOST      - PostgreSQL host (default: localhost)
#   TUMULT_PG_PORT      - PostgreSQL port (default: 5432)
#   TUMULT_PG_USER      - PostgreSQL user (default: postgres)
#   TUMULT_PG_PASSWORD  - Password (optional, not with a container)
#   TUMULT_CONTAINER_ID - Ask inside this container, in place of a host
#   TUMULT_RUNTIME      - Container runtime: docker or podman (default: docker)
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/postgres.sh"
. "${SCRIPT_DIR}/../lib/target.sh"
. "${SCRIPT_DIR}/../lib/psql.sh"

DATABASE="${TUMULT_PG_DATABASE:-postgres}"
validate_identifier "TUMULT_PG_DATABASE" "${DATABASE}"

pg_target psql
use_password_file_on_the_network
pg_psql -d "${DATABASE}" -t -A -c "SELECT version();"
