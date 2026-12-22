# Where a step of the MySQL scripts reaches the server: inside a container,
# or over the network. Source it after validate.sh:
#   . "$(dirname "$0")/../lib/mysql.sh"

# With TUMULT_CONTAINER_ID, the step runs the mysql client inside that
# container, against the server there. Else the client runs here, against
# TUMULT_MYSQL_HOST and TUMULT_MYSQL_PORT. Sets HOST, PORT, USER, CONTAINER
# and RUNTIME. A step names a container or a host, not both.
mysql_target() {
    HOST="${TUMULT_MYSQL_HOST:-localhost}"
    PORT="${TUMULT_MYSQL_PORT:-3306}"
    USER="${TUMULT_MYSQL_USER:-root}"
    CONTAINER="${TUMULT_CONTAINER_ID:-}"
    RUNTIME="${TUMULT_RUNTIME:-docker}"
    # The client reads the password from this variable, so it is never an
    # argument that a list of processes shows.
    export MYSQL_PWD="${TUMULT_MYSQL_PASSWORD:-}"
    if [ -z "${CONTAINER}" ]; then
        if ! command -v mysql >/dev/null 2>&1; then
            echo "error: mysql client not found" >&2
            exit 1
        fi
        return 0
    fi
    validate_enum "TUMULT_RUNTIME" "${RUNTIME}" "docker podman"
    validate_container "TUMULT_CONTAINER_ID" "${CONTAINER}"
    if [ -n "${TUMULT_MYSQL_HOST:-}${TUMULT_MYSQL_PORT:-}" ]; then
        echo "error: a step with container_id reaches the server inside the container: it takes no mysql_host or mysql_port" >&2
        exit 1
    fi
    if ! command -v "${RUNTIME}" >/dev/null 2>&1; then
        echo "error: ${RUNTIME} not found" >&2
        exit 1
    fi
}

# Run the mysql client with the arguments that follow, at the place
# mysql_target set. A container gets the password by the name of its
# variable, not by its value.
mysql_at() {
    if [ -z "${CONTAINER}" ]; then
        mysql -h "${HOST}" -P "${PORT}" -u "${USER}" "$@"
    elif [ "${RUNTIME}" = podman ]; then
        podman exec -e MYSQL_PWD "${CONTAINER}" mysql -u "${USER}" "$@"
    else
        docker exec -e MYSQL_PWD "${CONTAINER}" mysql -u "${USER}" "$@"
    fi
}
