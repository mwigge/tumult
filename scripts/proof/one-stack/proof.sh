#!/usr/bin/env bash
# Live proof of the one stack of the demo, SigNoz and Krönika (round 3.1.1,
# O1).
#
# It builds the images and starts the compose project tumult-demo from
# docker/docker-compose.demo.yml, docker/docker-compose.kronika.yml and
# docker/docker-compose.labs.yml on a
# clean state, with throwaway values in an env file of its own: never the
# .env of the checkout. check.py then checks that:
#   - every service with a health check is healthy, SigNoz too, every other
#     one runs, and the seed and the report of Krönika end with 0;
#   - every published port of the project is on 127.0.0.1, and the collector
#     publishes 18888 only, tumultd 14317 and 14318, SigNoz 3301;
#   - Krönika answers on 127.0.0.1:14318, and so does its web UI;
#   - with an empty TUMULT_MCP_DAEMON_TOKEN no token of admin stands in:
#     tumultd refuses the journal of a run of the CLI in tumult-mcp;
#   - a span sent to the collector inside the network reaches tumultd, and
#     SigNoz: the SigNoz UI answers, the collector runs with tumultd.yaml and
#     signoz-1.yaml and never restarted, its exporters to SigNoz sent spans
#     with no failure, and the ClickHouse of SigNoz holds the trace;
#   - with a wrong TUMULT_MCP_DAEMON_TOKEN, tumultd refuses the journal of a
#     run; with the token of a new operator user, the run lands;
#   - SIGNOZ=0: the stack starts again from nothing without the services of SigNoz,
#     as `SIGNOZ=0 make demo` starts it; no SigNoz container, the collector
#     runs with signoz-0.yaml, a trace still reaches tumultd and a run lands.
# Then it removes the project with its volumes (down -v, every profile) and
# checks that nothing of the project is left.
#
#   bash scripts/proof/one-stack/proof.sh [run-number]
#
# Needs docker with compose v2, python3, and about 11 GB of memory for the
# limits of the stack. The ports 5433, 8080, 2222, 3100, 3301, 8087, 8088, 18888,
# 14317 and 14318 of 127.0.0.1 must be free, and no
# container of another project may have a name of the stack (an old
# tumult-kronika project of `make ui` has the names of Krönika: stop it
# first). A project tumult-demo that is there already, with containers or
# volumes, is left alone unless PROOF_REPLACE=1: then it is removed with its
# data first. The proof touches no other compose project: never
# tumult-chaos-lab-*, WinBoat or the project `docker`. It builds and tags the
# images of the stack (tumult, tumult-mcp:demo, tumult-kronika:latest and
# the demo images) and keeps them as a build cache; the report service
# writes its HTML reports into demo-out/ of the checkout, which git ignores.
# Evidence lands in PROOF_WORK (default: a new temp dir). Exit 0 on PASS, 1
# when a check fails, 2 when a tool is missing, the host is not ready or the
# stack does not start.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
run="${1:-1}"
[[ "$run" =~ ^[0-9]{1,6}$ ]] || { echo "run number must be an integer, got '$run'" >&2; exit 2; }
project=tumult-demo

for tool in docker python3; do
    command -v "$tool" >/dev/null 2>&1 || { echo "this proof needs $tool"; exit 2; }
done

# Nothing of the caller's environment may change the stack.
unset KRONIKA_BOOTSTRAP_ADMIN_PASSWORD KRONIKA_BOOTSTRAP_TOKEN KRONIKA_INGEST_TOKEN \
    KRONIKA_HOST_GRPC_PORT KRONIKA_HOST_HTTP_PORT KRONIKA_NAME_PREFIX KRONIKA_IMAGE \
    KRONIKA_ENTITY_EVENTS TUMULT_MCP_DAEMON_TOKEN TUMULTD_FORECAST_URL \
    SIGNOZ COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_FILE COMPOSE_ENV_FILES

work="${PROOF_WORK:-$(mktemp -d)}"
mkdir -p "$work"
envfile="$work/stack-run$run.env"
secret() { python3 -c 'import secrets; print(secrets.token_hex(16))'; }
(
    umask 077
    {
        echo "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD=$(secret)"
        echo "KRONIKA_BOOTSTRAP_TOKEN=kro_proof_$(secret)"
        echo "KRONIKA_INGEST_TOKEN=kro_proof_ingest_$(secret)"
        echo "TUMULT_MCP_DAEMON_TOKEN="
    } >"$envfile"
)
compose=(docker compose --env-file "$envfile" -p "$project"
    -f "$repo/docker/docker-compose.demo.yml" -f "$repo/docker/docker-compose.kronika.yml"
    -f "$repo/docker/docker-compose.labs.yml")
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
    if docker network inspect tumult-demo >/dev/null 2>&1; then
        holder="$(docker network inspect -f '{{index .Labels "com.docker.compose.project"}}' tumult-demo)"
        if [[ "$holder" != "$project" ]]; then
            echo "the network tumult-demo of the project '${holder:-none}' is there: this proof leaves it alone"
            return 1
        fi
    fi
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

down() {
    "${compose[@]}" --profile forecast down -v --remove-orphans >/dev/null 2>&1 || true
}

finish() {
    local status=$?
    "${compose[@]}" ps -a >"$work/ps-run$run.txt" 2>&1 || true
    "${compose[@]}" logs --no-color >"$work/compose-run$run.log" 2>&1 || true
    down
    rm -f "$envfile"
    exit "$status"
}

echo "run $run: project $project; evidence in $work"
ready || exit 2
# A clean start: what PROOF_REPLACE=1 let go of goes now, with its data.
down
trap finish EXIT

echo "building the images (the first build takes a long time)"
if ! docker build -f "$repo/docker/Dockerfile.tumult" -t tumult "$repo" >"$work/build-run$run.log" 2>&1 \
    || ! "${compose[@]}" build >>"$work/build-run$run.log" 2>&1; then
    echo "the images did not build; see $work/build-run$run.log"
    exit 2
fi
# The group of the Docker socket, as make demo writes it: docker-proxy joins it.
gid="$(docker run --rm --entrypoint stat -v /var/run/docker.sock:/var/run/docker.sock \
    tumult-mcp:demo -c %g /var/run/docker.sock)"
echo "DOCKER_SOCKET_GID=$gid" >>"$envfile"
echo "starting the stack (it waits for the seed of Krönika)"
if ! "${compose[@]}" up -d >"$work/up-run$run.log" 2>&1; then
    echo "the stack did not start; see $work/up-run$run.log"
    exit 2
fi

set +e
python3 -B "$here/check.py" --env-file "$envfile" | tee "$work/check-run$run.log"
status="${PIPESTATUS[0]}"
set -e

"${compose[@]}" ps -a >"$work/ps-run$run.txt" 2>&1 || true
"${compose[@]}" logs --no-color >"$work/compose-run$run.log" 2>&1 || true
down
trap - EXIT
rm -f "$envfile"
left="$(docker ps -aq --filter "label=com.docker.compose.project=$project")"
left+="$(docker volume ls -q --filter "label=com.docker.compose.project=$project")"
left+="$(docker network ls -q --filter "label=com.docker.compose.project=$project")"
if [[ -n "$left" ]]; then
    echo "FAIL down -v left something of the project $project" | tee -a "$work/check-run$run.log"
    status=1
else
    echo "ok   down -v left no container, volume or network of the project" | tee -a "$work/check-run$run.log"
fi
exit "$status"
