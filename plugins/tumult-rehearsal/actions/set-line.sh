#!/bin/sh
# Set the line KEY=VALUE of a file of an area, such as a timeout of 0 that
# corrupts a configuration. Every line that starts with KEY= gets the
# value. Prints set.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"
. "${SCRIPT_DIR}/../lib/totals.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
NAME="${TUMULT_NAME:?TUMULT_NAME is required}"
KEY="${TUMULT_KEY:?TUMULT_KEY is required}"
NEW_VALUE="${TUMULT_VALUE:?TUMULT_VALUE is required}"
rehearsal_name "TUMULT_NAME" "${NAME}"
rehearsal_own_name "TUMULT_NAME" "${NAME}"
validate_identifier "TUMULT_KEY" "${KEY}"
case "${NEW_VALUE}" in
    *[!a-zA-Z0-9._:/-]*)
        rehearsal_fail "TUMULT_VALUE holds a character other than letters, digits and . _ : / -"
        ;;
esac
[ -f "${AREA_DIR:?}/${NAME:?}" ] || rehearsal_fail "the area has no file ${NAME}"
rehearsal_lock
# The new file beside the old one, before the move: its bytes, counted as
# awk writes them, every line of the key with the new value.
NEW_BYTES=$(LC_ALL=C awk -v key="${KEY}" -v value="${NEW_VALUE}" '
    index($0, key "=") == 1 { bytes += length(key) + length(value) + 2; next }
    { bytes += length($0) + 1 }
    END { print bytes + 0 }' "${AREA_DIR:?}/${NAME:?}")
rehearsal_room "${NEW_BYTES}" 1
LC_ALL=C awk -v key="${KEY}" -v value="${NEW_VALUE}" '
    index($0, key "=") == 1 { print key "=" value; next }
    { print }' "${AREA_DIR:?}/${NAME:?}" > "${AREA_DIR:?}/${NAME:?}.new"
mv "${AREA_DIR:?}/${NAME:?}.new" "${AREA_DIR:?}/${NAME:?}"
echo set
