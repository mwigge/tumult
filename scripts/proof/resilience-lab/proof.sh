#!/usr/bin/env bash
# Live proof of the resilience lab in the one demo stack (round 3.1.1, R4).
#
# It copies the committed tree of this checkout (git archive HEAD) to a new
# folder, as a clean clone has it: no .env. In that copy:
#   1. make demo. browser.py, as a learner in Chromium: the home page of the
#      shell, the resilience lab at /resilience/ with its targets ready, a
#      prediction, the run of Payday failover, the shop calling the orders
#      app while it runs, the failed checkouts of each window, what the
#      outage cost the SLO, the promises and the checks, the links to
#      Krönika, the shop and the pair put back; and the page at 390 px. The
#      pictures of the how-to go to the evidence folder.
#   2. check.py lesson: the shop, the pair and the orders app are healthy;
#      the shell lists the lab at /resilience/ with Tumult and its targets
#      ready and a Reset of four calls; the lesson runs through the shell
#      with a prediction; the shop calls the orders app during the run;
#      every check passes and the journal says completed; the RTO (1 to
#      30 s), the RPO (0 to 5 s) and back-to-normal are judged met; the
#      windows show the outage, with failed checkouts only in the windows
#      that saw it; the outage cost under 1 % of the budget and does not
#      cross the duration threshold, and the words of the readout match its
#      numbers; the lab reset the pair and switched the shop before and
#      after the run (eight calls, in order); the prediction is judged
#      right; after the run the shop works alone and the pair is a primary
#      and a streaming standby; Krönika holds the run in the environment lab
#      with its SLO budget, the DR page of the shop lists it as met, and the
#      DORA view of Tumult Learning Lab cites it while that of Demo Firm
#      does not.
#   3. check.py other-labs: the first lesson of the performance lab passes
#      on the shop alone, and the first lesson of the DR lab passes on the
#      pair the resilience run put back.
#   4. check.py reset: the shop switched to call the orders app, the primary
#      crashed and the standby promoted, all by hand; then Reset the lab
#      through the shell puts the shop alone and the pair back.
#   5. check.py stop: the lesson is stopped in the outage; the shop works
#      alone and the pair is back within 90 s, and the lesson runs and
#      passes once more.
#   6. make lab-reset LAB=resilience: the shop, the pair and the orders app
#      start from new, come up healthy, and Krönika keeps the runs
#      (check.py after-reset).
#   7. make demo-down, and nothing of the project is left.
#
#   bash scripts/proof/resilience-lab/proof.sh [run-number]
#
# The checks take about 12 minutes; the first build of the stack takes much
# longer. Needs docker with compose v2, git, make, python3, and the memory
# of the limits of the stack (README, "What the install starts").
# LAB_BROWSER_PYTHON is a Python with playwright and a Playwright Chromium,
# python3 by default; PLAYWRIGHT_CHROMIUM_EXECUTABLE may name the browser.
# RESILIENCE_STOP_AFTER_S is how long the stop check lets the run go (20 by
# default: the primary is down then). The ports 5433, 8080, 2222, 3100,
# 3301, 8088, 18888, 14317 and 14318 of 127.0.0.1 must be free, and no
# container of another project may have a name of the stack. A project
# tumult-demo that is there already, with containers or volumes, is left
# alone unless PROOF_REPLACE=1: then it is removed with its data first. The
# proof touches no other compose project: never tumult-chaos-lab-*, WinBoat
# or the project `docker`. It keeps the images it builds as a build cache.
# Evidence lands in PROOF_WORK (default: a new temp dir); the copy, with
# its .env, is removed at the end. Exit 0 on PASS, 1 when a check fails, 2
# when a tool is missing or the host is not ready.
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
    KRONIKA_ENTITY_EVENTS TUMULT_MCP_DAEMON_TOKEN TUMULT_MCP_TOKEN TUMULTD_FORECAST_URL \
    LAB_LEARNER_PASSWORD LAB_REVIEWER_PASSWORD \
    SIGNOZ COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_FILE COMPOSE_ENV_FILES MAKEFLAGS \
    LAB_URL OLLAMA_BASE_URL LAB_RESET_WAIT

work="${PROOF_WORK:-$(mktemp -d)}"
mkdir -p "$work"
clone="$work/clone-run$run"
checklog="$work/check-run$run.log"
names=(demo-postgres demo-postgres-standby demo-app demo-sshd demo-signoz demo-collector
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
    # The hints of make demo print the passwords of admin and of learner.
    # The stack is gone, but the logs are evidence that may be shared.
    for log in "$work"/*-run"$run".log; do
        [[ -f "$log" ]] || continue
        sed -i.bak 's/^\(  Password:  \).*/\1(removed)/' "$log" && rm -f "$log.bak"
    done
    exit "$status"
}

# make TARGET in the copy, its output in a log of the run.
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
    python3 -B "$here/check.py" "$1" --clone "$clone" | tee -a "$checklog"
    return "${PIPESTATUS[0]}"
}

browser() {
    echo "a learner in the browser: http://127.0.0.1:8088/ and the resilience lab" | tee -a "$checklog"
    if "$browser_python" -B "$here/browser.py" "$work/browser-run$run" \
        >"$work/browser-run$run.log" 2>&1; then
        echo "ok   the resilience lab runs Payday failover in the browser" | tee -a "$checklog"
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
browser || status=1
check lesson || status=1
check other-labs || status=1
check reset || status=1
check stop || status=1
step lab-reset lab-reset LAB=resilience || status=1
check after-reset || status=1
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
