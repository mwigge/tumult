#!/bin/sh
# Fill a file of an area with TUMULT_MEBIBYTES of zeros: disk pressure on
# the file system of the run. Prints filled.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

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
mkdir -p "${AREA_DIR:?}"
dd if=/dev/zero of="${AREA_DIR:?}/${NAME:?}" bs=1048576 count="${MEBIBYTES}" 2>/dev/null
echo filled
