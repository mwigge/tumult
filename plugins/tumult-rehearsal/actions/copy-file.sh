#!/bin/sh
# Copy a file of an area to another name, such as a copy to restore later.
# A control copies at the event TUMULT_AT names. Prints copied.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/control.sh"
. "${SCRIPT_DIR}/../lib/totals.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
rehearsal_acts_now || exit 0
FROM="${TUMULT_FROM:?TUMULT_FROM is required}"
TO="${TUMULT_TO:?TUMULT_TO is required}"
rehearsal_name "TUMULT_FROM" "${FROM}"
rehearsal_name "TUMULT_TO" "${TO}"
rehearsal_own_name "TUMULT_TO" "${TO}"
[ -f "${AREA_DIR:?}/${FROM:?}" ] || rehearsal_fail "the area has no file ${FROM}"
[ ! -d "${AREA_DIR:?}/${TO:?}" ] || rehearsal_fail "${TO} is a folder"
rehearsal_lock
# The copy and the file it goes through, before the move.
rehearsal_bytes_of "${AREA_DIR:?}/${FROM:?}"
rehearsal_room "${BYTES_OF}" 2
cp "${AREA_DIR:?}/${FROM:?}" "${AREA_DIR:?}/${TO:?}.new"
mv "${AREA_DIR:?}/${TO:?}.new" "${AREA_DIR:?}/${TO:?}"
echo copied
