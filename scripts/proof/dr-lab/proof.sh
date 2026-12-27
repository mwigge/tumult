#!/usr/bin/env bash
# Live proof of the DR lab in the one demo stack (round 3.1.1, D3, D4, D5,
# D6 and D7).
#
# It copies the committed tree of this checkout (git archive HEAD) to a new
# folder, as a clean clone has it: no .env. In that copy:
#   1. make demo. browser.py, as a learner in Chromium: the home page of the
#      shell, the DR lab at /dr/ with the pair ready, a prediction, the run
#      of the lesson Back up and restore, its RTO and RPO, its promises and
#      checks, the links to Krönika, the Reset part; then the lessons RTO
#      and RPO in depth (the timeline of the run), A missed target (the
#      miss and what an auditor reads), A planned switchover and A failover
#      after a crash (the server the orders app writes to after the switch,
#      and the pair put back), each opened with Next lesson; A drill by hand
#      (the restore button, the record submitted as learner, the reviewer
#      signing in to Krönika in a browser of its own to approve it and
#      verify its audit trail, the record verified in the lab, the learner
#      finding it among the evidence of DORA Art. 12(2) in Krönika, and the
#      questions); Read it like an auditor (the run that missed its target,
#      the plan of its fix, the DR page, the DORA view and the plans read in
#      Krönika as learner, and the questions); and the page at 390 px. The
#      pictures of the how-tos go to the evidence folder.
#   2. check.py lesson: dr-setup ran, the pair and the orders app are healthy
#      and publish no port; the shell lists the DR lab at /dr/ with Tumult
#      and the pair ready; the lesson runs through the shell with a
#      prediction, every check passes, the journal says completed with an
#      RTO of at most 30 s and an RPO of 3 to 10 s, the prediction is judged
#      right, the run says "Saved in Krönika" with a link, Krönika holds it
#      in the environment lab with a title "lab dr backup-restore", the DR
#      page of Krönika lists it as a DR test that met its targets, the DORA
#      view of Tumult Learning Lab cites it and that of Demo Firm does not,
#      and the orders app takes orders again after the run.
#   2b. check.py rto-rpo: the lesson RTO and RPO in depth passes, the journal
#      says completed with an RTO of 5 to 20 s and an RPO of 3 to 10 s, the
#      RTO is the time between the two reads of its timeline, the wait of
#      6 s ends inside it, and the DR page lists the run as met.
#   2c. check.py missed-target: the lesson A missed target passes, the
#      journal says deviated with the RTO met and the RPO breached (11 to
#      60 s), the page says the miss in plain words and what an auditor
#      reads, and the DR page lists the run as breached.
#   2d. check.py switchover: the lesson A planned switchover passes with an
#      RPO of 0, the orders app wrote to lab-pg-standby after the switch,
#      the lab reset the pair before and after the run (three calls each,
#      HTTP 200), the RTO clock starts after the stop and stops after the
#      promote, the pair is a primary and a streaming standby again with
#      the orders app on lab-pg-primary, the DR page lists the run as met,
#      and the DORA view of Tumult Learning Lab cites it.
#   2e. check.py failover: the lesson A failover after a crash passes with
#      an RPO of 3 to 10 s (the writes the paused standby did not copy),
#      the same checks of the switch and the pair, then Reset the lab
#      leaves a primary and a streaming standby.
#   2f. check.py drill: a second drill by hand through the API. The lab
#      restores the last backup into orders_check and counts its orders
#      inside the planned RTO, the orders app still writes to the primary,
#      the record lands in Krönika as a restore of dr-orders entered by
#      learner, Krönika refuses a sign-off by learner, reviewer verifies it
#      with a token admin gives it for the check, the seal and audit trail
#      check out, the lab shows it verified and on the DR page, the DR page
#      lists it with reviewer, DORA Art. 12(2) of Lab orders counts it and
#      Demo Firm does not, and the right answers finish the lesson.
#   2g. check.py auditor: lesson 7 names the run of A missed target and
#      its miss, the lab plans its fix in Krönika as learner (a planned
#      restore of dr-orders for Lab orders, due in 30 days, that the DR
#      page shows covering the orders app), and each answer holds in
#      Krönika: the run of A missed target is the one breached test, the
#      drill is manual with reviewer, Art. 11(6)(a) holds the runs under
#      Lab orders, Art. 12(2) counts the miss as failed at 50 %, Art. 24(5)
#      holds Lab orders at 0 with an open finding; the right answers finish
#      the lesson.
#   3. check.py reset: a failover by hand (a crash of the primary through
#      its control program, pg_promote on the standby), then Reset the lab
#      through the shell: the pair is a primary and a standby again and the
#      orders app writes to the primary.
#   4. check.py stop: the lesson is stopped part way; the orders app takes
#      orders again within 60 s, and the lesson runs and passes once more.
#   5. make lab-reset LAB=dr: the pair starts from empty volumes, comes up
#      healthy, and Krönika keeps the runs, the verified record of the
#      drill and the plan of the fix (check.py after-reset).
#   6. make demo-down, and nothing of the project is left.
#
#   bash scripts/proof/dr-lab/proof.sh [run-number]
#
# The checks take about 14 minutes; the first build of the stack takes much
# longer. Needs docker with compose v2, git, make, python3, and the memory
# of the limits of the stack (README, "What the install starts").
# LAB_BROWSER_PYTHON is a Python with playwright and a Playwright Chromium,
# python3 by default; PLAYWRIGHT_CHROMIUM_EXECUTABLE may name the browser.
# DR_STOP_AFTER_S is how long the stop check lets the run go (6 by
# default). The ports 5433, 8080, 2222, 3100, 3301, 8088, 18888, 14317 and
# 14318 of 127.0.0.1 must be free, and no container of another project may
# have a name of the stack. A project tumult-demo that is there already,
# with containers or volumes, is left alone unless PROOF_REPLACE=1: then it
# is removed with its data first. The proof touches no other compose
# project: never tumult-chaos-lab-*, WinBoat or the project `docker`. It
# keeps the images it builds as a build cache. Evidence lands in PROOF_WORK
# (default: a new temp dir); the copy, with its .env, is removed at the
# end. Exit 0 on PASS, 1 when a check fails, 2 when a tool is missing or
# the host is not ready.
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
    echo "a learner in the browser: http://127.0.0.1:$(python3 "$repo/scripts/proof/ports.py" LABS_PORT)/ and the DR lab" | tee -a "$checklog"
    if LAB_ENV_FILE="$clone/.env" "$browser_python" -B "$here/browser.py" \
        "$work/browser-run$run" >"$work/browser-run$run.log" 2>&1; then
        echo "ok   the DR lab runs its five lessons, the drill by hand and lesson 7 in the browser" \
            | tee -a "$checklog"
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
check rto-rpo || status=1
check missed-target || status=1
check switchover || status=1
check failover || status=1
check drill || status=1
check auditor || status=1
check reset || status=1
check stop || status=1
step lab-reset lab-reset LAB=dr || status=1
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
