#!/bin/sh
# Delete every key of one numbered test database (FLUSHDB)
# Outputs: the reply of redis-cli, OK on success. Never database 0, and
# only with confirm true.
#
# Environment variables:
#   TUMULT_CONFIRM        - Must be true (required)
#   TUMULT_REDIS_DB       - Database number, 1 or more (required)
#   TUMULT_REDIS_HOST     - Redis host (default: localhost)
#   TUMULT_REDIS_PORT     - Redis port (default: 6379)
#   TUMULT_REDIS_AUTH     - AUTH password (optional, not with a container)
#   TUMULT_CONTAINER_ID   - Run redis-cli inside this container, in place of a host
#   TUMULT_RUNTIME        - Container runtime: docker or podman (default: docker)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/redis.sh"
. "$(dirname "$0")/../lib/reply.sh"

CONFIRM="${TUMULT_CONFIRM:?TUMULT_CONFIRM is required: flush-db deletes every key of its database, give confirm true}"
: "${TUMULT_REDIS_DB:?TUMULT_REDIS_DB is required: a numbered test database, 1 or more}"
if [ "${CONFIRM}" != true ]; then
    echo "error: flush-db deletes every key of its database: give confirm true" >&2
    exit 1
fi

redis_target
if [ "${DB}" -lt 1 ]; then
    echo "error: flush-db never flushes database 0; name a test database, 1 or more" >&2
    exit 1
fi
REPLY=$(redis_at FLUSHDB)
redis_took "${REPLY}"
echo "${REPLY}"
