#!/bin/sh
# The session of the k6 that k6-start starts. This shell leads its own
# session and claims it in sessions/ of the folder of the run; the k6 is a
# member of the session. Tumult ends the session with the run, whatever
# ends the step, and when this shell is gone too. The k6 keeps the output
# of the step; this shell lets it go, writes k6.pid, which k6-stop reads,
# and waits for the k6.
#
# Usage: sh k6-session.sh RUN_DIR K6_ARGUMENT...
set -eu

. "$(dirname "$0")/../../lib/session.sh"

RUN_DIR="$1"
shift
SESSION="${RUN_DIR:?}/sessions/$$"
claim_session "${RUN_DIR:?}/sessions"
k6 "$@" &
K6_PID=$!
# k6-stop ends the session: this shell waits for the k6 and removes the
# claim.
trap '' TERM
exec >/dev/null 2>&1
# The pid of the k6, the line k6-stop looks for before it removes the file,
# and the session of the k6.
printf '%s\nwritten by k6-start\n%s\n' "${K6_PID}" "$$" > "${RUN_DIR:?}/k6.pid"
STATUS=0
wait "${K6_PID}" || STATUS=$?
rm -f "${SESSION}"
exit "${STATUS}"
