#!/usr/bin/env bash
#
# demo-check.sh — health-wait + per-domain fault sweep + telemetry assertions
# for the Tumult 2.2 one-command demo.
#
# Two modes:
#   full      (default) — delete all the data of the demo stack and start it
#                         again from nothing, then check it. Its first line
#                         says so. This is the dev smoke test
#                         (`make demo-check`). It asserts that the journal of
#                         every run says what demo/experiments/expectations.json
#                         expects, and the journal of each experiment of the
#                         Krönika seed what demo/kronika/experiments/
#                         expectations.json expects. It also runs the examples
#                         that examples/expectations.json gives to the proof
#                         `demo-check` (the PostgreSQL failover and the restore
#                         with its RPO) and the demo GameDay, and compares their
#                         journals too. Every run goes to the Krönika of the
#                         stack, and the check then asks it: scripts/dr-check.py
#                         for the DR view, the DR page, the DR reports and the
#                         plan scenarios the DR examples count for,
#                         scripts/incident-check.py for the demo incident the
#                         seed imported and for the incident feed of the DORA
#                         score, scripts/seed-check.py for the GameDay
#                         campaign of the seed, whose steps must have ended as
#                         demo/kronika/gamedays/expectations.json says, and
#                         scripts/starmap-check.py for the Star Map.
#                         Last, scripts/slo-dora-check.py walks the Tour step
#                         From SLO to DORA: it asks for the SLO example of the
#                         Krönika demo through tumult-mcp and follows its run
#                         from the SLO to the DORA row it cites.
#                         Exits non-zero on any failure.
#   populate           — run the ten domains once, best-effort, to warm the
#                         SigNoz dashboards. Never fails the caller
#                         (`make demo`, through scripts/demo-up.sh). It starts
#                         and deletes nothing.
#
# Usage:
#   scripts/demo-check.sh [--mode full|populate] [--no-wait] [--starmap-only]
#
# The stack is one compose project, tumult-demo, of
# docker/docker-compose.demo.yml, docker/docker-compose.kronika.yml and
# docker/docker-compose.labs.yml with the values of .env; COMPOSE_DEMO
# names another compose command. The full
# check starts it with `sh scripts/demo-up.sh --check`, which takes down
# every service of every profile with its volumes, builds the images,
# starts the stack and makes the token tumult-mcp sends its runs with. The
# daemon has entity events on, whatever .env says. Compose starts the
# report of Krönika only once its seed has ended with 0, so the seed is done
# when the start is: the check copies its journals out of its container.
# The check leaves the stack up, so its runs can be looked at in Krönika.
#
# The checks ask the Krönika of the stack on 127.0.0.1, on the port of .env
# (14318 unless the start moved it to 24318), with the token of admin of
# .env. They write to it: the Star Map check suppresses one risk to show a
# suppressed one. The collector of the stack sends tumultd the traces of
# the demo and the host it runs on, so the Star Map must also show the
# database of the demo app as an external peer (--ext-peers), and that host,
# live, with the demo app on it (--hosts).
#
# SigNoz runs unless SIGNOZ=0 left it out of the stack: SIGNOZ of the
# caller, else the one scripts/demo-up.sh keeps in .env. The check waits for
# SigNoz only when it runs.
#
# --starmap-only runs just the Star Map part, and only reads: against
# STARMAP_URL (with STARMAP_TOKEN when it asks for one), or else against the
# Krönika of the stack that is up. It starts and deletes nothing and does
# not need Docker. The suppressed-risk line is skipped unless a risk is
# suppressed already.
#
# The full check runs each experiment as the Tour of the learn labs does: it
# asks tumult-mcp for the run as the user demo-tour, and the daemon runs it.
# A person approves such a run. This is a check, so it approves each one
# itself, as admin, another user than the one who asks, and prints both names
# (scripts/stack_run.py). A run that is refused, rejected or left waiting is
# a failure with its reason. The daemon writes no journal file: the check
# reads the evidence of each run back from Krönika, in the layout of a
# journal, and judges that.
#
# The warm-up of make demo approves nothing. The person who typed make demo
# runs its experiments, with `tumult run` in the container of tumultd, the
# one that reaches Docker, through docker-proxy. The CLI sends each journal to
# Krönika and its spans to the collector, so the dashboards have data.
#
# The demo GameDay runs with the CLI in the container of tumult-mcp: its
# steps stay in a folder of their own and need no Docker.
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
#   docker compose --env-file .env -f docker/docker-compose.demo.yml rm -sfv demo-postgres-standby
#   docker compose --env-file .env -f docker/docker-compose.demo.yml up -d --wait demo-postgres demo-postgres-standby

set -euo pipefail

# ── Config ────────────────────────────────────────────────────────
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ENV_FILE="${REPO_ROOT}/.env"
COMPOSE="${COMPOSE_DEMO:-docker compose --env-file ${ENV_FILE} -p tumult-demo -f ${REPO_ROOT}/docker/docker-compose.demo.yml -f ${REPO_ROOT}/docker/docker-compose.kronika.yml -f ${REPO_ROOT}/docker/docker-compose.labs.yml}"
# The start of the stack: make demo and install.sh run it too.
LAUNCHER="${REPO_ROOT}/scripts/demo-up.sh"
MODE="full"
DO_WAIT=1

# The sweep runs what demo/experiments/expectations.json gives to the proof
# `demo-check`, in the order of that file. The same file says what the journal
# of each run must hold, so a run that halts by design is judged like any
# other: by its journal, not by the exit status of `tumult run`.
EXPECTATIONS="${REPO_ROOT}/demo/experiments/expectations.json"
JOURNAL_CHECK="${REPO_ROOT}/scripts/check-proof-journals.py"
# Asks for a run as an agent, approves it as admin and keeps its evidence.
STACK_RUN="${REPO_ROOT}/scripts/stack_run.py"
RUN_WAIT="${RUN_WAIT:-300}"
# Not in the warm-up of `make demo`, which runs the ten domains only.
FULL_ONLY=" demo-guard-halt demo-topo-lock demo-topo-recommended demo-topo-blind "
SWEEP=()
# The examples the full check runs in the demo, and what their journals
# must hold.
EXAMPLES="${REPO_ROOT}/examples/expectations.json"
EXAMPLE_SWEEP=()
# The demo GameDay: the Krönika GameDay of four steps, run with the CLI in
# the demo, so that it gets a GameDay score. Its expectations name the score.
GAMEDAY_EXPECTATIONS="${REPO_ROOT}/demo/kronika/gamedays/expectations.json"
GAMEDAY_NAME="platform-resilience"
# What the DR examples left in Krönika. The function is the one of the
# Krönika demo (demo/kronika/org.yaml) that binds their target,
# demo-postgres.
DR_CHECK="${REPO_ROOT}/scripts/dr-check.py"
DR_FUNCTION="cif-0001"
DR_WAIT="${DR_WAIT:-30}"
# The incident the seed of the Krönika demo imports, and the check that
# asks Krönika for it.
INCIDENT_CHECK="${REPO_ROOT}/scripts/incident-check.py"
INCIDENT_FILE="${REPO_ROOT}/demo/kronika/incidents/demo-incident.json"
INCIDENT_WAIT="${INCIDENT_WAIT:-30}"
CONNECTOR_WAIT="${CONNECTOR_WAIT:-240}"
# The GameDay campaign the seed ran, which must have ended.
SEED_CHECK="${REPO_ROOT}/scripts/seed-check.py"
SEED_WAIT="${SEED_WAIT:-30}"
SIGNOZ_WAIT="${SIGNOZ_WAIT:-60}"
# What the journal of each experiment of the Krönika seed must hold.
SEED_EXPECTATIONS="${REPO_ROOT}/demo/kronika/experiments/expectations.json"
# The Tour step From SLO to DORA: the check asks for its example through
# tumult-mcp, with the token for MCP of demo-tour, as the Tour does. Its
# evidence is judged by the same expectations file, under the proof
# demo-check.
SLO_DORA_CHECK="${REPO_ROOT}/scripts/slo-dora-check.py"
SLO_DORA_WAIT="${SLO_DORA_WAIT:-60}"
TOUR_TOKEN_FILE=/lab-daemon/demo-tour.token

# Journals and run logs of this check. See the header.
WORK=""
KEEP_WORK=0
JOURNAL_FAILS=0

# A value of .env: the last one when the key is there twice, empty when
# there is no .env.
env_value() {
  [[ -f "$ENV_FILE" ]] || return 0
  sed -n "s/^$1=//p" "$ENV_FILE" | tail -1
}

# The host port that the setting $1 gives, or the default $2: the shell of
# the caller first, then .env, as compose reads them.
host_port() {
  local port="${!1:-}"
  [[ -n "$port" ]] || port="$(env_value "$1")"
  echo "${port:-$2}"
}
# tumult-mcp and the metrics of the collector, on the ports of .env.
MCP_URL="${MCP_URL:-http://127.0.0.1:$(host_port TUMULT_MCP_PORT 3100)}"

# Containers that carry a healthcheck we wait on. demo-collector is excluded:
# its image is distroless (no in-container probe possible), so its readiness is
# instead proven by the span-throughput assertion at the end of the sweep.
HEALTH_CONTAINERS=(demo-postgres demo-postgres-standby demo-app demo-sshd demo-mcp demo-docker-proxy)
# SigNoz runs unless SIGNOZ=0 left it out of the stack.
SIGNOZ="${SIGNOZ:-$(env_value SIGNOZ)}"
[[ "${SIGNOZ:-1}" != 0 ]] && HEALTH_CONTAINERS+=(demo-signoz demo-signoz-clickhouse demo-signoz-ingester)

HEALTH_TIMEOUT="${HEALTH_TIMEOUT:-240}"
COLLECTOR_METRICS_URL="${COLLECTOR_METRICS_URL:-http://localhost:$(host_port COLLECTOR_METRICS_PORT 18888)/metrics}"

# The Krönika the checks ask, and its token: the one of the stack (see
# kronika_of_stack), or with --starmap-only the daemon STARMAP_URL names.
KRONIKA_URL=""
KRONIKA_TOKEN=""
STARMAP_URL="${STARMAP_URL:-}"
STARMAP_WAIT="${STARMAP_WAIT:-90}"
STARMAP_ONLY=0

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
# The directory of this run is removed on every way out, an interrupt
# included, unless a journal in it was not as expected.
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
# The full check and the warm-up drive the demo through Docker. Say so
# once, before anything runs, instead of once per step that cannot find
# the command.
require_docker() {
  local tool
  for tool in docker "${COMPOSE%% *}"; do
    command -v "$tool" >/dev/null 2>&1 && continue
    fail "'${tool}' is not installed or not on PATH: this check runs the demo through Docker. Without Docker, only the Star Map of a Krönika that is already running can be checked: $0 --starmap-only (STARMAP_URL=http://host:port for another one than the Krönika of the stack)"
    return 1
  done
}

# ── The stack ─────────────────────────────────────────────────────
# Delete all the data of the stack and start it again from nothing. The
# daemon stores entity events, whatever .env says, so the Star Map shows
# the host of the demo.
start_stack() {
  local rc=0
  echo "Starting the stack from nothing (scripts/demo-up.sh --check)..."
  KRONIKA_ENTITY_EVENTS=on sh "$LAUNCHER" --check </dev/null || rc=$?
  if [[ $rc -ne 0 ]]; then
    fail "the stack did not start: scripts/demo-up.sh --check ended with ${rc}"
    return 1
  fi
  pass "the stack started from nothing"
}

# The Krönika of the stack: its port on the host and the token of admin,
# as scripts/demo-up.sh left them in .env. Read once the stack is up: the
# start moves Krönika to another port when another container holds 14318.
kronika_of_stack() {
  local port="${KRONIKA_HOST_HTTP_PORT:-$(env_value KRONIKA_HOST_HTTP_PORT)}"
  KRONIKA_URL="http://127.0.0.1:${port:-14318}"
  KRONIKA_TOKEN="$(env_value KRONIKA_BOOTSTRAP_TOKEN)"
  [[ -n "$KRONIKA_TOKEN" ]] && return 0
  fail "there is no KRONIKA_BOOTSTRAP_TOKEN in ${ENV_FILE}, so the checks cannot ask Krönika"
  return 1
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

# ── Seed ──────────────────────────────────────────────────────────
# Judge the seed of Krönika by the journals it left in its container. The
# container stays after the seed ends, until the stack goes down. Sets
# JOURNAL_FAILS to the number of failed lines.
check_seed() {
  local id code
  JOURNAL_FAILS=1
  if ! work_dir || ! mkdir -p "${WORK}/seed"; then
    fail "seed: cannot make a directory for its journals"
    return 1
  fi
  id="$($COMPOSE ps -aq seed </dev/null 2>/dev/null)" || id=""
  if [[ -z "$id" ]]; then
    fail "seed: the stack has no seed container"
    return 1
  fi
  code="$(docker wait "$id" </dev/null 2>&1)" || code="unknown (${code})"
  if [[ "$code" != 0 ]]; then
    fail "seed: it ended with exit ${code}: $(seed_said "$id")"
    return 1
  fi
  if ! docker cp "${id}:/tmp/journals/." "${WORK}/seed" </dev/null >/dev/null 2>&1; then
    fail "seed: its journals could not be copied out of its container"
    return 1
  fi
  check_journals kronika-seed "$SEED_EXPECTATIONS" "${WORK}/seed" "seed: "
}

# What the seed container `$1` said of the parts that failed.
seed_said() {
  local said
  said="$(docker logs "$1" </dev/null 2>&1 | grep FAILED | tail -n 5 | tr '\n' ' ')" || said=""
  echo "${said:-see docker logs of the seed}"
}

# Ask Krönika whether the GameDay campaign of the seed ended.
assert_seed_gameday() {
  local rc=0 out
  out="$(TUMULT_DAEMON_TOKEN="$KRONIKA_TOKEN" python3 "$SEED_CHECK" "$KRONIKA_URL" \
    --expectations "$GAMEDAY_EXPECTATIONS" --wait "$SEED_WAIT" 2>&1)" || rc=1
  if [[ -z "$out" ]]; then
    fail "gameday: the check printed nothing"
    rc=1
  elif ! report_lines <<<"$out"; then
    rc=1
  fi
  return $rc
}

# ── Sweep ─────────────────────────────────────────────────────────
# The token for MCP of the user demo-tour, which lab-setup wrote to a volume
# that only labs reads. The Tour asks for its runs with it.
MCP_TOKEN=""
tour_token() {
  [[ -n "$MCP_TOKEN" ]] && return 0
  MCP_TOKEN="$($COMPOSE exec -T labs cat "$TOUR_TOKEN_FILE" </dev/null 2>/dev/null)" || MCP_TOKEN=""
  [[ -n "$MCP_TOKEN" ]] && return 0
  fail "labs has no ${TOUR_TOKEN_FILE}, the token for tumult-mcp. See: $COMPOSE logs lab-setup"
  return 1
}

# Ask for one experiment as the Tour does, approve it as admin, and keep its
# evidence. A run that gives none leaves no file, so the journal check fails
# it; the reason is printed here.
ask_for_run() {
  local name="$1" rc=0 line status
  local out="${WORK}/sweep/${name}"
  rm -f "${out}.journal.toon"
  TUMULT_DAEMON_TOKEN="$KRONIKA_TOKEN" MCP_TOKEN="$MCP_TOKEN" \
    python3 "$STACK_RUN" "$KRONIKA_URL" --mcp "$MCP_URL" \
    --experiment "/demo/experiments/${name}.toon" \
    --definition "${REPO_ROOT}/demo/experiments/${name}.toon" \
    --journal "${out}.journal.toon" --wait "$RUN_WAIT" \
    </dev/null >"${out}.log" 2>&1 || rc=$?
  while IFS= read -r line; do info "${line#ok   }"; done \
    < <(grep -E '^(ok   |FAIL )' "${out}.log")
  status="$(sed -n 's/^Status: //p' "${out}.log" | head -1)"
  info "${name}  (${status:-no status}, exit ${rc})"
}

# `tumult run` in the container of tumultd is the CLI: it reads no
# TUMULT_TOOL_POLICY, only the file in its home. Give it the policy of the
# demo, for the SSH commands of demo-ssh, which need an exact entry on the
# CLI too. The home of the user is read-only there, so it gets one in /tmp.
CLI_HOME=/tmp/demo-warm-up
give_the_cli_the_demo_policy() {
  # shellcheck disable=SC2016 # the shell of the container fills these in
  $COMPOSE exec -T tumultd sh -c \
    'umask 077 && mkdir -p "$1/.tumult" && cp "$TUMULT_TOOL_POLICY" "$1/.tumult/tools.toon"' \
    sh "$CLI_HOME" </dev/null >"${WORK}/cli-policy.log" 2>&1
}

# Run one experiment with the CLI in the container of tumultd, as a person
# there does, and bring its journal out. $2 is the directory of the
# experiment in the container, and $3 the directory of this check that takes
# the evidence. The journal of an earlier run is
# removed first, so a run that writes none leaves none. The CLI sends the
# journal to the daemon with the bootstrap token that its container has.
# -T: no TTY (safe under make / CI); stdin is not the caller's.
run_with_the_cli() {
  local name="$1" from="${2:-/demo/experiments}" into="${3:-sweep}" rc=0 status
  local journal="${CLI_HOME}/${name}.journal.toon"
  local out="${WORK}/${into}/${name}"
  $COMPOSE exec -T tumultd rm -f "$journal" </dev/null >/dev/null 2>&1 || true
  # shellcheck disable=SC2016 # the shell of the container fills these in
  $COMPOSE exec -T \
    -e "HOME=${CLI_HOME}" -e TUMULT_DAEMON_URL=http://localhost:4318 \
    -e OTEL_EXPORTER_OTLP_ENDPOINT=http://tumult-collector:4317 \
    -e OTEL_SERVICE_NAME=tumult -e TUMULT_OTEL_ENABLED=true \
    tumultd sh -c 'mkdir -p "$HOME" && cd "$HOME" && TUMULT_DAEMON_TOKEN="$KRONIKA_BOOTSTRAP_TOKEN" exec "$@"' sh \
    tumult run "${from}/${name}.toon" --journal-path "$journal" --force \
    </dev/null >"${out}.log" 2>&1 || rc=$?
  if ! $COMPOSE exec -T tumultd cat "$journal" </dev/null >"${out}.journal.toon" 2>/dev/null; then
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
  if [[ "$MODE" == "populate" ]]; then
    if ! give_the_cli_the_demo_policy; then
      warn "sweep: the CLI in tumultd could not get the demo policy: $(tail -1 "${WORK}/cli-policy.log")"
    fi
    for name in "${SWEEP[@]}"; do
      run_with_the_cli "$name"
    done
    $COMPOSE exec -T tumultd rm -rf "$CLI_HOME" </dev/null >/dev/null 2>&1 || true
    return 0
  fi
  tour_token || return 1
  echo "Each run is asked for as demo-tour and approved by this check as admin, another user."
  for name in "${SWEEP[@]}"; do
    ask_for_run "$name"
  done
  # The first runs once more in the same stack, and the journal check judges
  # that run: a run that completes leaves no fault behind to refuse it.
  if [[ ${#SWEEP[@]} -gt 0 ]]; then
    ask_for_run "${SWEEP[0]}"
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
# make the pair again after the last one. Each is a recovery drill: its method
# recovers, and nothing undoes its fault, so the daemon refuses it from an
# agent. The check runs it with the CLI, as a person does.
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
  if ! give_the_cli_the_demo_policy; then
    fail "examples: the CLI in tumultd could not get the demo policy: $(tail -1 "${WORK}/cli-policy.log")"
    return 1
  fi
  echo "Running the examples in the demo (${#EXAMPLE_SWEEP[@]})..."
  for name in "${EXAMPLE_SWEEP[@]}"; do
    reset_postgres_pair || return 1
    run_with_the_cli "$name" /demo/examples examples
    recovery_line "${WORK}/examples/${name}.journal.toon"
  done
  $COMPOSE exec -T tumultd rm -rf "$CLI_HOME" </dev/null >/dev/null 2>&1 || true
  reset_postgres_pair
}

# Run the demo GameDay with the CLI in the demo and bring its journal out.
# The CLI reads the experiments of a GameDay next to its file and writes
# its journal there, so both are copied to a directory of the container.
run_demo_gameday() {
  local out rc=0 score
  local dir="/tmp/demo-check-gameday"
  # scripts/demo-up.sh writes the token once tumultd answers. Without it the
  # daemon rejects the journals of the CLI in tumult-mcp.
  if [[ -z "$(env_value TUMULT_MCP_DAEMON_TOKEN)" ]]; then
    fail "gameday: there is no TUMULT_MCP_DAEMON_TOKEN in ${ENV_FILE}, so Krönika would reject the runs of the CLI in tumult-mcp. Run make demo: it makes one"
    return 1
  fi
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

# SigNoz holds traces of demo-app: its own collector took them. The traces
# reach tumult-collector also when SigNoz takes none.
assert_signoz() {
  [[ "${SIGNOZ:-1}" != 0 ]] || return 0
  local spans="" deadline=$((SECONDS + SIGNOZ_WAIT))
  while :; do
    spans="$($COMPOSE exec -T signoz-clickhouse clickhouse client -q \
      "SELECT count() FROM signoz_traces.distributed_signoz_index_v3 WHERE serviceName = 'demo-app'" \
      </dev/null 2>/dev/null)" || spans=""
    if [[ "$spans" =~ ^[1-9][0-9]*$ ]]; then
      pass "telemetry — SigNoz holds ${spans} spans of demo-app"
      return 0
    fi
    [[ $SECONDS -lt $deadline ]] || break
    sleep 2
  done
  fail "telemetry — SigNoz holds no span of demo-app. See: docker logs demo-signoz-ingester"
  return 1
}

# Krönika reads SigNoz with the key that make demo made, shows what it saw on
# the Star Map, and tells it of each finished run.
assert_connector() {
  [[ "${SIGNOZ:-1}" != 0 ]] || return 0
  local rc=0 out runs
  echo ""
  echo "Asking Krönika what it reads from SigNoz..."
  out="$(TUMULT_DAEMON_TOKEN="$KRONIKA_TOKEN" python3 "${REPO_ROOT}/scripts/connector-check.py" \
    "$KRONIKA_URL" --name signoz-demo --service demo-app --wait "$CONNECTOR_WAIT" 2>&1)" || rc=1
  if [[ -z "$out" ]]; then
    fail "connector: the check printed nothing"
    rc=1
  elif ! report_lines <<<"$out"; then
    rc=1
  fi
  runs="$($COMPOSE exec -T signoz-clickhouse clickhouse client -q \
    "SELECT count() FROM signoz_traces.distributed_signoz_index_v3 WHERE name = 'tumult.run'" \
    </dev/null 2>/dev/null)" || runs=""
  if [[ "$runs" =~ ^[1-9][0-9]*$ ]]; then
    pass "connector: SigNoz holds ${runs} runs that Krönika told it of"
  else
    fail "connector: SigNoz holds no run that Krönika told it of. See: docker logs demo-signoz-ingester"
    rc=1
  fi
  return $rc
}

# ── Krönika assertions ────────────────────────────────────────────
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

# Ask Krönika what the DR examples left there.
assert_dr() {
  local rc=0 out
  out="$(TUMULT_DAEMON_TOKEN="$KRONIKA_TOKEN" python3 "$DR_CHECK" "$KRONIKA_URL" \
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

# Ask Krönika for the incident its seed imported.
assert_incidents() {
  local rc=0 out
  out="$(TUMULT_DAEMON_TOKEN="$KRONIKA_TOKEN" python3 "$INCIDENT_CHECK" "$KRONIKA_URL" \
    --file "$INCIDENT_FILE" --wait "$INCIDENT_WAIT" 2>&1)" || rc=1
  if [[ -z "$out" ]]; then
    fail "incidents: the check printed nothing"
    rc=1
  elif ! report_lines <<<"$out"; then
    rc=1
  fi
  return $rc
}

# Walk the Tour step From SLO to DORA: the advice of the SLOs, the run of
# the SLO example, asked for through tumult-mcp and approved as admin, then
# the run on the page of its SLO and in the DORA evidence of Demo Firm. Then
# judge its evidence.
assert_slo_to_dora() {
  local rc=0 out
  if ! work_dir || ! mkdir -p "${WORK}/slo"; then
    fail "slo: cannot make a directory for the journal"
    return 1
  fi
  tour_token || return 1
  out="$(TUMULT_DAEMON_TOKEN="$KRONIKA_TOKEN" MCP_TOKEN="$MCP_TOKEN" \
    python3 "$SLO_DORA_CHECK" "$KRONIKA_URL" --mcp "$MCP_URL" \
    --journal "${WORK}/slo/api-worker-jobs-slo.journal.toon" --wait "$SLO_DORA_WAIT" 2>&1)" || rc=1
  if [[ -z "$out" ]]; then
    fail "slo: the check printed nothing"
    rc=1
  elif ! report_lines <<<"$out"; then
    rc=1
  fi
  check_journals demo-check "$SEED_EXPECTATIONS" "${WORK}/slo" "slo: journal " \
    || FAILURES=$((FAILURES + JOURNAL_FAILS))
  [[ $rc -eq 0 ]] || KEEP_WORK=1
  return $rc
}

# The Star Map of the Krönika of the stack, or with --starmap-only of the
# daemon STARMAP_URL names. Only the full check writes (it suppresses a
# risk): it deleted the data of the stack when it started.
assert_starmap() {
  local rc=0 out url="$KRONIKA_URL" token="$KRONIKA_TOKEN"
  local -a flags=()
  if [[ $STARMAP_ONLY -eq 1 && -n "$STARMAP_URL" ]]; then
    url="$STARMAP_URL"
    token="${STARMAP_TOKEN:-}"
  else
    # The seed sent the daemon the declared topology of the demos, and the
    # collector sends it the traces of the demo and the host it runs on.
    flags+=(--topology "${REPO_ROOT}/demo/kronika/topology.toml" --ext-peers --hosts)
    [[ $STARMAP_ONLY -eq 1 ]] || flags+=(--write)
  fi
  out="$(STARMAP_TOKEN="$token" python3 "${REPO_ROOT}/scripts/starmap-check.py" \
    "$url" --wait "$STARMAP_WAIT" ${flags[@]+"${flags[@]}"} 2>&1)" || rc=1
  if [[ -z "$out" ]]; then
    fail "star map — the check printed nothing"
    rc=1
  elif ! report_lines <<<"$out"; then
    rc=1
  fi
  return $rc
}

# --starmap-only: the daemon of STARMAP_URL, else the Krönika of the stack.
starmap_only() {
  [[ -n "$STARMAP_URL" ]] || kronika_of_stack || return 1
  assert_starmap
}

# The row of the Docker proxy: whether Docker answers through it, and the
# share of the calls of this check that Docker answered, with its SLO.
assert_docker_proxy() {
  local out rc=0
  out="$($COMPOSE exec -T docker-proxy python -B /proxy.py --status </dev/null 2>&1)" || rc=1
  if [[ $rc -eq 0 ]]; then
    pass "${out}"
    return 0
  fi
  fail "${out:-docker-proxy: the check printed nothing}"
  return 1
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
if [[ "$MODE" == "full" && $STARMAP_ONLY -eq 0 ]]; then
  echo "demo-check deletes all the data of the demo stack, Krönika and SigNoz with it, and starts the stack again from nothing."
fi
echo "=================================================================="
echo " Tumult demo check — mode: ${MODE}"
echo "=================================================================="

if [[ $STARMAP_ONLY -eq 1 ]]; then
  echo ""
  echo "Asserting the Star Map of the Krönika demo..."
  starmap_only || record_fail
  finish
fi

if ! require_docker; then
  [[ "$MODE" == "populate" ]] && exit 0
  exit 1
fi

if [[ "$MODE" == "full" ]]; then
  echo ""
  if ! start_stack || ! kronika_of_stack; then
    record_fail
    finish
  fi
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

echo "Checking the journal of each run of the Krönika seed against demo/kronika/experiments/expectations.json..."
check_seed || FAILURES=$((FAILURES + JOURNAL_FAILS))
echo "Asking Krönika whether the GameDay campaign of its seed ended..."
assert_seed_gameday || record_fail

echo ""
if sweep; then
  echo ""
  echo "Checking the journal of each run against demo/experiments/expectations.json..."
  check_journals demo-check "$EXPECTATIONS" "${WORK}/sweep" "" \
    || FAILURES=$((FAILURES + JOURNAL_FAILS))
else
  record_fail
fi

echo ""
if sweep_examples; then
  echo "Checking the journal of each example against examples/expectations.json..."
  check_journals demo-check "$EXAMPLES" "${WORK}/examples" "example: " \
    || FAILURES=$((FAILURES + JOURNAL_FAILS))
  echo ""
  echo "Asking Krönika what the DR examples left there..."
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
echo "Walking the Tour step From SLO to DORA..."
assert_slo_to_dora || record_fail

echo ""
echo "Asserting telemetry landed..."
assert_telemetry || record_fail
assert_signoz || record_fail
assert_connector || record_fail
echo ""
echo "Asking the Docker proxy for its health and its SLO..."
assert_docker_proxy || record_fail
echo ""
echo "Asking Krönika for the incident its seed imported..."
assert_incidents || record_fail
echo ""
echo "Asserting the Star Map of the Krönika demo..."
assert_starmap || record_fail

finish
