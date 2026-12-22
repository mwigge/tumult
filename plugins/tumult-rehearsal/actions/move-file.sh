#!/bin/sh
# Move a file of an area to another name, such as an endpoint out of reach.
# It fails when the file is not there, unless TUMULT_IF_PRESENT is true.
# Prints moved, or absent.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
FROM="${TUMULT_FROM:?TUMULT_FROM is required}"
TO="${TUMULT_TO:?TUMULT_TO is required}"
IF_PRESENT="${TUMULT_IF_PRESENT:-false}"
rehearsal_name "TUMULT_FROM" "${FROM}"
rehearsal_own_name "TUMULT_FROM" "${FROM}"
rehearsal_name "TUMULT_TO" "${TO}"
rehearsal_own_name "TUMULT_TO" "${TO}"
validate_enum "TUMULT_IF_PRESENT" "${IF_PRESENT}" "true false"
if [ ! -f "${AREA_DIR:?}/${FROM:?}" ]; then
    if [ "${IF_PRESENT}" = "true" ]; then
        echo absent
        exit 0
    fi
    rehearsal_fail "the area has no file ${FROM}"
fi
# Never into a folder: a file there would be one level down.
[ ! -d "${AREA_DIR:?}/${TO:?}" ] || rehearsal_fail "${TO} is a folder"
if [ "$(uname -s)" = Darwin ]; then
    # The mv of macOS has no -T.
    mv "${AREA_DIR:?}/${FROM:?}" "${AREA_DIR:?}/${TO:?}"
else
    mv -T "${AREA_DIR:?}/${FROM:?}" "${AREA_DIR:?}/${TO:?}"
fi
echo moved
