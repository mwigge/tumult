#!/usr/bin/env bash
# Topology suggestion live proof: a fresh daemon on a temp lake takes spans
# over OTLP/HTTP that show services calling each other, `tumult topology
# suggest` proposes the calls the declared topology lacks, the file is
# checked as a reviewer would, `tumult topology import` loads it into the
# stopped lake, and the Star Map then shows the edge as declared. No
# docker and no mocks. Exit non-zero on any failed expectation. Run it
# three times in a row before a release.
#
#   (cd web && npm ci && npm run build) && cargo build -p tumultd -p tumult-cli
#   bash scripts/proof/topology-suggest/proof.sh [run-number]
#
# The daemon listens on two ports that are free when the proof starts, and
# every post is preceded by a check that the listener on the HTTP port is
# the daemon this script started. Work files land under $PROOF_WORK/run-<n>
# (default: a new temp dir).
set -euo pipefail
S="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$S/../../.." && pwd)"
BIN=${TUMULT_BIN_DIR:-$REPO/target/debug}
OTLP=$REPO/scripts/proof/dora-score/otlp.py

pass() { echo "  ok   $1"; }
fail() { echo "  FAIL $1"; exit 1; }

RUN=${1:-1}
[[ "$RUN" =~ ^[0-9]{1,6}$ ]] || fail "run number must be digits, got '$RUN'"
if [[ -n "${PROOF_WORK:-}" ]]; then
    mkdir -p -- "$PROOF_WORK"
    ROOT=$(cd -- "$PROOF_WORK" && pwd -P)
else
    ROOT=$(mktemp -d -t topology-suggest-proof.XXXXXX)
    ROOT=$(cd -- "$ROOT" && pwd -P)
fi
case "$ROOT" in
    /|"$HOME"|"$REPO"|"$REPO"/*) fail "refusing to work under '$ROOT'" ;;
    /*) ;;
    *) fail "the work root must be an absolute path, got '$ROOT'" ;;
esac
WORK=$ROOT/run-$RUN
[[ ! -L "$WORK" ]] || fail "'$WORK' is a symbolic link"
rm -rf -- "$WORK"
mkdir -p -- "$WORK"

[[ -x "$BIN/tumultd" ]] || fail "no tumultd in $BIN (cargo build -p tumultd)"
[[ -x "$BIN/tumult" ]] || fail "no tumult in $BIN (cargo build -p tumult-cli)"
command -v ss >/dev/null || fail "ss (iproute2) is needed to check who listens on the proof port"

read -r GRPC_PORT HTTP_PORT < <(python3 -c '
import socket
socks = [socket.socket() for _ in range(2)]
for s in socks: s.bind(("127.0.0.1", 0))
print(*[s.getsockname()[1] for s in socks])')
[[ "$GRPC_PORT" =~ ^[0-9]+$ && "$HTTP_PORT" =~ ^[0-9]+$ ]] || fail "could not find two free ports"

# The daemon and the CLI work on the lake of this run only, and keep
# nothing in the home of the user.
export HOME=$WORK
export TUMULT_LAKE_PATH=$WORK/lake.duckdb
export KRONIKA_OTLP_GRPC_ADDR=127.0.0.1:$GRPC_PORT
export KRONIKA_OTLP_HTTP_ADDR=127.0.0.1:$HTTP_PORT
export KRONIKA_METRICS_DIR=$REPO/metrics
unset TUMULT_DAEMON_URL TUMULT_DAEMON_TOKEN
URL=http://127.0.0.1:$HTTP_PORT

py() { python3 -c "import json,sys; d=json.load(sys.stdin); $1"; }
tumult() { (cd "$WORK" && "$BIN/tumult" "$@"); }

DPID=
own_daemon() {
    [[ -n "$DPID" ]] || fail "no daemon started"
    kill -0 "$DPID" 2>/dev/null || { tail -20 "$WORK/tumultd.log"; fail "the proof daemon (pid $DPID) is not running"; }
    local listeners
    listeners=$(ss -H -ltnp "sport = :$HTTP_PORT")
    [[ -n "$listeners" ]] || fail "nothing listens on port $HTTP_PORT"
    if grep -v "pid=$DPID," <<<"$listeners" | grep -q .; then
        fail "port $HTTP_PORT is held by another process: $listeners"
    fi
}
start_daemon() {
    if [[ -n "$(ss -H -ltn "sport = :$HTTP_PORT")" || -n "$(ss -H -ltn "sport = :$GRPC_PORT")" ]]; then
        fail "port $HTTP_PORT or $GRPC_PORT was taken before the daemon started"
    fi
    RUST_LOG=warn "$BIN/tumultd" serve >>"$WORK/tumultd.log" 2>&1 &
    DPID=$!
    for _ in $(seq 1 60); do
        kill -0 "$DPID" 2>/dev/null || { cat "$WORK/tumultd.log"; fail "the daemon exited at start"; }
        curl -fs "$URL/healthz" >/dev/null 2>&1 && break
        sleep 0.5
    done
    curl -fs "$URL/healthz" >/dev/null || { cat "$WORK/tumultd.log"; fail "daemon did not come up"; }
    own_daemon
}
stop_daemon() {
    [[ -n "$DPID" ]] || return 0
    kill "$DPID" 2>/dev/null || true
    wait "$DPID" 2>/dev/null || true
    DPID=
}
trap stop_daemon EXIT

# One OTLP request of spans of one service, posted to the proof daemon.
send() { # <service> <otlp.py arguments>
    local service=$1
    shift
    own_daemon
    python3 "$OTLP" --service "$service" --resource deployment.environment.name=proof "$@" |
        curl -fsS --data-binary @- -H 'content-type: application/x-protobuf' "$URL/v1/traces" >/dev/null
}
# One call from <client> to <server>: a span of each in one trace, the
# span of the server under the span of the client.
call() { # <number> <client> <server>
    local trace parent child
    trace=$(printf '%032x' "$1")
    parent=$(printf '%016x' "$((2 * $1))")
    child=$(printf '%016x' "$((2 * $1 + 1))")
    send "$2" --trace-id "$trace" --span-id "$parent"
    send "$3" --trace-id "$trace" --span-id "$child" --parent-span-id "$parent"
}
# Wait until the Star Map passes the check $1, saving it to $2.
map_passes() { # <python check> <file>
    for _ in $(seq 1 60); do
        curl -fs -H 'Cache-Control: no-cache' "$URL/api/starmap?range=7d" >"$2"
        py "$1" <"$2" 2>"$WORK/check.err" && return 0
        sleep 0.5
    done
    cat "$WORK/check.err"
    return 1
}

echo "[1] declare gateway -> checkout and gateway -> auth on a stopped lake"
start_daemon
stop_daemon
cat >"$WORK/declared.toml" <<'TOML'
[[service]]
name = "gateway"
depends_on = ["checkout", "auth"]
tier = "edge"
owner = "team-edge"

[[service]]
name = "checkout"

[[service]]
name = "auth"
TOML
[[ "$(tumult topology import declared.toml)" == "imported 3 services, 2 dependencies from source file" ]] ||
    fail "the declared topology was not imported"
pass "3 services, 2 dependencies declared"

echo "[2] start tumultd and post spans: gateway calls checkout, checkout calls ledger twice and a database"
start_daemon
call 1 gateway checkout
call 2 checkout ledger
call 3 checkout ledger
send checkout --kind client --name "SELECT orders" \
    --attr db.system.name=postgresql --attr server.address=payments-db
pass "seven OTLP requests accepted"

echo "[3] the Star Map shows checkout -> ledger as observed, not declared"
before='
edges = {e["id"]: e for e in d["edges"]}
e = edges["svc:checkout|calls|svc:ledger"]
assert (e["source"], e["weight"]) == ("observed", 2), e
assert "svc:checkout|depends_on|svc:ledger" not in edges
assert edges["svc:gateway|depends_on|svc:checkout"]["source"] == "declared"
assert any(n["id"] == "ext:payments-db" for n in d["nodes"])
'
map_passes "$before" "$WORK/map-before.json" || fail "the Star Map never showed the calls"
pass "observed call checkout -> ledger (2), no declared edge for it; ext:payments-db on the map"

echo "[4] tumult topology suggest through the daemon prints what the daemon serves"
curl -fsS "$URL/api/topology/suggest" -o "$WORK/served.toml"
TUMULT_DAEMON_URL=$URL tumult topology suggest >"$WORK/printed.toml"
cmp -s "$WORK/served.toml" "$WORK/printed.toml" || fail "the CLI printed another text than GET /api/topology/suggest"
note=$(TUMULT_DAEMON_URL=$URL tumult topology suggest --output suggested.toml)
[[ "$note" == *"suggested.toml"*"tumult topology import"* ]] || fail "no note on the written file: $note"
cmp -s "$WORK/served.toml" "$WORK/suggested.toml" || fail "--output wrote another text"
pass "stdout, --output and the endpoint hold one text"

echo "[5] review: the file keeps the declared topology and adds checkout -> ledger with its counts"
python3 - "$WORK/suggested.toml" <<'PY' || fail "the suggestion does not read as expected"
import sys, tomllib
text = open(sys.argv[1]).read()
doc = {s["name"]: s for s in tomllib.loads(text)["service"]}
assert sorted(doc) == ["auth", "checkout", "gateway", "ledger"], sorted(doc)
assert doc["gateway"]["depends_on"] == ["checkout", "auth"], doc["gateway"]
assert (doc["gateway"]["tier"], doc["gateway"]["owner"]) == ("edge", "team-edge")
assert doc["checkout"]["depends_on"] == ["ledger"], doc["checkout"]
assert '    "ledger", # observed: 2 calls in 7d, 0 errors\n' in text, text
assert text.count("# observed:") == 1, text
assert "payments-db" not in text, text
assert "# A suggestion is never evidence." in text, text
PY
pass "gateway keeps checkout and auth (edge, team-edge); checkout -> ledger: 2 calls in 7d, 0 errors; no ext peer"

echo "[6] without a daemon URL, beside the running daemon, the lake is refused with the way through it"
if tumult topology suggest >"$WORK/beside.out" 2>"$WORK/beside.err"; then
    fail "a suggestion read the lake the daemon holds"
fi
grep -q "in use by another Tumult process" "$WORK/beside.err" || { cat "$WORK/beside.err"; fail "not the one-writer error"; }
grep -q "TUMULT_DAEMON_URL" "$WORK/beside.err" || { cat "$WORK/beside.err"; fail "no way through the daemon"; }
pass "refused: one writer, set TUMULT_DAEMON_URL"

echo "[7] stop tumultd: the stopped lake suggests the same file"
stop_daemon
tumult topology suggest >"$WORK/stopped.toml"
cmp -s "$WORK/suggested.toml" "$WORK/stopped.toml" || {
    diff "$WORK/suggested.toml" "$WORK/stopped.toml" || true
    fail "the stopped lake suggested another file"
}
pass "the daemon and the stopped lake give one text"

echo "[8] import the reviewed file on the stopped lake"
[[ "$(tumult topology import suggested.toml)" == "imported 4 services, 3 dependencies from source file" ]] ||
    fail "the suggestion was not imported"
pass "4 services, 3 dependencies declared"

echo "[9] start tumultd: the Star Map shows checkout -> ledger as declared, beside the old edges"
start_daemon
after='
edges = {e["id"]: e for e in d["edges"]}
for edge in ["svc:checkout|depends_on|svc:ledger", "svc:gateway|depends_on|svc:checkout", "svc:gateway|depends_on|svc:auth"]:
    assert edges[edge]["source"] == "declared", (edge, edges.get(edge))
assert edges["svc:checkout|calls|svc:ledger"]["source"] == "observed"
'
map_passes "$after" "$WORK/map-after.json" || fail "the Star Map does not show the imported edge as declared"
curl -fsS "$URL/api/topology/suggest" -o "$WORK/again.toml"
grep -q "# observed:" "$WORK/again.toml" && fail "a declared call was suggested again"
grep -q "is missing from the declared topology" "$WORK/again.toml" || fail "the new suggestion does not say all calls are declared"
pass "checkout -> ledger declared; the old edges kept; nothing left to suggest"

echo "ALL TOPOLOGY-SUGGEST PROOF CHECKS PASSED (run $RUN)"
