#!/bin/sh
# Probe: check if a process is running
# Outputs: "true" or "false"
#
# Environment variables:
#   TUMULT_PID       - Process ID to check (optional, preferred)
#   TUMULT_NAME      - Whole process name to check via pgrep -x (optional)
#   TUMULT_PATTERN   - Process pattern to check via pgrep -f (optional)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

# Default unset target vars so set -u does not abort before the friendly
# "one of TUMULT_PID, TUMULT_NAME, or TUMULT_PATTERN is required" check.
TUMULT_PID="${TUMULT_PID:-}"
TUMULT_NAME="${TUMULT_NAME:-}"
TUMULT_PATTERN="${TUMULT_PATTERN:-}"

# A name or a pattern reaches pgrep or pkill after `--`, and may not read as
# an option or match every process.
[ -z "${TUMULT_NAME}" ] || validate_process_name "TUMULT_NAME" "${TUMULT_NAME}"
[ -z "${TUMULT_PATTERN}" ] || validate_process_name "TUMULT_PATTERN" "${TUMULT_PATTERN}"
[ -z "${TUMULT_PATTERN}" ] || validate_pattern_length "TUMULT_PATTERN" "${TUMULT_PATTERN}"

if [ -n "${TUMULT_PID}" ]; then
    validate_integer "TUMULT_PID" "${TUMULT_PID}"
fi

if [ -n "${TUMULT_PID}" ]; then
    if kill -0 "${TUMULT_PID}" 2>/dev/null; then
        echo "true"
    else
        echo "false"
    fi
elif [ -n "${TUMULT_NAME}" ]; then
    if pgrep -x -- "$(literal_process_name "${TUMULT_NAME}")" >/dev/null 2>&1; then
        echo "true"
    else
        echo "false"
    fi
elif [ -n "${TUMULT_PATTERN}" ]; then
    if pgrep -f -- "${TUMULT_PATTERN}" >/dev/null 2>&1; then
        echo "true"
    else
        echo "false"
    fi
else
    echo "error: one of TUMULT_PID, TUMULT_NAME, or TUMULT_PATTERN is required" >&2
    exit 1
fi
