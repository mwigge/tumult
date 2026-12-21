#!/bin/sh
# One worker of entropy-drain or rng-pressure, the leader of its own
# session. It names the session in sessions/ of the folder of the run, so
# Tumult ends it with the run, and writes its pid in the pid file that
# stop-entropy-drain reads. It stays the leader while its reader runs, in
# its own process group, so the command line of the session names this
# script and one signal to the group ends the reader too.
#
# Usage: sh entropy-worker.sh RUN_DIR SECONDS drain|dd|openssl
set -eu

RUN_DIR="$1"
SECONDS_LEFT="$2"
KIND="$3"
SESSION="${RUN_DIR:?}/sessions/$$"

: > "${SESSION}"
echo "$$" >> "${RUN_DIR:?}/timewarp/entropy-drain.pids"
if [ "${KIND}" = drain ]; then
    dd if=/dev/random of=/dev/null bs=1 count=100000000 2>/dev/null &
elif [ "${KIND}" = openssl ]; then
    sh -c 'while openssl rand 1048576 >/dev/null 2>&1; do :; done' &
else
    sh -c 'while dd if=/dev/urandom of=/dev/null bs=1048576 count=1 >/dev/null 2>&1; do :; done' &
fi
READER=$!
ENDS=$(( $(date +%s) + SECONDS_LEFT ))
while kill -0 "${READER}" 2>/dev/null && [ "$(date +%s)" -lt "${ENDS}" ]; do
    sleep 1
done
kill "${READER}" 2>/dev/null || true
rm -f "${SESSION}"
