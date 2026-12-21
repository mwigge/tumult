#!/bin/sh
# Probe: wait until a topic exists, asking once a second
# Outputs: true when it exists. Fails when it does not exist
# TUMULT_DEADLINE_S seconds of wall-clock time after the first question,
# or when a query fails, with the message of the tool.
#
# Environment variables:
#   TUMULT_TOPIC           - The topic (required)
#   TUMULT_DEADLINE_S      - How long to wait, in seconds (default: 30)
#   TUMULT_KAFKA_BOOTSTRAP - Bootstrap servers (default: localhost:9092)
#   TUMULT_CONTAINER_ID    - Run the tool inside this container of the Apache Kafka image
#   TUMULT_RUNTIME         - Container runtime: docker or podman (default: docker)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"
. "$(dirname "$0")/../lib/kafka.sh"

TOPIC="${TUMULT_TOPIC:?TUMULT_TOPIC is required}"
DEADLINE="${TUMULT_DEADLINE_S:-30}"
validate_topic "TUMULT_TOPIC" "${TOPIC}"
validate_integer "TUMULT_DEADLINE_S" "${DEADLINE}"
kafka_target

# The deadline is wall-clock time: a slow query counts too.
START=$(date +%s)
while :; do
    FOUND=$(topic_exists "${TOPIC}")
    if [ "${FOUND}" = true ]; then
        echo true
        exit 0
    fi
    NOW=$(date +%s)
    if [ $((NOW - START)) -ge "${DEADLINE}" ]; then
        echo "error: topic ${TOPIC} does not exist after ${DEADLINE} seconds" >&2
        exit 1
    fi
    sleep 1
done
