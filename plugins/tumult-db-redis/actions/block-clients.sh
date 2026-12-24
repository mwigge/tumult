#!/bin/sh
# Block client connections using CLIENT PAUSE
#
# Environment variables:
#   TUMULT_REDIS_HOST - Redis host (default: localhost)
#   TUMULT_REDIS_PORT - Redis port (default: 6379)
#   TUMULT_REDIS_AUTH - AUTH password (optional)
#   TUMULT_DURATION   - Pause duration in milliseconds (default: 5000)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/redis.sh"

DURATION="${TUMULT_DURATION:-5000}"

# CLIENT PAUSE takes an integer millisecond count — reject anything else
# before it reaches redis-cli.
validate_integer "TUMULT_DURATION" "${DURATION}"

redis_target

echo "pausing Redis clients for ${DURATION}ms"
redis_must CLIENT PAUSE "${DURATION}"
echo "client pause applied"
