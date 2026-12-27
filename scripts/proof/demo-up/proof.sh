#!/usr/bin/env bash
# Live proof of the one start of the demo stack (round 3.1.1, O2): make demo,
# make demo-stop and make demo-reset, as a new user runs them.
#
# It copies the committed tree of this checkout (git archive HEAD) to a new
# folder, as a clean clone has it: no .env and no demo-out. In that copy:
#   1. make demo. check.py first: .env is for its owner only and holds every
#      secret, SIGNOZ and COMPOSE_PROFILES; each address make demo printed
#      answers (Krönika, the labs shell, SigNoz, the demo app, MCP); the
#      hints say where the password of admin is; TUMULT_MCP_DAEMON_TOKEN is
#      an operator token of demo-mcp, not the bootstrap token, and
#      tumult-mcp runs with it; a run in tumult-mcp lands in Krönika, and
#      the last use of that token moves.
#   2. make demo-stop. check.py stopped: no container of the project is
#      left, and the volumes of Krönika and SigNoz stay.
#   3. make demo again. check.py kept: the run is still in Krönika, .env
#      kept the token of tumult-mcp, and a new run lands with it.
#   4. make demo-reset. check.py reset: the run is gone, the password of
#      admin is the same, tumult-mcp has a new token, the addresses answer
#      again, and a new run lands with the new token.
#   5. make demo-down, and nothing of the project is left.
#
#   bash scripts/proof/demo-up/proof.sh [run-number]
#
# Needs docker with compose v2, git, make, python3, and about 11 GB of
# memory for the limits of the stack. The ports 5433, 8080, 2222, 3100,
# 3301, 8087, 8088, 18888, 14317 and 14318 of 127.0.0.1 must be free, and no
# container of another project may have a name of the stack. A project
# tumult-demo that is there already, with containers or volumes, is left
# alone unless PROOF_REPLACE=1: then it is removed with its data first. The
# proof touches no other compose project: never tumult-chaos-lab-*, WinBoat
# or the project `docker`. It builds and tags the images of the stack
# (tumult, tumult-mcp:demo, tumult-kronika:latest and the demo images) and
# keeps them as a build cache. Evidence lands in PROOF_WORK (default: a new
# temp dir); the copy, with its .env, is removed at the end. Exit 0 on
# PASS, 1 when a check fails, 2 when a tool is missing or the host is not
# ready.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
run="${1:-1}"
[[ "$run" =~ ^[0-9]{1,6}$ ]] || { echo "run number must be an integer, got '$run'" >&2; exit 2; }
project=tumult-demo

for tool in docker git make python3; do
    command -v "$tool" >/dev/null 2>&1 || { echo "this proof needs $tool"; exit 2; }
done

# Nothing of the caller's environment may change the stack.
unset KRONIKA_BOOTSTRAP_ADMIN_PASSWORD KRONIKA_BOOTSTRAP_TOKEN KRONIKA_INGEST_TOKEN \
    KRONIKA_HOST_GRPC_PORT KRONIKA_HOST_HTTP_PORT KRONIKA_NAME_PREFIX KRONIKA_IMAGE \
    KRONIKA_ENTITY_EVENTS TUMULT_MCP_DAEMON_TOKEN TUMULTD_FORECAST_URL \
    SIGNOZ COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_FILE COMPOSE_ENV_FILES MAKEFLAGS

work="${PROOF_WORK:-$(mktemp -d)}"
mkdir -p "$work"
clone="$work/clone-run$run"
state="$work/state-run$run.json"
checklog="$work/check-run$run.log"
names=(demo-docker-proxy demo-postgres demo-postgres-standby demo-app demo-sshd demo-signoz demo-signoz-clickhouse demo-signoz-ingester demo-collector
    demo-mcp demo-control-panel demo-traffic tumult-kronika-tumultd tumult-kronika-seed
    tumult-kronika-report tumult-kronika-forecastd)

# Whether the host can take the stack: nothing of another project in its way.
ready() {
    local name port holder
    if [[ -n "$(docker ps -aq --filter "label=com.docker.compose.project=$project")$(docker volume ls -q --filter "label=com.docker.compose.project=$project")" \
        && "${PROOF_REPLACE:-0}" != 1 ]]; then
        echo "the project $project has containers or volumes; PROOF_REPLACE=1 removes them with their data"
        return 1
    fi
    for name in "${names[@]}"; do
        docker inspect "$name" >/dev/null 2>&1 || continue
        holder="$(docker inspect -f '{{index .Config.Labels "com.docker.compose.project"}}' "$name")"
        if [[ "$holder" != "$project" ]]; then
            echo "a container $name of the project '${holder:-none}' is there: this proof leaves it alone"
            return 1
        fi
    done
    for port in 5433 8080 2222 3100 3301 8087 8088 18888 14317 14318; do
        python3 - "$port" <<'PY' && continue
import socket
import sys

with socket.socket() as probe:
    # Connections of the run before may sit in TIME_WAIT on the port; they
    # do not stop Docker from publishing it, so they must not stop this probe.
    probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    try:
        probe.bind(("127.0.0.1", int(sys.argv[1])))
    except OSError:
        sys.exit(1)
PY
        holder="$(docker ps --filter "publish=$port" --format '{{.Names}}' | head -1)"
        # A container of this project that PROOF_REPLACE=1 lets go of is
        # removed before the start, so its port is free by then.
        if [[ -n "$holder" && "${PROOF_REPLACE:-0}" == 1 \
            && "$(docker inspect -f '{{index .Config.Labels "com.docker.compose.project"}}' "$holder")" == "$project" ]]; then
            continue
        fi
        echo "port 127.0.0.1:$port is taken${holder:+ by the container $holder}: this proof leaves it alone"
        return 1
    done
}

# Remove the project with its data, whatever state it is in. The demo file
# alone needs no .env; the services of Krönika go as its orphans, and their
# volumes by the label of the project.
remove() {
    local volumes
    # The demo file needs the token of tumult-mcp to load; down uses none.
    docker compose -p "$project" -f "$repo/docker/docker-compose.demo.yml" \
        --profile forecast down -v --remove-orphans >/dev/null 2>&1 || true
    volumes="$(docker volume ls -q --filter "label=com.docker.compose.project=$project")"
    if [[ -n "$volumes" ]]; then
        # shellcheck disable=SC2086 # one volume name per word
        docker volume rm $volumes >/dev/null || echo "could not remove the volumes: $volumes"
    fi
}

# The logs of the containers of the stack, once.
save_logs() {
    [[ -f "$clone/.env" && ! -f "$work/compose-run$run.log" ]] || return 0
    docker compose --env-file "$clone/.env" -p "$project" \
        -f "$clone/docker/docker-compose.demo.yml" -f "$clone/docker/docker-compose.kronika.yml" \
        -f "$clone/docker/docker-compose.labs.yml" logs --no-color >"$work/compose-run$run.log" 2>&1 || true
}

finish() {
    local status=$?
    save_logs
    remove
    rm -rf "$clone"
    # On a terminal, the hints of make demo show the password of admin. The stack is gone,
    # but the logs are evidence that may be shared.
    for log in "$work"/*-run"$run".log; do
        [[ -f "$log" ]] || continue
        sed -i.bak 's/^\(  Password:  \).*/\1(removed)/' "$log" && rm -f "$log.bak"
    done
    exit "$status"
}

# make TARGET in the copy, its output in a log of the run.
step() {
    local label=$1 target=$2
    echo "make $target ($label)" | tee -a "$checklog"
    if ! (cd "$clone" && make "$target") >"$work/$label-run$run.log" 2>&1; then
        echo "FAIL make $target ended with an error; see $work/$label-run$run.log" | tee -a "$checklog"
        return 1
    fi
}

check() {
    local phase=$1 label=$2
    python3 -B "$here/check.py" "$phase" --clone "$clone" --state "$state" \
        ${label:+--log "$work/$label-run$run.log"} | tee -a "$checklog"
    return "${PIPESTATUS[0]}"
}

echo "run $run: project $project; evidence in $work"
: >"$checklog"
ready || exit 2
trap finish EXIT
# A clean start: what PROOF_REPLACE=1 let go of goes now, with its data.
remove

mkdir -p "$clone"
git -C "$repo" archive --format=tar HEAD | tar -x -C "$clone"
echo "a clean copy of $(git -C "$repo" rev-parse --short HEAD) in $clone (the first build takes a long time)"

status=0
step first demo || exit 1
check first first || status=1
step stop demo-stop || exit 1
check stopped "" || status=1
step again demo || exit 1
check kept again || status=1
step reset demo-reset || exit 1
check reset reset || status=1
save_logs
step down demo-down || exit 1

left="$(docker ps -aq --filter "label=com.docker.compose.project=$project")"
left+="$(docker volume ls -q --filter "label=com.docker.compose.project=$project")"
left+="$(docker network ls -q --filter "label=com.docker.compose.project=$project")"
if [[ -n "$left" ]]; then
    echo "FAIL make demo-down left something of the project $project" | tee -a "$checklog"
    status=1
else
    echo "ok   make demo-down left no container, volume or network of the project" | tee -a "$checklog"
fi
exit "$status"
