#!/bin/bash
# Start SigNoz in the demo. The image starts its collector, which takes the
# traces and metrics, at once. The tables it writes to need up to a minute on
# a new volume. The collector then ends, and after four tries in eight seconds
# supervisord gives it up: SigNoz runs and stays empty. The job that changes
# the tables afterwards fails in the same way. So both wait for the tables.
set -euo pipefail
CONF=/etc/supervisor/conf.d/signoz.conf
OURS=/tmp/signoz.conf

if [ "${1:-}" = after-the-tables ]; then
  shift
  # supervisorctl ends with an error for a job that is done, so only its words
  # count.
  until [[ "$(supervisorctl -c "$OURS" status schema-migrator-sync || true)" == *EXITED* ]]; do
    sleep 1
  done
  exec "$@"
fi

sed -e "s#^command=/usr/local/bin/otelcol-signoz#command=/bin/bash $0 after-the-tables /usr/local/bin/otelcol-signoz#" \
  -e "s#^command=/opt/signoz/wait-for-clickhouse.sh \\(/usr/local/bin/schema-migrator async\\)#command=/bin/bash $0 after-the-tables \\1#" \
  "$CONF" >"$OURS"
if [ "$(grep -c after-the-tables "$OURS")" != 2 ]; then
  echo "docker/signoz/start.sh: the image starts its collector in another way now" >&2
  exit 1
fi
exec /usr/bin/supervisord -c "$OURS"
