#!/bin/sh
# Probe: count active brokers in the Kafka cluster
# Outputs: integer count. A failed query exits non-zero with the message of
# the tool.
#
# Environment variables:
#   TUMULT_KAFKA_BOOTSTRAP - Bootstrap servers (default: localhost:9092)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

BOOTSTRAP="${TUMULT_KAFKA_BOOTSTRAP:-localhost:9092}"

# Bootstrap servers: host:port list — hostname, IP, port, and separator chars only.
case "${BOOTSTRAP}" in
    ''|-*|*[!a-zA-Z0-9.,:_-]*)
        echo "error: TUMULT_KAFKA_BOOTSTRAP contains invalid characters: '${BOOTSTRAP}'" >&2
        echo "  allowed: letters, digits, '.', ',', ':', '_', '-' ('-' not first)" >&2
        exit 1
        ;;
esac

# The Kafka tool comes from the PATH: the name of the Confluent packages,
# else the name of the Apache distribution. No value names a folder of tools.
if command -v kafka-broker-api-versions >/dev/null 2>&1; then
    kafka_broker_api_versions() { kafka-broker-api-versions "$@"; }
elif command -v kafka-broker-api-versions.sh >/dev/null 2>&1; then
    kafka_broker_api_versions() { kafka-broker-api-versions.sh "$@"; }
else
    echo "error: kafka-broker-api-versions not found" >&2
    exit 1
fi

# The query runs on its own first, so a failed query ends the probe with
# the status and the message of the tool. Each broker of the cluster is one
# line with its id, "host:port (id: 1 rack: null) -> (", whatever its host.
BROKERS=$(kafka_broker_api_versions --bootstrap-server "${BOOTSTRAP}")
printf '%s\n' "${BROKERS}" | awk '/ \(id: [0-9]+ rack: / { count++ } END { print count+0 }'
