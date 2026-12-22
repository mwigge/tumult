#!/bin/sh
# Probe: count active MySQL connections
# Outputs: a number, this connection included. A failed query fails the
# probe with the message of mysql.
#
# Environment variables:
#   TUMULT_MYSQL_HOST     - MySQL host (default: localhost)
#   TUMULT_MYSQL_PORT     - MySQL port (default: 3306)
#   TUMULT_MYSQL_USER     - MySQL user (default: root)
#   TUMULT_MYSQL_PASSWORD - Password (optional)
#   TUMULT_CONTAINER_ID   - Ask inside this container, in place of a host
#   TUMULT_RUNTIME        - Container runtime: docker or podman (default: docker)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/mysql.sh"

mysql_target
mysql_at -N -e "SELECT count(*) FROM information_schema.processlist;"
