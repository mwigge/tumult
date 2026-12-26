#!/bin/sh
# Drop one database on purpose: the loss a disaster recovery test restores
# from. It needs TUMULT_CONFIRM=true, and it never drops postgres,
# template0 or template1. The name is a plain lower-case identifier, so
# the SQL is fixed text with that name in it. Prints JSON: the database,
# the time it was dropped in epoch seconds, and whether FORCE ended the
# sessions on it.
#
# Environment variables:
#   TUMULT_PG_HOST      - Host of the server (default: localhost)
#   TUMULT_PG_PORT      - Port of the server (default: 5432)
#   TUMULT_PG_USER      - PostgreSQL user (default: postgres)
#   TUMULT_PG_PASSWORD  - Password (optional)
#   TUMULT_PG_DATABASE  - The database to drop (required)
#   TUMULT_CONFIRM      - Must be true (required)
#   TUMULT_FORCE        - true: end the sessions on it first (default: false)
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../../lib/json.sh"
. "${SCRIPT_DIR}/../lib/postgres.sh"

HOST="${TUMULT_PG_HOST:-localhost}"
PORT="${TUMULT_PG_PORT:-5432}"
USER="${TUMULT_PG_USER:-postgres}"
DATABASE="${TUMULT_PG_DATABASE:-}"
CONFIRM="${TUMULT_CONFIRM:-}"
FORCE="${TUMULT_FORCE:-false}"

if [ "${CONFIRM}" != "true" ]; then
    echo "error: TUMULT_CONFIRM must be true to drop a database" >&2
    exit 1
fi

# A case pattern reads the whole value: a lower-case letter or '_' first,
# then lower-case letters, digits and '_', at most 63 bytes.
# In some locales a-z holds capitals too, and PostgreSQL reads Orders as
# orders: C is the locale where it holds the 26 lower-case letters only.
LC_ALL=C
export LC_ALL
case "${DATABASE}" in
    ''|[!a-z_]*|*[!a-z0-9_]*)
        echo "error: TUMULT_PG_DATABASE must be a lower-case name: letters, digits and '_'" >&2
        exit 1
        ;;
    postgres|template0|template1)
        echo "error: TUMULT_PG_DATABASE may not name postgres, template0 or template1" >&2
        exit 1
        ;;
esac
if [ "${#DATABASE}" -gt 63 ]; then
    echo "error: TUMULT_PG_DATABASE is longer than 63 bytes" >&2
    exit 1
fi
validate_enum "TUMULT_FORCE" "${FORCE}" "true false"

need_tool psql
use_password_file

SQL="DROP DATABASE ${DATABASE}"
if [ "${FORCE}" = "true" ]; then
    SQL="${SQL} WITH (FORCE)"
fi

# A failed drop ends the action with the status and the message of psql.
psql -h "${HOST}" -p "${PORT}" -U "${USER}" -w -d postgres -v ON_ERROR_STOP=1 \
    -c "${SQL}" >/dev/null

printf '{"database":%s,"dropped_at":%s,"force":%s}\n' \
    "$(json_text "${DATABASE}")" "$(epoch_now)" "${FORCE}"
