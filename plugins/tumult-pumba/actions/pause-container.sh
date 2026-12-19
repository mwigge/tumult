#!/bin/sh
# tumult-pumba: Pause container processes for a duration.
#
# Pumba pauses the container and automatically unpauses after duration.
#
# Environment variables:
#   TUMULT_CONTAINER   — target container name or ID (required)
#   TUMULT_DURATION    — pause duration e.g. "10s", "1m" (default: 10s)
#   TUMULT_PUMBA_IMAGE — Pumba image, set by the operator only (default: ghcr.io/alexei-led/pumba:1.6.0, pinned by digest)

set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/json.sh"

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
DURATION="${TUMULT_DURATION:-10s}"
PUMBA_IMAGE="${TUMULT_PUMBA_IMAGE:-ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057}"

validate_container_pattern "TUMULT_CONTAINER" "${CONTAINER}"
validate_duration "TUMULT_DURATION" "$DURATION"

# The pumba argv as discrete quoted words, never one string that splits.
set -- pause -d "${DURATION}"

if command -v pumba >/dev/null 2>&1; then
    pumba "$@" "${CONTAINER}" >/dev/null 2>&1
else
    DOCKER_SOCK="${DOCKER_HOST:-unix:///var/run/docker.sock}"
    SOCK_PATH="$(echo "$DOCKER_SOCK" | sed 's|unix://||')"
    docker run --rm -v "${SOCK_PATH}:${SOCK_PATH}" -e "DOCKER_HOST=${DOCKER_SOCK}" \
        "${PUMBA_IMAGE}" "$@" "${CONTAINER}" >/dev/null 2>&1
fi

cat <<EOF
{"chaos.tool":"pumba","chaos.type":"container","chaos.action":"pause","chaos.container":$(json_text "${CONTAINER}"),"chaos.duration":$(json_text "${DURATION}"),"traceparent":$(json_text "${TRACEPARENT:-}")}
EOF
