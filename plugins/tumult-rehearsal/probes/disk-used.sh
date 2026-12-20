#!/bin/sh
# The share of the file system of the run folder in use, in percent, as
# df reports it: the disk that fill fills.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
df -P "${RUN_DIR}" | awk 'NR == 2 { sub("%", "", $5); print $5 }'
