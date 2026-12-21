#!/bin/sh
# Keep one CPU busy for TUMULT_SECONDS with a shell loop, then stop. It
# starts no program but the shell, and needs no folder. Prints burned.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"

SECONDS_BUSY="${TUMULT_SECONDS:?TUMULT_SECONDS is required}"
validate_integer "TUMULT_SECONDS" "${SECONDS_BUSY}"
if [ "${SECONDS_BUSY}" -lt 1 ] || [ "${SECONDS_BUSY}" -gt 30 ]; then
    echo "error: TUMULT_SECONDS must be from 1 to 30" >&2
    exit 1
fi
timeout "${SECONDS_BUSY}" sh -c 'while :; do :; done' || true
echo burned
