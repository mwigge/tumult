#!/bin/sh
# Terminate active PostgreSQL connections to a database
# Prints how many connections were terminated. A failed query fails the action.
#
# Environment variables:
#   TUMULT_PG_DATABASE  - The database whose connections end (required)
#   TUMULT_ONLY_IDLE    - true: end the idle connections only (default: false)
#   TUMULT_PG_HOST      - PostgreSQL host (default: localhost)
#   TUMULT_PG_PORT      - PostgreSQL port (default: 5432)
#   TUMULT_PG_USER      - PostgreSQL user (default: postgres)
#   TUMULT_PG_PASSWORD  - Password (optional, not with a container)
#   TUMULT_CONTAINER_ID - Reach the server inside this container, in place of a host
#   TUMULT_RUNTIME      - Container runtime: docker or podman (default: docker)
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/postgres.sh"
. "${SCRIPT_DIR}/../lib/target.sh"
. "${SCRIPT_DIR}/../lib/psql.sh"

DATABASE="${TUMULT_PG_DATABASE:?TUMULT_PG_DATABASE is required}"
ONLY_IDLE="${TUMULT_ONLY_IDLE:-false}"

validate_identifier "TUMULT_PG_DATABASE" "${DATABASE}"
validate_enum "TUMULT_ONLY_IDLE" "${ONLY_IDLE}" "true false"

IDLE=""
if [ "${ONLY_IDLE}" = true ]; then
    IDLE=" AND state = 'idle'"
fi

pg_target psql

# Use .pgpass file to avoid /proc/environ exposure
use_password_file_on_the_network

# A failed query ends the action with the status and the message of psql.
RESULT=$(pg_psql -d postgres -t \
    -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = \$\$${DATABASE}\$\$ AND pid <> pg_backend_pid()${IDLE};")
# One row per connection: t when it was terminated, f when it had gone already.
COUNT=$(echo "${RESULT}" | awk '$1 == "t" { count++ } END { print count+0 }')

echo "terminated ${COUNT} connections to ${DATABASE}"
