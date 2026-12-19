#!/bin/sh
# rng-pressure — sustain crypto/RNG load to stress the CRNG + crypto path.
#
# Mechanism & limits
# --------------------------
# Spawns N background workers that hammer the userspace crypto RNG by
# generating random bytes in a tight loop (openssl rand when available, else
# reads of /dev/urandom). This contends for the CRNG and for CPU, which is the
# realistic way "entropy/crypto skew" manifests today: not blocking on entropy,
# but degraded throughput/latency for RNG-dependent crypto (TLS handshakes, key
# generation). Measure the effect with the crypto-throughput probe. Note the
# limit: this is contention-driven slowdown, not entropy-pool depletion.
#
# Workers self-terminate after TUMULT_RNG_DURATION. PIDs go to a pidfile so
# stop-entropy-drain can roll both this and entropy-drain back together.
#
# Environment variables:
#   TUMULT_RNG_WORKERS  - number of workers (default: 4)
#   TUMULT_RNG_DURATION - seconds each worker runs before self-exit (default: 60)
#
# Exit codes: 0 = workers started.
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

WORKERS="${TUMULT_RNG_WORKERS:-4}"
DURATION="${TUMULT_RNG_DURATION:-60}"
# The files of the clock actions live in the folder that Tumult gives
# each run, under a fixed name.
STATE_DIR="${TUMULT_RUN_DIR:?Tumult gives each run a folder in TUMULT_RUN_DIR}/timewarp"

validate_integer "TUMULT_RNG_WORKERS" "${WORKERS}"
validate_integer "TUMULT_RNG_DURATION" "${DURATION}"

mkdir -p "${STATE_DIR}"
PIDFILE="${STATE_DIR}/entropy-drain.pids"   # shared with entropy-drain for unified rollback
touch "${PIDFILE}"

if command -v openssl >/dev/null 2>&1; then
    MODE="openssl"
else
    MODE="dd"
fi

# Each worker runs in its own process group (setsid) and records its leader
# PID (== PGID), so stop-entropy-drain kills the whole tree as a unit. timeout
# is the safety net that stops the worker even without an explicit rollback.
# The code of a worker is fixed text: the pid file, the duration and the
# mode reach it as its arguments $0, $1 and $2, never in the text.
echo "timewarp: applying RNG pressure — ${WORKERS} worker(s) via ${MODE} for up to ${DURATION}s"
i=0
while [ "${i}" -lt "${WORKERS}" ]; do
    setsid sh -c 'echo $$ >> "$0"; exec timeout "$1" sh -c '"'"'while :; do if [ "$0" = openssl ]; then openssl rand 1048576; else dd if=/dev/urandom of=/dev/null bs=1048576 count=1; fi >/dev/null 2>&1 || exit 0; done'"'"' "$2"' "${PIDFILE}" "${DURATION}" "${MODE}" >/dev/null 2>&1 &
    i=$(( i + 1 ))
done

echo "timewarp: rng-pressure active (pids in ${PIDFILE})"
