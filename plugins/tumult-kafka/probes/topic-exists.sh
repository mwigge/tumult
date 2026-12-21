#!/bin/sh
# Probe: whether a topic exists
# Outputs: true or false. A failed query exits non-zero with the message
# of the tool.
#
# Environment variables:
#   TUMULT_TOPIC           - The topic (required)
#   TUMULT_KAFKA_BOOTSTRAP - Bootstrap servers (default: localhost:9092)
#   TUMULT_CONTAINER_ID    - Run the tool inside this container of the Apache Kafka image
#   TUMULT_RUNTIME         - Container runtime: docker or podman (default: docker)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/kafka.sh"

TOPIC="${TUMULT_TOPIC:?TUMULT_TOPIC is required}"
validate_topic "TUMULT_TOPIC" "${TOPIC}"
kafka_target

topic_exists "${TOPIC}"
