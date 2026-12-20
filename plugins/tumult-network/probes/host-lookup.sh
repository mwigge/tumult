#!/bin/sh
# Probe: the address the system resolver gives a host name, as getent
# hosts reads it: the hosts file first, then DNS, as the system is set up.
# Outputs: the first address. Fails when the name does not resolve.
#
# Environment variables:
#   TUMULT_TARGET_HOST - Host name to look up (required)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

TARGET="${TUMULT_TARGET_HOST:?TUMULT_TARGET_HOST is required}"
validate_host "TUMULT_TARGET_HOST" "${TARGET}"

if ! command -v getent >/dev/null 2>&1; then
    echo "error: getent not found" >&2
    exit 1
fi

FOUND=$(getent hosts "${TARGET}") || {
    echo "error: ${TARGET} does not resolve" >&2
    exit 2
}
printf '%s\n' "${FOUND}" | awk 'NR == 1 { print $1 }'
