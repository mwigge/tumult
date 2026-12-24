#!/bin/sh
# tumult-pumba: Add packet loss to container egress traffic.
#
# Outputs structured JSON for OTel span enrichment and DuckDB analytics.
#
# Environment variables:
#   TUMULT_CONTAINER    — target container name or ID (required)
#   TUMULT_LOSS_PCT     — packet loss percentage 0-100 (default: 10)
#   TUMULT_CORRELATION  — correlation percentage 0-100 (default: 25)
#   TUMULT_DURATION     — chaos duration e.g. "30s", "5m" (default: 30s)
#   TUMULT_INTERFACE    — network interface inside container (default: eth0)
#   TUMULT_TARGET_IP    — optional: only affect traffic to this IP
#   TUMULT_PUMBA_IMAGE  — Pumba image, set by the operator only (default: ghcr.io/alexei-led/pumba:1.6.0, pinned by digest)

set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/json.sh"
. "$(dirname "$0")/../lib/pumba.sh"
pumba_needs_the_socket

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
LOSS_PCT="${TUMULT_LOSS_PCT:-10}"
CORRELATION="${TUMULT_CORRELATION:-25}"
DURATION="${TUMULT_DURATION:-30s}"
INTERFACE="${TUMULT_INTERFACE:-eth0}"
TARGET_IP="${TUMULT_TARGET_IP:-}"
PUMBA_IMAGE="${TUMULT_PUMBA_IMAGE:-ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057}"

validate_container_pattern "TUMULT_CONTAINER" "${CONTAINER}"
validate_number "TUMULT_LOSS_PCT" "$LOSS_PCT"
validate_number "TUMULT_CORRELATION" "$CORRELATION"
validate_duration "TUMULT_DURATION" "$DURATION"
validate_interface "TUMULT_INTERFACE" "$INTERFACE"

# Optional target: an IP address or a range, such as 10.0.1.0/24.
if [ -n "${TARGET_IP}" ]; then
    case "${TARGET_IP}" in
        *[!0-9a-fA-F.:/]*)
            echo "error: TUMULT_TARGET_IP contains invalid characters: '${TARGET_IP}'" >&2
            echo "  allowed: digits, hex letters, '.', ':', '/'" >&2
            exit 1
            ;;
    esac
fi

# The pumba argv as discrete quoted words, never one string that splits.
set -- netem --duration "${DURATION}" --interface "${INTERFACE}"

if [ -n "$TARGET_IP" ]; then
    set -- "$@" --target "${TARGET_IP}"
fi

set -- "$@" loss --percent "${LOSS_PCT}" --correlation "${CORRELATION}"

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

TARGET_IP_JSON="null"
[ -n "${TARGET_IP}" ] && TARGET_IP_JSON="$(json_text "${TARGET_IP}")"

cat <<EOF
{"chaos.tool":"pumba","chaos.type":"netem","chaos.action":"loss","chaos.container":$(json_text "${CONTAINER}"),"chaos.interface":$(json_text "${INTERFACE}"),"chaos.duration":$(json_text "${DURATION}"),"chaos.target_ip":${TARGET_IP_JSON},"netem.loss_pct":${LOSS_PCT},"netem.correlation_pct":${CORRELATION},"traceparent":$(json_text "${TRACEPARENT:-}")}
EOF
