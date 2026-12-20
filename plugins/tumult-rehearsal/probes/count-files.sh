#!/bin/sh
# How many files of an area have names that start with TUMULT_PREFIX.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
PREFIX="${TUMULT_PREFIX:?TUMULT_PREFIX is required}"
rehearsal_name "TUMULT_PREFIX" "${PREFIX}"
COUNT=0
for FILE in "${AREA_DIR:?}/${PREFIX:?}"*; do
    if [ -f "${FILE}" ]; then
        COUNT=$(( COUNT + 1 ))
    fi
done
echo "${COUNT}"
