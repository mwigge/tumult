#!/bin/sh
# Kill a process by PID, name, or pattern
#
# Environment variables:
#   TUMULT_PID       - Process ID to kill (optional, preferred)
#   TUMULT_NAME      - Whole process name to kill, matched with pgrep -x (optional)
#   TUMULT_PATTERN   - Process pattern to kill, matched with pgrep -f, at
#                      least 6 characters other than . (optional)
#   TUMULT_COUNT     - How many processes a name or a pattern may signal, 1
#                      to 16 (default: 1)
#   TUMULT_SIGNAL    - Signal to send (default: KILL)
#
# Priority: PID > NAME > PATTERN (first match wins)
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

SIGNAL="${TUMULT_SIGNAL:-KILL}"

# Validate signal name
case "${SIGNAL}" in
    HUP|INT|QUIT|ABRT|KILL|TERM|STOP|CONT|USR1|USR2|ALRM|PIPE|SEGV|0|1|2|3|6|9|14|15|17|18|19|23) ;;
    *) echo "error: invalid signal: ${SIGNAL}" >&2; exit 1 ;;
esac

if [ -n "${TUMULT_PID}" ]; then
    validate_integer "TUMULT_PID" "${TUMULT_PID}"
    refuse_pid_of_tumult "TUMULT_PID" "${TUMULT_PID}"
fi

if [ -n "${TUMULT_PID}" ]; then
    echo "killing PID ${TUMULT_PID} with signal ${SIGNAL}"
    kill -s "${SIGNAL}" "${TUMULT_PID}"
    echo "process ${TUMULT_PID} killed"
elif [ -n "${TUMULT_NAME}" ]; then
    echo "killing processes named '${TUMULT_NAME}'"
    TARGETS="$(pids_to_signal name "${TUMULT_NAME}" "${COUNT}")"
    signal_pids "${SIGNAL}" "${TARGETS}"
    echo "processes named '${TUMULT_NAME}' killed"
elif [ -n "${TUMULT_PATTERN}" ]; then
    echo "killing processes matching '${TUMULT_PATTERN}'"
    TARGETS="$(pids_to_signal pattern "${TUMULT_PATTERN}" "${COUNT}")"
    signal_pids "${SIGNAL}" "${TARGETS}"
    echo "processes matching '${TUMULT_PATTERN}' killed"
else
    echo "error: one of TUMULT_PID, TUMULT_NAME, or TUMULT_PATTERN is required" >&2
    exit 1
fi
