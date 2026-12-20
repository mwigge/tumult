#!/bin/sh
# How long ago the stand-in worker of an area last beat, in TUMULT_UNIT
# (s or ms), as a whole number. With TUMULT_WITHIN, it asks again every
# TUMULT_INTERVAL_MS until the age is at most TUMULT_WITHIN or
# TUMULT_TRIES asks are done, then prints the last age. An area with no
# beat yet prints the age since the epoch.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

AREA="${TUMULT_AREA:-}"
rehearsal_area
UNIT="${TUMULT_UNIT:-s}"
WITHIN="${TUMULT_WITHIN:-}"
TRIES="${TUMULT_TRIES:-1}"
INTERVAL_MS="${TUMULT_INTERVAL_MS:-100}"
validate_enum "TUMULT_UNIT" "${UNIT}" "s ms"
validate_integer "TUMULT_TRIES" "${TRIES}"
validate_integer "TUMULT_INTERVAL_MS" "${INTERVAL_MS}"
if [ -n "${WITHIN}" ]; then
    validate_integer "TUMULT_WITHIN" "${WITHIN}"
fi
if [ "${TRIES}" -lt 1 ] || [ "${TRIES}" -gt 100 ]; then
    rehearsal_fail "TUMULT_TRIES must be from 1 to 100"
fi
if [ "${INTERVAL_MS}" -lt 10 ] || [ "${INTERVAL_MS}" -gt 1000 ]; then
    rehearsal_fail "TUMULT_INTERVAL_MS must be from 10 to 1000"
fi
PAUSE="$(( INTERVAL_MS / 1000 )).$(printf '%03d' $(( INTERVAL_MS % 1000 )))"

# The time now in epoch milliseconds: to the millisecond where date prints
# nanoseconds (GNU), else to the second.
epoch_ms() {
    NOW=$(date +%s%N)
    case "${NOW}" in
        ''|*[!0-9]*) NOW="$(date +%s)000000" ;;
    esac
    echo $(( NOW / 1000000 ))
}

age() {
    LAST=$(cat "${AREA_DIR:?}/beat" 2>/dev/null || echo 0)
    case "${LAST}" in
        ''|*[!0-9]*) LAST=0 ;;
    esac
    NOW=$(epoch_ms)
    case "${UNIT}" in
        s) echo $(( NOW / 1000 - LAST / 1000 )) ;;
        ms) echo $(( NOW - LAST )) ;;
    esac
}

I=1
AGE=$(age)
while [ -n "${WITHIN}" ] && [ "${AGE}" -gt "${WITHIN}" ] && [ "${I}" -lt "${TRIES}" ]; do
    sleep "${PAUSE}"
    I=$(( I + 1 ))
    AGE=$(age)
done
echo "${AGE}"
