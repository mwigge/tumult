#!/bin/sh
# Probe: whether the server accepts connections, as pg_isready says
# Outputs: the line of pg_isready, such as
#   "/var/run/postgresql:5432 - accepting connections"
# Fails with the status of pg_isready when the server does not accept
# connections.
#
# Environment variables:
#   TUMULT_PG_DATABASE  - Database to ask for (default: postgres)
#   TUMULT_PG_HOST      - PostgreSQL host (default: localhost)
#   TUMULT_PG_PORT      - PostgreSQL port (default: 5432)
#   TUMULT_PG_USER      - PostgreSQL user (default: postgres)
#   TUMULT_CONTAINER_ID - Ask inside this container, in place of a host
#   TUMULT_RUNTIME      - Container runtime: docker or podman (default: docker)
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/postgres.sh"
. "${SCRIPT_DIR}/../lib/target.sh"

DATABASE="${TUMULT_PG_DATABASE:-postgres}"
validate_identifier "TUMULT_PG_DATABASE" "${DATABASE}"

# Run pg_isready with the arguments that follow, at the place pg_target
# set.
pg_isready_at() {
    if [ -z "${CONTAINER}" ]; then
        pg_isready -h "${HOST}" -p "${PORT}" -U "${USER}" "$@"
    elif [ "${RUNTIME}" = podman ]; then
        podman exec "${CONTAINER}" pg_isready -U "${USER}" "$@"
    else
        docker exec "${CONTAINER}" pg_isready -U "${USER}" "$@"
    fi
}

pg_target pg_isready
pg_isready_at -d "${DATABASE}"
