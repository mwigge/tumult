# Run psql at the place that pg_target of target.sh set. Source it after
# target.sh: . "${SCRIPT_DIR}/../lib/psql.sh"

# Run psql with the arguments that follow, at the place pg_target set.
pg_psql() {
    if [ -z "${CONTAINER}" ]; then
        psql -h "${HOST}" -p "${PORT}" -U "${USER}" "$@"
    elif [ "${RUNTIME}" = podman ]; then
        podman exec "${CONTAINER}" psql -U "${USER}" "$@"
    else
        docker exec "${CONTAINER}" psql -U "${USER}" "$@"
    fi
}
