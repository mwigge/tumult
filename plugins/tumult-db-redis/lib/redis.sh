# Where a step of the Redis scripts reaches the server: inside a container,
# or over the network. Source it after validate.sh:
#   . "$(dirname "$0")/../lib/redis.sh"

# With TUMULT_CONTAINER_ID, the step runs redis-cli inside that container,
# against the server there. Else redis-cli runs here, against
# TUMULT_REDIS_HOST and TUMULT_REDIS_PORT, with TUMULT_REDIS_AUTH. Sets
# HOST, PORT, DB, CONTAINER and RUNTIME. A step names a container or a
# host, not both, and a step in a container gives no password.
redis_target() {
    HOST="${TUMULT_REDIS_HOST:-localhost}"
    PORT="${TUMULT_REDIS_PORT:-6379}"
    DB="${TUMULT_REDIS_DB:-}"
    CONTAINER="${TUMULT_CONTAINER_ID:-}"
    RUNTIME="${TUMULT_RUNTIME:-docker}"
    [ -z "${DB}" ] || validate_integer "TUMULT_REDIS_DB" "${DB}"
    if [ -z "${CONTAINER}" ]; then
        if ! command -v redis-cli >/dev/null 2>&1; then
            echo "error: redis-cli not found" >&2
            exit 1
        fi
        # The password reaches redis-cli in its variable, never as an argument.
        export REDISCLI_AUTH="${TUMULT_REDIS_AUTH:-}"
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
    if [ -n "${TUMULT_REDIS_HOST:-}${TUMULT_REDIS_PORT:-}${TUMULT_REDIS_AUTH:-}" ]; then
        echo "error: a step with container_id reaches the server inside the container: it takes no redis_host, redis_port or redis_auth" >&2
        exit 1
    fi
    if ! command -v "${RUNTIME}" >/dev/null 2>&1; then
        echo "error: ${RUNTIME} not found" >&2
        exit 1
    fi
}

# Run redis-cli with the arguments that follow, at the place redis_target
# set, on the database DB when a step names one (else on 0, as redis-cli
# does).
redis_at() {
    if [ -z "${DB}" ]; then
        redis_cli_at "$@"
    else
        redis_cli_at -n "${DB}" "$@"
    fi
}

# Run redis-cli with the arguments that follow, at the place redis_target
# set.
redis_cli_at() {
    if [ -z "${CONTAINER}" ]; then
        redis-cli -h "${HOST}" -p "${PORT}" "$@"
    elif [ "${RUNTIME}" = podman ]; then
        podman exec "${CONTAINER}" redis-cli "$@"
    else
        docker exec "${CONTAINER}" redis-cli "$@"
    fi
}

# Run redis-cli with the arguments that follow, as redis_at does, and fail
# when the server refuses: redis-cli prints an error reply and exits 0.
redis_must() {
    REPLY=$(redis_at "$@") || {
        echo "${REPLY}" >&2
        exit 1
    }
    redis_took "${REPLY}"
    echo "${REPLY}"
}

# Fail unless the reply $1 is one of a command that was done: OK, or a number.
redis_took() {
    case "$1" in
        OK|'(integer) '[0-9]*) return 0 ;;
        ''|*[!0-9]*)
            echo "error: Redis did not do it. It says: $1" >&2
            exit 1
            ;;
    esac
}

# Refuse a key that does not start with tumult: (a key a test writes or
# removes), or that holds more than letters, digits and _ . : -.
# Usage: validate_test_key "TUMULT_KEY" "$KEY"
validate_test_key() {
    case "$2" in
        tumult:*) ;;
        *)
            echo "error: $1 must start with tumult: (a key that a test owns), got: '$2'" >&2
            exit 1
            ;;
    esac
    validate_key "$1" "$2"
}

# Refuse a key that holds more than letters, digits and _ . : -.
validate_key() {
    case "$2" in
        ''|-*|*[!a-zA-Z0-9_.:-]*)
            echo "error: $1 contains invalid characters: '$2'" >&2
            echo "  allowed: letters, digits, '_', '.', ':', '-' ('-' not first)" >&2
            exit 1
            ;;
    esac
}
