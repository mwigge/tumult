#!/usr/bin/env bash
# Live proof of the chaos lab, both ways it runs (round 3.1.1, F4). One test
# suite, chaos-lab/tests/browser_live.py, runs in both.
#
#   bash scripts/proof/chaos-lab/proof.sh standalone [run-number]
#   bash scripts/proof/chaos-lab/proof.sh stack [run-number]
#
# It copies the committed tree of this checkout (git archive HEAD) to a new
# folder, as a clean clone has it, and in that copy:
#
# standalone: the lab of chaos-lab/docker-compose.yml, as its own compose
#   project r311-chaos-lab-run<N> on 127.0.0.1:PROOF_PORT (default 8095),
#   never the project tumult-chaos-lab of a learner. compose.proof.yml gives
#   its images names of their own, so the build never tags the image
#   tumult-chaos-lab:1.0.0 of that project.
#   1. docker compose up --build --wait. check.py standalone: the lab has the
#      pinned Tumult release, publishes 127.0.0.1 only, mounts no Docker
#      socket, and lists its four lessons, each not started.
#   2. browser_live.py as a learner: predict, run the first lesson to its end
#      (journal deviated, prediction judged right, every check passed, the
#      lesson done), then stop a run of the fourth lesson (tried), reload.
#   3. restart_live.py: kill the lab during a fault; the teaching API ends
#      the fault by itself; the lab comes back and marks the run interrupted.
#      check.py restarted: the progress and the judged prediction are kept.
#   4. docker compose down -v, and nothing of the project is left.
#
# stack: the chaos lab at /chaos/ of the one demo stack (project tumult-demo).
#   1. make demo in the copy.
#   2. browser_live.py at http://127.0.0.1:8088/chaos/: the same checks, and
#      the run is saved in Krönika.
#   3. check.py stack: the lab runs the Tumult of this tree, the lesson is
#      done, the prediction judged right, the run saved in Krönika.
#   4. make demo-down, and nothing of the project is left.
#   The ports 5433, 8080, 2222, 3100, 3301, 8087, 8088, 18888, 14317 and
#   14318 of 127.0.0.1 must be free. A project tumult-demo that is there
#   already is left alone unless PROOF_REPLACE=1: then it is removed with its
#   data first.
#
# LAB_BROWSER_PYTHON is a Python with playwright and a Playwright Chromium,
# such as the venv of chaos-lab/requirements-dev.txt. Needs docker with
# compose v2 and buildx, git, make and python3. The proof touches no other
# compose project: never tumult-chaos-lab-*, WinBoat or the project `docker`.
# It keeps the images it builds as a build cache. Evidence lands in
# PROOF_WORK (default: a new temp dir); the copy is removed at the end. Exit
# 0 on PASS, 1 when a check fails, 2 when a tool is missing or the host is
# not ready.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
mode="${1:-}"
run="${2:-1}"
[[ "$mode" == standalone || "$mode" == stack ]] \
    || { echo "usage: proof.sh standalone|stack [run-number]" >&2; exit 2; }
[[ "$run" =~ ^[0-9]{1,6}$ ]] || { echo "run number must be an integer, got '$run'" >&2; exit 2; }
browser_python="${LAB_BROWSER_PYTHON:-python3}"
port="${PROOF_PORT:-8095}"
[[ "$port" =~ ^[0-9]{4,5}$ && "$port" != 8089 ]] \
    || { echo "PROOF_PORT must be a free port other than 8089, got '$port'" >&2; exit 2; }

for tool in docker git make python3 "$browser_python"; do
    command -v "$tool" >/dev/null 2>&1 || { echo "this proof needs $tool"; exit 2; }
done
"$browser_python" -c "import playwright.sync_api, httpx" 2>/dev/null \
    || { echo "LAB_BROWSER_PYTHON ($browser_python) needs playwright and httpx"; exit 2; }

# Nothing of the caller's environment may change the lab or the stack.
unset KRONIKA_BOOTSTRAP_ADMIN_PASSWORD KRONIKA_BOOTSTRAP_TOKEN KRONIKA_INGEST_TOKEN \
    KRONIKA_HOST_GRPC_PORT KRONIKA_HOST_HTTP_PORT KRONIKA_NAME_PREFIX KRONIKA_IMAGE \
    KRONIKA_ENTITY_EVENTS TUMULT_MCP_DAEMON_TOKEN TUMULTD_FORECAST_URL \
    LAB_LEARNER_PASSWORD LAB_REVIEWER_PASSWORD DEMO_SECOND_ADMIN_PASSWORD LAB_PORT \
    SIGNOZ COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_FILE COMPOSE_ENV_FILES MAKEFLAGS \
    LAB_URL OLLAMA_BASE_URL

work="${PROOF_WORK:-$(mktemp -d)}"
mkdir -p "$work"
clone="$work/clone-$mode-run$run"
checklog="$work/check-$mode-run$run.log"
if [[ "$mode" == standalone ]]; then
    project="r311-chaos-lab-run$run"
    url="http://127.0.0.1:$port"
    ports=("$port")
else
    project=tumult-demo
    url="http://127.0.0.1:$(python3 "$repo/scripts/proof/ports.py" LABS_PORT)/chaos/"
    ports=(5433 8080 2222 3100 3301 8087 8088 18888 14317 14318)
fi

free() {
    python3 - "$1" <<'PY'
import socket
import sys

with socket.socket() as probe:
    # A connection of the run before may sit in TIME_WAIT on the port.
    probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    try:
        probe.bind(("127.0.0.1", int(sys.argv[1])))
    except OSError:
        sys.exit(1)
PY
}

# Whether the host can take the lab: no project of the name, free ports.
ready() {
    local port
    if [[ -n "$(docker ps -aq --filter "label=com.docker.compose.project=$project")$(docker volume ls -q --filter "label=com.docker.compose.project=$project")" ]]; then
        if [[ "$mode" == standalone || "${PROOF_REPLACE:-0}" != 1 ]]; then
            echo "the project $project has containers or volumes: this proof leaves it alone"
            return 1
        fi
        remove
    fi
    for port in "${ports[@]}"; do
        free "$port" && continue
        echo "port 127.0.0.1:$port is taken: this proof leaves it alone"
        return 1
    done
}

# The environment of every compose call of the standalone lab: the project,
# the port, and the image names of the proof (compose.proof.yml).
lab_env() {
    env COMPOSE_PROJECT_NAME="$project" LAB_PORT="$port" PROOF_IMAGE="$project" \
        COMPOSE_FILE="docker-compose.yml:$clone/scripts/proof/chaos-lab/compose.proof.yml" \
        "$@"
}

lab_compose() {
    (cd "$clone/chaos-lab" && lab_env docker compose -p "$project" "$@")
}

# Remove the project with its data, whatever state it is in.
remove() {
    local volumes
    if [[ "$mode" == standalone ]]; then
        [[ -d "$clone/chaos-lab" ]] && lab_compose down -v --remove-orphans >/dev/null 2>&1 || true
    else
        # The demo file needs the token of tumult-mcp to load; down uses none.
        docker compose -p "$project" -f "$repo/docker/docker-compose.demo.yml" \
            --profile forecast down -v --remove-orphans >/dev/null 2>&1 || true
    fi
    volumes="$(docker volume ls -q --filter "label=com.docker.compose.project=$project")"
    if [[ -n "$volumes" ]]; then
        # shellcheck disable=SC2086 # one volume name per word
        docker volume rm $volumes >/dev/null || echo "could not remove the volumes: $volumes"
    fi
}

finish() {
    local status=$?
    if [[ -d "$clone" && ! -f "$work/compose-$mode-run$run.log" ]]; then
        if [[ "$mode" == standalone ]]; then
            lab_compose logs --no-color >"$work/compose-$mode-run$run.log" 2>&1 || true
        else
            (cd "$clone" && docker compose --env-file .env -p "$project" \
                -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml \
                -f docker/docker-compose.labs.yml logs --no-color) \
                >"$work/compose-$mode-run$run.log" 2>&1 || true
        fi
    fi
    remove
    rm -rf "$clone"
    for log in "$work"/*-"$mode"-run"$run".log; do
        [[ -f "$log" ]] || continue
        # On a terminal, the hints of make demo show the password of admin.
        sed -i.bak 's/^\(  Password:  \).*/\1(removed)/' "$log" && rm -f "$log.bak"
    done
    exit "$status"
}

say() { echo "$1" | tee -a "$checklog"; }

# A step of the proof, its output in a log of the run.
step() {
    local label=$1
    shift
    say "$label"
    if ! "$@" >"$work/$label-$mode-run$run.log" 2>&1; then
        say "FAIL $label; see $work/$label-$mode-run$run.log"
        return 1
    fi
}

check() {
    python3 -B "$here/check.py" "$@" --url "$url" --clone "$clone" --project "$project" \
        | tee -a "$checklog"
    return "${PIPESTATUS[0]}"
}

browser() {
    (cd "$clone/chaos-lab" && LAB_URL="$url" "$browser_python" -B tests/browser_live.py)
}

restart() {
    (cd "$clone/chaos-lab" && lab_env LAB_URL="$url" "$browser_python" -B tests/restart_live.py)
}

left() {
    local found
    found="$(docker ps -aq --filter "label=com.docker.compose.project=$project")"
    found+="$(docker volume ls -q --filter "label=com.docker.compose.project=$project")"
    found+="$(docker network ls -q --filter "label=com.docker.compose.project=$project")"
    if [[ -n "$found" ]]; then
        say "FAIL the project $project left a container, volume or network"
        return 1
    fi
    say "ok   nothing of the project $project is left"
}

echo "run $run of the $mode proof: project $project, $url; evidence in $work"
: >"$checklog"
ready || exit 2
trap finish EXIT
mkdir -p "$clone"
git -C "$repo" archive --format=tar HEAD | tar -x -C "$clone"
say "a clean copy of $(git -C "$repo" rev-parse --short HEAD) in $clone"

status=0
if [[ "$mode" == standalone ]]; then
    step up lab_compose up -d --build --wait --wait-timeout 300 || exit 1
    check standalone || status=1
    step browser browser || status=1
    step restart restart || status=1
    check restarted || status=1
    cp -r "$clone/chaos-lab/test-results" "$work/test-results-$mode-run$run" 2>/dev/null || true
    step down lab_compose down -v || exit 1
else
    step demo make -C "$clone" demo || exit 1
    step browser browser || status=1
    check stack || status=1
    cp -r "$clone/chaos-lab/test-results" "$work/test-results-$mode-run$run" 2>/dev/null || true
    step down make -C "$clone" demo-down || exit 1
fi
left || status=1
if [[ "$status" == 0 ]]; then
    say "PASS"
fi
exit "$status"
