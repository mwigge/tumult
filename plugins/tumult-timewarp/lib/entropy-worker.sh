#!/bin/sh
# One worker of entropy-drain or rng-pressure, the leader of its own
# session. It names the session in sessions/ of the folder of the run, so
# Tumult ends it with the run, and writes its pid in the pid file that
# stop-entropy-drain reads. It starts itself again with a fourth argument,
# read, as the reader, in its own process group: the command line of the
# leader and of the reader names this script of the private copy of the
# run, so Tumult ends the reader too when the leader is gone.
#
# Usage: sh entropy-worker.sh RUN_DIR SECONDS drain|dd|openssl [read]
set -eu

. "$(dirname "$0")/../../lib/session.sh"

RUN_DIR="$1"
SECONDS_LEFT="$2"
KIND="$3"

if [ "${4:-}" = "read" ]; then
    # A child, not exec: this shell keeps the command line that names the
    # copy while the tool reads.
    if [ "${KIND}" = drain ]; then
        dd if=/dev/random of=/dev/null bs=1 count=100000000 2>/dev/null
    elif [ "${KIND}" = openssl ]; then
        while openssl rand 1048576 >/dev/null 2>&1; do :; done
    else
        while dd if=/dev/urandom of=/dev/null bs=1048576 count=1 >/dev/null 2>&1; do :; done
    fi
    exit 0
fi

SESSION="${RUN_DIR:?}/sessions/$$"
claim_session "${RUN_DIR:?}/sessions"
echo "$$" >> "${RUN_DIR:?}/timewarp/entropy-drain.pids"
sh "$0" "${RUN_DIR}" "${SECONDS_LEFT}" "${KIND}" read &
READER=$!
ENDS=$(( $(date +%s) + SECONDS_LEFT ))
while kill -0 "${READER}" 2>/dev/null && [ "$(date +%s)" -lt "${ENDS}" ]; do
    sleep 1
done
rm -f "${SESSION}"
# The whole group, this shell with it: the reader and the tool it waits
# for.
kill -TERM "-$$" 2>/dev/null || true
