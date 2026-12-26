#!/bin/sh
# Kill active MySQL connections to a database
# Prints how many connections were killed. A failed list fails the action.
#
# Environment variables:
#   TUMULT_MYSQL_DATABASE - The database whose connections end (required)
#   TUMULT_ONLY_IDLE      - true: kill the idle connections only (default: false)
#   TUMULT_MYSQL_HOST     - MySQL host (default: localhost)
#   TUMULT_MYSQL_PORT     - MySQL port (default: 3306)
#   TUMULT_MYSQL_USER     - MySQL user (default: root)
#   TUMULT_MYSQL_PASSWORD - Password (optional)
#   TUMULT_CONTAINER_ID   - Reach the server inside this container, in place of a host
#   TUMULT_RUNTIME        - Container runtime: docker or podman (default: docker)
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/mysql.sh"

DATABASE="${TUMULT_MYSQL_DATABASE:?TUMULT_MYSQL_DATABASE is required}"
ONLY_IDLE="${TUMULT_ONLY_IDLE:-false}"

validate_identifier "TUMULT_MYSQL_DATABASE" "${DATABASE}"
validate_enum "TUMULT_ONLY_IDLE" "${ONLY_IDLE}" "true false"

IDLE=""
if [ "${ONLY_IDLE}" = true ]; then
    IDLE=" AND command = 'Sleep'"
fi

mysql_target

echo "killing connections to ${DATABASE}"
# A failed list ends the action with the status and the message of mysql.
PIDS=$(mysql_at -N -e \
    "SELECT id FROM information_schema.processlist WHERE db = '${DATABASE}' AND id <> CONNECTION_ID()${IDLE};")

# A connection can end between the list and its KILL. That KILL fails
# without failing the action, and only the connections killed are counted.
COUNT=0
# The list splits on blanks on purpose: one id a line. Each word is checked
# as a whole number before it is used, and no word is read as a file pattern.
set -f
for PID in ${PIDS}; do
    validate_integer "PID" "${PID}"
    if mysql_at -e "KILL ${PID};"; then
        COUNT=$((COUNT + 1))
    fi
done

echo "killed ${COUNT} connections to ${DATABASE}"
