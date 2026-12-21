#!/bin/sh
# Probe: the number of keys of a database (DBSIZE)
# Outputs: a whole number.
#
# Environment variables:
#   TUMULT_REDIS_DB       - Database number (default: the 0 of redis-cli)
#   TUMULT_REDIS_HOST     - Redis host (default: localhost)
#   TUMULT_REDIS_PORT     - Redis port (default: 6379)
#   TUMULT_REDIS_AUTH     - AUTH password (optional, not with a container)
#   TUMULT_CONTAINER_ID   - Run redis-cli inside this container, in place of a host
#   TUMULT_RUNTIME        - Container runtime: docker or podman (default: docker)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/redis.sh"

redis_target
redis_at DBSIZE
