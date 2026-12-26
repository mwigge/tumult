#!/bin/sh
# Exhaust PostgreSQL connection pool by opening idle connections
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/postgres.sh"

HOST="${TUMULT_PG_HOST:-localhost}"
PORT="${TUMULT_PG_PORT:-5432}"
USER="${TUMULT_PG_USER:-postgres}"
DATABASE="${TUMULT_PG_DATABASE:?TUMULT_PG_DATABASE is required}"
COUNT="${TUMULT_CONNECTION_COUNT:-50}"
DURATION="${TUMULT_DURATION:-30}"

validate_identifier "TUMULT_PG_DATABASE" "${DATABASE}"
validate_integer "TUMULT_CONNECTION_COUNT" "${COUNT}"
validate_integer "TUMULT_DURATION" "${DURATION}"

# Safety cap: max 500 connections to prevent fork-bombing the host
if [ "${COUNT}" -gt 500 ]; then
    echo "error: TUMULT_CONNECTION_COUNT capped at 500, got: ${COUNT}" >&2
    exit 1
fi

if ! command -v psql >/dev/null 2>&1; then
    echo "error: psql not found" >&2
    exit 1
fi

# Use .pgpass file to avoid /proc/environ exposure. The trap of cleanup
# below takes over the removal of the file.
use_password_file

echo "opening ${COUNT} idle connections to ${DATABASE} for ${DURATION}s"

set -f
PIDS=""
# What PostgreSQL says to the connections that it does not take.
REFUSED=$(mktemp)
# Clean up the background processes and the files at the end, however it ends.
# PIDS holds the process ids that this script started, split on blanks on
# purpose. No word of it is read as a file pattern (set -f above).
cleanup() {
    for PID in ${PIDS}; do
        kill "${PID}" 2>/dev/null || true
    done
    rm -f "${PGPASS_FILE}" "${REFUSED}"
}
trap cleanup EXIT
# A stop ends the connections: that PostgreSQL took none is then not true. What
# it said so far is told before the file is gone.
stopped() {
    if [ -s "${REFUSED}" ]; then
        echo "stopped. PostgreSQL said:" >&2
        head -n 3 "${REFUSED}" >&2
    fi
    exit 143
}
trap stopped INT TERM

i=0
while [ "$i" -lt "${COUNT}" ]; do
    psql -h "${HOST}" -p "${PORT}" -U "${USER}" -d "${DATABASE}" -c \
        "SELECT pg_sleep(${DURATION});" >/dev/null 2>>"${REFUSED}" &
    PIDS="${PIDS} $!"
    i=$((i + 1))
done

echo "holding the connections for ${DURATION}s"

HELD=0
for PID in ${PIDS}; do
    if wait "${PID}" 2>/dev/null; then
        HELD=$((HELD + 1))
    fi
done

# Some are refused at the limit of the server, which is the fault. When it
# took none, nothing was held.
if [ "${HELD}" -eq 0 ] && [ "${COUNT}" -gt 0 ]; then
    echo "error: PostgreSQL took none of the ${COUNT} connections. It says:" >&2
    head -n 3 "${REFUSED}" >&2
    exit 1
fi

echo "held ${HELD} of ${COUNT} connections, all released"
