#!/bin/sh
# tumult-pumba: Add network latency to container egress traffic.
#
# Uses Pumba's netem delay command to inject latency into a container's
# network namespace. Works on any platform where Docker runs — no root
# or Linux kernel access required on the host.
#
# Outputs structured JSON for OTel span enrichment and DuckDB analytics.
#
# Environment variables:
#   TUMULT_CONTAINER    — target container name or ID (required)
#   TUMULT_DELAY_MS     — latency to add in milliseconds (default: 100)
#   TUMULT_JITTER_MS    — jitter in milliseconds (default: 10)
#   TUMULT_CORRELATION  — correlation percentage 0-100 (default: 20)
#   TUMULT_DURATION     — chaos duration in seconds (default: 30)
#   TUMULT_INTERFACE    — network interface inside container (default: eth0)
#   TUMULT_TARGET_IP    — optional: only affect traffic to this IP
#   TUMULT_PUMBA_IMAGE  — Pumba image, set by the operator only (default: ghcr.io/alexei-led/pumba:1.6.0, pinned by digest)

set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/json.sh"
. "$(dirname "$0")/../lib/pumba.sh"
pumba_needs_the_socket

CONTAINER="${TUMULT_CONTAINER:?error: TUMULT_CONTAINER is required}"
DELAY_MS="${TUMULT_DELAY_MS:-100}"
JITTER_MS="${TUMULT_JITTER_MS:-10}"
CORRELATION="${TUMULT_CORRELATION:-20}"
DURATION="${TUMULT_DURATION:-30}"
INTERFACE="${TUMULT_INTERFACE:-eth0}"
TARGET_IP="${TUMULT_TARGET_IP:-}"
PUMBA_IMAGE="${TUMULT_PUMBA_IMAGE:-ghcr.io/alexei-led/pumba:1.6.0@sha256:11ed15538c7ec688628e2f53917d949e8c16418c146742731c3030ef276b6057}"

validate_container_pattern "TUMULT_CONTAINER" "${CONTAINER}"
validate_number "TUMULT_DELAY_MS" "$DELAY_MS"
validate_number "TUMULT_JITTER_MS" "$JITTER_MS"
validate_number "TUMULT_CORRELATION" "$CORRELATION"
validate_integer "TUMULT_DURATION" "$DURATION"

# Every value below is interpolated into the pumba argv and the JSON output,
# so anything outside a strict charset is rejected before it can word-split,
# inject extra arguments, or break the output document.

# Interface names: letters, digits, and _ . : - (eth0, ens1f0.50, br-9f2d1c).
case "${INTERFACE}" in
    ''|-*|*[!a-zA-Z0-9_.:-]*)
        echo "error: TUMULT_INTERFACE contains invalid characters: '${INTERFACE}'" >&2
        echo "  allowed: letters, digits, '_', '.', ':', '-' ('-' not first)" >&2
        exit 1
        ;;
esac

# Optional target IP: IPv4/IPv6 characters only.
if [ -n "${TARGET_IP}" ]; then
    case "${TARGET_IP}" in
        *[!0-9a-fA-F.:]*)
            echo "error: TUMULT_TARGET_IP contains invalid characters: '${TARGET_IP}'" >&2
            echo "  allowed: digits, hex letters, '.', ':'" >&2
            exit 1
            ;;
    esac
fi

# The container name lands inside the JSON output document — quotes or
# backslashes would corrupt it.
case "${CONTAINER}" in
    *[\"\\]*)
        echo "error: TUMULT_CONTAINER must not contain quotes or backslashes: '${CONTAINER}'" >&2
        exit 1
        ;;
esac

# Build the pumba argv as discrete quoted words (never an unquoted string,
# which would word-split and allow argument injection).
set -- netem --duration "${DURATION}s" --interface "${INTERFACE}"

if [ -n "${TARGET_IP}" ]; then
    set -- "$@" --target "${TARGET_IP}"
fi

set -- "$@" delay --time "${DELAY_MS}" --jitter "${JITTER_MS}" --correlation "${CORRELATION}"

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

# Structured JSON output for OTel enrichment + DuckDB analytics
# Fields follow the resilience.* namespace convention
TARGET_IP_JSON="null"
[ -n "${TARGET_IP}" ] && TARGET_IP_JSON="$(json_text "${TARGET_IP}")"

cat <<EOF
{"chaos.tool":"pumba","chaos.type":"netem","chaos.action":"delay","chaos.container":$(json_text "${CONTAINER}"),"chaos.interface":$(json_text "${INTERFACE}"),"chaos.duration":$(json_text "${DURATION}s"),"chaos.target_ip":${TARGET_IP_JSON},"netem.delay_ms":${DELAY_MS},"netem.jitter_ms":${JITTER_MS},"netem.correlation_pct":${CORRELATION},"traceparent":$(json_text "${TRACEPARENT:-}")}
EOF
