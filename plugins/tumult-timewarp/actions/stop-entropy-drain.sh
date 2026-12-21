#!/bin/sh
# stop-entropy-drain — rollback for entropy-drain / rng-pressure.
#
# entropy-drain and rng-pressure each launch their workers with setsid, so the
# pidfile holds process-group leader PIDs (== PGIDs). A line of the file is
# only a claim: a group is signalled only when one of its processes, in the
# session of the same id, runs the worker script of the private copy of
# this run. Then `kill -TERM -<pgid>` ends the worker and its
# reader together. A stale or forged line signals nothing. Safe to run
# repeatedly and safe when no workers are active (always exits 0).
#
# It takes no argument.
set -eu

# The files of the clock actions live in the folder that Tumult gives
# each run, under a fixed name.
STATE_DIR="${TUMULT_RUN_DIR:?Tumult gives each run a folder in TUMULT_RUN_DIR}/timewarp"
PIDFILE="${STATE_DIR}/entropy-drain.pids"
# The worker of the private copy of the run, by the path entropy-drain
# and rng-pressure start it with. Each run has a copy of its own, so the
# path names the run; the folder of the run after it would add nothing.
WORKER="$(dirname "$0")/../lib/entropy-worker.sh"
SEP=$(printf '\001')
# The first argument after the shell of a worker of this run.
WANT="${WORKER}${SEP}"

# Whether a process of the group $1, in the session $1, runs the worker of
# this copy.
own_group() {
    OWN_GROUP="$1"
    for OWN_STAT in /proc/[0-9]*/stat; do
        read -r OWN_LINE 2>/dev/null < "${OWN_STAT}" || continue
        # After the name in parentheses: state, ppid, pgrp, session.
        OWN_REST="${OWN_LINE##*) }"
        OWN_REST="${OWN_REST#* }"
        OWN_REST="${OWN_REST#* }"
        OWN_PGRP="${OWN_REST%% *}"
        OWN_REST="${OWN_REST#* }"
        OWN_SESSION="${OWN_REST%% *}"
        [ "${OWN_PGRP}" = "${OWN_GROUP}" ] && [ "${OWN_SESSION}" = "${OWN_GROUP}" ] || continue
        OWN_PID="${OWN_STAT#/proc/}"
        OWN_PID="${OWN_PID%/stat}"
        OWN_LINE=$(tr '\0' '\001' 2>/dev/null < "/proc/${OWN_PID}/cmdline") || continue
        OWN_ARGS="${OWN_LINE#*"${SEP}"}"
        if [ "${OWN_ARGS#"${WANT}"}" != "${OWN_ARGS}" ]; then
            return 0
        fi
    done
    return 1
}

killed=0
if [ -f "${PIDFILE}" ]; then
    while IFS= read -r pgid; do
        [ -n "${pgid}" ] || continue
        case "${pgid}" in *[!0-9]*) continue ;; esac
        own_group "${pgid}" || continue
        rm -f "${TUMULT_RUN_DIR:?}/sessions/${pgid}"
        # Negative PID targets the whole process group (leader + children).
        if kill -TERM "-${pgid}" 2>/dev/null; then
            killed=$(( killed + 1 ))
        fi
    done < "${PIDFILE}"
    rm -f "${PIDFILE}"
fi

echo "timewarp: entropy pressure stopped (terminated ${killed} worker group(s))"
