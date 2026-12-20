#!/bin/sh
# Freeze the stand-in worker of an area for TUMULT_SECONDS (SIGSTOP), then
# let it go on (SIGCONT). It fails when the area has no worker that runs.
# A run stopped while the worker is frozen leaves it frozen until
# stop-worker, which sends SIGCONT first, or the end of the run. Prints
# froze.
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
kill -STOP "${WORKER_PID}"
sleep "${SECONDS_FROZEN}"
kill -CONT "${WORKER_PID}"
echo froze
