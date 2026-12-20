#!/bin/sh
# The loop of the stand-in worker of a rehearsal. start-worker loads it to
# declare the programs the worker starts; rehearsal-worker.sh runs it.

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
