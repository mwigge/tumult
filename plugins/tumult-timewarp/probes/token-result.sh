#!/bin/sh
# Probe: the result line that token-ttl wrote in the folder of this run,
# such as "REJECTED_UNDER_SKEW skew=3600 ttl=2 ...". It reads the file and
# runs no check again. Fails when token-ttl did not run in this run.
set -eu

MARKER="${TUMULT_RUN_DIR:?Tumult gives each run a folder in TUMULT_RUN_DIR}/timewarp/token-result.txt"

if [ ! -f "${MARKER}" ]; then
    echo "error: no token-ttl result in the folder of this run" >&2
    exit 1
fi
cat "${MARKER}"
