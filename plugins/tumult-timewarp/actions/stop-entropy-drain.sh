#!/bin/sh
# stop-entropy-drain — rollback for entropy-drain / rng-pressure.
#
# entropy-drain and rng-pressure each launch their workers with setsid, so the
# pidfile holds process-group leader PIDs (== PGIDs). We kill each whole group
# with `kill -TERM -<pgid>`, which tears down the timeout wrapper AND the reader
# together — no orphans, no re-spawn race. Safe to run repeatedly and safe when
# no workers are active (always exits 0).
#
# It takes no argument.
set -eu

# The files of the clock actions live in the folder that Tumult gives
# each run, under a fixed name.
STATE_DIR="${TUMULT_RUN_DIR:?Tumult gives each run a folder in TUMULT_RUN_DIR}/timewarp"
PIDFILE="${STATE_DIR}/entropy-drain.pids"

killed=0
if [ -f "${PIDFILE}" ]; then
    while IFS= read -r pgid; do
        [ -n "${pgid}" ] || continue
        case "${pgid}" in *[!0-9]*) continue ;; esac
        # Negative PID targets the whole process group (leader + children).
        rm -f "${TUMULT_RUN_DIR:?}/sessions/${pgid}"
        if kill -TERM "-${pgid}" 2>/dev/null; then
            killed=$(( killed + 1 ))
        else
            # Group already gone (timeout fired); reap the leader if it lingers.
            kill -TERM "${pgid}" 2>/dev/null || true
        fi
    done < "${PIDFILE}"
    rm -f "${PIDFILE}"
fi

echo "timewarp: entropy pressure stopped (terminated ${killed} worker group(s))"
