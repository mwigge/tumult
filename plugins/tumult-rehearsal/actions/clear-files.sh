#!/bin/sh
# Remove the files of an area whose names start with TUMULT_PREFIX. A
# control removes them at the event TUMULT_AT names. Prints cleared.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/totals.sh"
. "${SCRIPT_DIR}/../lib/control.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
rehearsal_acts_now || exit 0
PREFIX="${TUMULT_PREFIX:?TUMULT_PREFIX is required}"
rehearsal_name "TUMULT_PREFIX" "${PREFIX}"
rehearsal_own_prefix "TUMULT_PREFIX" "${PREFIX}"
umask 077
rehearsal_make_area
for FILE in "${AREA_DIR:?}/${PREFIX:?}"*; do
    if [ -f "${FILE}" ]; then
        rm -f "${FILE:?}"
    fi
done
echo cleared
