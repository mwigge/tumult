#!/bin/sh
# entropy-drain — apply read pressure on the kernel RNG (/dev/random).
#
# Mechanism & limits
# --------------------------
# Spawns N background workers that continuously read from /dev/random. On
# kernels < 5.6 this genuinely drains the blocking pool and drops
# entropy_avail; on modern kernels (>= 5.6, and any container on a current
# host) the CRNG never blocks and entropy_avail is effectively a constant
# (~256), so this becomes RNG *read/CPU* pressure rather than true depletion.
# That is the actual state of the world — /dev/random no longer blocks — and
# is documented in the plugin README. Pair with the crypto-throughput probe to
# observe the real, measurable effect (slower crypto ops under contention).
#
# Workers self-terminate after TUMULT_DRAIN_DURATION as a safety net even if
# rollback never runs. PIDs are written to a pidfile for stop-entropy-drain.
#
# Environment variables:
#   TUMULT_DRAIN_WORKERS  - number of reader workers (default: 4)
#   TUMULT_DRAIN_DURATION - seconds each worker runs before self-exit (default: 60)
#
# Exit codes: 0 = workers started.
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

WORKERS="${TUMULT_DRAIN_WORKERS:-4}"
DURATION="${TUMULT_DRAIN_DURATION:-60}"
# The files of the clock actions live in the folder that Tumult gives
# each run, under a fixed name.
STATE_DIR="${TUMULT_RUN_DIR:?Tumult gives each run a folder in TUMULT_RUN_DIR}/timewarp"

validate_integer "TUMULT_DRAIN_WORKERS" "${WORKERS}"
validate_integer "TUMULT_DRAIN_DURATION" "${DURATION}"

mkdir -p "${STATE_DIR}" "${TUMULT_RUN_DIR:?}/sessions"
PIDFILE="${STATE_DIR}/entropy-drain.pids"
touch "${PIDFILE}"

# Each worker leads its own session (setsid) and records its pid in the
# shared pid file, so stop-entropy-drain ends the whole worker, timeout and
# reader, as a unit. It also names its session for Tumult, which ends it
# with the run. The worker ends itself after the duration, even if no
# rollback runs.

echo "timewarp: draining entropy — ${WORKERS} worker(s) reading /dev/random for up to ${DURATION}s"
# The worker by its whole path in the private copy of the run: the proof
# stop-entropy-drain and Tumult read in its command line.
WORKER="$(cd "$(dirname "$0")/../lib" && pwd)/entropy-worker.sh"
i=0
while [ "${i}" -lt "${WORKERS}" ]; do
    setsid sh "${WORKER}" "${TUMULT_RUN_DIR}" "${DURATION}" drain \
        >/dev/null 2>&1 </dev/null &
    i=$(( i + 1 ))
done

echo "timewarp: entropy-drain active (pids in ${PIDFILE})"
echo "timewarp: entropy_avail=$(cat /proc/sys/kernel/random/entropy_avail 2>/dev/null || echo NA)"
