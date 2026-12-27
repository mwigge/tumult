#!/usr/bin/env bash
# Live proof of the labs shell of the one demo stack (round 3.1.1, O4).
#
# It copies the committed tree of this checkout (git archive HEAD) to a new
# folder, as a clean clone has it: no .env. In that copy:
#   1. make demo. check.py shell: labs and chaos-target are healthy and
#      chaos-setup ended with 0; labs publishes 127.0.0.1:8088 only and
#      chaos-target no port; no lab container has the Docker socket; the
#      labs image has the tumult of this tree, its plugins, oha 1.16.0 and
#      psql of PostgreSQL 16 first on the PATH; the home page and /api/labs
#      answer, /chaos moves to /chaos/, and the chaos lab has its engine and
#      chaos-target ready; through the shell, the chaos lab runs the latency
#      lesson against chaos-target, one run at a time, and every journal
#      check of the run passes.
#   2. browser.py, as a learner: the home page of the shell, the chaos lab at
#      /chaos/, the first lesson run to its end with each journal check
#      shown as passed, the downloads, and a second run stopped. It takes the
#      pictures the how-to names (labs-home.png and the others) into the
#      evidence folder. The suite of the chaos lab itself,
#      chaos-lab/tests/browser_live.py, runs at /chaos/ in
#      scripts/proof/chaos-lab/proof.sh stack.
#   3. make demo-check in the same copy: it deletes the data of the stack,
#      starts it again and checks it. check.py after: the shell answers.
#   4. make demo-down, and nothing of the project is left.
#
#   LAB_BROWSER_PYTHON=/path/to/python bash scripts/proof/labs-shell/proof.sh [run-number]
#
# LAB_BROWSER_PYTHON is a Python with playwright and a Playwright Chromium,
# such as the venv of chaos-lab/requirements-dev.txt; it runs step 2.
# Needs docker with compose v2, git, make, python3, and the memory of the
# limits of the stack (README, "What the install starts"). The ports 5433,
# 8080, 2222, 3100, 3301, 8087, 8088, 18888, 14317 and 14318 of 127.0.0.1
# must be free, and no container of another project may have a name of the
# stack. A project tumult-demo that is there already, with containers or
# volumes, is left alone unless PROOF_REPLACE=1: then it is removed with its
# data first. The proof touches no other compose project: never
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
browser_python="${LAB_BROWSER_PYTHON:-python3}"

for tool in docker git make python3 "$browser_python"; do
    command -v "$tool" >/dev/null 2>&1 || { echo "this proof needs $tool"; exit 2; }
done
"$browser_python" -c "import playwright.sync_api" 2>/dev/null \
    || { echo "LAB_BROWSER_PYTHON ($browser_python) needs playwright"; exit 2; }

# Nothing of the caller's environment may change the stack.
unset KRONIKA_BOOTSTRAP_ADMIN_PASSWORD KRONIKA_BOOTSTRAP_TOKEN KRONIKA_INGEST_TOKEN \
    KRONIKA_HOST_GRPC_PORT KRONIKA_HOST_HTTP_PORT KRONIKA_NAME_PREFIX KRONIKA_IMAGE \
    KRONIKA_ENTITY_EVENTS TUMULT_MCP_DAEMON_TOKEN TUMULTD_FORECAST_URL \
    SIGNOZ COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_FILE COMPOSE_ENV_FILES MAKEFLAGS \
    LAB_URL OLLAMA_BASE_URL

work="${PROOF_WORK:-$(mktemp -d)}"
mkdir -p "$work"
clone="$work/clone-run$run"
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
    python3 -B "$here/check.py" "$1" --clone "$clone" | tee -a "$checklog"
    return "${PIPESTATUS[0]}"
}

browser() {
    echo "a learner in the browser: http://127.0.0.1:$(python3 "$repo/scripts/proof/ports.py" LABS_PORT)/ and the chaos lab" | tee -a "$checklog"
    if "$browser_python" -B "$here/browser.py" "$work/browser-run$run" \
        >"$work/browser-run$run.log" 2>&1; then
        echo "ok   the chaos lab runs a lesson in the browser and shows its journal checks" | tee -a "$checklog"
        return 0
    fi
    echo "FAIL the browser part; see $work/browser-run$run.log" | tee -a "$checklog"
    return 1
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
check shell || status=1
browser || status=1
step check demo-check || status=1
check after || status=1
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
