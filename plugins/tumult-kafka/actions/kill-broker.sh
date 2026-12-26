#!/bin/sh
# Kill the Kafka broker process of the machine the step runs on. To kill
# the broker of another machine, run this function there with run_tool of
# tumult-ssh.
#
# Environment variables:
#   TUMULT_SIGNAL - Signal to send (default: KILL)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

SIGNAL="${TUMULT_SIGNAL:-KILL}"

# Signal names/numbers: letters and digits only (KILL, SIGTERM, 9).
case "${SIGNAL}" in
    ''|*[!a-zA-Z0-9]*)
        echo "error: TUMULT_SIGNAL contains invalid characters: '${SIGNAL}'" >&2
        echo "  allowed: letters, digits" >&2
        exit 1
        ;;
esac

# Find Kafka broker process
PID=$(pgrep -f "kafka.Kafka" 2>/dev/null | head -1) || true

if [ -z "${PID}" ]; then
    # Try alternate process name patterns
    PID=$(pgrep -f "kafka-server-start" 2>/dev/null | head -1) || true
fi

if [ -z "${PID}" ]; then
    echo "error: no Kafka broker process found" >&2
    exit 1
fi

echo "killing Kafka broker PID ${PID} with signal ${SIGNAL}"
kill -s "${SIGNAL}" "${PID}"
echo "Kafka broker killed"
