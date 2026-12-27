#!/usr/bin/env bash
# Live proof of the performance lab in the one demo stack (round 3.1.1, P4,
# P5, P7 and G1).
#
# It copies the committed tree of this checkout (git archive HEAD) to a new
# folder, as a clean clone has it: no .env. In that copy:
#   1. make demo. browser.py first, as a learner in Chromium: the home page
#      of the shell, the performance lab at /perf/ with the first lesson
#      open and the others locked, a prediction, the run of the first
#      lesson, its numbers, windows, promises and checks, the next lesson,
#      and the page at 390 px; the pictures of the how-tos go to the
#      evidence folder.
#      check.py lessons: the shop is healthy and publishes no
#      port; the labs shell lists the performance lab and serves it at
#      /perf/ with Tumult and the shop ready. Then the seven lessons run in
#      their order through the shell, each with a prediction: baseline,
#      tail, soak, saturation, fault, regression and slo. Each lesson is
#      open before its run and done after it; the run holds the prediction
#      from its start; the shop answers on build 1.0.0 as soon as the run
#      ends, so the next lesson finds it; every check of the lesson passes;
#      the journal has the status the lesson expects; the verdict says what
#      tumult slo check found against the SLO of the shop (nothing to judge
#      for the six lessons with no probe that buys, missed for the SLO
#      lesson); the prediction is judged; the run says
#      "Saved in Krönika" with a link, and Krönika holds it in the
#      environment lab with a title "lab perf <lesson>". The numbers of each
#      load go to the log. After the lessons the shop runs build 1.0.0 with
#      no fault. The regression lesson: tumult perf in the lab says
#      regressed and exits 3, with build 1.0.0 and build 1.1.0 side by side
#      and the verdict in words; Krönika says regressed for the same pair on
#      the runs of the lessons, and inconclusive with its defaults (fewer
#      than 3 runs of each build). Krönika lists the shop in the environment
#      lab on its Performance page; the DORA view of Tumult Learning Lab
#      cites each run and that of Demo Firm does not. Krönika lists the SLO
#      of each lab target as active in the environment lab for its function
#      of Tumult Learning Lab, saved by admin and activated by reviewer,
#      learner sees those three and no other, the
#      run of the SLO lesson holds what it cost the SLO, and Demo Firm cites
#      no SLO of the labs. The last lesson, art9,
#      runs nothing: it is open, links to the DORA view of Tumult Learning
#      Lab, and the lab starts no run of it. The row rts1774.art9 of that
#      view counts each run for Checkout (lab-0001), passed at 100 % or, for
#      a run that deviated, failed at 50 %, and no run for the other two
#      functions; it does not apply to Demo Firm; and the user learner,
#      naming no legal entity, gets the view of Tumult Learning Lab with it,
#      a gap for the other two functions and a run of the shop to open.
#      browser.py regression: the run of the regression lesson, opened from
#      the history, shows its four steps, the two builds side by side, the
#      verdict in words and the command, also at 390 px, and its next step
#      is the SLO lesson.
#      browser.py slo: the SLO lesson, a journey users do not take refused,
#      the checkout picked, the candidate SLIs of the baseline with RED, the
#      SLO file of the shop, a prediction, a run of 48 users, and the line
#      of the SLO check: missed, with its command, and the line of the test
#      advice of the run alone: freeze; the page at 390 px.
#      browser.py art9: the last lesson, its link to Krönika, the sign in
#      of learner, the row of Art. 9 and its evidence panel, a wrong answer
#      then each answer right, the lesson done, and the page at 390 px.
#   2. make demo-down, and nothing of the project is left.
#
#   bash scripts/proof/perf-lab/proof.sh [run-number]
#
# The lessons take about 10 minutes; the first build of the stack takes much
# longer. Needs docker with compose v2, git, make, python3, and the memory
# of the limits of the stack (README, "What the install starts").
# LAB_BROWSER_PYTHON is a Python with playwright and a Playwright Chromium,
# python3 by default; PLAYWRIGHT_CHROMIUM_EXECUTABLE may name the browser. The ports
# 5433, 8080, 2222, 3100, 3301, 8088, 18888, 14317 and 14318 of 127.0.0.1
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
    LAB_LEARNER_PASSWORD LAB_REVIEWER_PASSWORD DEMO_SECOND_ADMIN_PASSWORD \
    SIGNOZ COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_FILE COMPOSE_ENV_FILES MAKEFLAGS \
    LAB_URL OLLAMA_BASE_URL

work="${PROOF_WORK:-$(mktemp -d)}"
mkdir -p "$work"
clone="$work/clone-run$run"
checklog="$work/check-run$run.log"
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

# browser.py STAGE: first (the first lesson), regression (the sixth), slo
# (the seventh, with a run of its own) or art9 (the last one, with
# Krönika). The .env of the copy holds the token admin gives learner a
# password with.
browser() {
    local stage=$1
    echo "a learner in the browser: http://127.0.0.1:$(python3 "$repo/scripts/proof/ports.py" LABS_PORT)/ and the performance lab ($stage)" | tee -a "$checklog"
    if LAB_ENV_FILE="$clone/.env" "$browser_python" -B "$here/browser.py" "$work/browser-run$run" "$stage" \
        >"$work/browser-$stage-run$run.log" 2>&1; then
        echo "ok   the $stage part of the performance lab in the browser" | tee -a "$checklog"
        return 0
    fi
    echo "FAIL the $stage part in the browser; see $work/browser-$stage-run$run.log" | tee -a "$checklog"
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
browser first || status=1
check lessons || status=1
browser regression || status=1
browser slo || status=1
browser art9 || status=1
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
