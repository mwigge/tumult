#!/bin/sh
# Set a key that a test owns (its name starts with tumult:)
# Outputs: the reply of redis-cli, OK on success.
#
# Environment variables:
#   TUMULT_KEY            - The key, starting with tumult: (required)
#   TUMULT_VALUE          - The value (required)
#   TUMULT_REDIS_DB       - Database number (default: the 0 of redis-cli)
#   TUMULT_REDIS_HOST     - Redis host (default: localhost)
#   TUMULT_REDIS_PORT     - Redis port (default: 6379)
#   TUMULT_REDIS_AUTH     - AUTH password (optional, not with a container)
#   TUMULT_CONTAINER_ID   - Run redis-cli inside this container, in place of a host
#   TUMULT_RUNTIME        - Container runtime: docker or podman (default: docker)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/redis.sh"
. "$(dirname "$0")/../lib/reply.sh"

KEY="${TUMULT_KEY:?TUMULT_KEY is required}"
NEW_VALUE="${TUMULT_VALUE:?TUMULT_VALUE is required}"
validate_test_key "TUMULT_KEY" "${KEY}"
case "${NEW_VALUE}" in
    *[!a-zA-Z0-9\ _.:,=/+-]*)
        echo "error: TUMULT_VALUE contains invalid characters" >&2
        exit 1
        ;;
esac

redis_target
REPLY=$(redis_at SET "${KEY}" "${NEW_VALUE}")
redis_took "${REPLY}"
echo "${REPLY}"
