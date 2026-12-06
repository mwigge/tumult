#!/bin/sh
# tumult-pumba: Check if target container is running.
#
# Environment variables:
#   TUMULT_CONTAINER — target container name or ID (required)

set -eu

. "$(dirname "$0")/../../lib/validate.sh"

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
validate_container "TUMULT_CONTAINER" "${CONTAINER}"

STATE=$(docker inspect --format '{{.State.Running}}' "${CONTAINER}" 2>/dev/null) || {
    echo "false"
    exit 0
}

echo "${STATE}"
