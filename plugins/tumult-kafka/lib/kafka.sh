# Where a step of the Kafka scripts runs its Kafka tool: inside a
# container of the Apache Kafka image, or here. Source it after
# validate.sh: . "$(dirname "$0")/../lib/kafka.sh"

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

# Run kafka-topics with the arguments that follow: inside the container, or
# the tool of the PATH (the name of the Confluent packages, else the name
# of the Apache distribution). No value names a folder of tools.
kafka_topics() {
    if [ -n "${CONTAINER}" ] && [ "${RUNTIME}" = podman ]; then
        podman exec "${CONTAINER}" /opt/kafka/bin/kafka-topics.sh "$@"
    elif [ -n "${CONTAINER}" ]; then
        docker exec "${CONTAINER}" /opt/kafka/bin/kafka-topics.sh "$@"
    elif command -v kafka-topics >/dev/null 2>&1; then
        kafka-topics "$@"
    elif command -v kafka-topics.sh >/dev/null 2>&1; then
        kafka-topics.sh "$@"
    else
        echo "error: kafka-topics not found" >&2
        exit 1
    fi
}

# Refuse a topic name that Kafka would refuse: 1 to 249 letters, digits,
# '.', '_' and '-', and not . or .. alone.
validate_topic() {
    case "$2" in
        ''|.|..|-*|*[!a-zA-Z0-9._-]*)
            echo "error: $1 is not a topic name: '$2'" >&2
            echo "  allowed: letters, digits, '.', '_', '-' ('-' not first)" >&2
            exit 1
            ;;
    esac
    if [ "${#2}" -gt 249 ]; then
        echo "error: $1 is longer than 249 characters" >&2
        exit 1
    fi
}

# Print true when the topic $1 exists, else false. A failed query fails,
# with the status and the message of the tool.
topic_exists() {
    TOPICS=$(kafka_topics --bootstrap-server "${BOOTSTRAP}" --list)
    if printf '%s\n' "${TOPICS}" | grep -qxF -- "$1"; then
        echo true
    else
        echo false
    fi
}
