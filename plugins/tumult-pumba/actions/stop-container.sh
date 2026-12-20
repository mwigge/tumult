#!/bin/sh
# tumult-pumba: Stop container with grace period and optional restart.
#
# Environment variables:
#   TUMULT_CONTAINER   — target container name or ID (required)
#   TUMULT_DURATION    — stop duration before restart e.g. "30s" (default: 30s)
#   TUMULT_RESTART     — restart after stop: "true"/"false" (default: false)
#   TUMULT_PUMBA_IMAGE — Pumba image, set by the operator only (default: ghcr.io/alexei-led/pumba:1.6.0, pinned by digest)

set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/json.sh"

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
DURATION="${TUMULT_DURATION:-30s}"
RESTART="${TUMULT_RESTART:-false}"
PUMBA_IMAGE="${TUMULT_PUMBA_IMAGE:-ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057}"

validate_container_pattern "TUMULT_CONTAINER" "${CONTAINER}"
validate_duration "TUMULT_DURATION" "$DURATION"
# RESTART also lands in the JSON output as a bare true or false.
validate_enum "TUMULT_RESTART" "${RESTART}" "true false"

# The pumba argv as discrete quoted words, never one string that splits.
if [ "$RESTART" = "true" ]; then
    set -- -d "${DURATION}" restart
else
    set -- stop -d "${DURATION}"
fi

if command -v pumba >/dev/null 2>&1; then
    pumba "$@" "${CONTAINER}" >/dev/null 2>&1
else
    DOCKER_SOCK="${DOCKER_HOST:-unix:///var/run/docker.sock}"
    SOCK_PATH="$(echo "$DOCKER_SOCK" | sed 's|unix://||')"
    docker run --rm -v "${SOCK_PATH}:${SOCK_PATH}" -e "DOCKER_HOST=${DOCKER_SOCK}" \
        "${PUMBA_IMAGE}" "$@" "${CONTAINER}" >/dev/null 2>&1
fi

cat <<EOF
{"chaos.tool":"pumba","chaos.type":"container","chaos.action":"stop","chaos.container":$(json_text "${CONTAINER}"),"chaos.duration":$(json_text "${DURATION}"),"chaos.restart":${RESTART},"traceparent":$(json_text "${TRACEPARENT:-}")}
EOF
