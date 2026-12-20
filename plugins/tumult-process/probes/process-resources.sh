#!/bin/sh
# Probe: get process CPU and memory usage
# Outputs: JSON with cpu_percent and mem_percent
#
# Environment variables:
#   TUMULT_PID       - Process ID to check (optional, preferred)
#   TUMULT_NAME      - Whole process name to check via pgrep -x (optional)
#   TUMULT_PATTERN   - Process pattern to check via pgrep -f (optional)
#
# Priority: PID > NAME > PATTERN (first match wins). A name or a pattern
# checks the oldest process that matches.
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
    PID="${TUMULT_PID}"
elif [ -n "${TUMULT_NAME}" ]; then
    PID=$(pgrep -o -x -- "$(literal_process_name "${TUMULT_NAME}")" 2>/dev/null) || {
        echo '{"cpu_percent": 0, "mem_percent": 0, "running": false}'
        exit 0
    }
elif [ -n "${TUMULT_PATTERN}" ]; then
    PID=$(pgrep -o -f -- "${TUMULT_PATTERN}" 2>/dev/null) || {
        echo '{"cpu_percent": 0, "mem_percent": 0, "running": false}'
        exit 0
    }
else
    echo "error: one of TUMULT_PID, TUMULT_NAME, or TUMULT_PATTERN is required" >&2
    exit 1
fi

if ! kill -0 "${PID}" 2>/dev/null; then
    echo '{"cpu_percent": 0, "mem_percent": 0, "running": false}'
    exit 0
fi

OS="$(uname -s)"
case "${OS}" in
    Linux)
        ps -p "${PID}" -o %cpu=,%mem= 2>/dev/null | awk '{ printf "{\"cpu_percent\": %s, \"mem_percent\": %s, \"running\": true}", $1, $2 }'
        ;;
    Darwin)
        ps -p "${PID}" -o %cpu=,%mem= 2>/dev/null | awk '{ printf "{\"cpu_percent\": %s, \"mem_percent\": %s, \"running\": true}", $1, $2 }'
        ;;
    *)
        echo "error: unsupported OS: ${OS}" >&2
        exit 1
        ;;
esac
