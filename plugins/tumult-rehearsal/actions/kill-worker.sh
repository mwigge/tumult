#!/bin/sh
# Kill the stand-in worker of an area with TUMULT_SIGNAL (term or kill),
# then wait up to 5 s until it is gone. It fails when the area has no
# worker that runs. The area keeps worker.pid, so a probe can see the
# worker is gone. Prints killed.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/worker.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
SIGNAL="${TUMULT_SIGNAL:-term}"
validate_enum "TUMULT_SIGNAL" "${SIGNAL}" "term kill"
rehearsal_worker || rehearsal_fail "the area ${AREA} has no worker that runs"
case "${SIGNAL}" in
    term) kill -TERM "${WORKER_PID}" ;;
    kill) kill -KILL "${WORKER_PID}" ;;
esac
I=0
while kill -0 "${WORKER_PID}" 2>/dev/null && [ "${I}" -lt 50 ]; do
    sleep 0.1
    I=$(( I + 1 ))
done
echo killed
