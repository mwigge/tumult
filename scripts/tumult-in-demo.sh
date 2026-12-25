#!/usr/bin/env bash
# The CLI of the demo stack: `tumult` with the arguments of this script, in a
# container of its own from the image of tumultd. The names of the demo
# (demo-app, demo-postgres) and Docker through docker-proxy are there. They
# are not on the host, and a user namespace that adds the names hides from
# Tumult who owns the folders of the programs, so it starts none.
#
# The checkout, and the folder of TUMULT_LAKE_PATH, are at the same paths in
# the container, and files belong to the caller. The container goes at the end.
#
# Usage: scripts/tumult-in-demo.sh run demo/experiments/demo-net.toon
# Env:   TUMULT_LAKE_PATH, TUMULT_CRITICALITY_FILE   passed on when set
#        COMPOSE_DEMO   the compose command of the stack, as in demo-check.sh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ENV_FILE="${LAB_ENV_FILE:-${ROOT}/.env}"
COMPOSE="${COMPOSE_DEMO:-docker compose --env-file ${ENV_FILE} -p tumult-demo -f ${ROOT}/docker/docker-compose.demo.yml -f ${ROOT}/docker/docker-compose.kronika.yml -f ${ROOT}/docker/docker-compose.labs.yml}"

options=(--rm --no-deps -T --user "$(id -u):$(id -g)" -e HOME=/tmp
  -v "${ROOT}:${ROOT}" --workdir "$PWD")
if [ -n "${TUMULT_LAKE_PATH:-}" ]; then
  lake_dir="$(cd "$(dirname "$TUMULT_LAKE_PATH")" && pwd)"
  options+=(-e "TUMULT_LAKE_PATH=${TUMULT_LAKE_PATH}")
  case "${lake_dir}/" in
    "${ROOT}/"*) ;;
    *) options+=(-v "${lake_dir}:${lake_dir}") ;;
  esac
fi
if [ -n "${TUMULT_CRITICALITY_FILE:-}" ]; then
  options+=(-e "TUMULT_CRITICALITY_FILE=${TUMULT_CRITICALITY_FILE}")
fi
# The CLI reads only the tool policy in its home, not TUMULT_TOOL_POLICY of the
# service. The one of the demo passes the address of docker-proxy to the steps.
# shellcheck disable=SC2016 # the shell of the container fills these in
with_policy='umask 077 && mkdir -p "$HOME/.tumult" \
  && cp "$TUMULT_TOOL_POLICY" "$HOME/.tumult/tools.toon" && umask 022 && exec tumult "$@"'
# shellcheck disable=SC2086 # COMPOSE is a command with its arguments
exec $COMPOSE --progress quiet run "${options[@]}" tumultd sh -c "$with_policy" tumult "$@"
