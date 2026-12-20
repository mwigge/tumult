#!/bin/sh
# Make TUMULT_COUNT files PREFIX1 to PREFIXn in an area at once, each
# after TUMULT_DELAY_MS, as a pool of batch jobs that finish. Prints made.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/totals.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
PREFIX="${TUMULT_PREFIX:?TUMULT_PREFIX is required}"
COUNT="${TUMULT_COUNT:?TUMULT_COUNT is required}"
DELAY_MS="${TUMULT_DELAY_MS:-0}"
rehearsal_name "TUMULT_PREFIX" "${PREFIX}"
validate_integer "TUMULT_COUNT" "${COUNT}"
validate_integer "TUMULT_DELAY_MS" "${DELAY_MS}"
if [ "${COUNT}" -lt 1 ] || [ "${COUNT}" -gt 100 ]; then
    rehearsal_fail "TUMULT_COUNT must be from 1 to 100"
fi
if [ "${DELAY_MS}" -gt 10000 ]; then
    rehearsal_fail "TUMULT_DELAY_MS must be at most 10000"
fi
umask 077
rehearsal_make_area
rehearsal_files_held
if [ $(( FILES_HELD + COUNT )) -gt 1000 ]; then
    rehearsal_fail "the areas of a run hold at most 1000 files"
fi
PAUSE="$(( DELAY_MS / 1000 )).$(printf '%03d' $(( DELAY_MS % 1000 )))"
I=1
while [ "${I}" -le "${COUNT}" ]; do
    (sleep "${PAUSE}"; : > "${AREA_DIR:?}/${PREFIX:?}${I}") &
    I=$(( I + 1 ))
done
wait
echo made
