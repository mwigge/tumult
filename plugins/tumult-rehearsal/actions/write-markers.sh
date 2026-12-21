#!/bin/sh
# Write TUMULT_MARKER_COUNT markers to a store of an area, TUMULT_INTERVAL_MS
# apart. A marker is the time in epoch milliseconds. Once the store has a
# marker, the same time goes to the ledger, so the ledger holds every
# marker the store confirmed. A control writes at the event TUMULT_AT
# names. Prints wrote N markers.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/totals.sh"
. "${SCRIPT_DIR}/../lib/control.sh"
. "${SCRIPT_DIR}/../lib/clock.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
rehearsal_acts_now || exit 0
NAME="${TUMULT_NAME:?TUMULT_NAME is required}"
LEDGER="${TUMULT_LEDGER:?TUMULT_LEDGER is required}"
MARKER_COUNT="${TUMULT_MARKER_COUNT:-1}"
INTERVAL_MS="${TUMULT_INTERVAL_MS:-500}"
rehearsal_name "TUMULT_NAME" "${NAME}"
rehearsal_own_name "TUMULT_NAME" "${NAME}"
rehearsal_name "TUMULT_LEDGER" "${LEDGER}"
rehearsal_own_name "TUMULT_LEDGER" "${LEDGER}"
validate_integer "TUMULT_MARKER_COUNT" "${MARKER_COUNT}"
validate_integer "TUMULT_INTERVAL_MS" "${INTERVAL_MS}"
if [ "${MARKER_COUNT}" -lt 1 ] || [ "${MARKER_COUNT}" -gt 120 ]; then
    rehearsal_fail "TUMULT_MARKER_COUNT must be from 1 to 120"
fi
if [ "${INTERVAL_MS}" -lt 100 ] || [ "${INTERVAL_MS}" -gt 1000 ]; then
    rehearsal_fail "TUMULT_INTERVAL_MS must be from 100 to 1000"
fi
if [ "${NAME}" = "${LEDGER}" ]; then
    rehearsal_fail "TUMULT_LEDGER must be another file than TUMULT_NAME"
fi
umask 077
rehearsal_make_area
rehearsal_unlock
PAUSE="$(( INTERVAL_MS / 1000 )).$(printf '%03d' $(( INTERVAL_MS % 1000 )))"
I=1
while :; do
    MARKER=$(epoch_ms)
    # Each marker under the lock: a line in the store and one in the ledger.
    rehearsal_lock
    rehearsal_room $(( 2 * ${#MARKER} + 2 )) 2
    echo "${MARKER}" >> "${AREA_DIR:?}/${NAME:?}"
    echo "${MARKER}" >> "${AREA_DIR:?}/${LEDGER:?}"
    rehearsal_unlock
    [ "${I}" -lt "${MARKER_COUNT}" ] || break
    I=$(( I + 1 ))
    sleep "${PAUSE}"
done
echo "wrote ${MARKER_COUNT} markers"
