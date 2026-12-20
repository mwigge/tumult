#!/bin/sh
# Probe: the answer to one of a fixed set of read-only questions, as one
# value. No SQL comes from the step: it names the question.
#   select-one        SELECT 1: the server runs a query (prints 1)
#   connection-count  the connections the server has, its own included
#   in-recovery       whether the server is a standby (prints t or f)
#   row-count         the rows of the table TUMULT_PG_TABLE
# A failed query fails the probe with the message of psql.
#
# Environment variables:
#   TUMULT_QUESTION     - The question (required)
#   TUMULT_PG_TABLE     - The table of row-count: a name, or schema.name
#   TUMULT_PG_DATABASE  - Database to connect to (default: postgres)
#   TUMULT_PG_HOST      - PostgreSQL host (default: localhost)
#   TUMULT_PG_PORT      - PostgreSQL port (default: 5432)
#   TUMULT_PG_USER      - PostgreSQL user (default: postgres)
#   TUMULT_PG_PASSWORD  - Password (optional, not with a container)
#   TUMULT_CONTAINER_ID - Ask inside this container, in place of a host
#   TUMULT_RUNTIME      - Container runtime: docker or podman (default: docker)
set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
. "${SCRIPT_DIR}/../../lib/validate.sh"
. "${SCRIPT_DIR}/../lib/postgres.sh"
. "${SCRIPT_DIR}/../lib/target.sh"
. "${SCRIPT_DIR}/../lib/psql.sh"

QUESTION="${TUMULT_QUESTION:?TUMULT_QUESTION is required}"
DATABASE="${TUMULT_PG_DATABASE:-postgres}"
validate_enum "TUMULT_QUESTION" "${QUESTION}" "select-one connection-count in-recovery row-count"
validate_identifier "TUMULT_PG_DATABASE" "${DATABASE}"

case "${QUESTION}" in
    select-one) QUERY="SELECT 1;" ;;
    connection-count) QUERY="SELECT count(*) FROM pg_stat_activity;" ;;
    in-recovery) QUERY="SELECT pg_is_in_recovery();" ;;
    row-count)
        TABLE="${TUMULT_PG_TABLE:?TUMULT_PG_TABLE is required for row-count}"
        validate_identifier "TUMULT_PG_TABLE" "${TABLE}"
        # A name of the system catalog, in any case, as PostgreSQL folds it.
        case "${TABLE}" in
            [Pp][Gg]_*|*.[Pp][Gg]_*|[Ii][Nn][Ff][Oo][Rr][Mm][Aa][Tt][Ii][Oo][Nn]_[Ss][Cc][Hh][Ee][Mm][Aa].*)
                echo "error: TUMULT_PG_TABLE names a table of the system catalog; row-count counts a table of the application" >&2
                exit 1
                ;;
        esac
        QUERY="SELECT count(*) FROM ${TABLE};"
        ;;
esac
if [ "${QUESTION}" != row-count ] && [ -n "${TUMULT_PG_TABLE:-}" ]; then
    echo "error: TUMULT_PG_TABLE is for the question row-count only" >&2
    exit 1
fi

pg_target psql
use_password_file_on_the_network
pg_psql -d "${DATABASE}" -t -A -c "${QUERY}"
