#!/bin/sh
# Start Krönika, the web UI of Tumult, with demo data, and say where it is.
#
# Usage:
#   make ui          (or: sh scripts/ui-up.sh)
#   make ui-down     stop it and keep its data
#   make ui-reset    delete the demo data and start again (sh scripts/ui-up.sh --reset):
#                    the way back in when the password of admin is lost
#
# install.sh runs it in two parts, so the address is in its last lines:
#   sh scripts/ui-up.sh --start-only   write .env and start the stack
#   sh scripts/ui-up.sh --hints        print the address and what to try
# make demo runs `sh scripts/ui-up.sh --env-only`: write .env, start nothing.
#
# Krönika is docker/docker-compose.kronika.yml, one compose project with the
# demo (docker/docker-compose.demo.yml); this starts its services only. It
# needs three KRONIKA_* values in .env. A value that is missing or empty is
# generated here; a value that is set is kept. They are credentials for a
# local demo only.

set -eu

cd "$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"

ENV_FILE=.env
COMPOSE="docker compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml"

MODE="${1:-all}"
case "$MODE" in
    all|--start-only|--hints|--reset|--env-only) ;;
    *) echo "Usage: $0 [--start-only|--hints|--reset|--env-only]" >&2; exit 2 ;;
esac

value() { sed -n "s/^$1=//p" "$ENV_FILE" | tail -1; }

if [ "$MODE" != "--hints" ]; then

command -v docker >/dev/null 2>&1 || { echo "Docker is required. Install Docker Desktop or Colima." >&2; exit 1; }
docker info >/dev/null 2>&1 || { echo "The Docker daemon is not running. Start Docker Desktop or 'colima start'." >&2; exit 1; }

secret() { head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n'; }
# Set KEY to VALUE in .env unless it has a value already. The values are
# hex and letters only, so they are safe in the sed expression. .env holds
# the password of admin and the tokens, so only its owner may read it, and
# the rewrite keeps it so.
set_if_empty() {
    [ -z "$(value "$1")" ] || return 0
    if grep -q "^$1=" "$ENV_FILE"; then
        (umask 077 && sed "s|^$1=.*|$1=$2|" "$ENV_FILE" > "$ENV_FILE.tmp")
        mv "$ENV_FILE.tmp" "$ENV_FILE"
        chmod 600 "$ENV_FILE"
    else
        printf '%s=%s\n' "$1" "$2" >> "$ENV_FILE"
    fi
    echo "Generated $1 in $ENV_FILE"
}

if [ ! -f "$ENV_FILE" ]; then
    cp .env.example "$ENV_FILE"
fi
chmod 600 "$ENV_FILE"
set_if_empty KRONIKA_BOOTSTRAP_ADMIN_PASSWORD "$(secret)"
set_if_empty KRONIKA_BOOTSTRAP_TOKEN "kro_demo_seed_$(secret)"
set_if_empty KRONIKA_INGEST_TOKEN "kro_demo_ingest_$(secret)"

# The collector of the observability bundle publishes 14317 and 14318 too,
# and answers "404 page not found" where the UI should be. When another
# container holds the port, the UI takes 24317 and 24318, and .env keeps
# that choice for the next start.
if [ -z "${KRONIKA_HOST_HTTP_PORT:-}" ] && [ -z "$(value KRONIKA_HOST_HTTP_PORT)" ]; then
    holder="$(docker ps --filter publish=14318 --format '{{.Names}}' 2>/dev/null | head -1)"
    case "$holder" in
        ""|"${KRONIKA_NAME_PREFIX:-tumult-kronika}-tumultd") ;;
        *)
            echo "Port 14318 is taken by the container '$holder'. The web UI takes port 24318."
            set_if_empty KRONIKA_HOST_HTTP_PORT 24318
            set_if_empty KRONIKA_HOST_GRPC_PORT 24317
            ;;
    esac
fi

[ "$MODE" != "--env-only" ] || exit 0

if [ "$MODE" = "--reset" ]; then
    # The store of the demo holds the users. Without it the daemon makes
    # `admin` again at its next start, with the password of .env. The demo
    # stops too: it is the same compose project.
    echo "Deleting the demo data of the web UI..."
    $COMPOSE down
    docker volume rm -f tumult-demo_tumult-kronika-data
fi

echo "Building and starting the web UI. The first build takes some minutes."
# Build first, then start. The seed and report services run the image that
# the tumultd service builds. With `up --build` in one step, some versions of
# Compose try to pull that image for them before it is built, and stop with
# "pull access denied for tumult-kronika".
$COMPOSE build tumultd
$COMPOSE up -d --pull never tumultd seed report

fi

[ "$MODE" != "--start-only" ] || exit 0

PORT="${KRONIKA_HOST_HTTP_PORT:-$(value KRONIKA_HOST_HTTP_PORT)}"
PORT="${PORT:-14318}"
cat <<HINTS

Krönika, the web UI of Tumult:  http://localhost:$PORT/
  User:      admin
  Password:  $(value KRONIKA_BOOTSTRAP_ADMIN_PASSWORD)

This password is for the first sign-in only. The UI then asks for a new one
of 12 characters or more: keep it, it is not stored anywhere else.
Lost it, or "invalid credentials"? 'make ui-reset' deletes the demo data and
starts again with the password above.

The demo runs eight experiments and one GameDay now, and defines three SLOs. The pages fill within
about a minute: docker logs -f tumult-kronika-seed

Try in the UI:
  Overview, Star Map, Scores, DORA   what the evidence of the demo says
  Runs > New run                     pick 'worker-process kill', env dev: dry run, then start
  Approvals                          sign in as bob (demo-bob-permanent-pw) to approve that run
  GameDays                           launch 'Q4 Platform Resilience Programme' again
  SLOs                               three SLOs of api-worker: one met, one with its budget nearly
                                     spent, one draft that bob can activate
  Author                             pick a fault; a wizard writes the experiment file

The runs of the UI happen inside its own container. They do not touch the
Docker targets that 'tumult run examples/...' uses.

Tour of every page: https://tumult.rs/guides/platform-walkthrough.html
Stop: make ui-down
HINTS
