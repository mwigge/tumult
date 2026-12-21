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

mkdir -p "${STATE_DIR}" "${TUMULT_RUN_DIR:?}/sessions"
PIDFILE="${STATE_DIR}/entropy-drain.pids"   # shared with entropy-drain for unified rollback
touch "${PIDFILE}"

if command -v openssl >/dev/null 2>&1; then
    MODE="openssl"
else
    MODE="dd"
fi

# Each worker leads its own session (setsid) and records its pid, so
# stop-entropy-drain ends the whole worker as a unit, and names its session
# for Tumult, which ends it with the run. The worker ends itself after
# the duration. The code of a worker is a fixed script: the duration
# and the mode reach it as arguments.
echo "timewarp: applying RNG pressure — ${WORKERS} worker(s) via ${MODE} for up to ${DURATION}s"
# The worker by its whole path in the private copy of the run: the proof
# stop-entropy-drain and Tumult read in its command line.
WORKER="$(cd "$(dirname "$0")/../lib" && pwd)/entropy-worker.sh"
i=0
while [ "${i}" -lt "${WORKERS}" ]; do
    setsid sh "${WORKER}" "${TUMULT_RUN_DIR}" "${DURATION}" "${MODE}" \
        >/dev/null 2>&1 </dev/null &
    i=$(( i + 1 ))
done

echo "timewarp: rng-pressure active (pids in ${PIDFILE})"
