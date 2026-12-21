#!/bin/sh
# Write a file of an area. A control writes it at the event TUMULT_AT
# names. Prints written.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/totals.sh"
. "${SCRIPT_DIR}/../lib/control.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
rehearsal_acts_now || exit 0
NAME="${TUMULT_NAME:?TUMULT_NAME is required}"
TEXT="${TUMULT_TEXT:-}"
rehearsal_name "TUMULT_NAME" "${NAME}"
rehearsal_own_name "TUMULT_NAME" "${NAME}"
if [ "${#TEXT}" -gt 4096 ]; then
    rehearsal_fail "TUMULT_TEXT is longer than 4096 characters"
fi
umask 077
rehearsal_make_area
[ ! -d "${AREA_DIR:?}/${NAME:?}" ] || rehearsal_fail "${NAME} is a folder"
rehearsal_room $(( ${#TEXT} + 1 )) 2
printf '%s\n' "${TEXT}" > "${AREA_DIR:?}/${NAME:?}.new"
mv "${AREA_DIR:?}/${NAME:?}.new" "${AREA_DIR:?}/${NAME:?}"
echo written
