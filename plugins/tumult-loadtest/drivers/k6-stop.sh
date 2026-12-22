#!/bin/sh
# Stop a running k6 load test
#
# It takes no argument: it reads and removes only k6.pid in the folder that
# Tumult gives each run, which k6-start of the same run wrote. It signals
# only the session of that k6, which k6-start claimed in sessions/ of the
# same folder, and in it only the processes that /proc shows in the
# session, that started no earlier than its leader and that have the folder
# of this run in their environment. Where the system has no /proc it signals
# nothing: the k6 ends at its duration, or with the run.
set -eu

. "$(dirname "$0")/../../lib/session.sh"

RUN_DIR="${TUMULT_RUN_DIR:?Tumult gives each run a folder in TUMULT_RUN_DIR}"
PIDFILE="${RUN_DIR}/k6.pid"

if [ ! -f "${PIDFILE}" ]; then
    echo "warning: no k6 PID file found at ${PIDFILE}" >&2
    exit 0
fi

# Remove the PID file when k6-start wrote it. A file of somebody else stays.
remove_pidfile() {
    if [ "$(sed -n 2p "${PIDFILE}")" = "written by k6-start" ]; then
        rm -f "${PIDFILE}"
        return
    fi
    echo "warning: ${PIDFILE} stays: k6-start did not write it" >&2
}

# The session of the k6, on the third line.
SESSION_ID=$(sed -n 3p "${PIDFILE}")
case "${SESSION_ID}" in
    ''|*[!0-9]*)
        echo "warning: ${PIDFILE} names no session of k6 ('${SESSION_ID}'); refusing to signal" >&2
        remove_pidfile
        exit 0
        ;;
esac
CLAIM="${RUN_DIR}/sessions/${SESSION_ID}"
if [ ! -f "${CLAIM}" ]; then
    echo "k6 session ${SESSION_ID} already ended"
    remove_pidfile
    exit 0
fi
START=""
read -r START < "${CLAIM}" || true
case "${START}" in
    ''|*[!0-9]*)
        echo "warning: no start time of the k6 session ${SESSION_ID}: this system has no /proc; k6 ends at its duration or with the run" >&2
        exit 0
        ;;
esac

# Print the pids of the session $1 whose leader started at $2, one per line:
# each process that is in the session, started no earlier than the leader,
# and has TUMULT_RUN_DIR=$3 in its own environment. A step can write any
# session in a claim, so the claim alone names nobody to signal. Nothing
# while the pid $1 is a process that started at another time. Nothing where
# there is no /proc.
session_processes() {
    session_start_of "$1"
    if [ -n "${START_OF}" ] && [ "${START_OF}" != "$2" ]; then
        return 0
    fi
    for OF_STAT in /proc/[0-9]*/stat; do
        read -r OF_LINE 2>/dev/null < "${OF_STAT}" || continue
        OF_LINE="${OF_LINE##*) }"
        # state ppid pgrp session ...
        OF_STATE="${OF_LINE%% *}"
        OF_LINE="${OF_LINE#* }"
        OF_LINE="${OF_LINE#* }"
        OF_LINE="${OF_LINE#* }"
        [ "${OF_LINE%% *}" = "$1" ] || continue
        [ "${OF_STATE}" != Z ] || continue
        OF_PID="${OF_STAT#/proc/}"
        OF_PID="${OF_PID%/stat}"
        session_start_of "${OF_PID}"
        [ -n "${START_OF}" ] && [ "${START_OF}" -ge "$2" ] || continue
        OF_ENV=$({ tr '\0' '\n' < "/proc/${OF_PID}/environ"; } 2>/dev/null) || continue
        case "
${OF_ENV}
" in
            *"
TUMULT_RUN_DIR=$3
"*) echo "${OF_PID}" ;;
        esac
    done
    return 0
}

of_the_k6() {
    session_processes "${SESSION_ID}" "${START}" "${RUN_DIR}"
}

# Signal $1 to each process of the session that comes from this run.
signal_session() {
    of_the_k6 | while read -r OF_THE_K6; do
        kill "-$1" "${OF_THE_K6}" 2>/dev/null || true
    done
}

if [ -z "$(of_the_k6)" ]; then
    echo "k6 session ${SESSION_ID} already ended"
    remove_pidfile
    exit 0
fi

echo "stopping k6 (session: ${SESSION_ID})"
signal_session TERM
# Wait up to 10 seconds for graceful shutdown
i=0
while [ "$i" -lt 10 ] && [ -n "$(of_the_k6)" ]; do
    sleep 1
    i=$((i + 1))
done
signal_session KILL
echo "k6 stopped"

remove_pidfile
