#!/bin/sh
# Whether a file or a folder of an area is there: prints present or
# missing. TUMULT_KIND folder asks for a folder, and TUMULT_WRITABLE true
# asks that it may be written too.
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/rehearsal.sh"

AREA="${TUMULT_AREA:?TUMULT_AREA is required}"
rehearsal_area
NAME="${TUMULT_NAME:?TUMULT_NAME is required}"
KIND="${TUMULT_KIND:-file}"
WRITABLE="${TUMULT_WRITABLE:-false}"
rehearsal_name "TUMULT_NAME" "${NAME}"
validate_enum "TUMULT_KIND" "${KIND}" "file folder"
validate_enum "TUMULT_WRITABLE" "${WRITABLE}" "true false"
TARGET="${AREA_DIR:?}/${NAME:?}"
case "${KIND}" in
    file) [ -f "${TARGET}" ] || { echo missing; exit 0; } ;;
    folder) [ -d "${TARGET}" ] || { echo missing; exit 0; } ;;
esac
if [ "${WRITABLE}" = "true" ] && [ ! -w "${TARGET}" ]; then
    echo missing
    exit 0
fi
echo present
