#!/bin/sh
# Remove a file, or an empty folder, of an area: a dependency that goes
# away. It is no error when it is not there. TUMULT_FAIL_AFTER true fails
# the step after the removal, as a restart that does not come back.
# Prints removed.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
NAME="${TUMULT_NAME:?TUMULT_NAME is required}"
FAIL_AFTER="${TUMULT_FAIL_AFTER:-false}"
rehearsal_name "TUMULT_NAME" "${NAME}"
rehearsal_own_name "TUMULT_NAME" "${NAME}"
validate_enum "TUMULT_FAIL_AFTER" "${FAIL_AFTER}" "true false"
if [ -d "${AREA_DIR:?}/${NAME:?}" ]; then
    rmdir "${AREA_DIR:?}/${NAME:?}"
else
    rm -f "${AREA_DIR:?}/${NAME:?}"
fi
echo removed
if [ "${FAIL_AFTER}" = "true" ]; then
    echo "error: ${NAME} was removed and does not come back" >&2
    exit 1
fi
