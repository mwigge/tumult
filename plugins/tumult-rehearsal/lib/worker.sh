#!/bin/sh
# Shared steps of the scripts that look at the stand-in worker of an area.
# Source it after rehearsal.sh.

# Set WORKER_PID to the worker of the area, when it is the bundled worker
# of this area that runs: its command line is the beat of the worker
# script for exactly this area. Return 1 when there is none.
rehearsal_worker() {
    WORKER_PID=""
    [ -f "${AREA_DIR}/worker.pid" ] || return 1
    FOUND=$(cat "${AREA_DIR}/worker.pid")
    case "${FOUND}" in
        ''|*[!0-9]*) return 1 ;;
    esac
    ARGS=$(ps -p "${FOUND}" -o args= 2>/dev/null) || return 1
    case "${ARGS}" in
        # The beat of this very area: the path of the area is a whole
        # argument, so the worker of ab is no worker of a.
        *"/rehearsal-worker.sh ${AREA_DIR} "*" beat") WORKER_PID="${FOUND}" ;;
        *) return 1 ;;
    esac
}
