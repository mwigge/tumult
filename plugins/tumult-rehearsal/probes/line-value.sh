#!/bin/sh
# The value of the first line KEY=VALUE of a file of an area; missing when
# the file or the line is not there.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
NAME="${TUMULT_NAME:?TUMULT_NAME is required}"
KEY="${TUMULT_KEY:?TUMULT_KEY is required}"
rehearsal_name "TUMULT_NAME" "${NAME}"
validate_identifier "TUMULT_KEY" "${KEY}"
if [ ! -f "${AREA_DIR:?}/${NAME:?}" ]; then
    echo missing
    exit 0
fi
awk -v key="${KEY}" '
    index($0, key "=") == 1 { print substr($0, length(key) + 2); found = 1; exit }
    END { if (!found) print "missing" }' "${AREA_DIR:?}/${NAME:?}"
