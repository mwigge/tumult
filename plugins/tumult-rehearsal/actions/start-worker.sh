#!/bin/sh
# Start the stand-in worker of an area: the bundled rehearsal-worker.sh,
# never a program of the step. It beats every TUMULT_BEAT_MS into the file
# beat of the area and stops on its own after TUMULT_LIFE_S, or when the
# area goes with the run. A worker the area had is stopped first. Waits
# for the first beat. A control starts it at the event TUMULT_AT names.
# Prints started.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/totals.sh"
. "${SCRIPT_DIR}/../lib/control.sh"
. "${SCRIPT_DIR}/../lib/worker.sh"
. "${SCRIPT_DIR}/../../lib/session.sh"
. "${SCRIPT_DIR}/../lib/beat.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
rehearsal_acts_now || exit 0
BEAT_MS="${TUMULT_BEAT_MS:-300}"
LIFE_S="${TUMULT_LIFE_S:-300}"
validate_integer "TUMULT_BEAT_MS" "${BEAT_MS}"
validate_integer "TUMULT_LIFE_S" "${LIFE_S}"
if [ "${BEAT_MS}" -lt 50 ] || [ "${BEAT_MS}" -gt 1000 ]; then
    rehearsal_fail "TUMULT_BEAT_MS must be from 50 to 1000"
fi
if [ "${LIFE_S}" -lt 1 ] || [ "${LIFE_S}" -gt 3600 ]; then
    rehearsal_fail "TUMULT_LIFE_S must be from 1 to 3600"
fi
umask 077
rehearsal_make_area
# A run has at most 4 workers: count those of the other areas.
OWN_AREA_DIR="${AREA_DIR}"
WORKERS=0
for AREA_DIR in "${RUN_DIR:?}/rehearsal"/*; do
    if [ "${AREA_DIR}" != "${OWN_AREA_DIR}" ] && rehearsal_worker; then
        WORKERS=$(( WORKERS + 1 ))
    fi
done
AREA_DIR="${OWN_AREA_DIR}"
if [ "${WORKERS}" -ge 4 ]; then
    rehearsal_fail "a run has at most 4 workers"
fi
if rehearsal_worker; then
    kill -CONT "${WORKER_PID}" 2>/dev/null || true
    kill -TERM "${WORKER_PID}" 2>/dev/null || true
fi
rm -f "${AREA_DIR:?}/worker.pid" "${AREA_DIR:?}/beat"
# Its two files: worker.pid and beat.
rehearsal_room 64 2
# Its own session, so the end of this step does not end it. It does not
# hold the lock of the totals.
setsid sh "${SCRIPT_DIR}/../lib/rehearsal-worker.sh" "${AREA_DIR}" "${BEAT_MS}" "${LIFE_S}" \
    >/dev/null 2>&1 </dev/null 9>&- &
I=0
while [ ! -f "${AREA_DIR:?}/beat" ]; do
    I=$(( I + 1 ))
    if [ "${I}" -gt 50 ]; then
        rehearsal_fail "the worker did not beat within 5 s"
    fi
    sleep 0.1
done
echo started
