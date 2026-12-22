#!/bin/sh
# The stand-in worker of a rehearsal: a watchdog and the beat it starts.
# start-worker loads this file to declare the programs the worker starts;
# rehearsal-worker.sh runs it.

# Write the pid of this shell to worker.pid of the area $1, then the time
# in epoch milliseconds to beat every $2 ms. Stop on its own after $3
# seconds, when the area is gone (the run ended), or when worker.pid names
# another process.
rehearsal_beat() {
    BEAT_AREA="$1"
    BEAT_EVERY_MS="$2"
    BEAT_LIFE_S="$3"
    echo "$$" > "${BEAT_AREA:?}/worker.pid.new"
    mv "${BEAT_AREA:?}/worker.pid.new" "${BEAT_AREA:?}/worker.pid"
    BEAT_PAUSE="$(( BEAT_EVERY_MS / 1000 )).$(printf '%03d' $(( BEAT_EVERY_MS % 1000 )))"
    BEAT_ENDS=$(( $(date +%s) + BEAT_LIFE_S ))
    while [ "$(date +%s)" -lt "${BEAT_ENDS}" ]; do
        [ -d "${BEAT_AREA}" ] || return 0
        [ "$(cat "${BEAT_AREA}/worker.pid" 2>/dev/null)" = "$$" ] || return 0
        BEAT_NOW=$(date +%s%N)
        case "${BEAT_NOW}" in
            ''|*[!0-9]*) BEAT_NOW="$(date +%s)000000" ;;
        esac
        echo $(( BEAT_NOW / 1000000 )) > "${BEAT_AREA:?}/beat.new"
        mv "${BEAT_AREA:?}/beat.new" "${BEAT_AREA:?}/beat"
        sleep "${BEAT_PAUSE}"
    done
}

# The watchdog of the worker, the leader of its own session: start the
# beat ($1 is the worker script) for the area $2, every $3 ms, for $4
# seconds. A freeze stops only the beat, so the watchdog still ends it
# (SIGCONT, then SIGKILL) when the area is gone or its life is over, and
# then ends itself. It claims its session in sessions/ of the folder of the
# run with claim_session of session.sh, so Tumult can end it at the end of
# the run.
rehearsal_watch() {
    WATCH_SCRIPT="$1"
    WATCH_AREA="$2"
    WATCH_EVERY_MS="$3"
    WATCH_LIFE_S="$4"
    WATCH_SESSIONS="${WATCH_AREA%/rehearsal/*}/sessions"
    mkdir -p "${WATCH_SESSIONS:?}"
    claim_session "${WATCH_SESSIONS:?}"
    sh "${WATCH_SCRIPT}" "${WATCH_AREA}" "${WATCH_EVERY_MS}" "${WATCH_LIFE_S}" beat \
        >/dev/null 2>&1 </dev/null &
    WATCH_BEAT=$!
    WATCH_PAUSE="$(( WATCH_EVERY_MS / 1000 )).$(printf '%03d' $(( WATCH_EVERY_MS % 1000 )))"
    WATCH_ENDS=$(( $(date +%s) + WATCH_LIFE_S ))
    while kill -0 "${WATCH_BEAT}" 2>/dev/null; do
        if [ ! -d "${WATCH_AREA}" ] || [ "$(date +%s)" -gt "${WATCH_ENDS}" ]; then
            kill -CONT "${WATCH_BEAT}" 2>/dev/null || true
            kill -KILL "${WATCH_BEAT}" 2>/dev/null || true
            break
        fi
        sleep "${WATCH_PAUSE}"
    done
    wait "${WATCH_BEAT}" 2>/dev/null || true
    rm -f "${WATCH_SESSIONS:?}/$$"
}
