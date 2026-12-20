#!/bin/sh
# Stop the stand-in worker of an area, frozen or not, and forget it. It is
# no error when there is none: a cleanup. A control stops it at the event
# TUMULT_AT names. Prints stopped.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/control.sh"
. "${SCRIPT_DIR}/../lib/worker.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
rehearsal_acts_now || exit 0
if rehearsal_worker; then
    kill -CONT "${WORKER_PID}" 2>/dev/null || true
    kill -TERM "${WORKER_PID}" 2>/dev/null || true
fi
rm -f "${AREA_DIR:?}/worker.pid"
echo stopped
