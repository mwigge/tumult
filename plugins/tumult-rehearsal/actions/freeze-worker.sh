#!/bin/sh
# Freeze the stand-in worker of an area for TUMULT_SECONDS (SIGSTOP), then
# let it go on (SIGCONT). It fails when the area has no worker that runs.
# Only the beat of the worker stops; its watchdog does not. Prints froze.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/worker.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
SECONDS_FROZEN="${TUMULT_SECONDS:?TUMULT_SECONDS is required}"
validate_integer "TUMULT_SECONDS" "${SECONDS_FROZEN}"
if [ "${SECONDS_FROZEN}" -lt 1 ] || [ "${SECONDS_FROZEN}" -gt 60 ]; then
    rehearsal_fail "TUMULT_SECONDS must be from 1 to 60"
fi
rehearsal_worker || rehearsal_fail "the area ${AREA} has no worker that runs"
# However this step ends, short of SIGKILL, the worker goes on. After a
# SIGKILL (a step timeout) the watchdog of the worker ends it when the area
# goes, and Tumult ends it at the end of the run.
PAUSE_PID=""
trap 'kill -CONT "${WORKER_PID}" 2>/dev/null || true; [ -z "${PAUSE_PID}" ] || kill "${PAUSE_PID}" 2>/dev/null || true' EXIT
trap 'exit 143' HUP INT TERM
kill -STOP "${WORKER_PID}"
# In the background, so a signal to this step ends the wait at once.
sleep "${SECONDS_FROZEN}" &
PAUSE_PID=$!
wait "${PAUSE_PID}"
PAUSE_PID=""
echo froze
