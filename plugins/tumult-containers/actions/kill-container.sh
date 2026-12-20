#!/bin/sh
# Kill a running container (SIGKILL)
#
# Environment variables:
#   TUMULT_CONTAINER_ID   - Container ID or name (required)
#   TUMULT_RUNTIME        - Container runtime: docker or podman (default: docker)
#   TUMULT_SIGNAL         - Signal to send (default: KILL)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

CONTAINER="${TUMULT_CONTAINER_ID:?TUMULT_CONTAINER_ID is required}"
RUNTIME="${TUMULT_RUNTIME:-docker}"
SIGNAL="${TUMULT_SIGNAL:-KILL}"

validate_enum "TUMULT_RUNTIME" "${RUNTIME}" "docker podman"

# Container names/IDs: letters, digits, '_', '.', '-' (docker naming rules).
case "${CONTAINER}" in
    ''|-*|*[!a-zA-Z0-9_.-]*)
        echo "error: TUMULT_CONTAINER_ID contains invalid characters: '${CONTAINER}'" >&2
        echo "  allowed: letters, digits, '_', '.', '-' ('-' not first)" >&2
        exit 1
        ;;
esac

# Signal names/numbers: letters and digits only (KILL, SIGTERM, 9).
case "${SIGNAL}" in
    ''|*[!a-zA-Z0-9]*)
        echo "error: TUMULT_SIGNAL contains invalid characters: '${SIGNAL}'" >&2
        echo "  allowed: letters, digits" >&2
        exit 1
        ;;
esac

if ! command -v "${RUNTIME}" >/dev/null 2>&1; then
    echo "error: ${RUNTIME} not found" >&2
    exit 1
fi

echo "killing container ${CONTAINER} with signal ${SIGNAL} via ${RUNTIME}"
"${RUNTIME}" kill --signal "${SIGNAL}" "${CONTAINER}"
echo "container ${CONTAINER} killed"
