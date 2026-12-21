#!/bin/sh
# Make a folder in an area. A control makes it at the event TUMULT_AT
# names. Prints made.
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
rehearsal_name "TUMULT_NAME" "${NAME}"
rehearsal_own_name "TUMULT_NAME" "${NAME}"
umask 077
rehearsal_make_area
if [ ! -d "${AREA_DIR:?}/${NAME:?}" ]; then
    rehearsal_room 4096 1
fi
mkdir -p "${AREA_DIR:?}/${NAME:?}"
echo made
