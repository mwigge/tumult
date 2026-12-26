#!/bin/sh
# tumult-pumba: Limit bandwidth on container egress.
#
# Environment variables:
#   TUMULT_CONTAINER   — target container name or ID (required)
#   TUMULT_RATE        — bandwidth limit e.g. "100kbit", "1mbit" (default: 100kbit)
#   TUMULT_DURATION    — chaos duration (default: 30s)
#   TUMULT_INTERFACE   — network interface inside container (default: eth0)
#   TUMULT_PUMBA_IMAGE — Pumba image, set by the operator only (default: ghcr.io/alexei-led/pumba:1.6.0, pinned by digest)

set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/json.sh"
. "$(dirname "$0")/../lib/pumba.sh"
pumba_needs_the_socket

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
RATE="${TUMULT_RATE:-100kbit}"
DURATION="${TUMULT_DURATION:-30s}"
INTERFACE="${TUMULT_INTERFACE:-eth0}"
PUMBA_IMAGE="${TUMULT_PUMBA_IMAGE:-ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057}"

validate_container_pattern "TUMULT_CONTAINER" "${CONTAINER}"
validate_duration "TUMULT_DURATION" "$DURATION"
validate_interface "TUMULT_INTERFACE" "$INTERFACE"

# Rate: digits, '.' and a unit, such as 100kbit or 1mbit.
case "${RATE}" in
    ''|*[!0-9a-zA-Z.]*)
        echo "error: TUMULT_RATE must be a rate such as 100kbit or 1mbit, got: '${RATE}'" >&2
        exit 1
        ;;
esac

# The pumba argv as discrete quoted words, never one string that splits.
set -- netem --duration "${DURATION}" --interface "${INTERFACE}" rate --rate "${RATE}"

# The error output of Pumba is kept for the journal; its output is not.
PUMBA_STATUS=0
if command -v pumba >/dev/null 2>&1; then
    PUMBA_ERRORS=$(pumba "$@" "${CONTAINER}" 2>&1 >/dev/null) || PUMBA_STATUS=$?
else
    DOCKER_SOCK="${DOCKER_HOST:-unix:///var/run/docker.sock}"
    SOCK_PATH="$(echo "$DOCKER_SOCK" | sed 's|unix://||')"
    PUMBA_ERRORS=$(docker run --rm -v "${SOCK_PATH}:${SOCK_PATH}" -e "DOCKER_HOST=${DOCKER_SOCK}" \
        "${PUMBA_IMAGE}" "$@" "${CONTAINER}" 2>&1 >/dev/null) || PUMBA_STATUS=$?
fi
pumba_result "${PUMBA_STATUS}" "${PUMBA_ERRORS}"

cat <<EOF
{"chaos.tool":"pumba","chaos.type":"netem","chaos.action":"rate","chaos.container":$(json_text "${CONTAINER}"),"chaos.interface":$(json_text "${INTERFACE}"),"chaos.duration":$(json_text "${DURATION}"),"netem.rate":$(json_text "${RATE}"),"traceparent":$(json_text "${TRACEPARENT:-}")}
EOF
