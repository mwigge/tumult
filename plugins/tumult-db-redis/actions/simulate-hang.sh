#!/bin/sh
# Make Redis hang with DEBUG SLEEP: it answers no client until the sleep ends.
#
# Environment variables:
#   TUMULT_REDIS_HOST - Redis host (default: localhost)
#   TUMULT_REDIS_PORT - Redis port (default: 6379)
#   TUMULT_REDIS_AUTH - AUTH password (optional)
#   TUMULT_DURATION   - Sleep duration in seconds (default: 5)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/redis.sh"

HOST="${TUMULT_REDIS_HOST:-localhost}"
PORT="${TUMULT_REDIS_PORT:-6379}"
DURATION="${TUMULT_DURATION:-5}"

# DEBUG SLEEP takes an integer second count — reject anything else before it
# reaches redis-cli.
validate_integer "TUMULT_DURATION" "${DURATION}"

if ! command -v redis-cli >/dev/null 2>&1; then
    echo "error: redis-cli not found" >&2
    exit 1
fi


export REDISCLI_AUTH="${TUMULT_REDIS_AUTH:-}"

# redis-cli runs in the background, so this action returns while Redis hangs.
# A server that refuses the command answers at once: Redis 7 takes DEBUG only
# with enable-debug-command in its configuration. So the answer is awaited for
# a second, and what comes back in that time says whether Redis hangs.
# The hang ends by itself after TUMULT_DURATION seconds.
ANSWER=$(mktemp -d)
trap 'rm -rf "${ANSWER}"' EXIT

echo "making Redis hang for ${DURATION}s with DEBUG SLEEP"
(
    CODE=0
    redis-cli -h "${HOST}" -p "${PORT}" DEBUG SLEEP "${DURATION}" >"${ANSWER}/reply" 2>&1 || CODE=$?
    echo "${CODE}" 2>/dev/null >"${ANSWER}/code"
) >/dev/null 2>&1 </dev/null &

i=0
while [ "${i}" -lt 10 ] && [ ! -s "${ANSWER}/code" ]; do
    sleep 0.1
    i=$((i + 1))
done
if [ ! -s "${ANSWER}/code" ]; then
    echo "Redis hangs"
    exit 0
fi
REPLY=$(cat "${ANSWER}/reply")
if [ "$(cat "${ANSWER}/code")" != 0 ]; then
    echo "error: redis-cli failed. It says: ${REPLY}" >&2
    exit 1
fi
redis_took "${REPLY}"
echo "Redis hung for ${DURATION}s and answers again"
