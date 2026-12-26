#!/bin/sh
# tumult-pumba: Kill container with configurable signal and timing.
#
# Environment variables:
#   TUMULT_CONTAINER   — target container name or regex (required)
#   TUMULT_SIGNAL      — kill signal (default: SIGKILL)
#   TUMULT_INTERVAL    — repeat interval e.g. "10s" (default: empty = once)
#   TUMULT_RANDOM      — if "true", pick random matching container (default: false)
#   TUMULT_PUMBA_IMAGE — Pumba image, set by the operator only (default: ghcr.io/alexei-led/pumba:1.6.0, pinned by digest)

set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/json.sh"
. "$(dirname "$0")/../lib/pumba.sh"
pumba_needs_the_socket

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
SIGNAL="${TUMULT_SIGNAL:-SIGKILL}"
INTERVAL="${TUMULT_INTERVAL:-}"
RANDOM_FLAG="${TUMULT_RANDOM:-false}"
PUMBA_IMAGE="${TUMULT_PUMBA_IMAGE:-ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057}"

validate_container_pattern "TUMULT_CONTAINER" "${CONTAINER}"
# RANDOM_FLAG also lands in the JSON output as a bare true or false.
validate_enum "TUMULT_RANDOM" "${RANDOM_FLAG}" "true false"
[ -z "${INTERVAL}" ] || validate_duration "TUMULT_INTERVAL" "${INTERVAL}"

# Signal names/numbers: letters and digits only (SIGKILL, KILL, 9).
case "${SIGNAL}" in
    ''|*[!a-zA-Z0-9]*)
        echo "error: TUMULT_SIGNAL contains invalid characters: '${SIGNAL}'" >&2
        echo "  allowed: letters, digits" >&2
        exit 1
        ;;
esac

# The pumba argv as discrete quoted words, never one string that splits.
set --
if [ -n "$INTERVAL" ]; then
    set -- "$@" --interval "${INTERVAL}"
fi
if [ "$RANDOM_FLAG" = "true" ]; then
    set -- "$@" --random
fi
set -- "$@" kill --signal "${SIGNAL}"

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
{"chaos.tool":"pumba","chaos.type":"container","chaos.action":"kill","chaos.container":$(json_text "${CONTAINER}"),"chaos.signal":$(json_text "${SIGNAL}"),"chaos.random":${RANDOM_FLAG},"traceparent":$(json_text "${TRACEPARENT:-}")}
EOF
