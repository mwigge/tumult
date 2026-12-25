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
. "$(dirname "$0")/../lib/reply.sh"

HOST="${TUMULT_REDIS_HOST:-localhost}"
PORT="${TUMULT_REDIS_PORT:-6379}"
DURATION="${TUMULT_DURATION:-5000}"

# CLIENT PAUSE takes an integer millisecond count — reject anything else
# before it reaches redis-cli.
validate_integer "TUMULT_DURATION" "${DURATION}"

if ! command -v redis-cli >/dev/null 2>&1; then
    echo "error: redis-cli not found" >&2
    exit 1
fi

export REDISCLI_AUTH="${TUMULT_REDIS_AUTH:-}"

echo "pausing Redis clients for ${DURATION}ms"
REPLY=$(redis-cli -h "${HOST}" -p "${PORT}" CLIENT PAUSE "${DURATION}")
redis_took "${REPLY}"
echo "client pause applied"
