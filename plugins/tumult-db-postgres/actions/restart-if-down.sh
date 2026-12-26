#!/bin/sh
# Restart the container of a server that does not answer a query
#
# Asks SELECT 1 with psql inside the container. When the query passes, the
# action does nothing more. When it fails, the action restarts the
# container, and fails when the restart fails.
#
# Environment variables:
#   TUMULT_CONTAINER_ID - The container of the server (required)
#   TUMULT_RUNTIME      - Container runtime: docker or podman (default: docker)
#   TUMULT_PG_DATABASE  - Database to ask (default: postgres)
#   TUMULT_PG_USER      - PostgreSQL user (default: postgres)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

CONTAINER="${TUMULT_CONTAINER_ID:?TUMULT_CONTAINER_ID is required}"
RUNTIME="${TUMULT_RUNTIME:-docker}"
DATABASE="${TUMULT_PG_DATABASE:-postgres}"
USER="${TUMULT_PG_USER:-postgres}"

validate_enum "TUMULT_RUNTIME" "${RUNTIME}" "docker podman"
validate_identifier "TUMULT_PG_DATABASE" "${DATABASE}"
case "${CONTAINER}" in
    ''|-*|*[!a-zA-Z0-9_.-]*)
        echo "error: TUMULT_CONTAINER_ID contains invalid characters: '${CONTAINER}'" >&2
        echo "  allowed: letters, digits, '_', '.', '-' ('-' not first)" >&2
        exit 1
        ;;
esac
case "${USER}" in
    ''|-*|*[!a-zA-Z0-9_.@-]*)
        echo "error: TUMULT_PG_USER contains invalid characters: '${USER}'" >&2
        exit 1
        ;;
esac

if ! command -v "${RUNTIME}" >/dev/null 2>&1; then
    echo "error: ${RUNTIME} not found" >&2
    exit 1
fi

if "${RUNTIME}" exec "${CONTAINER}" psql -U "${USER}" -d "${DATABASE}" -c "SELECT 1;"; then
    echo "the server in ${CONTAINER} answers; nothing to do"
    exit 0
fi

echo "the server in ${CONTAINER} does not answer; restarting the container"
"${RUNTIME}" restart "${CONTAINER}"
