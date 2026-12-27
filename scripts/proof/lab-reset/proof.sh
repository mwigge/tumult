#!/usr/bin/env bash
# Live proof of the resets of the learn labs and of make lab-check (round
# 3.1.1, O6).
#
# It copies the committed tree of this checkout (git archive HEAD) to a new
# folder, as a clean clone has it: no .env. In that copy:
#   1. make demo. check.py soft: a latency fault on chaos-target goes away
#      with Reset the lab of the chaos page; the tour page names the hard
#      reset; no reset runs while a chaos lesson runs.
#   2. make lab-reset LAB=chaos, then LAB=tour. check.py hard: each service
#      of the lab is a new container and up; tumultd, labs, tumult-mcp and
#      lab-setup keep their containers; Krönika keeps every run; the chaos
#      lab reaches its new target. make lab-reset LAB=nope names the labs.
#   3. make lab-check in the same copy: it deletes the data of the stack,
#      starts it again, runs the lessons of each lab, resets each lab and
#      checks that the lab runs stay apart from Demo Firm. check.py
#      lab-check reads its log: no FAIL line, and ALL CHECKS PASSED.
#   4. make demo-down, and nothing of the project is left.
#
#   bash scripts/proof/lab-reset/proof.sh [run-number]
#
# Needs docker with compose v2, git, make, python3, and the memory of the
# limits of the stack (README, "What the install starts"). The ports 5433,
# 8080, 2222, 3100, 3301, 8088, 18888, 14317 and 14318 of 127.0.0.1 must be
# free, and no container of another project may have a name of the stack.
# A project tumult-demo that is there already, with containers or volumes,
# is left alone unless PROOF_REPLACE=1: then it is removed with its data
# first. The proof touches no other compose project: never
# tumult-chaos-lab-*, WinBoat or the project `docker`. It keeps the images
# it builds as a build cache. Evidence lands in PROOF_WORK (default: a new
# temp dir); the copy, with its .env, is removed at the end. Exit 0 on PASS,
# 1 when a check fails, 2 when a tool is missing or the host is not ready.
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
    LAB_LEARNER_PASSWORD LAB_REVIEWER_PASSWORD DEMO_SECOND_ADMIN_PASSWORD LAB_RESET_WAIT LAB_CHECK_WAIT LAB_CHECK_POLL \
    LAB_CHECK_SETTLE \
    SIGNOZ COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_FILE COMPOSE_ENV_FILES MAKEFLAGS \
    LAB_URL OLLAMA_BASE_URL

work="${PROOF_WORK:-$(mktemp -d)}"
mkdir -p "$work"
clone="$work/clone-run$run"
checklog="$work/check-run$run.log"
ids="$work/ids-run$run.json"
names=(demo-docker-proxy demo-postgres demo-postgres-standby demo-app demo-sshd demo-signoz demo-signoz-clickhouse demo-signoz-ingester demo-collector
    demo-mcp demo-traffic tumult-kronika-tumultd tumult-kronika-seed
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
    for port in 5433 8080 2222 3100 3301 8088 18888 14317 14318; do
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
        if [[ -n "$holder" && "${PROOF_REPLACE:-0}" == 1 \
            && "$(docker inspect -f '{{index .Config.Labels "com.docker.compose.project"}}' "$holder")" == "$project" ]]; then
            continue
        fi
        echo "port 127.0.0.1:$port is taken${holder:+ by the container $holder}: this proof leaves it alone"
        return 1
    done
}

# Remove the project with its data, whatever state it is in. The demo file
# alone needs no .env; the services of Krönika and of the labs go as its
# orphans, and their volumes by the label of the project.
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
    # On a terminal, the hints of make demo show the passwords of admin and of learner.
    # The stack is gone, but the logs are evidence that may be shared.
    for log in "$work"/*-run"$run".log; do
        [[ -f "$log" ]] || continue
        sed -i.bak 's/^\(  Password:  \).*/\1(removed)/' "$log" && rm -f "$log.bak"
    done
    exit "$status"
}

# make TARGET [ARGS...] in the copy, its output in a log of the run.
step() {
    local label=$1
    shift
    echo "make $* ($label)" | tee -a "$checklog"
    if ! (cd "$clone" && make "$@") >"$work/$label-run$run.log" 2>&1; then
        echo "FAIL make $* ended with an error; see $work/$label-run$run.log" | tee -a "$checklog"
        return 1
    fi
}

check() {
    python3 -B "$here/check.py" "$@" --clone "$clone" | tee -a "$checklog"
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
step demo demo || exit 1
check soft || status=1
for lab in chaos tour; do
    check ids --out "$ids" || status=1
    step "reset-$lab" lab-reset "LAB=$lab" || status=1
    check hard "$lab" --before "$ids" || status=1
done
check unknown || status=1
step lab-check lab-check || status=1
check lab-check --log "$work/lab-check-run$run.log" || status=1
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
if [[ "$status" == 0 ]]; then
    echo "PASS" | tee -a "$checklog"
fi
exit "$status"
