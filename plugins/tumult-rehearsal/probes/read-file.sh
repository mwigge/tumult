#!/bin/sh
# Print a file of an area, at most its first 4096 bytes; missing when it
# is not there.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
NAME="${TUMULT_NAME:?TUMULT_NAME is required}"
rehearsal_name "TUMULT_NAME" "${NAME}"
if [ ! -f "${AREA_DIR:?}/${NAME:?}" ]; then
    echo missing
    exit 0
fi
head -c 4096 "${AREA_DIR:?}/${NAME:?}"
