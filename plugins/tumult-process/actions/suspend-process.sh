#!/bin/sh
# Suspend a process (SIGSTOP)
#
# Environment variables:
#   TUMULT_PID       - Process ID to suspend (optional, preferred)
#   TUMULT_NAME      - Whole process name to suspend, matched with pgrep -x (optional)
#   TUMULT_PATTERN   - Process pattern to suspend, matched with pgrep -f, at
#                      least 6 characters other than . (optional)
#   TUMULT_COUNT     - How many processes a name or a pattern may signal, 1
#                      to 16 (default: 1)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../../lib/process.sh"

# Default unset target vars so set -u does not abort before the friendly
# "one of TUMULT_PID, TUMULT_NAME, or TUMULT_PATTERN is required" check.
TUMULT_PID="${TUMULT_PID:-}"
TUMULT_NAME="${TUMULT_NAME:-}"
TUMULT_PATTERN="${TUMULT_PATTERN:-}"
# A name or a pattern may signal one process, or TUMULT_COUNT when the step
# gives it.
COUNT="${TUMULT_COUNT:-1}"
validate_process_count "TUMULT_COUNT" "${COUNT}"

# A name or a pattern reaches pgrep after `--`, and may not read as an
# option or match every process. A step never signals pid 0 or 1, Tumult,
# its parent or a process Tumult started (lib/process.sh).
[ -z "${TUMULT_NAME}" ] || validate_process_name "TUMULT_NAME" "${TUMULT_NAME}"
[ -z "${TUMULT_PATTERN}" ] || validate_process_name "TUMULT_PATTERN" "${TUMULT_PATTERN}"
[ -z "${TUMULT_PATTERN}" ] || validate_pattern_length "TUMULT_PATTERN" "${TUMULT_PATTERN}"

if [ -n "${TUMULT_PID}" ]; then
    validate_integer "TUMULT_PID" "${TUMULT_PID}"
    refuse_pid_of_tumult "TUMULT_PID" "${TUMULT_PID}"
fi

if [ -n "${TUMULT_PID}" ]; then
    echo "suspending PID ${TUMULT_PID}"
    kill -STOP "${TUMULT_PID}"
    echo "process ${TUMULT_PID} suspended"
elif [ -n "${TUMULT_NAME}" ]; then
    echo "suspending processes named '${TUMULT_NAME}'"
    TARGETS="$(pids_to_signal name "${TUMULT_NAME}" "${COUNT}")"
    signal_pids STOP "${TARGETS}"
    echo "processes named '${TUMULT_NAME}' suspended"
elif [ -n "${TUMULT_PATTERN}" ]; then
    echo "suspending processes matching '${TUMULT_PATTERN}'"
    TARGETS="$(pids_to_signal pattern "${TUMULT_PATTERN}" "${COUNT}")"
    signal_pids STOP "${TARGETS}"
    echo "processes matching '${TUMULT_PATTERN}' suspended"
else
    echo "error: one of TUMULT_PID, TUMULT_NAME, or TUMULT_PATTERN is required" >&2
    exit 1
fi
