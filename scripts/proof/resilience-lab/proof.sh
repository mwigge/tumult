#!/usr/bin/env bash
# Live proof of the resilience lab in the one demo stack (round 3.1.1, R4,
# R7, R6 and R8).
#
# It copies the committed tree of this checkout (git archive HEAD) to a new
# folder, as a clean clone has it: no .env. In that copy:
#   1. make demo. browser.py, as a learner in Chromium: the home page of the
#      shell, the resilience lab at /resilience/ with its targets ready, a
#      prediction, the run of Payday failover, the shop calling the orders
#      app while it runs, the failed checkouts of each window, what the
#      outage cost the SLO, the promises and the checks, the links to
#      Krönika, the shop and the pair put back. Then A slow third party and
#      A timeout and a fallback: the shop paying at the payment provider
#      while it is slow, the p95 of each window, how the shop paid, and the
#      shop and the provider put back. Then The GameDay: the run sheet, the
#      forecast, the shop switched between the runs, the score of the day,
#      the windows of the day, each run and the forecast, the checks, the
#      links to the GameDay and its runs in Krönika, and the targets put
#      back. Then Read the evidence: its links to Krönika, the sign in as
#      learner, the DR page of the shop, the SLO budget of Payday failover,
#      the p95 of the slow third party, the GameDay, the rows of Art. 11(6),
#      second subparagraph, and Art. 9 and the plan scenarios, then the
#      answers, one wrong first. Then From budget to evidence: the advice
#      panel and the link to the SLO in Krönika, the heavy test refused with
#      the reason when the advice does not allow it, the small test run, the
#      advice at its start, the test advice of its SLO check, and the run in
#      the drawer of Art. 25 of the DORA view of Tumult Learning Lab; and the
#      page at 390 px. The pictures of the how-tos go to the evidence folder.
#   2. check.py lesson: the shop, the pair, the orders app and the payment
#      provider are healthy; the shell lists the lab at /resilience/ with
#      Tumult and its targets ready and a Reset of five calls; the lesson runs
#      through the shell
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
#   3. check.py slow-third-party: A slow third party runs through the shell
#      with a prediction; during the run the shop pays at the payment
#      provider on build 1.0.0 and the provider is slow; every check passes;
#      the journal says deviated, the p95 breaks its promise of 50 ms and no
#      checkout fails; the first window is fast and the windows after the
#      fault wait over 300 ms; the shop waited; the lab ended the fault and
#      switched the shop before and after the run (four calls, in order).
#      Then A timeout and a fallback on build 1.5.0: the journal says
#      completed, the p95 is at most 33 ms (1.5 times the baseline of 22
#      ms) and no checkout fails; the shop used its fallback. After each run
#      the shop works alone on build 1.0.0 and the provider runs no fault;
#      Krönika holds the runs in the environment lab, and the DORA view of
#      Demo Firm cites neither.
#   3b. check.py gameday: The GameDay runs through the shell with the right
#      forecast; the shop pays at the provider on build 1.5.0 in run 1 and
#      calls the orders app on build 1.0.0 in run 2; every check passes;
#      the score reaches the bar of 0.90 and tumult gameday run exited 0;
#      the load impact is below 1, as the shared load saw the outage; both
#      runs completed with no load of their own, and the failover met its
#      RTO and RPO; only the windows of run 2 failed; the forecast is the
#      estimate block of the failover in the journal, judged by Tumult; the
#      hooks ran in order (eleven calls); Krönika holds each run in the
#      environment lab with its verdicts, Demo Firm cites neither and
#      Tumult Learning Lab cites the failover; the GameDays page holds the
#      campaign in the environment lab, from the CLI, passed and gold, for
#      the team learners, and the user learner sees it; the targets are put
#      back and the four lessons that run are done.
#   3c. check.py evidence: Read the evidence is open; as the user learner,
#      the DR page of the shop shows Payday failover met its RTO and RPO and
#      lists the failover of the GameDay and no slow third party; Payday
#      failover burned under 1 % of the budget and does not meet the
#      criterion of RTS 2024/1772; the link to the Experiments page finds
#      both runs of a slow third party, and build 1.0.0 broke its p95 with
#      no failed checkout; each campaign of the lab on the GameDays page is
#      gold at 0.90 or more with two runs; Art. 11(6), second subparagraph,
#      lists both failovers under Checkout; Art. 9 counts build 1.0.0 failed
#      at 50 % and build 1.5.0 passed at 100 %, and not Payday failover; the
#      plan scenarios of Checkout that passed are switchover,
#      third_party_failure and ict_asset_failure. The right answers finish
#      the lesson, the five lessons are done, and From budget to evidence is
#      open.
#   3d. check.py budget: admin saved each lab SLO and reviewer activated it in
#      the environment lab; learner reads the test advice of the SLO of the
#      checkout, care from the 14 days of made-up traffic lab-setup sent;
#      the lesson links the SLO page and the DORA view; the lab does not
#      start the heavy test, and says why with the reason of the advice; the
#      small test runs and passes its eight checks; the run keeps the advice
#      Krönika gave at its start; tumult slo check says met and room; the
#      hooks ran in order; Krönika holds the run in the environment lab with
#      what it cost the SLO, Demo Firm does not cite it, and Art. 25 of
#      Tumult Learning Lab lists it for Checkout and cites the SLO with what
#      the run cost it and the band care at its start, which tumult run read
#      from Krönika. The six lessons are done.
#   4. check.py other-labs: the first lesson of the performance lab passes
#      on the shop alone, the first lesson of the DR lab passes on the pair
#      the resilience runs put back, and the lesson latency of the chaos lab
#      passes on its target.
#   5. check.py reset: the shop switched to call the orders app, the primary
#      crashed and the standby promoted, and the payment provider slowed,
#      all by hand; then Reset the lab through the shell puts the shop alone,
#      the pair back and the provider with no fault.
#   6. check.py stop: the lesson is stopped in the outage; the shop works
#      alone and the pair is back within 90 s, and the lesson runs and
#      passes once more.
#   7. make lab-reset LAB=resilience: the shop, the pair, the orders app and
#      the payment provider start from new, come up healthy, and Krönika
#      keeps the runs (check.py after-reset).
#   8. make demo-down, and nothing of the project is left.
#
#   bash scripts/proof/resilience-lab/proof.sh [run-number]
#
# The checks take about 30 minutes; the first build of the stack takes much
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
    KRONIKA_ENTITY_EVENTS TUMULT_MCP_DAEMON_TOKEN TUMULTD_FORECAST_URL \
    LAB_LEARNER_PASSWORD LAB_REVIEWER_PASSWORD DEMO_SECOND_ADMIN_PASSWORD \
    SIGNOZ COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_FILE COMPOSE_ENV_FILES MAKEFLAGS \
    LAB_URL OLLAMA_BASE_URL LAB_RESET_WAIT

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
    echo "a learner in the browser: http://127.0.0.1:$(python3 "$repo/scripts/proof/ports.py" LABS_PORT)/ and the resilience lab" | tee -a "$checklog"
    if LAB_ENV_FILE="$clone/.env" "$browser_python" -B "$here/browser.py" "$work/browser-run$run" \
        >"$work/browser-run$run.log" 2>&1; then
        echo "ok   the resilience lab runs Payday failover, the slow third party and The GameDay, reads the evidence, and runs the test the advice allows, in the browser" | tee -a "$checklog"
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
check slow-third-party || status=1
check gameday || status=1
check evidence || status=1
check budget || status=1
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
