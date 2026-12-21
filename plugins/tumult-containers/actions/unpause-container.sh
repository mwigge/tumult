#!/bin/sh
# Unpause a paused container
#
# Environment variables:
#   TUMULT_CONTAINER_ID   - Container ID or name (required)
#   TUMULT_RUNTIME        - Container runtime: docker or podman (default: docker)
#   TUMULT_IF_NOT         - fail (default), ok: a running container is a
#                           success, ok-or-absent: so is a missing one,
#                           not-paused: so is a container in any state but
#                           paused
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/state.sh"

CONTAINER="${TUMULT_CONTAINER_ID:?TUMULT_CONTAINER_ID is required}"
RUNTIME="${TUMULT_RUNTIME:-docker}"
IF_NOT="${TUMULT_IF_NOT:-fail}"

validate_enum "TUMULT_RUNTIME" "${RUNTIME}" "docker podman"
validate_enum "TUMULT_IF_NOT" "${IF_NOT}" "fail ok ok-or-absent not-paused"

# Container names/IDs: letters, digits, '_', '.', '-' (docker naming rules).
case "${CONTAINER}" in
    ''|-*|*[!a-zA-Z0-9_.-]*)
        echo "error: TUMULT_CONTAINER_ID contains invalid characters: '${CONTAINER}'" >&2
        echo "  allowed: letters, digits, '_', '.', '-' ('-' not first)" >&2
        exit 1
        ;;
esac

if ! command -v "${RUNTIME}" >/dev/null 2>&1; then
    echo "error: ${RUNTIME} not found" >&2
    exit 1
fi

if [ "${IF_NOT}" = not-paused ]; then
    if acts_only_when "paused"; then
        exit 0
    fi
elif nothing_to_do "running"; then
    exit 0
fi

echo "unpausing container ${CONTAINER} via ${RUNTIME}"
"${RUNTIME}" unpause "${CONTAINER}"
echo "container ${CONTAINER} unpaused"
