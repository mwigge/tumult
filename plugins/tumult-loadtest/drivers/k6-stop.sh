#!/bin/sh
# Stop a running k6 load test
#
# It takes no argument: it reads and removes only k6.pid in the folder that
# Tumult gives each run, which k6-start of the same run wrote.
set -eu

PIDFILE="${TUMULT_RUN_DIR:?Tumult gives each run a folder in TUMULT_RUN_DIR}/k6.pid"

if [ ! -f "${PIDFILE}" ]; then
    echo "warning: no k6 PID file found at ${PIDFILE}" >&2
    exit 0
fi

PID=$(head -n 1 "${PIDFILE}")

# Remove the PID file when k6-start wrote it. A file of somebody else stays.
remove_pidfile() {
    if [ "$(sed -n 2p "${PIDFILE}")" = "written by k6-start" ]; then
        rm -f "${PIDFILE}"
        return
    fi
    echo "warning: ${PIDFILE} stays: k6-start did not write it" >&2
}

# Never signal a PID that cannot be identified as k6 (PID reuse).
case "${PID}" in
    ''|*[!0-9]*)
        echo "warning: ${PIDFILE} does not contain a numeric PID ('${PID}')" >&2
        remove_pidfile
        exit 0
        ;;
esac

if ! kill -0 "${PID}" 2>/dev/null; then
    echo "k6 process ${PID} already exited"
    remove_pidfile
    exit 0
fi
# Identity check, on every system: the command line of the process must
# mention k6, otherwise the pidfile is stale (or planted) and the current
# holder of the PID is an unrelated process we must not signal. /proc where
# there is one, else ps. A command line we cannot read refuses too.
if [ -r "/proc/${PID}/cmdline" ]; then
    COMMAND=$(tr '\0' ' ' < "/proc/${PID}/cmdline" 2>/dev/null || true)
else
    COMMAND=$(ps -p "${PID}" -o args= 2>/dev/null || true)
fi
case "${COMMAND}" in
    *k6*) ;;
    *)
        echo "warning: PID ${PID} from ${PIDFILE} is not a k6 process; refusing to kill" >&2
        remove_pidfile
        exit 0
        ;;
esac

echo "stopping k6 (PID: ${PID})"
kill -TERM "${PID}"
# Wait up to 10 seconds for graceful shutdown
i=0
while [ "$i" -lt 10 ] && kill -0 "${PID}" 2>/dev/null; do
    sleep 1
    i=$((i + 1))
done
if kill -0 "${PID}" 2>/dev/null; then
    kill -KILL "${PID}" 2>/dev/null || true
fi
echo "k6 stopped"

remove_pidfile
