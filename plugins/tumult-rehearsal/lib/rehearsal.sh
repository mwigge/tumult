#!/bin/sh
# Shared steps of the rehearsal scripts. Source it after validate.sh:
#   . "${SCRIPT_DIR}/../lib/rehearsal.sh"
#
# A rehearsal works only inside the folder Tumult gives the run of the
# plugin (TUMULT_RUN_DIR), in an area of its own: rehearsal/<area>. Tumult
# removes that folder when the run ends. A name of an area or of a file is
# a plain name, never a path, so no step reaches a file outside it.

# Fail with a message on stderr.
rehearsal_fail() {
    echo "error: $1" >&2
    exit 1
}

# Set AREA_DIR to the folder of the area AREA names. Each script sets AREA
# from TUMULT_AREA itself, so a reader of the script sees the argument.
rehearsal_area() {
    case "${AREA}" in
        ''|[!a-z]*|*[!a-z0-9-]*)
            rehearsal_fail "TUMULT_AREA must be a name: a lower-case letter, then letters, digits and '-'"
            ;;
    esac
    if [ "${#AREA}" -gt 32 ]; then
        rehearsal_fail "TUMULT_AREA is longer than 32 characters"
    fi
    RUN_DIR="${TUMULT_RUN_DIR:-}"
    if [ -z "${RUN_DIR}" ]; then
        rehearsal_fail "a rehearsal runs only as a step of a run: TUMULT_RUN_DIR is not set"
    fi
    AREA_DIR="${RUN_DIR}/rehearsal/${AREA}"
}

# Check that the value of the variable named $1 is a file name of an area:
# a lower-case letter or digit, then letters, digits, '.', '_' and '-'.
rehearsal_name() {
    NAME_VALUE="$2"
    case "${NAME_VALUE}" in
        ''|[!a-z0-9]*|*[!a-z0-9._-]*)
            rehearsal_fail "$1 must be a file name: a lower-case letter or digit, then letters, digits, '.', '_' and '-'"
            ;;
    esac
    if [ "${#NAME_VALUE}" -gt 64 ]; then
        rehearsal_fail "$1 is longer than 64 characters"
    fi
}

# The files the stand-in worker keeps in its area: worker.pid, beat, and
# the .new file each is written through. A step that writes, moves or
# removes a file never takes one: it could forge the worker.

# Fail when the value $2 of the variable named $1 is a file the worker
# keeps.
rehearsal_own_name() {
    case "$2" in
        worker.pid|worker.pid.new|beat|beat.new)
            rehearsal_fail "$1 names $2, a file the worker keeps"
            ;;
    esac
}

# Fail when the prefix $2 (the variable named $1) starts a file the worker
# keeps.
rehearsal_own_prefix() {
    WORKER_FILE="worker.pid"
    if [ "${WORKER_FILE#"$2"}" != "${WORKER_FILE}" ]; then
        rehearsal_fail "$1 starts worker.pid, a file the worker keeps"
    fi
    WORKER_FILE="beat"
    if [ "${WORKER_FILE#"$2"}" != "${WORKER_FILE}" ]; then
        rehearsal_fail "$1 starts beat, a file the worker keeps"
    fi
}
