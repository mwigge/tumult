#!/bin/sh
# The seconds of data a store of an area lost: the newest marker of the
# ledger minus the newest marker left in the store, with two decimals, 0.00
# when nothing is lost. It fails while the store is gone or empty, as a
# store that does not answer.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
NAME="${TUMULT_NAME:?TUMULT_NAME is required}"
LEDGER="${TUMULT_LEDGER:?TUMULT_LEDGER is required}"
rehearsal_name "TUMULT_NAME" "${NAME}"
rehearsal_name "TUMULT_LEDGER" "${LEDGER}"

# The last line of a file of the area, when it is a whole number.
newest() {
    [ -s "${AREA_DIR:?}/$1" ] || rehearsal_fail "the area has no markers in $1"
    LAST=$(tail -n 1 "${AREA_DIR:?}/$1")
    case "${LAST}" in
        ''|*[!0-9]*) rehearsal_fail "the newest marker of $1 is no number" ;;
    esac
    echo "${LAST}"
}

KEPT=$(newest "${NAME}")
CONFIRMED=$(newest "${LEDGER}")
LOST=$(( CONFIRMED - KEPT ))
if [ "${LOST}" -lt 0 ]; then
    LOST=0
fi
echo "$(( LOST / 1000 )).$(printf '%02d' $(( LOST % 1000 / 10 )))"
