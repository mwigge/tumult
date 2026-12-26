#!/bin/sh
# Probe: count active brokers in the Kafka cluster
# Outputs: integer count. A failed query exits non-zero with the message of
# the tool.
#
# Environment variables:
#   TUMULT_KAFKA_BOOTSTRAP - Bootstrap servers (default: localhost:9092)
#   TUMULT_CONTAINER_ID    - Run the tool inside this container of the Apache Kafka image
#   TUMULT_RUNTIME         - Container runtime: docker or podman (default: docker)
set -eu

. "$(dirname "$0")/../../lib/validate.sh"

# Read TUMULT_KAFKA_BOOTSTRAP, TUMULT_CONTAINER_ID and TUMULT_RUNTIME, and
# check them. Sets BOOTSTRAP, CONTAINER and RUNTIME. With a container, the
# tool runs inside it from /opt/kafka/bin, as in the Apache Kafka image,
# and the bootstrap servers are read from inside the container.
kafka_target() {
    BOOTSTRAP="${TUMULT_KAFKA_BOOTSTRAP:-localhost:9092}"
    CONTAINER="${TUMULT_CONTAINER_ID:-}"
    RUNTIME="${TUMULT_RUNTIME:-docker}"
    # Bootstrap servers: host:port list: hostname, IP, port, and separator chars only.
    case "${BOOTSTRAP}" in
        ''|-*|*[!a-zA-Z0-9.,:_-]*)
            echo "error: TUMULT_KAFKA_BOOTSTRAP contains invalid characters: '${BOOTSTRAP}'" >&2
            echo "  allowed: letters, digits, '.', ',', ':', '_', '-' ('-' not first)" >&2
            exit 1
            ;;
    esac
    [ -n "${CONTAINER}" ] || return 0
    validate_enum "TUMULT_RUNTIME" "${RUNTIME}" "docker podman"
    case "${CONTAINER}" in
        -*|*[!a-zA-Z0-9_.-]*)
            echo "error: TUMULT_CONTAINER_ID contains invalid characters: '${CONTAINER}'" >&2
            echo "  allowed: letters, digits, '_', '.', '-' ('-' not first)" >&2
            exit 1
            ;;
    esac
    if ! command -v "${RUNTIME}" >/dev/null 2>&1; then
        echo "error: ${RUNTIME} not found" >&2
        exit 1
    fi
}

# Run kafka-broker-api-versions with the arguments that follow, inside the
# container, or the tool of the PATH (the name of the Confluent packages,
# else the name of the Apache distribution). No value names a folder of
# tools.
kafka_broker_api_versions() {
    if [ -n "${CONTAINER}" ] && [ "${RUNTIME}" = podman ]; then
        podman exec "${CONTAINER}" /opt/kafka/bin/kafka-broker-api-versions.sh "$@"
    elif [ -n "${CONTAINER}" ]; then
        docker exec "${CONTAINER}" /opt/kafka/bin/kafka-broker-api-versions.sh "$@"
    elif command -v kafka-broker-api-versions >/dev/null 2>&1; then
        kafka-broker-api-versions "$@"
    elif command -v kafka-broker-api-versions.sh >/dev/null 2>&1; then
        kafka-broker-api-versions.sh "$@"
    else
        echo "error: kafka-broker-api-versions not found" >&2
        exit 1
    fi
}

kafka_target

# The query runs on its own first, so a failed query ends the probe with
# the status and the message of the tool. Each broker of the cluster is one
# line with its id, "host:port (id: 1 rack: null) -> (", whatever its host.
BROKERS=$(kafka_broker_api_versions --bootstrap-server "${BOOTSTRAP}")
printf '%s\n' "${BROKERS}" | awk '/ \(id: [0-9]+ rack: / { count++ } END { print count+0 }'
