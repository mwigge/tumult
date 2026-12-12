#!/usr/bin/env bash
#
# demo-check.sh — health-wait + per-domain fault sweep + telemetry assertions
# for the Tumult 2.2 one-command demo.
#
# Two modes:
#   full      (default) — assert that the journal of every run says what
#                         demo/experiments/expectations.json expects AND that
#                         spans reached the collector, then assert the Star
#                         Map of the Krönika demo. Exits non-zero on any
#                         failure. This is the dev smoke test
#                         (`make demo-check`). It also runs the examples that
#                         examples/expectations.json gives to the proof
#                         `demo-check` (the PostgreSQL failover and the
#                         restore with its RPO) and the demo GameDay, and
#                         compares their journals too. The examples report
#                         to the daemon of the Krönika stack of the check,
#                         and scripts/dr-check.py then asks that daemon for
#                         the DR view, the DR page, the DR reports and the
#                         plan scenarios they count for.
#                         scripts/incident-check.py asks it for the demo
#                         incident its seed imported, and for the incident
#                         feed of the DORA score.
#   populate           — run the ten domains once, best-effort, to warm the
#                         SigNoz dashboards. Never fails the caller
#                         (`make demo`).
#
# Usage:
#   scripts/demo-check.sh [--mode full|populate] [--no-wait] [--starmap-only]
#
# The Star Map assertions (scripts/starmap-check.py) need a Krönika daemon
# that holds the Krönika demo. By default this script brings
# docker/docker-compose.kronika.yml up as its own compose project, with its
# own container names and image tag (tumult-demo-check-kronika), on a fresh
# volume with throwaway credentials and on host ports 24317/24318, so a
# Krönika demo that is already up is left alone. It runs the seed, compares
# each seed journal with demo/kronika/experiments/expectations.json, checks the
# map (suppressing one risk to show a suppressed one) and removes the project
# again, also when it is interrupted; the image stays as a build cache.
# In the full check the stack comes up before the examples: its daemon
# joins the network of the demo, and each example sends its journal and its
# definition there, as `tumult run` does with TUMULT_DAEMON_URL. With
# STARMAP_URL the examples report to no daemon, and the DR check is skipped.
# While the stack is up, the collector of the demo sends its traces to that
# daemon instead of to tumultd of the demo: it is made again with
# docker/docker-compose.demo-check.yml, and without it at the end, when it
# takes the ingest token of the demo from .env again. What it sends to
# SigNoz stays the same. The Star Map check then asks for the
# database of the demo app as an external peer (--ext-peers). The daemon
# has entity events on, whatever the caller's environment says, and the
# collector sends it the host it runs on as an entity event too. The Star
# Map check then also asks for that host, live, with the demo app on it
# (--hosts).
# The project, its names and its ports are the same for every run, so one
# check at a time has the stack: a second one waits for the first (up to
# STARMAP_LOCK_WAIT seconds, 900 by default) on a lock file,
# ${TMPDIR:-/tmp}/tumult-demo-check-kronika.lock, and touches nothing if it
# cannot have its turn. To check a daemon that is already running, set
# STARMAP_URL (and STARMAP_TOKEN when it asks for one): nothing is started,
# removed or written then, so the suppressed-risk line is skipped unless a
# risk is suppressed already. --starmap-only runs just this part, and with
# STARMAP_URL it is the one use of this script that does not need Docker.
#
# Assumes the demo stack is already `up` (the Makefile brings it up first).
# The stack is one compose project, tumult-demo, of
# docker/docker-compose.demo.yml and docker/docker-compose.kronika.yml with
# the values of .env; COMPOSE_DEMO names another compose command. It waits
# for SigNoz only with SIGNOZ=1, as SigNoz runs only then.
# Runs each experiment inside the tumult-mcp container via `tumult run`, the
# same path the control panel exercises through the MCP run_experiment tool.
#
# Journals and run logs go to a directory of this run. It is removed at the
# end, unless a journal was not as expected: then it is kept and its path is
# printed.
#
# The failover example stops demo-postgres and promotes
# demo-postgres-standby, and the restore example drops the orders database
# of demo-postgres and restores it from a backup. The check makes the pair
# again before and after each example: it removes the standby with its
# data, starts the primary, and starts a new standby, which copies the
# primary. Do the same by hand to set the demo back after a failover:
#   docker compose -f docker/docker-compose.demo.yml rm -sfv demo-postgres-standby
#   docker compose -f docker/docker-compose.demo.yml up -d --wait demo-postgres demo-postgres-standby

set -euo pipefail

# ── Config ────────────────────────────────────────────────────────
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
COMPOSE="${COMPOSE_DEMO:-docker compose --env-file ${REPO_ROOT}/.env -p tumult-demo -f ${REPO_ROOT}/docker/docker-compose.demo.yml -f ${REPO_ROOT}/docker/docker-compose.kronika.yml}"
MODE="full"
DO_WAIT=1

# The sweep runs what demo/experiments/expectations.json gives to the proof
# `demo-check`, in the order of that file. The same file says what the journal
# of each run must hold, so a run that halts by design is judged like any
# other: by its journal, not by the exit status of `tumult run`.
EXPECTATIONS="${REPO_ROOT}/demo/experiments/expectations.json"
JOURNAL_CHECK="${REPO_ROOT}/scripts/check-proof-journals.py"
# Not in the warm-up of `make demo`, which runs the ten domains only.
FULL_ONLY=" demo-guard-halt demo-topo-recommended demo-topo-blind "
SWEEP=()
# The examples the full check runs in the demo, and what their journals
# must hold.
EXAMPLES="${REPO_ROOT}/examples/expectations.json"
EXAMPLE_SWEEP=()
# The demo GameDay: the Krönika GameDay of four steps, run with the CLI in
# the demo, so that it gets a GameDay score. Its expectations name the score.
GAMEDAY_EXPECTATIONS="${REPO_ROOT}/demo/kronika/gamedays/expectations.json"
GAMEDAY_NAME="platform-resilience"
# What the DR examples left in the daemon they reported to. The function is
# the one of the Krönika demo (demo/kronika/org.yaml) that binds their
# target, demo-postgres.
DR_CHECK="${REPO_ROOT}/scripts/dr-check.py"
DR_FUNCTION="cif-0001"
DR_WAIT="${DR_WAIT:-30}"
# The incident the seed of the Krönika demo imports, and the check that
# asks the daemon of the stack for it.
INCIDENT_CHECK="${REPO_ROOT}/scripts/incident-check.py"
INCIDENT_FILE="${REPO_ROOT}/demo/kronika/incidents/demo-incident.json"
INCIDENT_WAIT="${INCIDENT_WAIT:-30}"
# The network of the demo, which the daemon of the Krönika stack joins.
DEMO_NETWORK="${DEMO_NETWORK:-tumult-demo}"

# Journals and run logs of this check. See the header.
WORK=""
KEEP_WORK=0
JOURNAL_FAILS=0

# Containers that carry a healthcheck we wait on. demo-collector is excluded:
# its image is distroless (no in-container probe possible), so its readiness is
# instead proven by the span-throughput assertion at the end of the sweep.
HEALTH_CONTAINERS=(demo-postgres demo-postgres-standby demo-app demo-sshd demo-mcp)
# SigNoz runs only with its profile, which SIGNOZ=1 starts.
[[ "${SIGNOZ:-0}" == 1 ]] && HEALTH_CONTAINERS+=(demo-signoz)

HEALTH_TIMEOUT="${HEALTH_TIMEOUT:-240}"
COLLECTOR_METRICS_URL="${COLLECTOR_METRICS_URL:-http://localhost:18888/metrics}"

# Star Map: the compose project this script owns, and where its daemon listens.
# The command is an array so that a checkout path with a space stays one word;
# COMPOSE_KRONIKA, when set, is split on whitespace like COMPOSE_DEMO.
KRONIKA_PROJECT="tumult-demo-check-kronika"
KRONIKA_COMPOSE=(docker compose -f "${REPO_ROOT}/docker/docker-compose.kronika.yml")
if [[ -n "${COMPOSE_KRONIKA:-}" ]]; then
  read -r -a KRONIKA_COMPOSE <<<"$COMPOSE_KRONIKA"
fi
KRONIKA_COMPOSE+=(-p "$KRONIKA_PROJECT")
KRONIKA_STARTED=0
KRONIKA_LOCK="${TMPDIR:-/tmp}/${KRONIKA_PROJECT}.lock"
KRONIKA_LOCKED=0
KRONIKA_WAITER=""
STARMAP_LOCK_WAIT="${STARMAP_LOCK_WAIT:-900}"
STARMAP_URL="${STARMAP_URL:-}"
# The Krönika stack is the check's own unless STARMAP_URL names a daemon.
OWN_DAEMON=1
[[ -n "$STARMAP_URL" ]] && OWN_DAEMON=0
# Whether the stack came up: empty until it is tried, then up or failed.
KRONIKA_STATE=""
# The collector of the demo with the pipeline to the daemon of the stack.
CHECK_COMPOSE="${REPO_ROOT}/docker/docker-compose.demo-check.yml"
# 1 from when the collector is made again with that pipeline until it is
# set back; EXT_PEERS is 1 when it took the pipeline, so the map can show
# the database and the host of the demo app.
TRACES_ROUTED=0
EXT_PEERS=0
# What `exec` gives an example run: the daemon to report to, by name, so
# the token is on no command line. Empty while no daemon of the check is in
# the demo network.
DAEMON_ENV=()
STARMAP_WAIT="${STARMAP_WAIT:-90}"
STARMAP_ONLY=0
# What the journal of each experiment of the Krönika seed must hold.
SEED_EXPECTATIONS="${REPO_ROOT}/demo/kronika/experiments/expectations.json"

# ── Args ──────────────────────────────────────────────────────────
while [[ $# -gt 0 ]]; do
  case "$1" in
    --mode)     MODE="${2:?--mode needs a value}"; shift 2 ;;
    --mode=*)   MODE="${1#*=}"; shift ;;
    --no-wait)  DO_WAIT=0; shift ;;
    --starmap-only) STARMAP_ONLY=1; shift ;;
    -h|--help)  grep '^#' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown arg: $1" >&2; exit 2 ;;
  esac
done

if [[ "$MODE" != "full" && "$MODE" != "populate" ]]; then
  echo "invalid --mode: $MODE (expected 'full' or 'populate')" >&2
  exit 2
fi

# ── Output helpers ────────────────────────────────────────────────
c_green=$'\033[32m'; c_red=$'\033[31m'; c_yellow=$'\033[33m'; c_reset=$'\033[0m'
pass() { printf "  %sPASS%s  %s\n" "$c_green" "$c_reset" "$1"; }
fail() { printf "  %sFAIL%s  %s\n" "$c_red" "$c_reset" "$1"; }
warn() { printf "  %sWARN%s  %s\n" "$c_yellow" "$c_reset" "$1"; }
info() { printf "  ----  %s\n" "$1"; }

FAILURES=0
record_fail() { FAILURES=$((FAILURES + 1)); }
# A problem that fails the full check and is only a warning in a warm-up.
complain() {
  if [[ "$MODE" == "full" ]]; then fail "$1"; else warn "$1"; fi
}

# ── Work directory ────────────────────────────────────────────────
# Whatever this script started or made is removed on every way out, an
# interrupt included.
arm_cleanup() {
  trap cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
}

work_dir() {
  [[ -n "$WORK" ]] && return 0
  WORK="$(mktemp -d)" || return 1
  arm_cleanup
}

cleanup() {
  kronika_cleanup
  [[ -z "$WORK" || $KEEP_WORK -eq 1 ]] && return 0
  rm -rf "$WORK"
  WORK=""
}

# ── Journal check ─────────────────────────────────────────────────
# Compare the journals in a directory with what an expectations file says
# the proof $1 must find. A line of the check is `ok   name`, `FAIL name`,
# or a detail of the FAIL above it. $4 goes in front of each name. Sets
# JOURNAL_FAILS to the number of names that failed.
check_journals() {
  local proof="$1" expectations="$2" journals="$3" prefix="$4"
  local out line rc=0 fails=0
  out="$(python3 "$JOURNAL_CHECK" --proof "$proof" "$expectations" "$journals" 2>&1)" || rc=1
  while IFS= read -r line; do
    case "$line" in
      "ok   "*) pass "${prefix}${line#ok   }" ;;
      "FAIL "*) fail "${prefix}${line#FAIL }"; fails=$((fails + 1)) ;;
      *)        printf '        %s\n' "${line#     }" ;;
    esac
  done <<<"$out"
  if [[ $rc -eq 1 && $fails -eq 0 ]]; then
    fail "${prefix}the journal check did not run"
    fails=1
  fi
  JOURNAL_FAILS=$fails
  [[ $fails -eq 0 ]] && return 0
  KEEP_WORK=1
  return 1
}

# ── Docker ────────────────────────────────────────────────────────
# Everything here drives the demo through Docker, except a Star Map check
# of a daemon that is already running. Say so once, before anything runs,
# instead of once per step that cannot find the command.
require_docker() {
  [[ $STARMAP_ONLY -eq 1 && -n "$STARMAP_URL" ]] && return 0
  local -a tools=("${KRONIKA_COMPOSE[0]}")
  [[ $STARMAP_ONLY -eq 1 ]] || tools+=(docker "${COMPOSE%% *}")
  local tool
  for tool in "${tools[@]}"; do
    command -v "$tool" >/dev/null 2>&1 && continue
    fail "'${tool}' is not installed or not on PATH: this check runs the demo through Docker. Without Docker, only a Krönika daemon that is already running can be checked: STARMAP_URL=http://host:port $0 --starmap-only"
    return 1
  done
}

# ── Health wait ───────────────────────────────────────────────────
container_health() {
  # Prints the container's health status, or "missing" if it does not exist.
  docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}nohealthcheck{{end}}' "$1" 2>/dev/null || echo "missing"
}

wait_for_health() {
  echo "Waiting for services to become healthy (timeout ${HEALTH_TIMEOUT}s)..."
  local deadline=$((SECONDS + HEALTH_TIMEOUT))
  while true; do
    local all_ok=1 pending=""
    for c in "${HEALTH_CONTAINERS[@]}"; do
      local st; st="$(container_health "$c")"
      if [[ "$st" != "healthy" ]]; then
        all_ok=0; pending+=" ${c}:${st}"
      fi
    done
    if [[ $all_ok -eq 1 ]]; then
      pass "all services healthy"
      return 0
    fi
    if [[ $SECONDS -ge $deadline ]]; then
      fail "health timeout; still pending:${pending}"
      return 1
    fi
    printf "\r  ....  pending:%s   " "${pending}"
    sleep 4
  done
}

# ── Sweep ─────────────────────────────────────────────────────────
# Run one experiment in the demo and bring its journal out. The journal of
# an earlier run is removed first, so a run that writes none leaves none.
# $2 is the directory of the experiment in the container, $3 the directory
# of this check that takes its journal, and the rest goes to the `exec` of
# the run.
# -T: no TTY (safe under make / CI); stdin is not the caller's.
run_experiment() {
  local name="$1" from="${2:-/demo/experiments}" into="${3:-sweep}" rc=0 status
  local -a env=("${@:4}")
  local journal="/journals/${name}.journal.toon"
  local out="${WORK}/${into}/${name}"
  $COMPOSE exec -T tumult-mcp rm -f "$journal" </dev/null >/dev/null 2>&1 || true
  $COMPOSE exec -T ${env[@]+"${env[@]}"} tumult-mcp \
    tumult run "${from}/${name}.toon" --journal-path "$journal" --force \
    </dev/null >"${out}.log" 2>&1 || rc=$?
  if ! $COMPOSE exec -T tumult-mcp cat "$journal" </dev/null >"${out}.journal.toon" 2>/dev/null; then
    rm -f "${out}.journal.toon"
  fi
  status="$(sed -n 's/^Status: //p' "${out}.log" | head -1)"
  info "${name}  (${status:-no status}, exit ${rc})"
}

# Fill SWEEP with the names this mode runs, in the order of the expectations.
sweep_list() {
  local listed name
  if ! listed="$(python3 "$JOURNAL_CHECK" --proof demo-check --list "$EXPECTATIONS" 2>&1)"; then
    complain "sweep — nothing to run: ${listed##*$'\n'}"
    return 1
  fi
  SWEEP=()
  while IFS= read -r name; do
    name="${name%.toon}"
    [[ "$MODE" == "populate" && "$FULL_ONLY" == *" ${name} "* ]] && continue
    SWEEP+=("$name")
  done <<<"$listed"
}

sweep() {
  sweep_list || return 1
  if ! work_dir || ! mkdir -p "${WORK}/sweep"; then
    complain "sweep — cannot make a directory for the journals"
    return 1
  fi
  echo "Running the fault sweep (${#SWEEP[@]} experiments)..."
  local name
  for name in "${SWEEP[@]}"; do
    run_experiment "$name"
  done
  # The first runs once more in the same stack, and the journal check judges
  # that run: a run that completes leaves no fault behind to refuse it.
  if [[ "$MODE" == "full" && ${#SWEEP[@]} -gt 0 ]]; then
    run_experiment "${SWEEP[0]}"
  fi
}

# Make the PostgreSQL pair of the demo again: a primary and a standby that
# copied it. The standby goes with its data; the primary keeps its data and
# starts if it was stopped.
reset_postgres_pair() {
  local log="${WORK}/examples/reset.log"
  if ! $COMPOSE rm -sfv demo-postgres-standby </dev/null >>"$log" 2>&1 \
    || ! $COMPOSE up -d --wait demo-postgres demo-postgres-standby </dev/null >>"$log" 2>&1; then
    fail "examples: the PostgreSQL pair of the demo did not come back"
    tail -12 "$log" | sed 's/^/        /'
    return 1
  fi
}

# The RTO and the RPO a DR run measured, each against its target, for the
# log of the check. A target the run does not declare is left out.
recovery_line() {
  local journal="$1" line="" pair kind measured target
  [[ -s "$journal" ]] || return 0
  for pair in RTO:rto RPO:rpo; do
    kind="${pair#*:}"
    target="$(sed -n "s/^  ${kind}_target_s: //p" "$journal" | head -1)"
    [[ -n "$target" ]] || continue
    measured="$(sed -n "s/^  ${kind}_measured_s: //p" "$journal" | head -1)"
    line+="${line:+; }${pair%%:*} measured ${measured:-none} s, target ${target} s"
  done
  [[ -n "$line" ]] || return 0
  info "$(basename "$journal" .journal.toon): ${line}"
}

# Run the examples of the full check, each on a fresh PostgreSQL pair, and
# make the pair again after the last one. Each reports to the daemon of
# DAEMON_ENV, when there is one.
sweep_examples() {
  local listed name
  if ! listed="$(python3 "$JOURNAL_CHECK" --proof demo-check --list "$EXAMPLES" 2>&1)"; then
    fail "examples: nothing to run: ${listed##*$'\n'}"
    return 1
  fi
  EXAMPLE_SWEEP=()
  while IFS= read -r name; do EXAMPLE_SWEEP+=("${name%.toon}"); done <<<"$listed"
  if ! work_dir || ! mkdir -p "${WORK}/examples"; then
    fail "examples: cannot make a directory for the journals"
    return 1
  fi
  echo "Running the examples in the demo (${#EXAMPLE_SWEEP[@]})..."
  for name in "${EXAMPLE_SWEEP[@]}"; do
    reset_postgres_pair || return 1
    run_experiment "$name" /demo/examples examples ${DAEMON_ENV[@]+"${DAEMON_ENV[@]}"}
    recovery_line "${WORK}/examples/${name}.journal.toon"
  done
  reset_postgres_pair
}

# Run the demo GameDay with the CLI in the demo and bring its journal out.
# The CLI reads the experiments of a GameDay next to its file and writes
# its journal there, so both are copied to a directory of the container.
run_demo_gameday() {
  local out rc=0 score
  local dir="/tmp/demo-check-gameday"
  if ! work_dir || ! mkdir -p "${WORK}/gameday"; then
    fail "gameday: cannot make a directory for the journal"
    return 1
  fi
  out="${WORK}/gameday"
  echo "Running the demo GameDay in the demo..."
  $COMPOSE exec -T tumult-mcp sh -c "rm -rf ${dir} && mkdir ${dir} \
    && cp /demo/kronika/experiments/*.toon /demo/kronika/gamedays/${GAMEDAY_NAME}.gameday.toon ${dir}/ \
    && tumult gameday run ${dir}/${GAMEDAY_NAME}.gameday.toon --force" \
    </dev/null >"${out}/${GAMEDAY_NAME}.log" 2>&1 || rc=$?
  if ! $COMPOSE exec -T tumult-mcp cat "${dir}/${GAMEDAY_NAME}.gameday.journal.toon" \
    </dev/null >"${out}/${GAMEDAY_NAME}.gameday.journal.toon" 2>/dev/null; then
    rm -f "${out}/${GAMEDAY_NAME}.gameday.journal.toon"
  fi
  score="$(sed -n 's/^GameDay score: //p' "${out}/${GAMEDAY_NAME}.log" | head -1)"
  info "${GAMEDAY_NAME}  (GameDay score ${score:-none}, $(sed -n 's/^  Recovery: *//p' "${out}/${GAMEDAY_NAME}.log" | head -1) recovery, exit ${rc})"
}

# ── Telemetry assertion ───────────────────────────────────────────
# Assert the collector accepted spans. Its self-telemetry (published on host
# :18888) exposes otelcol_receiver_accepted_spans* — a value > 0 proves the
# experiment runs and demo-app traffic reached the collector.
assert_telemetry() {
  local metrics
  if ! metrics="$(curl -sf -m 8 "$COLLECTOR_METRICS_URL" 2>/dev/null)"; then
    fail "telemetry — could not scrape collector self-metrics at ${COLLECTOR_METRICS_URL}"
    return 1
  fi
  local accepted
  accepted="$(printf '%s\n' "$metrics" \
    | grep -E '^otelcol_receiver_accepted_spans' \
    | grep -v '#' \
    | awk '{s += $NF} END {printf "%d", s}')"
  accepted="${accepted:-0}"
  if [[ "$accepted" -gt 0 ]]; then
    pass "telemetry — collector accepted ${accepted} spans"
    return 0
  fi
  # Fallback: grep the collector logs for exported traces.
  if $COMPOSE logs tumult-collector 2>/dev/null | grep -qiE 'TracesExporter|"spans"|ResourceSpans'; then
    pass "telemetry — collector logs show exported spans"
    return 0
  fi
  fail "telemetry — no spans observed at the collector"
  return 1
}

# ── Star Map assertion ────────────────────────────────────────────
throwaway_secret() { head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n'; }

kronika_down() {
  if ! "${KRONIKA_COMPOSE[@]}" down -v --remove-orphans >/dev/null 2>&1; then
    warn "star map — could not remove the Krönika check stack"
  fi
}

# Take the lock file on descriptor 9 if nobody holds it, waiting up to
# $1 seconds. The lock is on the open file, so it lasts until this script
# closes the descriptor or ends, however it ends: there is no stale lock
# to clear. python3 (needed for the check anyway) is used because flock(1)
# is not on every system this script runs on. It waits in the background
# so that an interrupt ends this script at once, not after the wait; the
# waiter gives up as soon as this script is gone.
kronika_try_lock() {
  python3 -c '
import fcntl, os, signal, sys, time
signal.signal(signal.SIGINT, signal.SIG_DFL)
deadline = time.monotonic() + float(sys.argv[1])
while os.getppid() == int(sys.argv[2]):
    try:
        fcntl.flock(9, fcntl.LOCK_EX | fcntl.LOCK_NB)
        sys.exit(0)
    except OSError:
        if time.monotonic() >= deadline:
            sys.exit(1)
        time.sleep(0.2)
sys.exit(1)
' "$1" "$$" >/dev/null 2>&1 &
  KRONIKA_WAITER=$!
  local got=0
  wait "$KRONIKA_WAITER" || got=$?
  KRONIKA_WAITER=""
  return $got
}

# One check at a time owns the check stack: without this a second run
# would remove the stack the first one is still using.
kronika_lock() {
  if ! exec 9>>"$KRONIKA_LOCK"; then
    fail "star map — cannot open the lock file ${KRONIKA_LOCK}"
    return 1
  fi
  if ! kronika_try_lock 0; then
    info "star map — waiting for another demo check to finish (up to ${STARMAP_LOCK_WAIT}s)"
    if ! kronika_try_lock "$STARMAP_LOCK_WAIT"; then
      exec 9>&-
      fail "star map — another demo check still holds ${KRONIKA_LOCK}; its stack was left alone"
      return 1
    fi
  fi
  KRONIKA_LOCKED=1
}

kronika_unlock() {
  [[ $KRONIKA_LOCKED -eq 1 ]] || return 0
  KRONIKA_LOCKED=0
  exec 9>&-
}

# Remove the check stack once, however the script ends, and let the next
# check have its turn. The collector lets go of its daemon first.
kronika_cleanup() {
  unroute_traces
  if [[ -n "$KRONIKA_WAITER" ]]; then
    kill "$KRONIKA_WAITER" 2>/dev/null || true
    KRONIKA_WAITER=""
  fi
  if [[ $KRONIKA_STARTED -eq 1 ]]; then
    KRONIKA_STARTED=0
    kronika_down
  fi
  kronika_unlock
}

# What the compose file reads. Container names and the image tag are global
# to the Docker host, so they are always the check's own: a Krönika demo the
# user has up keeps its containers and its image.
kronika_env() {
  export KRONIKA_NAME_PREFIX="$KRONIKA_PROJECT"
  export KRONIKA_IMAGE="${KRONIKA_PROJECT}:latest"
  export KRONIKA_HOST_GRPC_PORT="${KRONIKA_HOST_GRPC_PORT:-24317}"
  export KRONIKA_HOST_HTTP_PORT="${KRONIKA_HOST_HTTP_PORT:-24318}"
  export KRONIKA_BOOTSTRAP_ADMIN_PASSWORD KRONIKA_BOOTSTRAP_TOKEN KRONIKA_INGEST_TOKEN
  KRONIKA_BOOTSTRAP_ADMIN_PASSWORD="$(throwaway_secret)"
  # The daemon takes a bootstrap token only in the shape of its own tokens.
  KRONIKA_BOOTSTRAP_TOKEN="kro_$(throwaway_secret)"
  KRONIKA_INGEST_TOKEN="$(throwaway_secret)"
  # The Star Map check asks for the host of the demo, so the daemon stores
  # entity events, whatever the caller's environment says.
  export KRONIKA_ENTITY_EVENTS=on
}

# Bring the Krönika demo up on a fresh volume, run its seed and compare the
# seed journals with what is expected of them. Sets STARMAP_URL and
# STARMAP_TOKEN for the daemon it started. From here on the stack is removed
# on every way out, an interrupt included. The seed does not run as this
# user, so the directory it writes its journals to is open to all.
kronika_up() {
  kronika_env
  arm_cleanup
  kronika_lock || return 1
  local seed_journals
  if ! work_dir || ! mkdir -p "${WORK}/seed" || ! chmod 777 "${WORK}/seed"; then
    fail "star map — cannot make a directory for the seed journals"
    return 1
  fi
  seed_journals="${WORK}/seed"
  local log; log="$(mktemp)"
  kronika_down
  KRONIKA_STARTED=1
  if ! "${KRONIKA_COMPOSE[@]}" up -d --build --wait tumultd >"$log" 2>&1; then
    fail "star map — the Krönika daemon did not come up"
    tail -12 "$log" | sed 's/^/        /'
    rm -f "$log"
    return 1
  fi
  if ! "${KRONIKA_COMPOSE[@]}" run --rm -v "${seed_journals}:/tmp/journals" seed >"$log" 2>&1; then
    fail "star map — the Krönika seed exited non-zero"
    tail -12 "$log" | sed 's/^/        /'
    rm -f "$log"
    return 1
  fi
  mv "$log" "${WORK}/seed.log"
  check_journals kronika-seed "$SEED_EXPECTATIONS" "$seed_journals" "seed — " || return 1
  pass "star map — Krönika demo seeded"
  STARMAP_URL="http://127.0.0.1:${KRONIKA_HOST_HTTP_PORT}"
  STARMAP_TOKEN="$KRONIKA_BOOTSTRAP_TOKEN"
}

# Print each line of a check script as a PASS, a FAIL or a skipped line of
# this script. Fails if any line is not an `ok` or a `skip`.
report_lines() {
  local line failed=0
  while IFS= read -r line; do
    case "$line" in
      "ok  "*) pass "${line#ok  }" ;;
      "skip "*) warn "${line#skip }" ;;
      *)       fail "${line#FAIL }"; failed=1 ;;
    esac
  done
  return $failed
}

# Bring the check's own Krönika stack up, or find it up already: one stack
# serves the examples, the DR check and the Star Map.
own_daemon() {
  [[ "$KRONIKA_STATE" == up ]] && return 0
  if kronika_up; then
    KRONIKA_STATE=up
    return 0
  fi
  KRONIKA_STATE=failed
  kronika_cleanup
  return 1
}

# Let the examples reach the daemon of the stack: it joins the network of
# the demo, and DAEMON_ENV gives each example run its URL there and the
# token of the stack.
join_demo_network() {
  local daemon="${KRONIKA_PROJECT}-tumultd" log
  if ! log="$(docker network connect "$DEMO_NETWORK" "$daemon" 2>&1)"; then
    fail "krönika stack: its daemon did not join the network ${DEMO_NETWORK}: ${log}"
    return 1
  fi
  export TUMULT_DAEMON_URL="http://${daemon}:4318"
  export TUMULT_DAEMON_TOKEN="$STARMAP_TOKEN"
  DAEMON_ENV=(-e TUMULT_DAEMON_URL -e TUMULT_DAEMON_TOKEN)
  pass "krönika stack: its daemon joined the network ${DEMO_NETWORK}, and the examples report to it"
}

# Let the traces of the demo reach the daemon of the stack too: the
# collector of the demo is made again with a second traces pipeline, to
# that daemon with the ingest token of the stack. Its other pipelines,
# SigNoz among them, stay as they are.
route_traces() {
  local log
  TRACES_ROUTED=1
  if ! log="$($COMPOSE -f "$CHECK_COMPOSE" up -d --no-deps tumult-collector </dev/null 2>&1)"; then
    fail "collector: it did not start with the pipeline to the daemon of the stack: ${log##*$'\n'}"
    return 1
  fi
  EXT_PEERS=1
  pass "collector: the traces of the demo go to the daemon of the stack too"
}

# Make the collector of the demo again as the demo has it. The ingest token
# of the check is in the environment of this script; without it, compose
# reads the token of tumultd of the demo from .env.
unroute_traces() {
  [[ $TRACES_ROUTED -eq 1 ]] || return 0
  TRACES_ROUTED=0
  EXT_PEERS=0
  if ! env -u KRONIKA_INGEST_TOKEN $COMPOSE up -d --no-deps tumult-collector </dev/null >/dev/null 2>&1; then
    warn "collector: it still has the pipeline to the daemon of the check; run: ${COMPOSE} up -d tumult-collector"
  fi
}

# Ask the daemon the DR examples reported to what they left there. A daemon
# named by STARMAP_URL got no run of the examples, so nothing is asked.
assert_dr() {
  local rc=0 out
  if [[ $OWN_DAEMON -eq 0 ]]; then
    warn "dr: not checked: the DR examples report only to the Krönika stack of this check, and STARMAP_URL names another daemon"
    return 0
  fi
  if [[ ${#DAEMON_ENV[@]} -eq 0 ]]; then
    fail "dr: not checked: the DR examples reported to no daemon"
    return 1
  fi
  out="$(TUMULT_DAEMON_TOKEN="$STARMAP_TOKEN" python3 "$DR_CHECK" "$STARMAP_URL" \
    --expectations "$EXAMPLES" --journals "${WORK}/examples" \
    --function "$DR_FUNCTION" --wait "$DR_WAIT" 2>&1)" || rc=1
  if [[ -z "$out" ]]; then
    fail "dr: the check printed nothing"
    rc=1
  elif ! report_lines <<<"$out"; then
    rc=1
  fi
  [[ $rc -eq 0 ]] || KEEP_WORK=1
  return $rc
}

# Ask the daemon of the stack for the incident its seed imported. A daemon
# named by STARMAP_URL was not seeded by this check, so nothing is asked.
assert_incidents() {
  local rc=0 out
  if [[ $OWN_DAEMON -eq 0 ]]; then
    warn "incidents: not checked: the seed of this check imports the demo incident, and STARMAP_URL names another daemon"
    return 0
  fi
  if [[ "$KRONIKA_STATE" == failed ]]; then
    fail "incidents: not checked: the Krönika daemon did not come up"
    return 1
  fi
  own_daemon || return 1
  out="$(TUMULT_DAEMON_TOKEN="$STARMAP_TOKEN" python3 "$INCIDENT_CHECK" "$STARMAP_URL" \
    --file "$INCIDENT_FILE" --wait "$INCIDENT_WAIT" 2>&1)" || rc=1
  if [[ -z "$out" ]]; then
    fail "incidents: the check printed nothing"
    rc=1
  elif ! report_lines <<<"$out"; then
    rc=1
  fi
  return $rc
}

# The check writes (it suppresses a risk) only to the stack this script
# started and removes; a daemon named by STARMAP_URL is read, never written.
assert_starmap() {
  local rc=0 out
  local -a flags=()
  [[ $EXT_PEERS -eq 1 ]] && flags+=(--ext-peers --hosts)
  if [[ $OWN_DAEMON -eq 1 ]]; then
    # Its seed sent the daemon the declared topology of the demos.
    flags+=(--write --topology "${REPO_ROOT}/demo/kronika/topology.toml")
    # A stack that did not come up is not tried again.
    if [[ "$KRONIKA_STATE" == failed ]]; then
      fail "star map: not checked: the Krönika daemon did not come up"
      return 1
    fi
    own_daemon || return 1
  fi
  out="$(STARMAP_TOKEN="${STARMAP_TOKEN:-}" python3 "${REPO_ROOT}/scripts/starmap-check.py" \
    "$STARMAP_URL" --wait "$STARMAP_WAIT" ${flags[@]+"${flags[@]}"} 2>&1)" || rc=1
  if [[ -z "$out" ]]; then
    fail "star map — the check printed nothing"
    rc=1
  elif ! report_lines <<<"$out"; then
    rc=1
  fi
  kronika_cleanup
  return $rc
}

finish() {
  echo ""
  echo "------------------------------------------------------------------"
  if [[ $KEEP_WORK -eq 1 ]]; then
    info "run logs and journals kept in ${WORK}"
  fi
  if [[ $FAILURES -eq 0 ]]; then
    pass "ALL CHECKS PASSED"
    echo "------------------------------------------------------------------"
    exit 0
  fi
  fail "${FAILURES} check(s) failed"
  echo "------------------------------------------------------------------"
  exit 1
}

# ── Main ──────────────────────────────────────────────────────────
echo "=================================================================="
echo " Tumult demo check — mode: ${MODE}"
echo "=================================================================="

if ! require_docker; then
  [[ "$MODE" == "populate" ]] && exit 0
  exit 1
fi

if [[ $STARMAP_ONLY -eq 1 ]]; then
  echo ""
  echo "Asserting the Star Map of the Krönika demo..."
  assert_starmap || record_fail
  finish
fi

if [[ $DO_WAIT -eq 1 ]]; then
  if ! wait_for_health; then
    [[ "$MODE" == "full" ]] && exit 1
    warn "continuing despite unhealthy services (populate mode)"
  fi
fi

echo ""
if [[ "$MODE" == "populate" ]]; then
  sweep || true
  echo ""
  echo "------------------------------------------------------------------"
  info "populate mode — dashboards warmed; not asserting (exit 0)"
  echo "------------------------------------------------------------------"
  exit 0
fi

if sweep; then
  echo ""
  echo "Checking the journal of each run against demo/experiments/expectations.json..."
  check_journals demo-check "$EXPECTATIONS" "${WORK}/sweep" "" \
    || FAILURES=$((FAILURES + JOURNAL_FAILS))
else
  record_fail
fi

if [[ $OWN_DAEMON -eq 1 ]]; then
  echo ""
  echo "Bringing up the Krönika demo the DR examples and the traces of the demo report to..."
  if ! own_daemon || ! join_demo_network || ! route_traces; then
    record_fail
  fi
fi

echo ""
if sweep_examples; then
  echo "Checking the journal of each example against examples/expectations.json..."
  check_journals demo-check "$EXAMPLES" "${WORK}/examples" "example: " \
    || FAILURES=$((FAILURES + JOURNAL_FAILS))
  echo ""
  echo "Asking the Krönika daemon what the DR examples left there..."
  assert_dr || record_fail
else
  record_fail
fi

echo ""
if run_demo_gameday; then
  echo "Checking the GameDay journal against demo/kronika/gamedays/expectations.json..."
  check_journals demo-check "$GAMEDAY_EXPECTATIONS" "${WORK}/gameday" "gameday: " \
    || FAILURES=$((FAILURES + JOURNAL_FAILS))
else
  record_fail
fi

echo ""
echo "Asserting telemetry landed..."
assert_telemetry || record_fail
echo ""
echo "Asking the Krönika daemon for the incident its seed imported..."
assert_incidents || record_fail
echo ""
echo "Asserting the Star Map of the Krönika demo..."
assert_starmap || record_fail

finish
