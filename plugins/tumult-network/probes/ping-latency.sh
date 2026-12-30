#!/bin/sh
# Probe: measure round-trip latency to a host
# Outputs: latency in milliseconds (float). A host that does not answer fails
# the probe with the message of ping.
#
# Environment variables:
#   TUMULT_TARGET_HOST - Host to ping (required)
#   TUMULT_PING_COUNT  - Number of pings (default: 3)
#   TUMULT_WAIT_S      - Seconds to wait for each answer, 1 to 60 (default: the wait of ping)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

TARGET="${TUMULT_TARGET_HOST:?TUMULT_TARGET_HOST is required}"
COUNT="${TUMULT_PING_COUNT:-3}"
WAIT="${TUMULT_WAIT_S:-}"
validate_host "TUMULT_TARGET_HOST" "${TARGET}"
validate_integer "TUMULT_PING_COUNT" "${COUNT}"
if [ -n "${WAIT}" ]; then
    validate_integer "TUMULT_WAIT_S" "${WAIT}"
    if [ "${WAIT}" -lt 1 ] || [ "${WAIT}" -gt 60 ]; then
        echo "error: TUMULT_WAIT_S must be 1 to 60 seconds, got: '${WAIT}'" >&2
        exit 1
    fi
fi

# The options and the summary line of ping differ on another system.
OS="$(uname -s)"
if [ "${OS}" != Linux ]; then
    echo "error: unsupported OS: ${OS}" >&2
    exit 1
fi

set --
if [ -n "${WAIT}" ]; then
    set -- -W "${WAIT}"
fi

# The ping runs on its own first, so a host that does not answer ends the
# probe with the status of ping, and what ping printed goes to stderr.
OUTPUT=$(ping -c "${COUNT}" "$@" -q "${TARGET}") || {
    STATUS=$?
    printf '%s\n' "${OUTPUT}" >&2
    exit "${STATUS}"
}

# The summary line is "rtt min/avg/max/mdev = 0.045/0.052/0.061/0.007 ms". A
# ping without one measured nothing either.
LATENCY=$(printf '%s\n' "${OUTPUT}" | awk -F'/' '/^rtt/ { print $5 }')
if [ -z "${LATENCY}" ]; then
    echo "error: ping ${TARGET} printed no round-trip time" >&2
    printf '%s\n' "${OUTPUT}" >&2
    exit 1
fi

echo "${LATENCY}"
