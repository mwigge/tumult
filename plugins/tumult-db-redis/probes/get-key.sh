#!/bin/sh
# Probe: the value of a key
# Outputs: the value, or an empty line when there is no such key.
#
# Environment variables:
#   TUMULT_KEY            - The key; it starts with tumult: (required)
#   TUMULT_REDIS_DB       - Database number (default: the 0 of redis-cli)
#   TUMULT_REDIS_HOST     - Redis host (default: localhost)
#   TUMULT_REDIS_PORT     - Redis port (default: 6379)
#   TUMULT_REDIS_AUTH     - AUTH password (optional, not with a container)
#   TUMULT_CONTAINER_ID   - Run redis-cli inside this container, in place of a host
#   TUMULT_RUNTIME        - Container runtime: docker or podman (default: docker)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/redis.sh"

KEY="${TUMULT_KEY:?TUMULT_KEY is required}"
validate_test_key "TUMULT_KEY" "${KEY}"

redis_target
redis_at GET "${KEY}"
