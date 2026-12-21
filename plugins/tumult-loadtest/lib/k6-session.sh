#!/bin/sh
# The session of the k6 that k6-start starts: the leader of its own
# session, named in sessions/ of the folder of the run, so Tumult ends it
# and its k6 with the run, whatever ends the step. The k6 keeps the output
# of the step; this shell lets it go, writes the pid of the k6 in k6.pid,
# which k6-stop reads, and waits for the k6: a child, not exec, so the
# command line of the session names this script of the private copy.
#
# Usage: sh k6-session.sh RUN_DIR K6_ARGUMENT...
set -eu

RUN_DIR="$1"
shift
SESSION="${RUN_DIR:?}/sessions/$$"
: > "${SESSION}"
k6 "$@" &
K6_PID=$!
exec >/dev/null 2>&1
# k6-stop removes the file only when it finds this second line.
printf '%s\nwritten by k6-start\n' "${K6_PID}" > "${RUN_DIR:?}/k6.pid"
STATUS=0
wait "${K6_PID}" || STATUS=$?
rm -f "${SESSION}"
exit "${STATUS}"
