#!/bin/sh
# Start the demo stack of Tumult and say where it is: the demo system,
# Krönika (the web UI of Tumult), SigNoz and the learn labs, as one compose
# project.
#
# Usage:
#   make demo          (or: sh scripts/demo-up.sh)   pull or build, start, print the addresses
#   make demo-stop     stop the stack and keep its data
#   make demo-reset    delete all the data and start again (sh scripts/demo-up.sh --reset):
#                      the way back in when the password of admin is lost
#   make demo-down     stop the stack and delete all its data
#   make ui, ui-down and ui-reset are the same as demo, demo-stop and demo-reset.
#
# install.sh runs it in two parts, so the addresses are in its last lines:
#   sh scripts/demo-up.sh --start-only   write .env and start the stack
#   sh scripts/demo-up.sh --hints        print the addresses and what to try
# make demo-check runs `sh scripts/demo-up.sh --check`: delete all the data,
# as --reset does, start the stack and make the token of tumult-mcp. No
# warm-up, no dashboards and no hints: the check runs the sweep itself.
#
# The images of tumult, tumultd and tumult-mcp: a clean clone at the tag of
# its version (v3.1.1 for the version 3.1.1 of Cargo.toml) pulls the ones of
# that release from ghcr.io/mwigge, and builds only the images that no
# release has. Any other tree builds every image from source, and so does
# TUMULT_BUILD=1. The script says which way it goes, and why.
#
# The stack is docker/docker-compose.demo.yml,
# docker/docker-compose.kronika.yml and docker/docker-compose.labs.yml, the
# compose project tumult-demo. .env
# holds its secrets. The three KRONIKA_* values, the passwords of the
# lab users learner and reviewer (LAB_LEARNER_PASSWORD and
# LAB_REVIEWER_PASSWORD, which lab-setup gives them), and TUMULT_MCP_TOKEN,
# the token a client of tumult-mcp and the labs send it, are generated here
# when they are missing or empty, and kept when they are set. TUMULT_MCP_DAEMON_TOKEN
# is the token tumult-mcp sends the journals of its runs to Krönika with:
# once tumultd is up, this script asks it for an operator token, and asks
# again when tumultd no longer knows the token of .env. .env also keeps
# SIGNOZ (1, the default, or 0: no SigNoz) and COMPOSE_PROFILES. A value of
# the command line goes into .env, so the next start and docker compose by
# hand use it too. These are credentials for a local demo only.

set -eu

cd "$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"

ENV_FILE=.env
COMPOSE="docker compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml -f docker/docker-compose.labs.yml"
# The memory limits of the stack in MiB, as the compose files set them:
# every service that starts by default, SigNoz of them, and forecastd of
# the profile forecast. A test keeps them equal to the compose files.
LIMITS_MIB=11648
SIGNOZ_MIB=4096
FORECAST_MIB=2048
# How long the start waits for tumultd to answer: tries, 2 seconds apart.
DAEMON_TRIES=60
# Where each release publishes the images of tumult, tumultd and
# tumult-mcp: for linux/amd64, and for linux/arm64 too from 3.1.1 on.
REGISTRY=ghcr.io/mwigge

MODE="${1:-all}"
case "$MODE" in
    all|--start-only|--hints|--reset|--check) ;;
    *) echo "Usage: $0 [--start-only|--hints|--reset|--check]" >&2; exit 2 ;;
esac

# tumult-mcp gets the token of .env. Compose would take one of the caller's
# shell first.
unset TUMULT_MCP_DAEMON_TOKEN

value() { sed -n "s/^$1=//p" "$ENV_FILE" | tail -1; }

# SIGNOZ and COMPOSE_PROFILES: the command line first, then .env.
read_settings() {
    SIGNOZ="${SIGNOZ:-$(value SIGNOZ)}"
    SIGNOZ="${SIGNOZ:-1}"
    COMPOSE_PROFILES="${COMPOSE_PROFILES-$(value COMPOSE_PROFILES)}"
    case "$SIGNOZ" in
        0|1) ;;
        *) echo "SIGNOZ must be 0 or 1, not '$SIGNOZ'." >&2; exit 2 ;;
    esac
    case "$COMPOSE_PROFILES" in
        *[!A-Za-z0-9_,-]*)
            echo "COMPOSE_PROFILES must be names of profiles with commas between them, not '$COMPOSE_PROFILES'." >&2
            exit 2
            ;;
    esac
    export SIGNOZ COMPOSE_PROFILES
}

if [ "$MODE" != "--hints" ]; then

command -v docker >/dev/null 2>&1 || { echo "Docker is required. Install Docker Desktop or Colima." >&2; exit 1; }
docker info >/dev/null 2>&1 || { echo "The Docker daemon is not running. Start Docker Desktop or 'colima start'." >&2; exit 1; }
# The labs image builds with a second build context, which needs Buildx.
docker buildx version >/dev/null 2>&1 || {
    echo "The demo stack builds its images with Docker Buildx, and this Docker has no buildx. Install the Buildx plugin (Docker Desktop has it), check it with: docker buildx version. Then run make demo again." >&2
    exit 1
}

secret() { head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n'; }
# Set KEY to VALUE in .env. The values are hex, letters, commas and dashes
# only, so they are safe in the sed expression. .env holds the password of
# admin and the tokens, so only its owner may read it, and a rewrite keeps
# it so.
set_value() {
    if ! grep -q "^$1=" "$ENV_FILE"; then
        printf '%s=%s\n' "$1" "$2" >> "$ENV_FILE"
        return 0
    fi
    [ "$(value "$1")" != "$2" ] || return 0
    (umask 077 && sed "s|^$1=.*|$1=$2|" "$ENV_FILE" > "$ENV_FILE.tmp")
    mv "$ENV_FILE.tmp" "$ENV_FILE"
    chmod 600 "$ENV_FILE"
}
# Set KEY to VALUE in .env unless it has a value already.
set_if_empty() {
    [ -z "$(value "$1")" ] || return 0
    set_value "$1" "$2"
    echo "Generated $1 in $ENV_FILE"
}

# Ask tumultd inside its container: ask TOKEN METHOD PATH [BODY]. The token
# goes on stdin, so no argument list of a process holds it. Prints the body
# of the answer, and fails on an HTTP error.
ask() {
    ask_token=$1
    shift
    if [ $# -ge 3 ]; then
        printf 'Authorization: Bearer %s\n' "$ask_token" \
            | $COMPOSE exec -T tumultd curl -sf -H @- -H 'content-type: application/json' -X "$1" -d "$3" "http://localhost:4318$2"
        return
    fi
    printf 'Authorization: Bearer %s\n' "$ask_token" \
        | $COMPOSE exec -T tumultd curl -sf -H @- -X "$1" "http://localhost:4318$2"
}

# An old Krönika, from before 3.1.0, is the compose project
# tumult-kronika. It has the container names and the ports 14317 and 14318
# of this stack, so this stack cannot start next to it. Stop it and keep
# its data.
stop_old_kronika() {
    [ -n "$(docker ps -aq --filter label=com.docker.compose.project=tumult-kronika)" ] || return 0
    echo "Stopping the old Krönika (compose project tumult-kronika): it has the ports and names of this stack."
    docker compose --env-file .env -p tumult-kronika -f docker/docker-compose.kronika.yml --profile forecast down
    volumes="$(docker volume ls -q --filter label=com.docker.compose.project=tumult-kronika | tr '\n' ' ')"
    volumes="${volumes% }"
    [ -n "$volumes" ] || return 0
    echo "Its data stays in its volumes. To delete it: docker volume rm $volumes"
}

# MiB in GB (1024 MiB), with one decimal, as Docker counts. It rounds to the
# nearest tenth, as the README does.
gb() { echo "$((($1 * 10 + 512) / 1024 / 10)).$((($1 * 10 + 512) / 1024 % 10))"; }

warn_memory() {
    need=$LIMITS_MIB
    [ "$SIGNOZ" = 1 ] || need=$((need - SIGNOZ_MIB))
    case ",$COMPOSE_PROFILES," in
        *,forecast,*) need=$((need + FORECAST_MIB)) ;;
    esac
    have="$(docker info --format '{{.MemTotal}}' 2>/dev/null)" || have=""
    case "$have" in
        ""|*[!0-9]*)
            echo "Could not read how much memory Docker has. The memory limits of this stack add up to $(gb "$need") GB." >&2
            return 0
            ;;
    esac
    have=$((have / 1048576))
    [ "$have" -lt "$need" ] || return 0
    echo "Warning: Docker has $(gb "$have") GB of memory, and the memory limits of this stack add up to $(gb "$need") GB. It may run short." >&2
    if [ "$SIGNOZ" = 1 ]; then
        echo "  Give Docker more memory, or start without SigNoz ($(gb $((need - SIGNOZ_MIB))) GB): SIGNOZ=0 make demo" >&2
        return 0
    fi
    echo "  Give Docker more memory." >&2
}

wait_for_daemon() {
    tries=0
    until ask "$(value KRONIKA_BOOTSTRAP_TOKEN)" GET /healthz >/dev/null 2>&1; do
        tries=$((tries + 1))
        if [ "$tries" -ge "$DAEMON_TRIES" ]; then
            echo "tumultd did not answer in $((DAEMON_TRIES * 2)) seconds. See: $COMPOSE logs tumultd" >&2
            exit 1
        fi
        sleep 2
    done
}

# Whether tumultd knows the token $1 as an operator with no environment
# scope. It refuses a journal sent with a scoped token.
operator_token() {
    me="$(ask "$1" GET /api/me)" || return 1
    case "$me" in *'"authenticated":true'*) ;; *) return 1 ;; esac
    case "$me" in *'"role":"operator"'*) ;; *) return 1 ;; esac
    case "$me" in *'"env_scopes":[]'*) ;; *) return 1 ;; esac
}

# The token of tumult-mcp: the user demo-mcp, an operator. A token that
# tumultd knows is kept. Else admin makes the user, or finds the one of an
# earlier start, and gives it a new token; tumult-mcp then starts again to
# read it from .env.
mcp_token() {
    boot="$(value KRONIKA_BOOTSTRAP_TOKEN)"
    token="$(value TUMULT_MCP_DAEMON_TOKEN)"
    if [ -n "$token" ] && operator_token "$token"; then
        return 0
    fi
    user="$(ask "$boot" POST /api/users '{"username":"demo-mcp","role":"operator"}' \
        | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')"
    if [ -z "$user" ]; then
        user="$(ask "$boot" GET /api/users \
            | sed -n 's/.*"id":"\([^"]*\)"[^}]*"username":"demo-mcp".*/\1/p')"
    fi
    if [ -z "$user" ]; then
        echo "Krönika has no user demo-mcp for tumult-mcp, and could not make one. See: $COMPOSE logs tumultd" >&2
        exit 1
    fi
    token="$(ask "$boot" POST /api/tokens "{\"name\":\"demo-mcp\",\"user_id\":\"$user\"}" \
        | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')"
    if [ -z "$token" ]; then
        echo "Krönika made no token for tumult-mcp. See: $COMPOSE logs tumultd" >&2
        exit 1
    fi
    set_value TUMULT_MCP_DAEMON_TOKEN "$token"
    echo "Made an operator token for tumult-mcp: TUMULT_MCP_DAEMON_TOKEN in $ENV_FILE"
    $COMPOSE up -d --no-deps tumult-mcp
}

# The version of the workspace in Cargo.toml, or nothing.
tree_version() {
    [ -f Cargo.toml ] || return 0
    sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([0-9A-Za-z.+-]*\)"$/\1/p' Cargo.toml | head -1
}

# Why this tree builds the images of tumult, tumultd and tumult-mcp
# itself, or nothing when it may pull those of its release. A release
# builds its images from the commit of its tag, so only a clean tree at the
# tag of its version runs them: a tree ahead of the tag, or with local
# changes, holds other code than the images.
build_reason() {
    if [ "${TUMULT_BUILD:-0}" = 1 ]; then
        echo "TUMULT_BUILD=1 asks for it"
        return 0
    fi
    version="$(tree_version)"
    if [ -z "$version" ]; then
        echo "Cargo.toml names no version"
        return 0
    fi
    # No git, no clone or no such tag: each answer is "not the release".
    head="$(git rev-parse -q --verify 'HEAD^{commit}' 2>/dev/null)" || head=""
    tag="$(git rev-parse -q --verify "refs/tags/v$version^{commit}" 2>/dev/null)" || tag=""
    if [ -z "$tag" ] || [ "$head" != "$tag" ]; then
        echo "this tree is not the release $version (HEAD is not the tag v$version)"
        return 0
    fi
    if ! changes="$(git status --porcelain)" || [ -n "$changes" ]; then
        echo "this tree has local changes (see git status)"
    fi
}

# Pull the images of release $1, for the architecture of this machine,
# and give them the names the compose files build them under. A release
# before 3.1.1 has no image for arm64, so the pull fails on Apple silicon.
pull_release() {
    for image in tumult tumultd tumult-mcp; do
        docker pull "$REGISTRY/$image:$1" || return 1
    done
    # Compose takes KRONIKA_IMAGE of the shell first, then the one of .env.
    daemon="${KRONIKA_IMAGE:-$(value KRONIKA_IMAGE)}"
    docker tag "$REGISTRY/tumult:$1" tumult || return 1
    docker tag "$REGISTRY/tumultd:$1" "${daemon:-tumult-kronika:latest}" || return 1
    docker tag "$REGISTRY/tumult-mcp:$1" tumult-mcp:demo || return 1
}

# The services of the list $1 that build here when the images of a
# release are pulled: all but tumultd and tumult-mcp.
local_builds() {
    for service in $1; do
        case "$service" in
            tumultd|tumult-mcp) ;;
            *) printf '%s ' "$service" ;;
        esac
    done
}

# Pull the images of the release of this tree, or build them from it, and
# build the images that no release has: the demo app, its traffic, the SSH
# target, the labs and their targets, and forecastd with its profile.
build_images() {
    reason="$(build_reason)"
    version="$(tree_version)"
    if [ -z "$reason" ]; then
        echo "Pulling the images of release $version: tumult, tumultd and tumult-mcp. This tree is that release; TUMULT_BUILD=1 builds them from this tree instead."
        if pull_release "$version"; then
            echo "Building the images that no release has: the demo app, its traffic, the labs and their targets."
            services="$($COMPOSE config --services)"
            builds="$(local_builds "$services")"
            [ -z "$builds" ] || $COMPOSE build $builds
            return 0
        fi
        reason="the images of release $version could not be pulled for this machine"
    fi
    echo "Building every image of the demo stack from this tree: $reason. The first build takes a long time."
    # tumult-mcp builds FROM the full tumult image, so that one comes first.
    docker build -f docker/Dockerfile.tumult -t tumult .
    $COMPOSE build
}

if [ ! -f "$ENV_FILE" ]; then
    cp .env.example "$ENV_FILE"
fi
chmod 600 "$ENV_FILE"
set_if_empty KRONIKA_BOOTSTRAP_ADMIN_PASSWORD "$(secret)"
set_if_empty KRONIKA_BOOTSTRAP_TOKEN "kro_demo_seed_$(secret)"
set_if_empty KRONIKA_INGEST_TOKEN "kro_demo_ingest_$(secret)"
set_if_empty LAB_LEARNER_PASSWORD "$(secret)"
set_if_empty LAB_REVIEWER_PASSWORD "$(secret)"
set_if_empty TUMULT_MCP_TOKEN "$(secret)"
read_settings
set_value SIGNOZ "$SIGNOZ"
set_value COMPOSE_PROFILES "$COMPOSE_PROFILES"

stop_old_kronika

# The collector of the observability bundle publishes 14317 and 14318 too,
# and answers "404 page not found" where the UI should be. When a container
# of another project holds the port, Krönika takes 24317 and 24318, and
# .env keeps that choice for the next start.
if [ -z "${KRONIKA_HOST_HTTP_PORT:-}" ] && [ -z "$(value KRONIKA_HOST_HTTP_PORT)" ]; then
    holder="$(docker ps --filter publish=14318 --format '{{.Names}} {{.Label "com.docker.compose.project"}}' 2>/dev/null | head -1)"
    case "$holder" in
        ""|*" tumult-demo") ;;
        *)
            echo "Port 14318 is taken by the container '${holder% *}'. Krönika takes port 24318."
            set_if_empty KRONIKA_HOST_HTTP_PORT 24318
            set_if_empty KRONIKA_HOST_GRPC_PORT 24317
            ;;
    esac
fi

warn_memory

if [ "$MODE" = "--reset" ] || [ "$MODE" = "--check" ]; then
    echo "Deleting all the data of the demo stack: Krönika, SigNoz and the demo..."
    $COMPOSE --profile forecast down -v --remove-orphans
fi

build_images
echo "Starting the demo stack..."
if [ "$SIGNOZ" = 0 ]; then
    $COMPOSE up -d --scale signoz=0
else
    $COMPOSE up -d
fi

wait_for_daemon
mcp_token
[ "$MODE" != "--check" ] || exit 0

echo "Running one fault per domain once, so the dashboards and Krönika have data..."
COMPOSE_DEMO="$COMPOSE" bash scripts/demo-check.sh --mode populate
if [ "$SIGNOZ" = 1 ]; then
    echo "Importing the SigNoz dashboards..."
    bash docker/signoz/dashboards/import-dashboards.sh http://localhost:3301 \
        || echo "  (dashboards not imported: see docker/signoz/README.md, then run 'make dashboards')"
fi

fi

[ "$MODE" != "--start-only" ] || exit 0

read_settings
PORT="${KRONIKA_HOST_HTTP_PORT:-$(value KRONIKA_HOST_HTTP_PORT)}"
PORT="${PORT:-14318}"
SIGNOZ_AT="http://localhost:3301/"
[ "$SIGNOZ" = 1 ] || SIGNOZ_AT="off (SIGNOZ=0 in .env; SIGNOZ=1 make demo starts it)"
cat <<HINTS

The Tumult demo is up: the demo, Krönika, SigNoz and the learn labs, as one stack.

  Krönika, the web UI of Tumult ... http://localhost:$PORT/
  Learn labs, the tour first ...... http://localhost:8088/
  SigNoz, traces and metrics ...... $SIGNOZ_AT
  Demo app, an order service ...... http://localhost:8080/orders
  Tumult MCP (HTTP) ............... http://localhost:3100/mcp

Sign in to Krönika:
  User:      admin
  Password:  $(value KRONIKA_BOOTSTRAP_ADMIN_PASSWORD)
  The password is in $(pwd)/.env, as KRONIKA_BOOTSTRAP_ADMIN_PASSWORD.

This password is for the first sign-in only. The UI then asks for a new one
of 12 characters or more: keep it, it is not stored anywhere else.
Lost it, or "invalid credentials"? 'make demo-reset' deletes all the data of
the demo and starts again with the password above.

The demo runs eight experiments and one GameDay now, and defines three SLOs. The pages fill within
about a minute: docker logs -f tumult-kronika-seed

Try in Krönika:
  Overview, Star Map, Scores, DORA   what the evidence of the demo says
  Runs > New run                     pick 'worker-process kill', env dev: dry run, then start
  Approvals                          sign in as bob (demo-bob-permanent-pw) to approve that run
  GameDays                           launch 'Q4 Platform Resilience Programme' again
  SLOs                               three SLOs of api-worker: one met, one with its budget nearly
                                     spent, one draft that bob can activate
  Author                             pick a fault; a wizard writes the experiment file

The runs of the UI happen inside its own container. They do not touch the
Docker targets that 'tumult run examples/...' uses.

In the learn labs: take the tour first. Its first lesson runs an experiment
through tumult-mcp and links to the run in Krönika. Then open the chaos lab,
run its first lesson, and read the journal checks of the run. That run is
saved in Krönika, in the environment lab: the lesson page links to it.

Sign in as learner to see the runs of the learn labs only:
  User:      learner
  Password:  $(value LAB_LEARNER_PASSWORD)
  The password is in $(pwd)/.env, as LAB_LEARNER_PASSWORD.
  The first sign-in asks for a new one, as for admin.

Walk through every page: https://tumult.rs/guides/platform-walkthrough.html
Stop:    make demo-stop    (keeps the data)
Lab:     make lab-reset LAB=chaos   (starts one lab again, keeps Krönika)
Reset:   make demo-reset   (deletes all the data, starts again)
Delete:  make demo-down    (stops the stack and deletes all its data)

Start here: open http://localhost:8088/ and select Take the tour.
  It runs your first experiment and links to it in Krönika.
  Your first hour, step by step: https://tumult.rs/get-started/first-hour.html
HINTS
