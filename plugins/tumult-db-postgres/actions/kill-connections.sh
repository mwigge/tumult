#!/bin/sh
# Terminate active PostgreSQL connections to a database, or the idle
# connections of every database of the server.
# Prints how many connections were terminated. A failed query fails the action.
#
# Environment variables:
#   TUMULT_PG_DATABASE  - The database whose connections end (required, unless TUMULT_ALL)
#   TUMULT_ALL          - true: the idle connections of every database; takes
#                         no TUMULT_PG_DATABASE and needs TUMULT_ONLY_IDLE=true (default: false)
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

ALL="${TUMULT_ALL:-false}"
ONLY_IDLE="${TUMULT_ONLY_IDLE:-false}"
validate_enum "TUMULT_ALL" "${ALL}" "true false"
validate_enum "TUMULT_ONLY_IDLE" "${ONLY_IDLE}" "true false"

IDLE=""
if [ "${ONLY_IDLE}" = true ]; then
    IDLE=" AND state = 'idle'"
fi
if [ "${ALL}" = true ]; then
    if [ -n "${TUMULT_PG_DATABASE:-}" ]; then
        echo "error: TUMULT_ALL and TUMULT_PG_DATABASE do not go together" >&2
        exit 1
    fi
    if [ "${ONLY_IDLE}" != true ]; then
        echo "error: TUMULT_ALL ends idle connections only: set TUMULT_ONLY_IDLE=true" >&2
        exit 1
    fi
    WHERE="pid <> pg_backend_pid()${IDLE}"
    NAMED="every database"
else
    DATABASE="${TUMULT_PG_DATABASE:?TUMULT_PG_DATABASE is required}"
    validate_identifier "TUMULT_PG_DATABASE" "${DATABASE}"
    WHERE="datname = \$\$${DATABASE}\$\$ AND pid <> pg_backend_pid()${IDLE}"
    NAMED="${DATABASE}"
fi

pg_target psql

# Use .pgpass file to avoid /proc/environ exposure
use_password_file_on_the_network

# A failed query ends the action with the status and the message of psql.
RESULT=$(pg_psql -d postgres -t \
    -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE ${WHERE};")
# One row per connection: t when it was terminated, f when it had gone already.
COUNT=$(echo "${RESULT}" | awk '$1 == "t" { count++ } END { print count+0 }')

echo "terminated ${COUNT} connections to ${NAMED}"
