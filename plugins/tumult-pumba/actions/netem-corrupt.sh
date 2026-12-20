#!/bin/sh
# tumult-pumba: Corrupt packets on container egress.
#
# Environment variables:
#   TUMULT_CONTAINER      — target container name or ID (required)
#   TUMULT_CORRUPTION_PCT — corruption percentage 0-100 (default: 5)
#   TUMULT_DURATION       — chaos duration (default: 30s)
#   TUMULT_INTERFACE      — network interface inside container (default: eth0)
#   TUMULT_PUMBA_IMAGE    — Pumba image, set by the operator only (default: ghcr.io/alexei-led/pumba:1.6.0, pinned by digest)

set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/json.sh"

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
CORRUPT_PCT="${TUMULT_CORRUPTION_PCT:-5}"
DURATION="${TUMULT_DURATION:-30s}"
INTERFACE="${TUMULT_INTERFACE:-eth0}"
PUMBA_IMAGE="${TUMULT_PUMBA_IMAGE:-ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057}"

validate_container_pattern "TUMULT_CONTAINER" "${CONTAINER}"
validate_number "TUMULT_CORRUPTION_PCT" "$CORRUPT_PCT"
validate_duration "TUMULT_DURATION" "$DURATION"
validate_interface "TUMULT_INTERFACE" "$INTERFACE"

# The pumba argv as discrete quoted words, never one string that splits.
set -- -d "${DURATION}" netem --interface "${INTERFACE}" corrupt -p "${CORRUPT_PCT}"

if command -v pumba >/dev/null 2>&1; then
    pumba "$@" "${CONTAINER}" >/dev/null 2>&1
else
    DOCKER_SOCK="${DOCKER_HOST:-unix:///var/run/docker.sock}"
    SOCK_PATH="$(echo "$DOCKER_SOCK" | sed 's|unix://||')"
    docker run --rm -v "${SOCK_PATH}:${SOCK_PATH}" -e "DOCKER_HOST=${DOCKER_SOCK}" \
        "${PUMBA_IMAGE}" "$@" "${CONTAINER}" >/dev/null 2>&1
fi

cat <<EOF
{"chaos.tool":"pumba","chaos.type":"netem","chaos.action":"corrupt","chaos.container":$(json_text "${CONTAINER}"),"chaos.interface":$(json_text "${INTERFACE}"),"chaos.duration":$(json_text "${DURATION}"),"netem.corruption_pct":${CORRUPT_PCT},"traceparent":$(json_text "${TRACEPARENT:-}")}
EOF
