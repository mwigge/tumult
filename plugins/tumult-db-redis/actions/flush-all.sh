#!/bin/sh
# Flush all data from Redis (FLUSHALL)
#
# *** WARNING: DESTRUCTIVE — NO ROLLBACK ***
# This action performs FLUSHALL: every key in every database on the target
# Redis instance is deleted immediately and irreversibly. There is no
# rollback action; the only recovery is from an external backup, replica,
# or AOF/RDB snapshot taken beforehand. Do not run this against an instance
# whose data you cannot afford to lose.
#
# Environment variables:
#   TUMULT_REDIS_HOST - Redis host (default: localhost)
#   TUMULT_REDIS_PORT - Redis port (default: 6379)
#   TUMULT_REDIS_AUTH - AUTH password (optional)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/redis.sh"


redis_target

echo "flushing all data from Redis at ${HOST}:${PORT}"
redis_must FLUSHALL
echo "all data flushed"
