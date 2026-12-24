#!/bin/sh
# Tumult demo: an agent asks for the experiments of a GameDay
#
# An agent looks at each fault experiment of the Q2 PostgreSQL GameDay over
# MCP, asks for it, and follows it. The daemon judges each one. You approve
# it here, as the person who did not ask. The fault then runs against the
# real PostgreSQL target.
#
# Prerequisites: Docker, curl, python3, and the binaries:
#   cargo build --release -p tumult-mcp -p tumultd
#
# Usage:
#   ./scripts/gameday-demo.sh [--yes]
#
#   --yes  approve each run without a question, for a run with no terminal
#
# What happens:
#   1. Starts the chaos targets (PostgreSQL, Redis, Kafka, SSH)
#   2. Starts tumultd on loopback, with a new lake in a temp folder and a
#      tool policy that names the one container of the experiments
#   3. Makes the operator olga and a token for MCP of hers
#   4. Starts tumult-mcp (Streamable HTTP) beside that daemon
#   5. As the agent of olga: tumult_dry_run, then tumult_submit_run
#   6. As the admin: approves the run, when you say yes
#   7. As the agent: tumult_run_status until it ended, tumult_run_findings
#   8. Stops both servers and removes the temp folder
#
# The shared load and the score of the GameDay need the whole campaign:
#   tumult gameday run gamedays/q2-postgres-resilience.gameday.toon --force

set -eu

PROJECT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
HOST="127.0.0.1"
MCP_PORT="${MCP_PORT:-3100}"
DAEMON_PORT="${DAEMON_PORT:-4418}"
GRPC_PORT="${GRPC_PORT:-4417}"
MCP="http://${HOST}:${MCP_PORT}/mcp"
DAEMON="http://${HOST}:${DAEMON_PORT}"
EXPERIMENTS="${EXPERIMENTS:-pg-connection-kill pg-container-pause pg-cpu-stress pg-mem-stress}"
MCP_PID=""
DAEMON_PID=""
WORK=""

YES=0
case "${1:-}" in
    --yes) YES=1 ;;
    "") ;;
    *)
        echo "usage: $0 [--yes]" >&2
        exit 2
        ;;
esac

# ── Helpers ──────────────────────────────────────────────────

cleanup() {
    echo ""
    echo "Cleaning up..."
    for pid in $MCP_PID $DAEMON_PID; do
        kill "$pid" 2>/dev/null && wait "$pid" 2>/dev/null || true
    done
    [ -n "$WORK" ] && rm -rf "$WORK"
    echo "Both servers stopped. './start.sh down' stops the targets."
}
trap cleanup EXIT

binary() {
    if [ -x "./target/release/$1" ]; then
        echo "./target/release/$1"
    elif command -v "$1" >/dev/null 2>&1; then
        command -v "$1"
    else
        echo "Error: $1 not found. Build it: cargo build --release -p $1" >&2
        exit 1
    fi
}

random() {
    od -An -N24 -tx1 /dev/urandom | tr -d ' \n'
}

# A value of the JSON on stdin, by its path, such as facts.approval.pin.
field() {
    python3 -c '
import json, sys
value = json.load(sys.stdin)
for name in sys.argv[1].split("."):
    value = value[int(name)] if isinstance(value, list) else value.get(name)
    if value is None:
        break
print("" if value is None else value)
' "$1"
}

# api <token> <method> <path> [body]: a request of a person to the daemon.
api() {
    printf 'header = "Authorization: Bearer %s"\n' "$1" |
        curl -s --config - -X "$2" -H 'Content-Type: application/json' \
            ${4:+--data "$4"} "$DAEMON$3"
}

# tool <name> <arguments>: a call of the agent; prints the answer as JSON.
tool() {
    printf 'header = "Authorization: Bearer %s"\n' "$AGENT_TOKEN" |
        curl -s --max-time 60 --config - -X POST "$MCP" \
            -H 'Content-Type: application/json' \
            -H 'Accept: text/event-stream, application/json' \
            -H 'MCP-Protocol-Version: 2026-07-28' \
            -H 'Mcp-Method: tools/call' -H "Mcp-Name: $1" \
            --data "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"$1\",\"arguments\":$2,\"_meta\":{\"io.modelcontextprotocol/protocolVersion\":\"2026-07-28\",\"io.modelcontextprotocol/clientInfo\":{\"name\":\"gameday-demo\",\"version\":\"1.0\"},\"io.modelcontextprotocol/clientCapabilities\":{}}}}" |
        python3 -c '
import json, sys
lines = [l.removeprefix("data:").strip() for l in sys.stdin.read().splitlines()]
answers = [json.loads(l) for l in lines if l.startswith("{")]
answer = next((a for a in answers if a.get("id") == 1), None)
if answer is None or "error" in answer:
    sys.exit(f"the server refused the call: {answer}")
result = answer["result"]
if result.get("isError"):
    sys.exit("refused: " + result["content"][0]["text"])
print(json.dumps(result["structuredContent"]))
'
}

wait_for() {
    for _ in $(seq 1 60); do
        curl -s -o /dev/null "$1" && return 0
        sleep 0.5
    done
    echo "Error: nothing answers at $1" >&2
    exit 1
}

# ── The targets ──────────────────────────────────────────────

cd "$PROJECT_DIR"
TUMULTD="$(binary tumultd)"
TUMULT_MCP="$(binary tumult-mcp)"
WORK="$(mktemp -d)"

echo "── Chaos targets ──"
./start.sh infra 2>&1 | grep -E "Starting|Started" | head -2 || true
sleep 5

# ── The daemon and its people ────────────────────────────────

echo "── The daemon ($DAEMON) ──"
ADMIN_TOKEN="kro_$(random)"
mkdir -m 700 "$WORK/policy"
# A service reaches only the targets its operator lists.
echo 'targets[1]: docker-postgres-1' >"$WORK/policy/tools.toon"
chmod 600 "$WORK/policy/tools.toon"
HOME="$WORK" TUMULT_LAKE_PATH="$WORK/lake.duckdb" TUMULT_ENVIRONMENT=dev \
    TUMULT_TOOL_POLICY="$WORK/policy/tools.toon" \
    KRONIKA_BOOTSTRAP_ADMIN_PASSWORD="$(random)" KRONIKA_BOOTSTRAP_TOKEN="$ADMIN_TOKEN" \
    KRONIKA_OTLP_HTTP_ADDR="$HOST:$DAEMON_PORT" KRONIKA_OTLP_GRPC_ADDR="$HOST:$GRPC_PORT" \
    KRONIKA_METRICS_DIR="$PROJECT_DIR/metrics" \
    "$TUMULTD" serve >"$WORK/tumultd.log" 2>&1 &
DAEMON_PID=$!
wait_for "$DAEMON/api/me"

OLGA="$(api "$ADMIN_TOKEN" POST /api/users '{"username":"olga","role":"operator"}' | field id)"
AGENT_TOKEN="$(api "$ADMIN_TOKEN" POST /api/tokens \
    "{\"name\":\"gameday demo\",\"kind\":\"mcp\",\"user_id\":\"$OLGA\"}" | field token)"
if [ -z "$AGENT_TOKEN" ]; then
    echo "Error: the daemon made no token for MCP; see its log:" >&2
    tail -5 "$WORK/tumultd.log" >&2
    exit 1
fi
echo "  olga is an operator. Her agent has a token for MCP."

echo "── The MCP server ($MCP) ──"
HOME="$WORK" TUMULT_LAKE_PATH="$WORK/mcp.duckdb" TUMULT_MCP_WORKSPACE="$PROJECT_DIR" \
    TUMULT_DAEMON_URL="$DAEMON" TUMULT_MCP_KRONIKA_URL="$DAEMON" \
    "$TUMULT_MCP" --transport http --port "$MCP_PORT" >"$WORK/mcp.log" 2>&1 &
MCP_PID=$!
wait_for "http://${HOST}:$((MCP_PORT + 1))/health"

# ── Each experiment: look, ask, approve, follow ──────────────

approved() {
    [ "$YES" = 1 ] && return 0
    printf '  You are the admin. Approve this run? [y/N] '
    read -r answer </dev/tty
    [ "$answer" = y ] || [ "$answer" = Y ]
}

for name in $EXPERIMENTS; do
    echo ""
    echo "── $name ──"
    run="\"experiment_path\":\"gamedays/$name.toon\",\"environment\":\"lab\""
    seen="$(tool tumult_dry_run "{$run}")"
    if [ "$(echo "$seen" | field facts.allowed)" != True ]; then
        echo "  The daemon would not run it:"
        echo "  $(echo "$seen" | field facts.refusals.0.reason)"
        continue
    fi
    echo "  Tier $(echo "$seen" | field facts.tier), approved by: $(echo "$seen" | field facts.approver_role)"
    hash="$(echo "$seen" | field facts.execution_hash)"
    asked="$(tool tumult_submit_run "{$run,\"execution_hash\":\"$hash\",\"request_key\":\"gameday-demo $name\"}")"
    id="$(echo "$asked" | field facts.run_id)"
    echo "  Asked for: $(echo "$asked" | field facts.state)"
    echo "  Its page:  $(echo "$asked" | field facts.page)"
    if ! approved; then
        echo "  Not approved. It waits until its request expires."
        continue
    fi
    pin="$(echo "$asked" | field facts.approval.pin)"
    binding="$(echo "$asked" | field facts.approval.binding)"
    api "$ADMIN_TOKEN" POST "/api/runs/$id/approve" "{\"pin\":\"$pin\",\"binding\":$binding}" >/dev/null
    state=queued
    while :; do
        status="$(tool tumult_run_status "{\"run_id\":\"$id\"}")"
        state="$(echo "$status" | field facts.state)"
        case "$state" in
            queued | validating | running | stopping) sleep 1 ;;
            *) break ;;
        esac
    done
    echo "  Ended: $state"
    evidence="$(echo "$status" | field facts.experiment_id)"
    if [ -n "$evidence" ]; then
        found="$(tool tumult_run_findings "{\"run_id\":\"$evidence\"}")"
        echo "  Found: $(echo "$found" | field facts.run.status), steps: $(echo "$found" | field facts.steps)"
    fi
done

echo ""
echo "Agent, tumult-mcp, tumultd, your approval, PostgreSQL: each run is in the"
echo "audit trail of the daemon under olga, and names who approved it."
