# Where a step of the PostgreSQL scripts reaches the server: inside a
# container, or over the network. Source it after validate.sh and
# postgres.sh: . "${SCRIPT_DIR}/../lib/target.sh"

# Where a step reaches the server. With TUMULT_CONTAINER_ID, inside that
# container: its own psql or pg_isready, over the local socket of the
# server and with the login rules of the container. Else over the network,
# at TUMULT_PG_HOST and TUMULT_PG_PORT. Sets USER, CONTAINER, RUNTIME,
# HOST and PORT. A step names a container or a host, not both, and a step
# in a container gives no password.
pg_target() {
    USER="${TUMULT_PG_USER:-postgres}"
    CONTAINER="${TUMULT_CONTAINER_ID:-}"
    RUNTIME="${TUMULT_RUNTIME:-docker}"
    HOST="${TUMULT_PG_HOST:-localhost}"
    PORT="${TUMULT_PG_PORT:-5432}"
    # The manifest checks these too; the script does not rely on it.
    validate_host "TUMULT_PG_HOST" "${HOST}"
    case "${USER}" in
        ''|[!a-zA-Z0-9_]*|*[!a-zA-Z0-9_.@-]*)
            echo "error: TUMULT_PG_USER contains invalid characters: '${USER}'" >&2
            echo "  allowed: letters, digits, '_', '.', '@', '-' (a letter, a digit or '_' first)" >&2
            exit 1
            ;;
    esac
    validate_integer "TUMULT_PG_PORT" "${PORT}"
    if [ -z "${CONTAINER}" ]; then
        need_tool "$1"
        return 0
    fi
    validate_enum "TUMULT_RUNTIME" "${RUNTIME}" "docker podman"
    case "${CONTAINER}" in
        ''|-*|*[!a-zA-Z0-9_.-]*)
            echo "error: TUMULT_CONTAINER_ID contains invalid characters: '${CONTAINER}'" >&2
            echo "  allowed: letters, digits, '_', '.', '-' ('-' not first)" >&2
            exit 1
            ;;
    esac
    if [ -n "${TUMULT_PG_HOST:-}${TUMULT_PG_PORT:-}${TUMULT_PG_PASSWORD:-}" ]; then
        echo "error: a step with container_id reaches the server inside the container: it takes no pg_host, pg_port or pg_password" >&2
        exit 1
    fi
    if [ "${RUNTIME}" = podman ]; then
        need_tool podman
    else
        need_tool docker
    fi
}

# Give the password to psql over the network only: inside a container the
# server takes the login rules of the container.
use_password_file_on_the_network() {
    if [ -z "${CONTAINER}" ]; then
        use_password_file
    fi
}
