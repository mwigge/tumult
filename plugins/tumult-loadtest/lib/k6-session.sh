#!/bin/sh
# The session of the k6 that k6-start starts. This shell leads its own
# session and claims it in sessions/ of the folder of the run; the k6 is a
# member of the session. Tumult ends the session with the run, whatever
# ends the step, and when this shell is gone too. Nothing here holds the
# output of the step: what the k6 says goes to k6.log in the folder of the
# run, its first LOG_BYTES bytes. The rest is read and dropped, so a full
# file never holds the k6 back.
#
# Usage: sh k6-session.sh RUN_DIR K6_ARGUMENT...
set -eu

. "$(dirname "$0")/../../lib/session.sh"

RUN_DIR="$1"
shift
LOG_BYTES=1048576
SESSION="${RUN_DIR:?}/sessions/$$"
exec >/dev/null 2>>"${RUN_DIR:?}/k6.log"
claim_session "${RUN_DIR:?}/sessions"
# k6-stop ends the session with SIGTERM: this shell waits for the k6 and
# removes the claim. A shell resets such a trap in the processes it starts,
# so the signal still ends the k6. An empty trap would reach the k6 too.
trap : TERM
{
    k6 "$@" 2>&1 &
    K6_PID=$!
    trap '' TERM
    # The k6 is the only one that holds the pipe of its output.
    exec >/dev/null 2>&1
    # The pid of the k6, the line k6-stop looks for before it removes the
    # file, and the session of the k6.
    printf '%s\nwritten by k6-start\n%s\n' "${K6_PID}" "$$" > "${RUN_DIR:?}/k6.pid"
    STATUS=0
    wait "${K6_PID}" || STATUS=$?
    printf '%s\n' "${STATUS}" > "${RUN_DIR:?}/k6.status.$$"
} | {
    # It reads to the end of the k6, which may write a summary on SIGTERM.
    trap '' TERM
    head -c "${LOG_BYTES}" >> "${RUN_DIR:?}/k6.log"
    cat > /dev/null
} || true
# The k6 ended and its output is written: k6-start may read both.
cat "${RUN_DIR:?}/k6.status.$$" > "${RUN_DIR:?}/k6.exit.$$" || true
rm -f "${SESSION}"
