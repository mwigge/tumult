#!/bin/sh
# Whether the stand-in worker of an area runs: prints running or missing.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/worker.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
if rehearsal_worker; then
    echo running
else
    echo missing
fi
