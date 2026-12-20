#!/bin/sh
# Create a topic that a test owns: its name starts with tumult and one of
# '.', '_' or '-'. A topic that exists already is a success.
# Outputs: the line of the tool.
#
# Environment variables:
#   TUMULT_TOPIC              - The topic, such as tumult-orders (required)
#   TUMULT_PARTITIONS         - Partitions (default: 1)
#   TUMULT_REPLICATION_FACTOR - Replication factor (default: 1)
#   TUMULT_KAFKA_BOOTSTRAP    - Bootstrap servers (default: localhost:9092)
#   TUMULT_CONTAINER_ID       - Run the tool inside this container of the Apache Kafka image
#   TUMULT_RUNTIME            - Container runtime: docker or podman (default: docker)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/kafka.sh"

TOPIC="${TUMULT_TOPIC:?TUMULT_TOPIC is required}"
PARTITIONS="${TUMULT_PARTITIONS:-1}"
REPLICATION="${TUMULT_REPLICATION_FACTOR:-1}"
validate_topic "TUMULT_TOPIC" "${TOPIC}"
validate_integer "TUMULT_PARTITIONS" "${PARTITIONS}"
validate_integer "TUMULT_REPLICATION_FACTOR" "${REPLICATION}"
case "${TOPIC}" in
    tumult[._-]?*) ;;
    *)
        echo "error: TUMULT_TOPIC must start with tumult and one of '.', '_' or '-' (a topic that a test owns), got: '${TOPIC}'" >&2
        exit 1
        ;;
esac
kafka_target

kafka_topics --bootstrap-server "${BOOTSTRAP}" --create --if-not-exists \
    --topic "${TOPIC}" --partitions "${PARTITIONS}" --replication-factor "${REPLICATION}"
