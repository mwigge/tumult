#!/bin/sh
# Fill a file of an area with TUMULT_MEBIBYTES of zeros: disk pressure on
# the file system of the run. Prints filled.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/totals.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
NAME="${TUMULT_NAME:?TUMULT_NAME is required}"
MEBIBYTES="${TUMULT_MEBIBYTES:?TUMULT_MEBIBYTES is required}"
rehearsal_name "TUMULT_NAME" "${NAME}"
rehearsal_own_name "TUMULT_NAME" "${NAME}"
validate_integer "TUMULT_MEBIBYTES" "${MEBIBYTES}"
if [ "${MEBIBYTES}" -lt 1 ] || [ "${MEBIBYTES}" -gt 512 ]; then
    rehearsal_fail "TUMULT_MEBIBYTES must be from 1 to 512"
fi
umask 077
rehearsal_make_area
# The size of the files in the areas of the run, in bytes, before this
# fill: a run fills at most 1024 MiB in all.
HELD=0
for HELD_FILE in "${RUN_DIR:?}/rehearsal"/*/*; do
    if [ -f "${HELD_FILE}" ]; then
        SIZE=$(wc -c < "${HELD_FILE}")
        HELD=$(( HELD + SIZE ))
    fi
done
if [ $(( HELD + MEBIBYTES * 1048576 )) -gt $(( 1024 * 1048576 )) ]; then
    rehearsal_fail "the files of a run hold at most 1024 MiB in all"
fi
dd if=/dev/zero of="${AREA_DIR:?}/${NAME:?}" bs=1048576 count="${MEBIBYTES}" 2>/dev/null
echo filled
